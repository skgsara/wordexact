//! Deterministic pure-Rust PostScript (Level 3 DSC 3.0) and PDF 1.4 exporters.
//!
//! Uses strictly exact integer math (`1 WPU = 0.06 pt = 6 centipt`;
//! `1/50 pt = 0.02 pt = 2 centipt`) with zero floating-point formatting,
//! zero timestamps, and zero random IDs so output bytes are bit-for-bit
//! identical across Linux, macOS, and Windows.

use crate::sheet::{booklet_sheets, compose_sheets};
use crate::afm::AfmMetrics;
use crate::codes::PageNumberMethod;
use crate::graphics::{DecodedGraphic, DecodedRaster, SharedGraphic};
use crate::layout::{DocumentLayout, FontStyle, PageLayout, PositionedGlyph};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use thiserror::Error;

/// Errors returned by configurable PostScript / PDF export APIs.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ExportError {
    #[error("For booklet printing, each page must be a 1x2 or 2x1 label/subdivided page.")]
    NotABooklet,
    #[error("invalid PFB Type 1 font data: {0}")]
    InvalidPfb(String),
    #[error("invalid page subset specification '{0}'")]
    InvalidPageSpec(String),
    #[error("page subset matched zero pages")]
    EmptyPageSelection,
}

/// Owned Type 1 font payload supplied by a `FontEmbedProvider` for embedding in PS/PDF.
#[derive(Debug, Clone)]
pub struct EmbeddedType1Font {
    pub font_name: String,
    pub afm: AfmMetrics,
    pub pfb_bytes: Vec<u8>,
    /// The style is italic but the font is not: its letters have to be slanted.
    pub slanted: bool,
}

/// Parsed Adobe PFB segments normalized for PostScript PFA and PDF `/FontFile` embedding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PfbSegments {
    pub ascii_header: Vec<u8>,
    pub binary_eexec: Vec<u8>,
    pub ascii_trailer: Vec<u8>,
}

/// Decoupled font embedding source so `wp-core` remains free of filesystem/GUI/FreeType deps.
pub trait FontEmbedProvider {
    fn resolve_type1_font(&self, style: &FontStyle) -> Option<EmbeddedType1Font>;
}

/// Whether exported PS/PDF documents reference Base-14 fonts or embed Type 1 outlines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FontEmbedMode {
    #[default]
    Base14,
    EmbedType1,
}

/// Subset of document pages to include in an export (1-based page numbers in specs/variants).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PageSubset {
    #[default]
    All,
    Range(usize, usize),
    Pages(Vec<usize>),
    OddOnly,
    EvenOnly,
}

impl PageSubset {
    /// Parse a human-friendly page specification (`"all"`, `"odd"`, `"even"`, `"2"`, `"1-3"`, `"1,3-5"`).
    pub fn parse(spec: &str) -> Result<Self, ExportError> {
        let trimmed = spec.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.is_empty() || lower == "all" {
            return Ok(Self::All);
        }
        if lower == "odd" {
            return Ok(Self::OddOnly);
        }
        if lower == "even" {
            return Ok(Self::EvenOnly);
        }
        let mut pages = BTreeSet::new();
        let parts: Vec<&str> = trimmed.split(',').collect();
        let single_range = if parts.len() == 1 {
            parts[0].trim().split_once('-')
        } else {
            None
        };
        if let Some((a_s, b_s)) = single_range {
            let a = a_s
                .trim()
                .parse::<usize>()
                .map_err(|_| ExportError::InvalidPageSpec(spec.to_string()))?;
            let b = b_s
                .trim()
                .parse::<usize>()
                .map_err(|_| ExportError::InvalidPageSpec(spec.to_string()))?;
            if a == 0 || b == 0 || a > b {
                return Err(ExportError::InvalidPageSpec(spec.to_string()));
            }
            return Ok(Self::Range(a, b));
        }
        for raw_part in parts {
            let part = raw_part.trim();
            if part.is_empty() {
                return Err(ExportError::InvalidPageSpec(spec.to_string()));
            }
            if let Some((a_s, b_s)) = part.split_once('-') {
                let a = a_s
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| ExportError::InvalidPageSpec(spec.to_string()))?;
                let b = b_s
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| ExportError::InvalidPageSpec(spec.to_string()))?;
                if a == 0 || b == 0 || a > b {
                    return Err(ExportError::InvalidPageSpec(spec.to_string()));
                }
                for p in a..=b {
                    pages.insert(p);
                }
            } else {
                let p = part
                    .parse::<usize>()
                    .map_err(|_| ExportError::InvalidPageSpec(spec.to_string()))?;
                if p == 0 {
                    return Err(ExportError::InvalidPageSpec(spec.to_string()));
                }
                pages.insert(p);
            }
        }
        if pages.is_empty() {
            return Err(ExportError::InvalidPageSpec(spec.to_string()));
        }
        Ok(Self::Pages(pages.into_iter().collect()))
    }

    /// Resolve this subset into ordered 0-based page indices into `0..total_pages`.
    pub fn select_indices(
        &self,
        total_pages: usize,
        reverse: bool,
    ) -> Result<Vec<usize>, ExportError> {
        let mut out: Vec<usize> = match self {
            Self::All => (0..total_pages).collect(),
            Self::Range(start, end) => {
                if *start == 0 || *end == 0 || start > end {
                    return Err(ExportError::InvalidPageSpec(format!("{start}-{end}")));
                }
                (*start..=*end)
                    .filter_map(|p| (p <= total_pages).then_some(p - 1))
                    .collect()
            }
            Self::Pages(list) => {
                let mut set = BTreeSet::new();
                for &p in list {
                    if p == 0 {
                        return Err(ExportError::InvalidPageSpec(p.to_string()));
                    }
                    if p <= total_pages {
                        set.insert(p - 1);
                    }
                }
                set.into_iter().collect()
            }
            Self::OddOnly => (0..total_pages).filter(|i| (i + 1) % 2 == 1).collect(),
            Self::EvenOnly => (0..total_pages).filter(|i| (i + 1) % 2 == 0).collect(),
        };
        if out.is_empty() {
            return Err(ExportError::EmptyPageSelection);
        }
        if reverse {
            out.reverse();
        }
        Ok(out)
    }
}

/// Optional deterministic document metadata written to DSC comments and PDF `/Info`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportMetadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
}

/// The order in which WP 8.1 prints the sides of a booklet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Booklet {
    /// First the front of every sheet, then every back: the paper is turned by hand.
    FrontsFirst,
    /// The back follows its front, for a printer that prints on both sides.
    TwoSided,
}

/// Options controlling deterministic PostScript and PDF 1.4 export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOptions {
    pub font_embed_mode: FontEmbedMode,
    pub page_subset: PageSubset,
    pub reverse_order: bool,
    /// The pages of a booklet: two beside each other on a sheet, in the order for folding.
    pub booklet: Option<Booklet>,
    pub emit_page_labels: bool,
    pub metadata: ExportMetadata,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            font_embed_mode: FontEmbedMode::Base14,
            page_subset: PageSubset::All,
            reverse_order: false,
            booklet: None,
            emit_page_labels: true,
            metadata: ExportMetadata::default(),
        }
    }
}

/// Map a WP 1/50th-point font size (`600` = `12.00 pt`) to exact hundredths of a point.
#[inline]
fn size_50pt_to_centipt(size_50pt: u32) -> i64 {
    size_50pt as i64 * 2
}

/// Map a WPU coordinate (`1200 WPU` = `72.00 pt`) to exact hundredths of a point.
#[inline]
fn wpu_to_centipt(wpu: i32) -> i64 {
    wpu as i64 * 6
}

/// Format an integer number of hundredths of a point with exactly 2 decimal places.
///
/// Examples: `7200 -> "72.00"`, `-150 -> "-1.50"`, `5 -> "0.05"`, `0 -> "0.00"`.
pub fn fmt_centipt(c: i64) -> String {
    if c < 0 {
        let abs = c.unsigned_abs();
        format!("-{}.{:02}", abs / 100, abs % 100)
    } else {
        format!("{}.{:02}", c / 100, c % 100)
    }
}

fn fmt_rgb_unit(v: u8) -> String {
    if v == 0 {
        "0".to_string()
    } else if v == 255 {
        "1".to_string()
    } else {
        let hundredths = ((v as i64) * 100 + 127) / 255;
        fmt_centipt(hundredths)
    }
}

fn fmt_angle_centideg(italic_angle: f32) -> String {
    let centi = (italic_angle as f64 * 100.0).round() as i64;
    if centi == 0 {
        "0".to_string()
    } else if centi % 100 == 0 {
        (centi / 100).to_string()
    } else {
        fmt_centipt(centi)
    }
}

/// Map a WordPerfect `FontStyle` to a deterministic PDF/PostScript Base-14 font name.
pub fn base14_font_name(style: &FontStyle) -> &'static str {
    let fam = style.family.to_ascii_lowercase();
    let bold = style.bold || fam.contains("bold");
    let italic = style.italic || fam.contains("italic") || fam.contains("oblique");
    if fam.contains("courier") || fam.contains("mono") || fam == "line printer" {
        match (bold, italic) {
            (false, false) => "Courier",
            (true, false) => "Courier-Bold",
            (false, true) => "Courier-Oblique",
            (true, true) => "Courier-BoldOblique",
        }
    } else if fam.contains("helve")
        || fam.contains("arial")
        || fam.contains("swiss")
        || fam.contains("univers")
        || fam.contains("sans")
        || fam.contains("zurich")
        || fam.contains("humanist")
        || fam.contains("gothic")
    {
        match (bold, italic) {
            (false, false) => "Helvetica",
            (true, false) => "Helvetica-Bold",
            (false, true) => "Helvetica-Oblique",
            (true, true) => "Helvetica-BoldOblique",
        }
    } else {
        match (bold, italic) {
            (false, false) => "Times-Roman",
            (true, false) => "Times-Bold",
            (false, true) => "Times-Italic",
            (true, true) => "Times-BoldItalic",
        }
    }
}

/// Encode a Unicode character into a WinAnsi (CP1252 / Latin-1) byte if representable.
pub fn unicode_to_winansi_opt(ch: char) -> Option<u8> {
    let code = ch as u32;
    if (0x20..=0x7E).contains(&code) || (0xA0..=0xFF).contains(&code) {
        return Some(code as u8);
    }
    Some(match ch {
        '€' => 0x80,
        '‚' => 0x82,
        'ƒ' => 0x83,
        '„' => 0x84,
        '…' => 0x85,
        '†' => 0x86,
        '‡' => 0x87,
        'ˆ' => 0x88,
        '‰' => 0x89,
        'Š' => 0x8A,
        '‹' => 0x8B,
        'Œ' => 0x8C,
        'Ž' => 0x8E,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' | '∙' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '˜' => 0x98,
        '™' => 0x99,
        'š' => 0x9A,
        '›' => 0x9B,
        'œ' => 0x9C,
        'ž' => 0x9E,
        'Ÿ' => 0x9F,
        _ => return None,
    })
}

/// Encode a Unicode character into a single WinAnsi (CP1252 / Latin-1) byte.
pub fn char_to_winansi(ch: char) -> u8 {
    unicode_to_winansi_opt(ch).unwrap_or(b'?')
}

/// Returns `true` for Unicode Box Drawing & Block Elements (`U+2500..=U+259F`).
#[inline]
pub fn is_box_drawing_char(ch: char) -> bool {
    ('\u{2500}'..='\u{259F}').contains(&ch)
}

/// Map non-WinAnsi Greek/Math/Iconic Unicode scalars to Adobe Base-14 `Symbol` encoding.
const ADOBE_SYMBOL_MAP: &[(u8, char)] = &[
    (0x22, '∀'),
    (0x24, '∃'),
    (0x27, '∋'),
    (0x2A, '∗'),
    (0x2D, '−'),
    (0x40, '≅'),
    (0x41, 'Α'),
    (0x42, 'Β'),
    (0x43, 'Χ'),
    (0x44, 'Δ'),
    (0x45, 'Ε'),
    (0x46, 'Φ'),
    (0x47, 'Γ'),
    (0x48, 'Η'),
    (0x49, 'Ι'),
    (0x4A, 'ϑ'),
    (0x4B, 'Κ'),
    (0x4C, 'Λ'),
    (0x4D, 'Μ'),
    (0x4E, 'Ν'),
    (0x4F, 'Ο'),
    (0x50, 'Π'),
    (0x51, 'Θ'),
    (0x52, 'Ρ'),
    (0x53, 'Σ'),
    (0x54, 'Τ'),
    (0x55, 'Υ'),
    (0x56, 'ς'),
    (0x57, 'Ω'),
    (0x58, 'Ξ'),
    (0x59, 'Ψ'),
    (0x5A, 'Ζ'),
    (0x5C, '∴'),
    (0x5E, '⊥'),
    (0x61, 'α'),
    (0x62, 'β'),
    (0x63, 'χ'),
    (0x64, 'δ'),
    (0x65, 'ε'),
    (0x66, 'φ'),
    (0x67, 'γ'),
    (0x68, 'η'),
    (0x69, 'ι'),
    (0x6A, 'ϕ'),
    (0x6B, 'κ'),
    (0x6C, 'λ'),
    (0x6D, 'μ'),
    (0x6E, 'ν'),
    (0x6F, 'ο'),
    (0x70, 'π'),
    (0x71, 'θ'),
    (0x72, 'ρ'),
    (0x73, 'σ'),
    (0x74, 'τ'),
    (0x75, 'υ'),
    (0x76, 'ϖ'),
    (0x77, 'ω'),
    (0x78, 'ξ'),
    (0x79, 'ψ'),
    (0x7A, 'ζ'),
    (0xA1, 'ϒ'),
    (0xA2, '′'),
    (0xA3, '≤'),
    (0xA4, '⁄'),
    (0xA5, '∞'),
    (0xA6, 'ƒ'),
    (0xA7, '♣'),
    (0xA8, '♦'),
    (0xA9, '♥'),
    (0xAA, '♠'),
    (0xAB, '↔'),
    (0xAC, '←'),
    (0xAD, '↑'),
    (0xAE, '→'),
    (0xAF, '↓'),
    (0xB0, '°'),
    (0xB1, '±'),
    (0xB2, '″'),
    (0xB3, '≥'),
    (0xB4, '×'),
    (0xB5, '∝'),
    (0xB6, '∂'),
    (0xB7, '•'),
    (0xB8, '÷'),
    (0xB9, '≠'),
    (0xBA, '≡'),
    (0xBB, '≈'),
    (0xBC, '…'),
    (0xC0, 'ℵ'),
    (0xC1, 'ℑ'),
    (0xC2, 'ℜ'),
    (0xC3, '℘'),
    (0xC4, '⊗'),
    (0xC5, '⊕'),
    (0xC6, '∅'),
    (0xC7, '∩'),
    (0xC8, '∪'),
    (0xC9, '⊃'),
    (0xCA, '⊇'),
    (0xCB, '⊄'),
    (0xCC, '⊂'),
    (0xCD, '⊆'),
    (0xCE, '∈'),
    (0xCF, '∉'),
    (0xD0, '∠'),
    (0xD1, '∇'),
    (0xD5, '∏'),
    (0xD6, '√'),
    (0xD7, '⋅'),
    (0xD8, '¬'),
    (0xD9, '∧'),
    (0xDA, '∨'),
    (0xDB, '⇔'),
    (0xDC, '⇐'),
    (0xDD, '⇑'),
    (0xDE, '⇒'),
    (0xDF, '⇓'),
    (0xE0, '◊'),
    (0xE5, '∑'),
    (0xF2, '∫'),
];

/// Return the Adobe Base-14 `Symbol` encoding byte for `ch`, if present.
pub fn unicode_to_adobe_symbol(ch: char) -> Option<u8> {
    ADOBE_SYMBOL_MAP
        .iter()
        .find_map(|&(byte, mapped)| (mapped == ch).then_some(byte))
}

/// Return the Unicode scalar corresponding to an Adobe Base-14 `Symbol` byte.
pub fn adobe_symbol_to_unicode(byte: u8) -> Option<char> {
    ADOBE_SYMBOL_MAP
        .iter()
        .find_map(|&(b, mapped)| (b == byte).then_some(mapped))
}

/// How a character that no font of a printer has is drawn instead of `?`.
enum Missing {
    /// By the Latin letter that looks the same.
    Like(char),
    Strokes(crate::stroke_signs::StrokeSign),
}

fn missing_character(ch: char) -> Option<Missing> {
    if is_box_drawing_char(ch) || unicode_to_winansi_opt(ch).is_some() || unicode_to_adobe_symbol(ch).is_some() {
        return None;
    }
    let like = crate::stroke_signs::latin_look_alike(ch).map(Missing::Like);
    like.or_else(|| crate::stroke_signs::stroke_sign(ch).map(Missing::Strokes))
}

/// The polylines of a drawn character in hundredths of a point, the width of their pen, and whether they are
/// filled and whether they are paper.
fn stroke_lines(sign: &crate::stroke_signs::StrokeSign, x_c: i64, y_c: i64, size_c: i64, bold: bool) -> Vec<(Vec<(i64, i64)>, i64, bool, bool)> {
    let pen = if bold { 80 } else { 42 };
    let at = |em: i32| (i64::from(em) * size_c).div_euclid(1000);
    let lines = sign.strokes.iter().map(|stroke| {
        let mut points: Vec<(i64, i64)> = stroke.points.iter().map(|&(x, y)| (x_c + at(x), y_c + at(y))).collect();
        if points.len() == 1 {
            points.push(points[0]);
        }
        (points, at(if stroke.dot { pen * 3 / 2 } else if stroke.filled { pen / 4 } else { pen }).max(1), stroke.filled, stroke.paper)
    });
    lines.collect()
}

fn should_route_to_symbol(ch: char) -> Option<u8> {
    if is_box_drawing_char(ch) || unicode_to_winansi_opt(ch).is_some() {
        return None;
    }
    unicode_to_adobe_symbol(ch)
}

/// Decode a single WinAnsi (CP1252 / Latin-1) byte into its Unicode scalar value.
///
/// Returns `None` for control bytes `< 0x20` and the 5 undefined CP1252 slots
/// (`0x81`, `0x8D`, `0x8F`, `0x90`, `0x9D`).
pub fn winansi_to_unicode(byte: u8) -> Option<char> {
    match byte {
        0x20..=0x7E | 0xA0..=0xFF => char::from_u32(byte as u32),
        0x80 => Some('€'),
        0x82 => Some('‚'),
        0x83 => Some('ƒ'),
        0x84 => Some('„'),
        0x85 => Some('…'),
        0x86 => Some('†'),
        0x87 => Some('‡'),
        0x88 => Some('ˆ'),
        0x89 => Some('‰'),
        0x8A => Some('Š'),
        0x8B => Some('‹'),
        0x8C => Some('Œ'),
        0x8E => Some('Ž'),
        0x91 => Some('‘'),
        0x92 => Some('’'),
        0x93 => Some('“'),
        0x94 => Some('”'),
        0x95 => Some('•'),
        0x96 => Some('–'),
        0x97 => Some('—'),
        0x98 => Some('˜'),
        0x99 => Some('™'),
        0x9A => Some('š'),
        0x9B => Some('›'),
        0x9C => Some('œ'),
        0x9E => Some('ž'),
        0x9F => Some('Ÿ'),
        _ => None,
    }
}

/// Normalize CRLF/CR line endings in an ASCII Type 1 segment to LF-only.
fn normalize_ascii_lf(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        if src[i] == b'\r' {
            out.push(b'\n');
            if i + 1 < src.len() && src[i + 1] == b'\n' {
                i += 2;
            } else {
                i += 1;
            }
        } else {
            out.push(src[i]);
            i += 1;
        }
    }
    out
}

/// Parse an Adobe Type 1 `.pfb` binary into normalized ASCII header, binary eexec, and ASCII trailer.
///
/// Stops cleanly at the `0x80 0x03` EOF marker (ignoring any trailing padding bytes seen in
/// a small number of Corel Type 1 `.pfb` files such as `futurmci.pfb`, `kabelbn.pfb`, `monalren.pfb`).
pub fn parse_pfb_segments(pfb: &[u8]) -> Result<PfbSegments, ExportError> {
    if pfb.len() < 8 {
        return Err(ExportError::InvalidPfb("buffer shorter than 8 bytes".to_string()));
    }
    let mut pos = 0usize;
    let mut seen_binary = false;
    let mut header_raw = Vec::new();
    let mut binary_eexec = Vec::new();
    let mut trailer_raw = Vec::new();

    while pos < pfb.len() {
        if pfb[pos] != 0x80 {
            return Err(ExportError::InvalidPfb(format!(
                "expected marker 0x80 at offset {pos}, found 0x{:02X}",
                pfb[pos]
            )));
        }
        if pos + 1 >= pfb.len() {
            return Err(ExportError::InvalidPfb(format!(
                "truncated segment header at offset {pos}"
            )));
        }
        let seg_type = pfb[pos + 1];
        if seg_type == 3 {
            break;
        }
        if pos + 6 > pfb.len() {
            return Err(ExportError::InvalidPfb(format!(
                "truncated segment length at offset {pos}"
            )));
        }
        let seg_len = u32::from_le_bytes([
            pfb[pos + 2],
            pfb[pos + 3],
            pfb[pos + 4],
            pfb[pos + 5],
        ]) as usize;
        let data_start = pos + 6;
        let data_end = data_start
            .checked_add(seg_len)
            .ok_or_else(|| ExportError::InvalidPfb("segment length overflow".to_string()))?;
        if data_end > pfb.len() {
            return Err(ExportError::InvalidPfb(format!(
                "segment at offset {pos} extends past EOF ({data_end} > {})",
                pfb.len()
            )));
        }
        let slice = &pfb[data_start..data_end];
        match seg_type {
            1 => {
                if !seen_binary {
                    header_raw.extend_from_slice(slice);
                } else {
                    trailer_raw.extend_from_slice(slice);
                }
            }
            2 => {
                seen_binary = true;
                binary_eexec.extend_from_slice(slice);
            }
            other => {
                return Err(ExportError::InvalidPfb(format!(
                    "unknown PFB segment type 0x{other:02X} at offset {pos}"
                )));
            }
        }
        pos = data_end;
    }

    let mut ascii_header = normalize_ascii_lf(&header_raw);
    let mut ascii_trailer = normalize_ascii_lf(&trailer_raw);
    if ascii_header.is_empty() {
        return Err(ExportError::InvalidPfb("missing ASCII header segment".to_string()));
    }
    if binary_eexec.is_empty() {
        return Err(ExportError::InvalidPfb("missing binary eexec segment".to_string()));
    }
    // Guarantee `currentfile eexec` ends with a single LF boundary byte.
    while ascii_header.ends_with(b"\n") {
        ascii_header.pop();
    }
    ascii_header.push(b'\n');
    if !ascii_trailer.is_empty() && !ascii_trailer.ends_with(b"\n") {
        ascii_trailer.push(b'\n');
    }

    Ok(PfbSegments {
        ascii_header,
        binary_eexec,
        ascii_trailer,
    })
}

/// Convert parsed PFB segments into an ASCII PostScript Type 1 (PFA) font program.
///
/// Formats the binary `eexec` body as 64 uppercase hexadecimal characters (32 bytes) per LF line.
pub fn pfb_to_pfa(segments: &PfbSegments) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let hex_lines = (segments.binary_eexec.len() + 31) / 32;
    let cap = segments.ascii_header.len()
        + segments.binary_eexec.len() * 2
        + hex_lines
        + segments.ascii_trailer.len()
        + 4;
    let mut out = String::with_capacity(cap);
    out.push_str(&String::from_utf8_lossy(&segments.ascii_header));
    for chunk in segments.binary_eexec.chunks(32) {
        for &b in chunk {
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
        out.push('\n');
    }
    out.push_str(&String::from_utf8_lossy(&segments.ascii_trailer));
    out
}

fn sanitize_ps_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'))
        .collect();
    if cleaned.is_empty() {
        "EmbeddedFont".to_string()
    } else {
        cleaned
    }
}

/// Extract the actual PostScript `/FontName` from a Type 1 ASCII header.
fn extract_pfb_font_name(ascii_header: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(ascii_header).ok()?;
    let bytes = text.as_bytes();
    let needle = b"/FontName";
    let mut i = 0;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            let prev_ok = i == 0 || bytes[i - 1].is_ascii_whitespace() || matches!(bytes[i - 1], b'{' | b'[' | b'\n');
            if prev_ok {
                let mut j = i + needle.len();
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'/' {
                    j += 1;
                    let start = j;
                    while j < bytes.len()
                        && !bytes[j].is_ascii_whitespace()
                        && !matches!(bytes[j], b'/' | b'[' | b']' | b'(' | b')' | b'<' | b'>' | b'{' | b'}')
                    {
                        j += 1;
                    }
                    if j > start {
                        return Some(sanitize_ps_name(&text[start..j]));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Append a single WinAnsi byte escaped for a PostScript/PDF literal string `(...)`.
fn push_escaped_winansi(out: &mut String, byte: u8) {
    match byte {
        b'(' => out.push_str("\\("),
        b')' => out.push_str("\\)"),
        b'\\' => out.push_str("\\\\"),
        0x20..=0x7E => out.push(byte as char),
        _ => {
            let _ = write!(out, "\\{byte:03o}");
        }
    }
}

/// Format a Unicode metadata string as a deterministic PDF literal string `(...)` in WinAnsi.
fn format_pdf_literal_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    out.push('(');
    for ch in s.chars() {
        push_escaped_winansi(&mut out, char_to_winansi(ch));
    }
    out.push(')');
    out
}

/// Format a literal PostScript/PDF string for a single encoded byte.
fn format_byte_literal(byte: u8) -> String {
    let mut s = String::with_capacity(6);
    s.push('(');
    push_escaped_winansi(&mut s, byte);
    s.push(')');
    s
}

/// A code, free in WinAnsiEncoding, for the glyph with which WP prints the typographic apostrophe in
/// the fonts of a PostScript printer (`docs/re/09`).
const PRINTED_QUOTES: [(u8, &str, char); 1] = [(0x81, "quotesingle", '’')];

/// The string of a letter of the text.
fn format_text_glyph(ch: char, style: &FontStyle) -> String {
    if ch == '∙' && style.family.starts_with("Printer ") {
        // The small bullet, character 4,3, is the printer's `periodcentered`.
        return format_glyph_string('·');
    }
    let own = PRINTED_QUOTES.iter().find(|quote| quote.2 == ch && style.family.starts_with("Printer "));
    own.map_or_else(|| format_glyph_string(ch), |quote| format_byte_literal(quote.0))
}

/// Format a literal PostScript/PDF string for a single character.
fn format_glyph_string(ch: char) -> String {
    format_byte_literal(char_to_winansi(ch))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoxArm {
    None,
    Single,
    Double,
    Heavy,
}

fn box_drawing_arms(ch: char) -> Option<(BoxArm, BoxArm, BoxArm, BoxArm)> {
    use BoxArm::{Double as D, Heavy as H, None as N, Single as S};
    Some(match ch {
        '─' | '╌' | '╴' | '╶' => (S, S, N, N),
        '│' | '╎' | '╵' | '╷' => (N, N, S, S),
        '┌' | '╭' => (N, S, N, S),
        '┐' | '╮' => (S, N, N, S),
        '└' | '╰' => (N, S, S, N),
        '┘' | '╯' => (S, N, S, N),
        '├' => (N, S, S, S),
        '┤' => (S, N, S, S),
        '┬' => (S, S, N, S),
        '┴' => (S, S, S, N),
        '┼' => (S, S, S, S),
        '═' => (D, D, N, N),
        '║' => (N, N, D, D),
        '╔' => (N, D, N, D),
        '╗' => (D, N, N, D),
        '╚' => (N, D, D, N),
        '╝' => (D, N, D, N),
        '╠' => (N, D, D, D),
        '╣' => (D, N, D, D),
        '╦' => (D, D, N, D),
        '╩' => (D, D, D, N),
        '╬' => (D, D, D, D),
        '╒' => (N, D, N, S),
        '╓' => (N, S, N, D),
        '╕' => (D, N, N, S),
        '╖' => (S, N, N, D),
        '╘' => (N, D, S, N),
        '╙' => (N, S, D, N),
        '╛' => (D, N, S, N),
        '╜' => (S, N, D, N),
        '╞' => (N, D, S, S),
        '╟' => (N, S, D, D),
        '╡' => (D, N, S, S),
        '╢' => (S, N, D, D),
        '╤' => (D, D, N, S),
        '╥' => (S, S, N, D),
        '╧' => (D, D, S, N),
        '╨' => (S, S, D, N),
        '╪' => (D, D, S, S),
        '╫' => (S, S, D, D),
        '━' | '╍' | '╸' | '╺' => (H, H, N, N),
        '┃' | '╏' | '╹' | '╻' => (N, N, H, H),
        '┏' => (N, H, N, H),
        '┓' => (H, N, N, H),
        '┗' => (N, H, H, N),
        '┛' => (H, N, H, N),
        '┣' => (N, H, H, H),
        '┫' => (H, N, H, H),
        '┳' => (H, H, N, H),
        '┻' => (H, H, H, N),
        '╋' => (H, H, H, H),
        _ => return Option::None,
    })
}

/// Emit exact bottom-up centipt `(x_c, y_c, w_c, h_c)` rectangles for a Box Drawing glyph.
fn box_drawing_rects_centipt(
    page_height_wpu: i32,
    g: &PositionedGlyph,
) -> Vec<(i64, i64, i64, i64)> {
    let x0 = wpu_to_centipt(g.x_wpu);
    let w_c = wpu_to_centipt(g.advance_wpu.max(1));
    let h_c = size_50pt_to_centipt(g.style.size_50pt).max(100);
    let y0 = page_y_centipt(page_height_wpu, g.baseline_y_wpu) - (h_c * 20) / 100;
    let cx = x0 + w_c / 2;
    let cy = y0 + h_c / 2;
    let thin = (h_c / 14).max(40);
    let thick = thin * 2;
    let dbl_gap = thin + thin / 2 + 20;

    let mut out = Vec::new();
    let mut rect = |ax0: i64, ay0: i64, ax1: i64, ay1: i64| {
        let rw = ax1 - ax0;
        let rh = ay1 - ay0;
        if rw > 0 && rh > 0 {
            out.push((ax0, ay0, rw, rh));
        }
    };

    if let Some((left, right, up, down)) = box_drawing_arms(g.ch) {
        let lx1 = if left == BoxArm::None { cx } else { cx + thin / 2 };
        let rx0 = if right == BoxArm::None { cx } else { cx - thin / 2 };
        let by1 = if down == BoxArm::None { cy } else { cy + thin / 2 };
        let ty0 = if up == BoxArm::None { cy } else { cy - thin / 2 };
        let mut draw_h = |arm: BoxArm, ax0: i64, ax1: i64| match arm {
            BoxArm::None => {}
            BoxArm::Single => rect(ax0, cy - thin / 2, ax1, cy + (thin + 1) / 2),
            BoxArm::Heavy => rect(ax0, cy - thick / 2, ax1, cy + (thick + 1) / 2),
            BoxArm::Double => {
                rect(ax0, cy + dbl_gap - thin / 2, ax1, cy + dbl_gap + (thin + 1) / 2);
                rect(ax0, cy - dbl_gap - thin / 2, ax1, cy - dbl_gap + (thin + 1) / 2);
            }
        };
        draw_h(left, x0, lx1);
        draw_h(right, rx0, x0 + w_c);
        let mut draw_v = |arm: BoxArm, ay0: i64, ay1: i64| match arm {
            BoxArm::None => {}
            BoxArm::Single => rect(cx - thin / 2, ay0, cx + (thin + 1) / 2, ay1),
            BoxArm::Heavy => rect(cx - thick / 2, ay0, cx + (thick + 1) / 2, ay1),
            BoxArm::Double => {
                rect(cx - dbl_gap - thin / 2, ay0, cx - dbl_gap + (thin + 1) / 2, ay1);
                rect(cx + dbl_gap - thin / 2, ay0, cx + dbl_gap + (thin + 1) / 2, ay1);
            }
        };
        draw_v(down, y0, by1);
        draw_v(up, ty0, y0 + h_c);
        return out;
    }

    match g.ch {
        '█' => rect(x0, y0, x0 + w_c, y0 + h_c),
        '▀' => rect(x0, cy, x0 + w_c, y0 + h_c),
        '▄' => rect(x0, y0, x0 + w_c, cy),
        '▌' => rect(x0, y0, cx, y0 + h_c),
        '▐' => rect(cx, y0, x0 + w_c, y0 + h_c),
        '■' | '▪' => rect(x0 + w_c / 5, y0 + h_c / 4, x0 + (w_c * 4) / 5, y0 + (h_c * 3) / 4),
        '□' | '▫' => {
            let (bx0, by0, bx1, by1) =
                (x0 + w_c / 5, y0 + h_c / 4, x0 + (w_c * 4) / 5, y0 + (h_c * 3) / 4);
            rect(bx0, by0, bx1, by0 + thin);
            rect(bx0, by1 - thin, bx1, by1);
            rect(bx0, by0, bx0 + thin, by1);
            rect(bx1 - thin, by0, bx1, by1);
        }
        '░' | '▒' | '▓' => {
            // Deterministic horizontal stipple bars matching PS/PDF fill rasterization 1:1.
            let step = match g.ch {
                '░' => 4,
                '▒' => 2,
                _ => 1,
            };
            let stripe = (h_c / 8).max(40);
            let mut sy = y0;
            let mut idx = 0;
            while sy < y0 + h_c {
                if g.ch == '▓' {
                    if idx % 3 != 2 {
                        rect(x0, sy, x0 + w_c, (sy + stripe).min(y0 + h_c));
                    }
                } else if idx % step == 0 {
                    rect(x0, sy, x0 + w_c, (sy + stripe).min(y0 + h_c));
                }
                sy += stripe;
                idx += 1;
            }
        }
        _ => rect(x0 + w_c / 4, y0 + h_c / 3, x0 + (w_c * 3) / 4, y0 + (h_c * 2) / 3),
    }
    out
}

/// Compute bottom-up page-space Y coordinate in centipt from top-down WPU `y_wpu`.
#[inline]
fn page_y_centipt(page_height_wpu: i32, y_wpu: i32) -> i64 {
    wpu_to_centipt(page_height_wpu - y_wpu)
}

#[inline]
fn glyph_fg_rgb(g: &PositionedGlyph) -> (u8, u8, u8) {
    if g.reverse_video {
        (255, 255, 255)
    } else if g.redline {
        // As WP prints it.
        (255, 64, 64)
    } else {
        (g.color_rgb[0], g.color_rgb[1], g.color_rgb[2])
    }
}

/// Compute bounding-box bottom/height in centipt for a glyph's reverse-video background rect.
fn reverse_box_centipt(page_height_wpu: i32, g: &PositionedGlyph) -> (i64, i64, i64, i64) {
    let size_c = size_50pt_to_centipt(g.style.size_50pt);
    let x_c = wpu_to_centipt(g.x_wpu);
    let w_c = wpu_to_centipt(g.advance_wpu).max(0);
    let base_y_c = page_y_centipt(page_height_wpu, g.baseline_y_wpu);
    let desc_c = (size_c * 22) / 100;
    let h_c = size_c;
    (x_c, base_y_c - desc_c, w_c, h_c)
}

/// Highlight behind a glyph; it is as high as the line, as on the screen.
fn highlight_box_centipt(
    page_height_wpu: i32,
    line: &crate::layout::LayoutLine,
    g: &PositionedGlyph,
    rgb: (u8, u8, u8),
) -> (i64, i64, i64, i64, (u8, u8, u8)) {
    (
        wpu_to_centipt(g.x_wpu),
        page_y_centipt(page_height_wpu, line.y_top_wpu + line.line_height_wpu),
        wpu_to_centipt(g.advance_wpu).max(0),
        wpu_to_centipt(line.line_height_wpu),
        rgb,
    )
}

/// Decoration rule segment `(x_c, y_c, w_c, thickness_c)` in bottom-up centipt coordinates.
fn decoration_rules_centipt(
    page_height_wpu: i32,
    g: &PositionedGlyph,
) -> Vec<(i64, i64, i64, i64)> {
    let mut rules = Vec::new();
    let x_c = wpu_to_centipt(g.x_wpu);
    let w_c = wpu_to_centipt(g.advance_wpu);
    if w_c <= 0 {
        return rules;
    }
    let thick_c = wpu_to_centipt(g.underline_thickness_wpu.max(10));
    if g.underline || g.double_underline {
        let y_c = page_y_centipt(page_height_wpu, g.baseline_y_wpu + g.underline_offset_wpu);
        rules.push((x_c, y_c, w_c, thick_c));
        if g.double_underline {
            rules.push((x_c, y_c - 2 * thick_c, w_c, thick_c));
        }
    }
    if g.strikeout {
        let y_c = page_y_centipt(page_height_wpu, g.baseline_y_wpu - g.strikeout_offset_wpu);
        rules.push((x_c, y_c, w_c, wpu_to_centipt(10)));
    }
    rules
}

/// Merge contiguous or overlapping horizontal rectangles sharing `(y_c, h_c, rgb)` within 2 WPU (`12 centipt`).
fn merge_horizontal_rects(
    mut rects: Vec<(i64, i64, i64, i64, (u8, u8, u8))>,
) -> Vec<(i64, i64, i64, i64, (u8, u8, u8))> {
    if rects.len() <= 1 {
        return rects;
    }
    rects.sort_by_key(|&(x_c, y_c, _w_c, h_c, rgb)| (y_c, h_c, rgb, x_c));
    let mut merged: Vec<(i64, i64, i64, i64, (u8, u8, u8))> = Vec::with_capacity(rects.len());
    for (x, y, w, h, rgb) in rects {
        if w <= 0 || h <= 0 {
            continue;
        }
        if let Some(last) = merged.last_mut() {
            if last.1 == y && last.3 == h && last.4 == rgb && x <= last.0 + last.2 + 12 {
                let new_end = (last.0 + last.2).max(x + w);
                last.2 = new_end - last.0;
                continue;
            }
        }
        merged.push((x, y, w, h, rgb));
    }
    merged
}

fn rule_rect_centipt(page_height_wpu: i32, r: &crate::layout::LayoutRule) -> (i64, i64, i64, i64) {
    let t = r.thickness_wpu.max(4);
    if r.y0_wpu == r.y1_wpu {
        let x0 = r.x0_wpu.min(r.x1_wpu);
        let x1 = r.x0_wpu.max(r.x1_wpu);
        (
            wpu_to_centipt(x0),
            page_y_centipt(page_height_wpu, r.y0_wpu + t),
            wpu_to_centipt((x1 - x0) + t),
            wpu_to_centipt(t),
        )
    } else {
        let x0 = r.x0_wpu.min(r.x1_wpu);
        let x1 = r.x0_wpu.max(r.x1_wpu);
        let y0 = r.y0_wpu.min(r.y1_wpu);
        let y1 = r.y0_wpu.max(r.y1_wpu);
        (
            wpu_to_centipt(x0),
            page_y_centipt(page_height_wpu, y1 + t),
            wpu_to_centipt((x1 - x0).max(t)),
            wpu_to_centipt((y1 - y0) + t),
        )
    }
}

enum ResolvedFont {
    Base14(&'static str),
    Base14Symbol,
    Embedded {
        ps_name: String,
        afm: AfmMetrics,
        segments: PfbSegments,
    },
}

/// The ASCII quotes as WP prints them, and what they mean when text is copied from a PDF.
const CURLY_QUOTES: [(u8, &str); 2] = [(39, "quoteright"), (96, "quoteleft")];
const QUOTES_TO_UNICODE: &str = "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /WEQuotesToUnicode def\n\
/CMapType 2 def\n1 begincodespacerange\n<20> <FF>\nendcodespacerange\n3 beginbfchar\n<27> <0027>\n<60> <0060>\n<81> <2019>\n\
endbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n";

/// Codes whose glyph is not that of WinAnsiEncoding, in every font.
fn base14_differences() -> impl Iterator<Item = (u8, &'static str)> {
    CURLY_QUOTES.into_iter().chain(PRINTED_QUOTES.map(|(code, glyph, _)| (code, glyph)))
}

/// Codes whose glyph in an embedded font is not that of WinAnsiEncoding: curly quotes and superscripts.
fn pdf_overrides(afm: &AfmMetrics) -> Vec<(u8, &'static str)> {
    let mut all: Vec<_> = base14_differences().filter(|(_, glyph)| afm.widths_by_name.contains_key(*glyph)).collect();
    all.extend(superior_digit_overrides(afm));
    all
}

/// Codes whose glyph in an embedded font is not that of the PostScript prologue.
fn ps_overrides(afm: &AfmMetrics) -> Vec<(u8, &'static str)> {
    let mut all: Vec<_> = [(39, "quoteright", "quotesingle"), (96, "quoteleft", "grave"), (0x81, "quotesingle", "quoteright")]
        .into_iter()
        .filter(|(_, curly, _)| !afm.widths_by_name.contains_key(*curly))
        .map(|(code, _, straight)| (code, straight))
        .collect();
    all.extend(superior_digit_overrides(afm));
    all
}

/// WinAnsi codes of superscript digits that an embedded font (such as TeX Gyre) names
/// `two.superior` instead of the standard `twosuperior`; empty for conventionally named fonts.
fn superior_digit_overrides(afm: &AfmMetrics) -> Vec<(u8, &'static str)> {
    [
        (178, "twosuperior", "two.superior"),
        (179, "threesuperior", "three.superior"),
        (185, "onesuperior", "one.superior"),
    ]
    .into_iter()
    .filter(|(_, standard, own)| {
        !afm.widths_by_name.contains_key(*standard) && afm.widths_by_name.contains_key(*own)
    })
    .map(|(code, _, own)| (code, own))
    .collect()
}

/// How far the shadow of a letter stands from it.
fn shadow_offset_centipt(g: &PositionedGlyph) -> i64 {
    i64::from(g.style.size_50pt) / 10
}

/// Text matrix that slants letters as WP 8.1 does for a font without italics: 15 to 64.
const SLANTED_TEXT: &str = "1 0 0.234375 1";

struct FontRegistry {
    by_style: BTreeMap<(crate::layout::FontName, bool, bool), String>,
    /// Italic styles whose font has no italic version.
    slanted: BTreeSet<(crate::layout::FontName, bool, bool)>,
    fonts: BTreeMap<String, ResolvedFont>,
}

impl FontRegistry {
    fn collect(
        pages: &[&PageLayout],
        options: &ExportOptions,
        provider: Option<&dyn FontEmbedProvider>,
    ) -> Self {
        let mut by_style: BTreeMap<(crate::layout::FontName, bool, bool), String> = BTreeMap::new();
        let mut fonts: BTreeMap<String, ResolvedFont> = BTreeMap::new();
        let mut slanted = BTreeSet::new();
        let mut register_style = |ch: char, style: &FontStyle| {
            if is_box_drawing_char(ch) {
                return;
            }
            if should_route_to_symbol(ch).is_some() {
                fonts
                    .entry("Symbol".to_string())
                    .or_insert(ResolvedFont::Base14Symbol);
                return;
            }
            let key = (style.family, style.bold, style.italic);
            if by_style.contains_key(&key) {
                return;
            }
            let resolved = if options.font_embed_mode == FontEmbedMode::EmbedType1 {
                provider
                    .and_then(|p| p.resolve_type1_font(style))
                    .and_then(|emb| {
                        let segments = parse_pfb_segments(&emb.pfb_bytes).ok()?;
                        let ps_name = extract_pfb_font_name(&segments.ascii_header)
                            .unwrap_or_else(|| sanitize_ps_name(&emb.font_name));
                        Some((ps_name, emb.afm, segments, emb.slanted))
                    })
            } else {
                None
            };
            if let Some((ps_name, afm, segments, is_slanted)) = resolved {
                if is_slanted {
                    slanted.insert(key);
                }
                fonts
                    .entry(ps_name.clone())
                    .or_insert_with(|| ResolvedFont::Embedded {
                        ps_name: ps_name.clone(),
                        afm,
                        segments,
                    });
                by_style.insert(key, ps_name);
            } else {
                let b14 = base14_font_name(style);
                let name = b14.to_string();
                fonts
                    .entry(name.clone())
                    .or_insert(ResolvedFont::Base14(b14));
                by_style.insert(key, name);
            }
        };
        // Pages share the lines of a watermark they all show.
        let mut watermarks_seen = BTreeSet::new();
        for page in pages {
            let new_watermark = watermarks_seen.insert(std::sync::Arc::as_ptr(&page.watermark_lines));
            for line in page
                .watermark_lines
                .iter()
                .filter(|_| new_watermark)
                .chain(page.all_drawable_lines().into_iter())
            {
                for g in &line.glyphs {
                    register_style(g.ch, &g.style);
                }
            }
            for gbox in &page.graphics_boxes {
                for cl in &gbox.caption_lines {
                    for g in &cl.glyphs {
                        register_style(g.ch, &g.style);
                    }
                }
                let graphic = gbox.content.graphic();
                match (&gbox.content, graphic.as_deref()) {
                    (crate::layout::LayoutBoxContent::TextBox { lines }, _) => {
                        for tl in lines {
                            for g in &tl.glyphs {
                                register_style(g.ch, &g.style);
                            }
                        }
                    }
                    (crate::layout::LayoutBoxContent::Equation(eq), _) => {
                        for g in &eq.glyphs {
                            register_style(g.ch, &g.style);
                        }
                    }
                    (_, Some(DecodedGraphic::Vector(vg))) => {
                        for prim in &vg.primitives {
                            if let crate::graphics::VectorPrimitive::Text {
                                text,
                                size_50pt,
                                bold,
                                ..
                            } = prim
                            {
                                let st = FontStyle {
                                    family: crate::graphics::TEXT_FAMILY.into(),
                                    size_50pt: *size_50pt,
                                    bold: *bold,
                                    italic: false,
                                    ..FontStyle::default()
                                };
                                for ch in text.chars() {
                                    register_style(ch, &st);
                                }
                            }
                        }
                    }
                    (crate::layout::LayoutBoxContent::Graphic(_), _) => {}
                }
            }
        }
        Self { by_style, slanted, fonts }
    }

    fn is_slanted(&self, style: &FontStyle) -> bool {
        self.slanted.contains(&(style.family, style.bold, style.italic))
    }

    /// The matrix of a PDF text line, without its position.
    fn pdf_text_matrix(&self, style: &FontStyle, ch: char) -> &'static str {
        if self.is_slanted(style) && should_route_to_symbol(ch).is_none() {
            SLANTED_TEXT
        } else {
            "1 0 0 1"
        }
    }

    fn font_name_for(&self, style: &FontStyle) -> &str {
        self.by_style
            .get(&(style.family, style.bold, style.italic))
            .map(String::as_str)
            .unwrap_or_else(|| base14_font_name(style))
    }
}

fn page_orientation_label(w_wpu: i32, h_wpu: i32) -> &'static str {
    if w_wpu > h_wpu {
        "Landscape"
    } else {
        "Portrait"
    }
}

/// Export a single laid-out page as deterministic PostScript (DSC 3.0) bytes (Base-14).
pub fn export_postscript(layout: &PageLayout) -> Vec<u8> {
    export_postscript_pages(&[layout], &ExportOptions::default(), None)
}

/// Export all pages of a `DocumentLayout` as deterministic PostScript (DSC 3.0) bytes (Base-14).
pub fn export_postscript_document(layout: &DocumentLayout) -> Vec<u8> {
    let refs: Vec<&PageLayout> = layout.pages.iter().map(|p| &**p).collect();
    let sheets = compose_sheets(&refs);
    let refs: Vec<&PageLayout> = sheets.iter().map(AsRef::as_ref).collect();
    export_postscript_pages(&refs, &ExportOptions::default(), None)
}

/// Export selected pages of a `DocumentLayout` as deterministic PostScript (DSC 3.0) bytes.
pub fn export_postscript_with_options(
    layout: &DocumentLayout,
    options: &ExportOptions,
    fonts: Option<&dyn FontEmbedProvider>,
) -> Result<Vec<u8>, ExportError> {
    let indices = options
        .page_subset
        .select_indices(layout.pages.len(), options.reverse_order)?;
    let refs: Vec<&PageLayout> = indices.into_iter().map(|i| &*layout.pages[i]).collect();
    let sheets = match options.booklet {
        Some(order) => booklet_sheets(&refs, order == Booklet::TwoSided).ok_or(ExportError::NotABooklet)?,
        None => compose_sheets(&refs),
    };
    let refs: Vec<&PageLayout> = sheets.iter().map(AsRef::as_ref).collect();
    Ok(export_postscript_pages(&refs, options, fonts))
}

fn export_postscript_pages(
    pages: &[&PageLayout],
    options: &ExportOptions,
    provider: Option<&dyn FontEmbedProvider>,
) -> Vec<u8> {
    let first_w = pages.first().map(|p| p.page_width_wpu).unwrap_or(10_200);
    let first_h = pages.first().map(|p| p.page_height_wpu).unwrap_or(13_200);
    let max_w = pages
        .iter()
        .map(|p| p.page_width_wpu)
        .max()
        .unwrap_or(first_w);
    let max_h = pages
        .iter()
        .map(|p| p.page_height_wpu)
        .max()
        .unwrap_or(first_h);
    let pw_c = wpu_to_centipt(max_w);
    let ph_c = wpu_to_centipt(max_h);
    let bb_w = (pw_c + 99) / 100;
    let bb_h = (ph_c + 99) / 100;
    let setup_pw_c = wpu_to_centipt(first_w);
    let setup_ph_c = wpu_to_centipt(first_h);

    let registry = FontRegistry::collect(pages, options, provider);
    let mut supplied: Vec<&str> = Vec::new();
    let mut needed: Vec<&str> = Vec::new();
    for (name, rf) in &registry.fonts {
        match rf {
            ResolvedFont::Embedded { .. } => supplied.push(name.as_str()),
            ResolvedFont::Base14(_) | ResolvedFont::Base14Symbol => needed.push(name.as_str()),
        }
    }

    let mut images = ExportImages::collect(pages, MAX_EXPORT_PIXELS);
    let mut ps = String::new();
    if !images.images.is_empty() {
        // Growing by doubling could need twice the memory. The rest is a guess at the text.
        ps.reserve_exact(images.output_len() + (pages.len() << 18).min(1 << 26) + (1 << 20));
    }
    ps.push_str("%!PS-Adobe-3.0\n");
    ps.push_str("%%Creator: wordexact\n");
    if let Some(title) = options.metadata.title.as_deref().filter(|s| !s.is_empty()) {
        let clean: String = title.chars().filter(|&c| c != '\r' && c != '\n').collect();
        let _ = writeln!(ps, "%%Title: {clean}");
    }
    ps.push_str("%%LanguageLevel: 3\n");
    let _ = writeln!(ps, "%%Orientation: {}", page_orientation_label(first_w, first_h));
    let _ = writeln!(ps, "%%BoundingBox: 0 0 {bb_w} {bb_h}");
    let _ = writeln!(
        ps,
        "%%HiResBoundingBox: 0 0 {} {}",
        fmt_centipt(pw_c),
        fmt_centipt(ph_c)
    );
    let _ = writeln!(ps, "%%Pages: {}", pages.len());
    if !supplied.is_empty() {
        let _ = writeln!(ps, "%%DocumentSuppliedResources: font {}", supplied.join(" "));
    }
    if !needed.is_empty() {
        let _ = writeln!(ps, "%%DocumentNeededResources: font {}", needed.join(" "));
    }
    ps.push_str("%%EndComments\n");

    ps.push_str("%%BeginProlog\n");
    ps.push_str("/WE_Dict 16 dict def\n");
    ps.push_str("WE_Dict begin\n");
    // Re-encode any Base-14 or embedded Type 1 font to the PDF's encoding: WinAnsiEncoding with the two
    // ASCII quotes of Adobe's StandardEncoding, which are curly. WP prints these.
    ps.push_str("/WE_MakeWinAnsi {\n");
    ps.push_str("  exch findfont dup length dict begin\n");
    ps.push_str("    { 1 index /FID ne { def } { pop pop } ifelse } forall\n");
    ps.push_str("    ISOLatin1Encoding dup length array copy\n");
    ps.push_str("    dup 39 /quoteright put\n");
    ps.push_str("    dup 45 /hyphen put\n");
    ps.push_str("    dup 96 /quoteleft put\n");
    ps.push_str("    dup 128 /Euro put\n");
    ps.push_str("    dup 129 /quotesingle put\n");
    ps.push_str("    dup 130 /quotesinglbase put\n");
    ps.push_str("    dup 131 /florin put\n");
    ps.push_str("    dup 132 /quotedblbase put\n");
    ps.push_str("    dup 133 /ellipsis put\n");
    ps.push_str("    dup 134 /dagger put\n");
    ps.push_str("    dup 135 /daggerdbl put\n");
    ps.push_str("    dup 136 /circumflex put\n");
    ps.push_str("    dup 137 /perthousand put\n");
    ps.push_str("    dup 138 /Scaron put\n");
    ps.push_str("    dup 139 /guilsinglleft put\n");
    ps.push_str("    dup 140 /OE put\n");
    ps.push_str("    dup 142 /Zcaron put\n");
    ps.push_str("    dup 145 /quoteleft put\n");
    ps.push_str("    dup 146 /quoteright put\n");
    ps.push_str("    dup 147 /quotedblleft put\n");
    ps.push_str("    dup 148 /quotedblright put\n");
    ps.push_str("    dup 149 /bullet put\n");
    ps.push_str("    dup 150 /endash put\n");
    ps.push_str("    dup 151 /emdash put\n");
    ps.push_str("    dup 152 /tilde put\n");
    ps.push_str("    dup 153 /trademark put\n");
    ps.push_str("    dup 154 /scaron put\n");
    ps.push_str("    dup 155 /guilsinglright put\n");
    ps.push_str("    dup 156 /oe put\n");
    ps.push_str("    dup 158 /zcaron put\n");
    ps.push_str("    dup 159 /Ydieresis put\n");
    ps.push_str("    /Encoding exch def\n");
    ps.push_str("    currentdict\n");
    ps.push_str("  end definefont pop\n");
    ps.push_str("} bind def\n");
    ps.push_str("/SF { findfont exch scalefont setfont } bind def\n");
    ps.push_str("/T { moveto show } bind def\n");
    ps.push_str("/TO { moveto false charpath 0.30 setlinewidth stroke } bind def\n");
    // Match PDF `re f` closed-path fill rasterization identically in Ghostscript at 100 & 300 DPI.
    ps.push_str("/TF { 4 2 roll moveto 1 index 0 rlineto 0 exch rlineto neg 0 rlineto closepath fill } bind def\n");
    ps.push_str("end\n");
    ps.push_str("%%EndProlog\n");

    ps.push_str("%%BeginSetup\n");
    let _ = writeln!(
        ps,
        "<< /PageSize [{} {}] >> setpagedevice",
        fmt_centipt(setup_pw_c),
        fmt_centipt(setup_ph_c)
    );
    for (name, rf) in &registry.fonts {
        if let ResolvedFont::Embedded { segments, .. } = rf {
            let _ = writeln!(ps, "%%BeginResource: font {name}");
            let pfa = pfb_to_pfa(segments);
            ps.push_str(&pfa);
            if !pfa.ends_with('\n') {
                ps.push('\n');
            }
            ps.push_str("%%EndResource\n");
        }
    }
    ps.push_str("WE_Dict begin\n");
    for (name, rf) in &registry.fonts {
        if !matches!(rf, ResolvedFont::Base14Symbol) {
            let _ = writeln!(ps, "/{name} /WE_{name} WE_MakeWinAnsi");
        }
        if let ResolvedFont::Embedded { afm, .. } = rf {
            let overrides = ps_overrides(afm);
            if !overrides.is_empty() {
                let _ = writeln!(ps, "/WE_{name} findfont dup length dict begin");
                ps.push_str("  { 1 index /FID ne { def } { pop pop } ifelse } forall\n");
                ps.push_str("  Encoding 256 array copy\n");
                for (code, glyph) in overrides {
                    let _ = writeln!(ps, "  dup {code} /{glyph} put");
                }
                ps.push_str("  /Encoding exch def currentdict end\n");
                let _ = writeln!(ps, "/WE_{name} exch definefont pop");
            }
        }
    }
    let slanted: BTreeSet<&str> =
        registry.slanted.iter().filter_map(|key| registry.by_style.get(key)).map(String::as_str).collect();
    for name in slanted {
        let _ = writeln!(ps, "/WE_{name}_Slanted /WE_{name} findfont [{SLANTED_TEXT} 0 0] makefont definefont pop");
    }
    // Pictures shown more than once are sent once.
    for (index, image) in images.images.iter().enumerate() {
        if image.uses > 1 {
            let name = ps_image_name(index);
            let (_, _, rgb) = images.pixels(image.raster(&image.graphic.decoded()));
            let _ = writeln!(
                ps,
                "/{name} currentfile /ASCIIHexDecode filter << >> /ReusableStreamDecode filter"
            );
            push_ascii_hex_rgb888(&mut ps, &rgb);
            ps.push_str("\ndef\n");
        }
    }
    let watermarks = SharedWatermarks::collect(pages);
    let watermark_calls: Vec<String> = watermarks
        .first_pages
        .iter()
        .enumerate()
        .map(|(index, page)| define_ps_watermark(&mut ps, index, page, &registry))
        .collect();
    ps.push_str("end\n");
    ps.push_str("%%EndSetup\n");

    let mut prev_size = (first_w, first_h);
    for (i, layout) in pages.iter().enumerate() {
        let num = i + 1;
        let cur_w_c = wpu_to_centipt(layout.page_width_wpu);
        let cur_h_c = wpu_to_centipt(layout.page_height_wpu);
        let p_bb_w = (cur_w_c + 99) / 100;
        let p_bb_h = (cur_h_c + 99) / 100;
        let _ = writeln!(ps, "%%Page: {num} {num}");
        let _ = writeln!(ps, "%%PageBoundingBox: 0 0 {p_bb_w} {p_bb_h}");
        let _ = writeln!(
            ps,
            "%%PageOrientation: {}",
            page_orientation_label(layout.page_width_wpu, layout.page_height_wpu)
        );
        let cur_size = (layout.page_width_wpu, layout.page_height_wpu);
        if cur_size != prev_size {
            let _ = writeln!(
                ps,
                "<< /PageSize [{} {}] >> setpagedevice",
                fmt_centipt(cur_w_c),
                fmt_centipt(cur_h_c)
            );
            prev_size = cur_size;
        }
        ps.push_str("gsave\n");
        ps.push_str("WE_Dict begin\n");
        let watermark = watermarks.of_page[i].map(|w| watermark_calls[w].as_str());
        render_ps_page_body(&mut ps, layout, &registry, &mut images, watermark);
        ps.push_str("end\n");
        ps.push_str("grestore\n");
        ps.push_str("showpage\n");
    }
    ps.push_str("%%Trailer\n");
    ps.push_str("%%EOF\n");
    ps.into_bytes()
}

fn emit_ps_rgb(ps: &mut String, cur_rgb: &mut (u8, u8, u8), rgb: (u8, u8, u8)) {
    if *cur_rgb != rgb {
        let _ = writeln!(
            ps,
            "{} {} {} setrgbcolor",
            fmt_rgb_unit(rgb.0),
            fmt_rgb_unit(rgb.1),
            fmt_rgb_unit(rgb.2)
        );
        *cur_rgb = rgb;
    }
}

fn scale_round_i64(v: i64, num: i64, den: i64) -> i64 {
    let d = den.max(1);
    let prod = v.saturating_mul(num);
    if prod >= 0 {
        (prod + d / 2) / d
    } else {
        (prod - d / 2) / d
    }
}

/// Length of `push_ascii_hex_rgb888`'s output for `rgb_len` bytes.
fn ascii_hex_len(rgb_len: usize) -> usize {
    rgb_len * 2 + rgb_len / 36 + 1
}

fn push_ascii_hex_rgb888(out: &mut String, rgb: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.reserve(ascii_hex_len(rgb.len()));
    let mut col = 0usize;
    for &b in rgb {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
        col += 2;
        if col >= 72 {
            out.push('\n');
            col = 0;
        }
    }
    out.push('>');
}

/// Pixels written by one export. Images are reduced when all together have more, so that a small
/// file with many large pictures cannot ask for any amount of memory. A pixel takes six bytes.
const MAX_EXPORT_PIXELS: u64 = 128 * 1024 * 1024;

struct ExportImage {
    graphic: SharedGraphic,
    /// Position in `DecodedGraphic::rasters`.
    raster_index: usize,
    pixels: (u32, u32),
    uses: usize,
}

impl ExportImage {
    fn raster<'a>(&self, decoded: &'a DecodedGraphic) -> &'a DecodedRaster {
        decoded.rasters().nth(self.raster_index).expect("raster counted when collected")
    }
}

/// The distinct bitmaps of an export and the order in which the pages draw them.
struct ExportImages {
    images: Vec<ExportImage>,
    /// Index into `images` for every drawn bitmap, page by page in z-order.
    drawn: Vec<usize>,
    /// First entry of `drawn` for each page.
    page_start: Vec<usize>,
    next: usize,
    /// Images are written with `1 / shrink` of their width and height.
    shrink: u32,
}

impl ExportImages {
    fn collect(pages: &[&PageLayout], max_pixels: u64) -> Self {
        let mut out = Self {
            images: Vec::new(),
            drawn: Vec::new(),
            page_start: Vec::new(),
            next: 0,
            shrink: 1,
        };
        for page in pages {
            out.page_start.push(out.drawn.len());
            for_each_box_in_zorder(page, |gbox| {
                if let Some(fill) = gbox.fill_graphic() {
                    out.add_graphic(&fill);
                }
                if let crate::layout::LayoutBoxContent::Graphic(graphic) = &gbox.content {
                    out.add_graphic(graphic);
                }
            });
        }
        while out.total_pixels() > max_pixels && out.shrink < crate::graphics::MAX_GRAPHIC_DIM {
            out.shrink += 1;
        }
        out
    }

    fn add_graphic(&mut self, graphic: &SharedGraphic) {
        // All bitmaps of a picture are added together, in order.
        let known = self.images.iter().position(|i| i.graphic.same_source(graphic));
        let first = known.unwrap_or(self.images.len());
        if known.is_none() {
            for (raster_index, r) in graphic.decoded().rasters().enumerate() {
                self.images.push(ExportImage {
                    graphic: graphic.clone(),
                    raster_index,
                    pixels: (r.width, r.height),
                    uses: 0,
                });
            }
        }
        for index in first..self.images.len() {
            if !self.images[index].graphic.same_source(graphic) {
                break;
            }
            self.images[index].uses += 1;
            self.drawn.push(index);
        }
    }

    fn scaled(&self, (w, h): (u32, u32)) -> (u32, u32) {
        (w.div_ceil(self.shrink), h.div_ceil(self.shrink))
    }

    fn scaled_size(&self, r: &DecodedRaster) -> (u32, u32) {
        self.scaled((r.width, r.height))
    }

    fn total_pixels(&self) -> u64 {
        let area = |(w, h): (u32, u32)| u64::from(w) * u64::from(h);
        self.images.iter().map(|i| area(self.scaled(i.pixels))).sum()
    }

    /// Bytes that the image data adds to the output.
    fn output_len(&self) -> usize {
        ascii_hex_len(usize::try_from(self.total_pixels() * 3).unwrap_or(0))
    }

    /// Index of the next bitmap to draw, and whether it is drawn more than once.
    fn next_image(&mut self) -> Option<(usize, bool)> {
        let index = *self.drawn.get(self.next)?;
        self.next += 1;
        Some((index, self.images[index].uses > 1))
    }

    /// `(width, height, RGB888)` over white; reduced images average the pixels they merge.
    fn pixels(&self, r: &DecodedRaster) -> (u32, u32, Vec<u8>) {
        let rgb = r.composite_over_white_rgb888();
        if self.shrink == 1 {
            return (r.width, r.height, rgb);
        }
        let (w, h) = self.scaled_size(r);
        let (step, src_w, src_h) = (self.shrink as usize, r.width as usize, r.height as usize);
        let mut out = Vec::with_capacity(w as usize * h as usize * 3);
        for y0 in (0..src_h).step_by(step) {
            for x0 in (0..src_w).step_by(step) {
                let mut sum = [0u32; 3];
                let mut n = 0u32;
                for y in y0..(y0 + step).min(src_h) {
                    for x in x0..(x0 + step).min(src_w) {
                        let at = (y * src_w + x) * 3;
                        for (s, v) in sum.iter_mut().zip(&rgb[at..at + 3]) {
                            *s += u32::from(*v);
                        }
                        n += 1;
                    }
                }
                out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
            }
        }
        (w, h, out)
    }
}

/// Watermarks shown on more than one page. Like pictures, each is written to the file once.
struct SharedWatermarks<'a> {
    /// The first page each one is shown on.
    first_pages: Vec<&'a PageLayout>,
    /// Index into `first_pages` for every page that shows one of them.
    of_page: Vec<Option<usize>>,
}

impl<'a> SharedWatermarks<'a> {
    fn collect(pages: &[&'a PageLayout]) -> Self {
        let mut found: Vec<(&PageLayout, usize)> = Vec::new();
        let mut of_page = Vec::with_capacity(pages.len());
        for &page in pages {
            if page.watermark_lines.is_empty() {
                of_page.push(None);
                continue;
            }
            // A watermark with the page number in it differs on every page: compare a few only.
            let index = (found.len().saturating_sub(8)..found.len()).rev().find(|&i| {
                let first = found[i].0;
                first.page_height_wpu == page.page_height_wpu
                    && first.watermark_lines == page.watermark_lines
            });
            let index = index.unwrap_or_else(|| {
                found.push((page, 0));
                found.len() - 1
            });
            found[index].1 += 1;
            of_page.push(Some(index));
        }
        let mut first_pages = Vec::new();
        let shared: Vec<Option<usize>> = found
            .into_iter()
            .map(|(page, uses)| {
                (uses > 1).then(|| {
                    first_pages.push(page);
                    first_pages.len() - 1
                })
            })
            .collect();
        for index in &mut of_page {
            *index = index.and_then(|i| shared[i]);
        }
        Self { first_pages, of_page }
    }
}

/// Define procedures that draw the watermark of `page`, and return the code that runs them.
fn define_ps_watermark(
    ps: &mut String,
    index: usize,
    page: &PageLayout,
    registry: &FontRegistry,
) -> String {
    let mut body = String::from("0 0 0 setrgbcolor\n");
    render_ps_lines(
        &mut body,
        page.watermark_lines.iter(),
        page.page_height_wpu,
        registry,
        &mut None,
        &mut (0, 0, 0),
    );
    let mut calls = String::from("gsave\n");
    // A procedure is an array, which older interpreters limit to 65535 elements.
    let lines: Vec<&str> = body.lines().collect();
    for (part, chunk) in lines.chunks(4096).enumerate() {
        let _ = writeln!(ps, "/WE_Wm{index}_{part} {{");
        for line in chunk {
            ps.push_str(line);
            ps.push('\n');
        }
        ps.push_str("} bind def\n");
        let _ = writeln!(calls, "WE_Wm{index}_{part}");
    }
    calls.push_str("grestore\n");
    calls
}

fn ps_image_name(index: usize) -> String {
    format!("WE_Im{}", index + 1)
}

fn rect_wpu_to_centipt(
    page_height_wpu: i32,
    x_wpu: i32,
    y_wpu: i32,
    w_wpu: i32,
    h_wpu: i32,
) -> (i64, i64, i64, i64) {
    (
        wpu_to_centipt(x_wpu),
        page_y_centipt(page_height_wpu, y_wpu + h_wpu),
        wpu_to_centipt(w_wpu.max(0)),
        wpu_to_centipt(h_wpu.max(0)),
    )
}

fn vec_pt_centipt(
    gbox: &crate::layout::LayoutGraphicsBox,
    vw: i64,
    vh: i64,
    page_height_wpu: i32,
    lx: i32,
    ly: i32,
) -> (i64, i64) {
    let cx_c = wpu_to_centipt(gbox.content_x_wpu);
    let cy_top_c = page_y_centipt(page_height_wpu, gbox.content_y_wpu);
    let cw_c = wpu_to_centipt(gbox.content_w_wpu.max(1));
    let ch_c = wpu_to_centipt(gbox.content_h_wpu.max(1));
    (
        cx_c + scale_round_i64(i64::from(lx), cw_c, vw),
        cy_top_c - scale_round_i64(i64::from(ly), ch_c, vh),
    )
}

fn vec_stroke_centipt(gbox: &crate::layout::LayoutGraphicsBox, vw: i64, stroke_wpu: i32) -> i64 {
    let cw_c = wpu_to_centipt(gbox.content_w_wpu.max(1));
    scale_round_i64(i64::from(stroke_wpu.max(12)), cw_c, vw).max(6)
}

fn equation_as_layout_line(
    gbox: &crate::layout::LayoutGraphicsBox,
    eq: &crate::equation::LaidOutEquation,
) -> crate::layout::LayoutLine {
    let (ox, oy) = crate::layout::equation_origin_wpu(gbox, eq);
    let mut glyphs = eq.glyphs.clone();
    for g in &mut glyphs {
        g.x_wpu += ox;
        g.baseline_y_wpu += oy;
    }
    crate::layout::LayoutLine {
        tab_ends: Vec::new(),
        boxes: Vec::new(),
        end_x_wpu: ox + eq.width_wpu,
        grown_wpu: 0,
        measured: Vec::new(),
        cell: None,
        spread: None,
        part: None,
        line_index: 0,
        start_token: 0,
        end_token: 0,
        x_start_wpu: ox,
        margin_left_wpu: ox,
        margin_right_wpu: 0,
        width_wpu: eq.width_wpu,
        y_top_wpu: oy,
        baseline_y_wpu: oy + eq.baseline_y_wpu,
        line_height_wpu: eq.height_wpu,
        justification: crate::layout::Justification::Left,
        ended_by: crate::layout::LineBreakKind::HardReturn,
        glyphs,
    }
}

/// Emit contiguous WinAnsi text runs cleanly inside vector labels so `show`/`Tj` keep identical spacing
/// across PS and PDF while routing Symbol characters through `/Symbol`.
fn vector_text_runs(
    gbox: &crate::layout::LayoutGraphicsBox,
    vw: i64,
    vh: i64,
    page_height_wpu: i32,
    x: i32,
    y: i32,
    text: &str,
    size_50pt: u32,
    bold: bool,
) -> (FontStyle, i64, i64, i64, Vec<(bool, String, i64)>) {
    let cx_c = wpu_to_centipt(gbox.content_x_wpu);
    let cy_top_c = page_y_centipt(page_height_wpu, gbox.content_y_wpu);
    let cw_c = wpu_to_centipt(gbox.content_w_wpu.max(1));
    let ch_c = wpu_to_centipt(gbox.content_h_wpu.max(1));
    let x_c = cx_c + scale_round_i64(i64::from(x), cw_c, vw);
    let y_c = cy_top_c - scale_round_i64(i64::from(y), ch_c, vh);
    let scaled_50pt = (scale_round_i64(
        i64::from(size_50pt),
        i64::from(gbox.content_h_wpu.max(1)),
        vh,
    ))
    .clamp(20, 12_000) as u32;
    let size_c = size_50pt_to_centipt(scaled_50pt);
    let style = FontStyle {
        family: crate::graphics::TEXT_FAMILY.into(),
        size_50pt: scaled_50pt,
        bold,
        italic: false,
        ..FontStyle::default()
    };
    let est_adv_c = (size_c * 55 / 100).max(50);
    let mut runs: Vec<(bool, String, i64)> = Vec::new();
    let mut buf = String::new();
    let mut pen_c = x_c;
    let mut run_x_c = x_c;
    for ch in text.chars() {
        if let Some(sym_b) = should_route_to_symbol(ch) {
            if !buf.is_empty() {
                runs.push((false, std::mem::take(&mut buf), run_x_c));
            }
            runs.push((true, format_byte_literal(sym_b), pen_c));
            pen_c += est_adv_c;
            run_x_c = pen_c;
        } else if !is_box_drawing_char(ch) {
            if buf.is_empty() {
                run_x_c = pen_c;
            }
            buf.push(ch);
            pen_c += est_adv_c;
        }
    }
    if !buf.is_empty() {
        runs.push((false, buf, run_x_c));
    }
    (style, x_c, y_c, size_c, runs)
}

fn format_winansi_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('(');
    for ch in s.chars() {
        let b = char_to_winansi(ch);
        match b {
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            b'\\' => out.push_str("\\\\"),
            0x20..=0x7E => out.push(b as char),
            other => {
                let _ = write!(out, "\\{other:03o}");
            }
        }
    }
    out.push(')');
    out
}

fn emit_ps_rect_stroke(
    ps: &mut String,
    x_c: i64,
    y_bot_c: i64,
    w_c: i64,
    h_c: i64,
    t_c: i64,
) {
    let th = t_c.max(6).min(w_c.max(6)).min(h_c.max(6));
    // The line lies on the edge, half of it outside.
    let (x_c, y_bot_c, w_c, h_c) = (x_c - th / 2, y_bot_c - th / 2, w_c + th, h_c + th);
    for (rx, ry, rw, rh) in [
        (x_c, y_bot_c + h_c - th, w_c, th),
        (x_c, y_bot_c, w_c, th),
        (x_c, y_bot_c, th, h_c),
        (x_c + w_c - th, y_bot_c, th, h_c),
    ] {
        let _ = writeln!(
            ps,
            "{} {} {} {} TF",
            fmt_centipt(rx),
            fmt_centipt(ry),
            fmt_centipt(rw),
            fmt_centipt(rh)
        );
    }
}

fn emit_ps_poly_path(ps: &mut String, pts: &[(i64, i64)], closed: bool) {
    if pts.is_empty() {
        return;
    }
    let _ = writeln!(
        ps,
        "newpath {} {} moveto",
        fmt_centipt(pts[0].0),
        fmt_centipt(pts[0].1)
    );
    for &(px, py) in &pts[1..] {
        let _ = writeln!(ps, "{} {} lineto", fmt_centipt(px), fmt_centipt(py));
    }
    if closed {
        ps.push_str("closepath\n");
    }
}

fn emit_ps_raster(
    ps: &mut String,
    x_c: i64,
    y_bot_c: i64,
    w_c: i64,
    h_c: i64,
    raster: &DecodedRaster,
    images: &mut ExportImages,
) {
    let Some((index, repeated)) = images.next_image() else {
        return;
    };
    if w_c <= 0 || h_c <= 0 {
        return;
    }
    let _ = writeln!(ps, "gsave");
    let _ = writeln!(ps, "{} {} translate", fmt_centipt(x_c), fmt_centipt(y_bot_c));
    let _ = writeln!(ps, "{} {} scale", fmt_centipt(w_c), fmt_centipt(h_c));
    if repeated {
        let (w, h) = images.scaled_size(raster);
        let name = ps_image_name(index);
        let _ = writeln!(ps, "{name} 0 setfileposition");
        let _ = writeln!(ps, "{w} {h} 8 [{w} 0 0 -{h} 0 {h}] {name} false 3 colorimage");
        ps.push_str("grestore\n");
    } else {
        let (w, h, rgb) = images.pixels(raster);
        let _ = writeln!(
            ps,
            "{w} {h} 8 [{w} 0 0 -{h} 0 {h}] currentfile /ASCIIHexDecode filter false 3 colorimage"
        );
        push_ascii_hex_rgb888(ps, &rgb);
        ps.push_str("\ngrestore\n");
    }
}

/// Matrix that turns text around its content rectangle by quarter turns, counterclockwise.
fn turn_matrix(turns: u8, x: i64, y: i64, w: i64, h: i64) -> String {
    let (m, e, f) = match turns & 3 {
        1 => ("0 1 -1 0", x + y + h, y - x),
        2 => ("-1 0 0 -1", 2 * x + w, 2 * y + h),
        _ => ("0 -1 1 0", x + w - y - h, x + y + h),
    };
    format!("{m} {} {}", fmt_centipt(e), fmt_centipt(f))
}

fn render_ps_graphics_box(
    ps: &mut String,
    gbox: &crate::layout::LayoutGraphicsBox,
    page_height_wpu: i32,
    registry: &FontRegistry,
    cur_font: &mut Option<(String, i64)>,
    cur_rgb: &mut (u8, u8, u8),
    images: &mut ExportImages,
) {
    use crate::graphics::VectorPrimitive;
    use crate::layout::LayoutBoxContent;

    // 1. Background fill.
    if let (Some(fill), Some(graphic)) = (&gbox.fill_rect, gbox.fill_graphic()) {
        let (x, y, w, h) =
            rect_wpu_to_centipt(page_height_wpu, fill.x_wpu, fill.y_wpu, fill.width_wpu, fill.height_wpu);
        if let DecodedGraphic::Raster(r) = &*graphic.decoded() {
            emit_ps_raster(ps, x, y, w, h, r, images);
        }
    } else if let Some(fill) = &gbox.fill_rect {
        emit_ps_rgb(ps, cur_rgb, (fill.rgb[0], fill.rgb[1], fill.rgb[2]));
        let (x_c, y_c, w_c, h_c) =
            rect_wpu_to_centipt(page_height_wpu, fill.x_wpu, fill.y_wpu, fill.width_wpu, fill.height_wpu);
        let _ = writeln!(
            ps,
            "{} {} {} {} TF",
            fmt_centipt(x_c),
            fmt_centipt(y_c),
            fmt_centipt(w_c),
            fmt_centipt(h_c)
        );
    }

    // 2. Content payload clipped to content box when Vector or Raster or TextBox.
    let (ccx, ccy, ccw, cch) = rect_wpu_to_centipt(
        page_height_wpu,
        gbox.content_x_wpu,
        gbox.content_y_wpu,
        gbox.content_w_wpu,
        gbox.content_h_wpu,
    );
    let graphic = gbox.content.graphic();
    match (&gbox.content, graphic.as_deref()) {
        (LayoutBoxContent::Graphic(_), None) => {}
        (_, Some(DecodedGraphic::Raster(r))) => {
            emit_ps_raster(ps, ccx, ccy, ccw, cch, r, images);
        }
        (_, Some(DecodedGraphic::Vector(vg))) => {
            let saved_rgb = *cur_rgb;
            let saved_font = cur_font.clone();
            ps.push_str("gsave\n");
            let _ = writeln!(
                ps,
                "{} {} {} {} rectclip",
                fmt_centipt(ccx),
                fmt_centipt(ccy),
                fmt_centipt(ccw),
                fmt_centipt(cch)
            );
            if let Some(bg) = vg.bg_rgb {
                emit_ps_rgb(ps, cur_rgb, (bg[0], bg[1], bg[2]));
                let _ = writeln!(
                    ps,
                    "{} {} {} {} TF",
                    fmt_centipt(ccx),
                    fmt_centipt(ccy),
                    fmt_centipt(ccw),
                    fmt_centipt(cch)
                );
            }
            let vw = i64::from(vg.width_wpu.max(1));
            let vh = i64::from(vg.height_wpu.max(1));
            ps.push_str("0 setlinecap 0 setlinejoin\n");
            for prim in &vg.primitives {
                match prim {
                    VectorPrimitive::Line {
                        x0,
                        y0,
                        x1,
                        y1,
                        stroke_rgb,
                        stroke_wpu,
                        ..
                    } => {
                        emit_ps_rgb(ps, cur_rgb, (stroke_rgb[0], stroke_rgb[1], stroke_rgb[2]));
                        let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                        let p0 = vec_pt_centipt(gbox, vw, vh, page_height_wpu, *x0, *y0);
                        let p1 = vec_pt_centipt(gbox, vw, vh, page_height_wpu, *x1, *y1);
                        let _ = writeln!(ps, "{} setlinewidth", fmt_centipt(lw));
                        emit_ps_poly_path(ps, &[p0, p1], false);
                        ps.push_str("stroke\n");
                    }
                    VectorPrimitive::Rect {
                        x,
                        y,
                        w,
                        h,
                        radius_wpu,
                        fill_rgb,
                        stroke_rgb,
                        stroke_wpu,
                    } => {
                        if *radius_wpu > 0 {
                            let pts: Vec<(i64, i64)> =
                                crate::graphics::rounded_rect_polygon_points(*x, *y, *w, *h, *radius_wpu)
                                    .into_iter()
                                    .map(|p| vec_pt_centipt(gbox, vw, vh, page_height_wpu, p[0], p[1]))
                                    .collect();
                            if let Some(rgb) = fill_rgb {
                                emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                                emit_ps_poly_path(ps, &pts, true);
                                ps.push_str("eofill\n");
                            }
                            if let Some(rgb) = stroke_rgb {
                                emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                                let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                                let _ = writeln!(ps, "{} setlinewidth", fmt_centipt(lw));
                                emit_ps_poly_path(ps, &pts, true);
                                ps.push_str("stroke\n");
                            }
                        } else {
                            let p_tl = vec_pt_centipt(gbox, vw, vh, page_height_wpu, *x, *y);
                            let p_br = vec_pt_centipt(
                                gbox,
                                vw,
                                vh,
                                page_height_wpu,
                                x.saturating_add(*w),
                                y.saturating_add(*h),
                            );
                            let rx = p_tl.0.min(p_br.0);
                            let ry = p_tl.1.min(p_br.1);
                            let rw = (p_br.0 - p_tl.0).abs().max(0);
                            let rh = (p_tl.1 - p_br.1).abs().max(0);
                            if let Some(rgb) = fill_rgb {
                                emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                                let _ = writeln!(
                                    ps,
                                    "{} {} {} {} TF",
                                    fmt_centipt(rx),
                                    fmt_centipt(ry),
                                    fmt_centipt(rw),
                                    fmt_centipt(rh)
                                );
                            }
                            if let Some(rgb) = stroke_rgb {
                                emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                                let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                                emit_ps_rect_stroke(ps, rx, ry, rw, rh, lw);
                            }
                        }
                    }
                    VectorPrimitive::Ellipse {
                        cx,
                        cy,
                        rx,
                        ry,
                        fill_rgb,
                        stroke_rgb,
                        stroke_wpu,
                    } => {
                        let pts: Vec<(i64, i64)> =
                            crate::graphics::ellipse_polygon_points(*cx, *cy, *rx, *ry, 72)
                                .into_iter()
                                .map(|p| vec_pt_centipt(gbox, vw, vh, page_height_wpu, p[0], p[1]))
                                .collect();
                        if let Some(rgb) = fill_rgb {
                            emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                            emit_ps_poly_path(ps, &pts, true);
                            ps.push_str("eofill\n");
                        }
                        if let Some(rgb) = stroke_rgb {
                            emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                            let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                            let _ = writeln!(ps, "{} setlinewidth", fmt_centipt(lw));
                            emit_ps_poly_path(ps, &pts, true);
                            ps.push_str("stroke\n");
                        }
                    }
                    VectorPrimitive::Polygon {
                        points,
                        closed,
                        fill_rgb,
                        stroke_rgb,
                        stroke_wpu,
                    } => {
                        let pts: Vec<(i64, i64)> = points
                            .iter()
                            .map(|p| vec_pt_centipt(gbox, vw, vh, page_height_wpu, p[0], p[1]))
                            .collect();
                        if *closed {
                            if let Some(rgb) = fill_rgb {
                                emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                                emit_ps_poly_path(ps, &pts, true);
                                ps.push_str("eofill\n");
                            }
                        }
                        if let Some(rgb) = stroke_rgb {
                            emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                            let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                            let _ = writeln!(ps, "{} setlinewidth", fmt_centipt(lw));
                            emit_ps_poly_path(ps, &pts, *closed);
                            ps.push_str("stroke\n");
                        }
                    }
                    VectorPrimitive::PolyCurve {
                        start,
                        segments,
                        closed,
                        fill_rgb,
                        stroke_rgb,
                        stroke_wpu,
                    } => {
                        let mut pts =
                            vec![vec_pt_centipt(gbox, vw, vh, page_height_wpu, start[0], start[1])];
                        let mut cur = *start;
                        for seg in segments {
                            let p1 = [seg[0], seg[1]];
                            let p2 = [seg[2], seg[3]];
                            let p3 = [seg[4], seg[5]];
                            for p in crate::graphics::subdivide_cubic_bezier(cur, p1, p2, p3, 8) {
                                pts.push(vec_pt_centipt(gbox, vw, vh, page_height_wpu, p[0], p[1]));
                            }
                            cur = p3;
                        }
                        if *closed {
                            if let Some(rgb) = fill_rgb {
                                emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                                emit_ps_poly_path(ps, &pts, true);
                                ps.push_str("eofill\n");
                            }
                        }
                        if let Some(rgb) = stroke_rgb {
                            emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                            let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                            let _ = writeln!(ps, "{} setlinewidth", fmt_centipt(lw));
                            emit_ps_poly_path(ps, &pts, *closed);
                            ps.push_str("stroke\n");
                        }
                    }
                    VectorPrimitive::Arc {
                        cx,
                        cy,
                        rx,
                        ry,
                        start_deg10,
                        end_deg10,
                        pie,
                        fill_rgb,
                        stroke_rgb,
                        stroke_wpu,
                    } => {
                        let pts: Vec<(i64, i64)> = crate::graphics::arc_polygon_points(
                            *cx,
                            *cy,
                            *rx,
                            *ry,
                            *start_deg10,
                            *end_deg10,
                            *pie,
                        )
                        .into_iter()
                        .map(|p| vec_pt_centipt(gbox, vw, vh, page_height_wpu, p[0], p[1]))
                        .collect();
                        if let Some(rgb) = fill_rgb {
                            emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                            emit_ps_poly_path(ps, &pts, true);
                            ps.push_str("eofill\n");
                        }
                        if let Some(rgb) = stroke_rgb {
                            emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                            let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                            let _ = writeln!(ps, "{} setlinewidth", fmt_centipt(lw));
                            emit_ps_poly_path(ps, &pts, *pie);
                            ps.push_str("stroke\n");
                        }
                    }
                    VectorPrimitive::Text {
                        x,
                        y,
                        text,
                        size_50pt,
                        rgb,
                        bold,
                        ..
                    } => {
                        let (style, _x_c, y_c, size_c, runs) =
                            vector_text_runs(gbox, vw, vh, page_height_wpu, *x, *y, text, *size_50pt, *bold);
                        emit_ps_rgb(ps, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                        for (is_sym, raw, rx_c) in runs {
                            let (ps_font_id, lit) = if is_sym {
                                ("/Symbol".to_string(), raw)
                            } else {
                                (
                                    format!("/WE_{}", registry.font_name_for(&style)),
                                    format_winansi_string(&raw),
                                )
                            };
                            if cur_font
                                .as_ref()
                                .is_none_or(|(fnm, sc)| fnm != &ps_font_id || *sc != size_c)
                            {
                                let _ = writeln!(ps, "{} {ps_font_id} SF", fmt_centipt(size_c));
                                *cur_font = Some((ps_font_id, size_c));
                            }
                            let _ = writeln!(ps, "{lit} {} {} T", fmt_centipt(rx_c), fmt_centipt(y_c));
                        }
                    }
                    VectorPrimitive::Shaded { points, x, y, w, h, raster, .. } => {
                        let place = |[x, y]: [i32; 2]| vec_pt_centipt(gbox, vw, vh, page_height_wpu, x, y);
                        let points: Vec<_> = points.iter().map(|p| place(*p)).collect();
                        let (a, b) = (place([*x, *y]), place([x.saturating_add(*w), y.saturating_add(*h)]));
                        ps.push_str("gsave\n");
                        emit_ps_poly_path(ps, &points, true);
                        ps.push_str("eoclip newpath\n");
                        emit_ps_raster(ps, a.0, b.1, b.0 - a.0, a.1 - b.1, raster, images);
                        ps.push_str("grestore\n");
                    }
                    VectorPrimitive::Raster {
                        x,
                        y,
                        w,
                        h,
                        raster,
                    } => {
                        let p_tl = vec_pt_centipt(gbox, vw, vh, page_height_wpu, *x, *y);
                        let p_br = vec_pt_centipt(
                            gbox,
                            vw,
                            vh,
                            page_height_wpu,
                            x.saturating_add(*w),
                            y.saturating_add(*h),
                        );
                        emit_ps_raster(
                            ps,
                            p_tl.0.min(p_br.0),
                            p_tl.1.min(p_br.1),
                            (p_br.0 - p_tl.0).abs().max(0),
                            (p_tl.1 - p_br.1).abs().max(0),
                            raster,
                            images,
                        );
                    }
                }
            }
            ps.push_str("grestore\n");
            *cur_rgb = saved_rgb;
            *cur_font = saved_font;
        }
        (LayoutBoxContent::TextBox { lines }, None) => {
            if gbox.text_turns & 3 != 0 {
                let saved = (*cur_rgb, cur_font.clone());
                let _ = writeln!(ps, "gsave [{}] concat", turn_matrix(gbox.text_turns, ccx, ccy, ccw, cch));
                render_ps_lines(ps, lines.iter(), page_height_wpu, registry, cur_font, cur_rgb);
                ps.push_str("grestore\n");
                (*cur_rgb, *cur_font) = saved;
            } else {
                render_ps_lines(ps, lines.iter(), page_height_wpu, registry, cur_font, cur_rgb);
            }
        }
        (LayoutBoxContent::Equation(eq), None) => {
            let (ox, oy) = crate::layout::equation_origin_wpu(gbox, eq);
            for rule in &eq.rules {
                let shifted = crate::layout::LayoutRule {
                    x0_wpu: ox + rule.x0_wpu,
                    y0_wpu: oy + rule.y0_wpu,
                    x1_wpu: ox + rule.x1_wpu,
                    y1_wpu: oy + rule.y1_wpu,
                    ..*rule
                };
                emit_ps_rgb(ps, cur_rgb, (shifted.rgb[0], shifted.rgb[1], shifted.rgb[2]));
                let (rx, ry, rw, rh) = rule_rect_centipt(page_height_wpu, &shifted);
                let _ = writeln!(
                    ps,
                    "{} {} {} {} TF",
                    fmt_centipt(rx),
                    fmt_centipt(ry),
                    fmt_centipt(rw),
                    fmt_centipt(rh)
                );
            }
            if !eq.segments.is_empty() {
                let saved_rgb = *cur_rgb;
                ps.push_str("gsave\n1 setlinecap 1 setlinejoin\n");
                for seg in &eq.segments {
                    emit_ps_rgb(ps, cur_rgb, (seg.rgb[0], seg.rgb[1], seg.rgb[2]));
                    let lw = wpu_to_centipt(seg.thickness_wpu.max(4));
                    let x0 = wpu_to_centipt(ox + seg.x0_wpu);
                    let y0 = page_y_centipt(page_height_wpu, oy + seg.y0_wpu);
                    let x1 = wpu_to_centipt(ox + seg.x1_wpu);
                    let y1 = page_y_centipt(page_height_wpu, oy + seg.y1_wpu);
                    let _ = writeln!(ps, "{} setlinewidth", fmt_centipt(lw));
                    emit_ps_poly_path(ps, &[(x0, y0), (x1, y1)], false);
                    ps.push_str("stroke\n");
                }
                ps.push_str("grestore\n");
                *cur_rgb = saved_rgb;
            }
            let eq_line = equation_as_layout_line(gbox, eq);
            render_ps_lines(
                ps,
                std::iter::once(&eq_line),
                page_height_wpu,
                registry,
                cur_font,
                cur_rgb,
            );
        }
    }

    // 3. Border rules.
    for rule in gbox.border_rules.iter().flat_map(crate::layout::LayoutRule::pieces) {
        emit_ps_rgb(ps, cur_rgb, (rule.rgb[0], rule.rgb[1], rule.rgb[2]));
        let (rx, ry, rw, rh) = rule_rect_centipt(page_height_wpu, &rule);
        let _ = writeln!(
            ps,
            "{} {} {} {} TF",
            fmt_centipt(rx),
            fmt_centipt(ry),
            fmt_centipt(rw),
            fmt_centipt(rh)
        );
    }

    // 4. Optional captions.
    if !gbox.caption_lines.is_empty() {
        render_ps_lines(
            ps,
            gbox.caption_lines.iter(),
            page_height_wpu,
            registry,
            cur_font,
            cur_rgb,
        );
    }
}

fn render_ps_page_body(
    ps: &mut String,
    layout: &PageLayout,
    registry: &FontRegistry,
    images: &mut ExportImages,
    shared_watermark: Option<&str>,
) {
    let mut cur_font: Option<(String, i64)> = None;
    let mut cur_rgb: (u8, u8, u8) = (0, 0, 0);
    ps.push_str("0 0 0 setrgbcolor\n");

    // 0. Centered watermark underlay strictly beneath table fills, rules, and foreground text.
    if let Some(calls) = shared_watermark {
        ps.push_str(calls);
    } else if !layout.watermark_lines.is_empty() {
        render_ps_lines(
            ps,
            layout.watermark_lines.iter(),
            layout.page_height_wpu,
            registry,
            &mut cur_font,
            &mut cur_rgb,
        );
    }

    for gbox in &layout.graphics_boxes {
        if gbox.wrap == crate::codes::BoxWrapType::NoWrapBehind {
            render_ps_graphics_box(ps, gbox, layout.page_height_wpu, registry, &mut cur_font, &mut cur_rgb, images);
        }
    }

    for fill in &layout.table_fills {
        let rgb = (fill.rgb[0], fill.rgb[1], fill.rgb[2]);
        emit_ps_rgb(ps, &mut cur_rgb, rgb);
        let x_c = wpu_to_centipt(fill.x_wpu);
        let y_c = page_y_centipt(layout.page_height_wpu, fill.y_wpu + fill.height_wpu);
        let w_c = wpu_to_centipt(fill.width_wpu.max(0));
        let h_c = wpu_to_centipt(fill.height_wpu.max(0));
        let _ = writeln!(
            ps,
            "{} {} {} {} TF",
            fmt_centipt(x_c),
            fmt_centipt(y_c),
            fmt_centipt(w_c),
            fmt_centipt(h_c)
        );
    }
    for rule in layout.table_rules.iter().chain(layout.footnote_rules.iter()).flat_map(crate::layout::LayoutRule::pieces) {
        let rgb = (rule.rgb[0], rule.rgb[1], rule.rgb[2]);
        emit_ps_rgb(ps, &mut cur_rgb, rgb);
        let (rx, ry, rw, rh) = rule_rect_centipt(layout.page_height_wpu, &rule);
        let _ = writeln!(
            ps,
            "{} {} {} {} TF",
            fmt_centipt(rx),
            fmt_centipt(ry),
            fmt_centipt(rw),
            fmt_centipt(rh)
        );
    }

    for gbox in &layout.graphics_boxes {
        if gbox.wrap != crate::codes::BoxWrapType::NoWrapBehind
            && gbox.wrap != crate::codes::BoxWrapType::NoWrapInFront
        {
            render_ps_graphics_box(ps, gbox, layout.page_height_wpu, registry, &mut cur_font, &mut cur_rgb, images);
        }
    }

    render_ps_text(ps, layout, registry, &mut cur_font, &mut cur_rgb);

    for gbox in &layout.graphics_boxes {
        if gbox.wrap == crate::codes::BoxWrapType::NoWrapInFront {
            render_ps_graphics_box(ps, gbox, layout.page_height_wpu, registry, &mut cur_font, &mut cur_rgb, images);
        }
    }
}

/// The text of a page, with its printer commands where they stand in it.
fn render_ps_text(
    ps: &mut String,
    layout: &PageLayout,
    registry: &FontRegistry,
    cur_font: &mut Option<(String, i64)>,
    cur_rgb: &mut (u8, u8, u8),
) {
    let all = layout.all_drawable_lines();
    if layout.printer_commands.is_empty() {
        return render_ps_lines(ps, all, layout.page_height_wpu, registry, cur_font, cur_rgb);
    }
    let mut commands = layout.printer_commands.iter().peekable();
    let send = |ps: &mut String, command: &crate::typesetting::PrinterCommand, cur_font: &mut Option<(String, i64)>| {
        let bytes = command.bytes().unwrap_or_default();
        ps.extend(bytes.iter().filter(|b| b.is_ascii()).map(|b| char::from(*b)));
        ps.push('\n');
        // The command may have changed the font.
        *cur_font = None;
    };
    for line in all {
        let part = |ps: &mut String, cur_font: &mut _, cur_rgb: &mut _, glyphs: &[PositionedGlyph]| {
            let part = crate::layout::LayoutLine { glyphs: glyphs.to_vec(), ..line.clone() };
            render_ps_lines(ps, [&part], layout.page_height_wpu, registry, cur_font, cur_rgb);
        };
        let mut rest = &line.glyphs[..];
        while let Some((token, command)) = commands.peek() {
            let Some(at) = rest.iter().position(|g| g.token_index > *token) else { break };
            let (before, after) = rest.split_at(at);
            part(ps, cur_font, cur_rgb, before);
            send(ps, command, cur_font);
            rest = after;
            commands.next();
        }
        part(ps, cur_font, cur_rgb, rest);
    }
    for (_, command) in commands {
        send(ps, command, cur_font);
    }
}

fn render_ps_lines<'a>(
    ps: &mut String,
    lines: impl IntoIterator<Item = &'a crate::layout::LayoutLine>,
    page_height_wpu: i32,
    registry: &FontRegistry,
    cur_font: &mut Option<(String, i64)>,
    cur_rgb: &mut (u8, u8, u8),
) {
    for line in lines {
        // 1. Merged highlight and reverse-video background boxes.
        let mut rev_boxes = Vec::new();
        for g in &line.glyphs {
            if g.reverse_video {
                let (bx, by, bw, bh) = reverse_box_centipt(page_height_wpu, g);
                rev_boxes.push((bx, by, bw, bh, (0, 0, 0)));
            } else if let Some([r, g_, b]) = g.highlight_rgb {
                rev_boxes.push(highlight_box_centipt(page_height_wpu, line, g, (r, g_, b)));
            }
        }
        for (bx, by, bw, bh, rgb) in merge_horizontal_rects(rev_boxes) {
            emit_ps_rgb(ps, cur_rgb, rgb);
            let _ = writeln!(
                ps,
                "{} {} {} {} TF",
                fmt_centipt(bx),
                fmt_centipt(by),
                fmt_centipt(bw),
                fmt_centipt(bh)
            );
        }

        // 2. Non-space glyphs.
        for g in &line.glyphs {
            if g.is_space {
                continue;
            }
            let fg_rgb = glyph_fg_rgb(g);
            if is_box_drawing_char(g.ch) {
                emit_ps_rgb(ps, cur_rgb, fg_rgb);
                for (bx, by, bw, bh) in box_drawing_rects_centipt(page_height_wpu, g) {
                    let _ = writeln!(
                        ps,
                        "{} {} {} {} TF",
                        fmt_centipt(bx),
                        fmt_centipt(by),
                        fmt_centipt(bw),
                        fmt_centipt(bh)
                    );
                }
                continue;
            }
            let x_c = wpu_to_centipt(g.x_wpu);
            let y_c = page_y_centipt(page_height_wpu, g.baseline_y_wpu);
            let size_c = size_50pt_to_centipt(g.style.size_50pt);
            let missing = missing_character(g.ch);
            if let Some(Missing::Strokes(sign)) = &missing {
                emit_ps_rgb(ps, cur_rgb, fg_rgb);
                // The comment says which character this is, for scripts that read the file.
                let _ = writeln!(ps, "% U+{:04X} {} {}", u32::from(g.ch), fmt_centipt(x_c), fmt_centipt(y_c));
                ps.push_str("gsave 1 setlinecap 1 setlinejoin\n");
                for (points, pen, filled, paper) in stroke_lines(sign, x_c, y_c, size_c, g.style.bold || g.style.family.contains("Bold")) {
                    let _ = writeln!(ps, "{} setlinewidth", fmt_centipt(pen));
                    for (i, (x, y)) in points.iter().enumerate() {
                        let op = if i == 0 { "moveto" } else { "lineto" };
                        let start = if i == 0 { "newpath " } else { "" };
                        let _ = writeln!(ps, "{start}{} {} {op}", fmt_centipt(*x), fmt_centipt(*y));
                    }
                    let paint = if filled { "closepath gsave fill grestore stroke" } else { "stroke" };
                    let _ = if paper { writeln!(ps, "gsave 1 setgray {paint} grestore") } else { writeln!(ps, "{paint}") };
                }
                ps.push_str("grestore\n");
                continue;
            }
            let shown = if let Some(Missing::Like(latin)) = missing { latin } else { g.ch };
            let (ps_font_id, lit) = if let Some(sym_byte) = should_route_to_symbol(g.ch) {
                ("/Symbol".to_string(), format_byte_literal(sym_byte))
            } else {
                let font_name = registry.font_name_for(&g.style);
                let slanted = if registry.is_slanted(&g.style) { "_Slanted" } else { "" };
                (format!("/WE_{font_name}{slanted}"), format_text_glyph(shown, &g.style))
            };

            if cur_font
                .as_ref()
                .is_none_or(|(fnm, sc)| fnm != &ps_font_id || *sc != size_c)
            {
                let _ = writeln!(ps, "{} {ps_font_id} SF", fmt_centipt(size_c));
                *cur_font = Some((ps_font_id, size_c));
            }
            if g.shadow {
                // As WP prints it: the letter a twentieth of the size lower and further right, and over it an
                // outlined white one.
                let off = shadow_offset_centipt(g);
                emit_ps_rgb(ps, cur_rgb, fg_rgb);
                let _ = writeln!(ps, "{lit} {} {} T", fmt_centipt(x_c + off), fmt_centipt(y_c - off));
                emit_ps_rgb(ps, cur_rgb, (255, 255, 255));
                let _ = writeln!(ps, "{lit} {} {} T", fmt_centipt(x_c), fmt_centipt(y_c));
            }
            emit_ps_rgb(ps, cur_rgb, fg_rgb);
            if g.outline || g.shadow {
                let _ = writeln!(ps, "{lit} {} {} TO", fmt_centipt(x_c), fmt_centipt(y_c));
            } else {
                let _ = writeln!(ps, "{lit} {} {} T", fmt_centipt(x_c), fmt_centipt(y_c));
            }
        }

        // 3. Merged underline / double-underline / strikeout runs.
        let mut dec_runs = Vec::new();
        for g in &line.glyphs {
            let fg_rgb = glyph_fg_rgb(g);
            for (rx, ry, rw, rh) in decoration_rules_centipt(page_height_wpu, g) {
                dec_runs.push((rx, ry, rw, rh, fg_rgb));
            }
        }
        for (rx, ry, rw, rh, rgb) in merge_horizontal_rects(dec_runs) {
            emit_ps_rgb(ps, cur_rgb, rgb);
            let _ = writeln!(
                ps,
                "{} {} {} {} TF",
                fmt_centipt(rx),
                fmt_centipt(ry),
                fmt_centipt(rw),
                fmt_centipt(rh)
            );
        }
    }
}

/// Export a single laid-out page as deterministic PDF 1.4 bytes (Base-14).
pub fn export_pdf(layout: &PageLayout) -> Vec<u8> {
    export_pdf_pages(&[layout], &ExportOptions::default(), None)
}

/// Export all pages of a `DocumentLayout` as deterministic PDF 1.4 bytes (Base-14).
pub fn export_pdf_document(layout: &DocumentLayout) -> Vec<u8> {
    let refs: Vec<&PageLayout> = layout.pages.iter().map(|p| &**p).collect();
    let sheets = compose_sheets(&refs);
    let refs: Vec<&PageLayout> = sheets.iter().map(AsRef::as_ref).collect();
    export_pdf_pages(&refs, &ExportOptions::default(), None)
}

/// Export selected pages of a `DocumentLayout` as deterministic PDF 1.4 bytes.
pub fn export_pdf_with_options(
    layout: &DocumentLayout,
    options: &ExportOptions,
    fonts: Option<&dyn FontEmbedProvider>,
) -> Result<Vec<u8>, ExportError> {
    let indices = options
        .page_subset
        .select_indices(layout.pages.len(), options.reverse_order)?;
    let refs: Vec<&PageLayout> = indices.into_iter().map(|i| &*layout.pages[i]).collect();
    let sheets = match options.booklet {
        Some(order) => booklet_sheets(&refs, order == Booklet::TwoSided).ok_or(ExportError::NotABooklet)?,
        None => compose_sheets(&refs),
    };
    let refs: Vec<&PageLayout> = sheets.iter().map(AsRef::as_ref).collect();
    Ok(export_pdf_pages(&refs, options, fonts))
}

fn emit_pdf_rgb(content: &mut String, cur_rgb: &mut (u8, u8, u8), rgb: (u8, u8, u8)) {
    if *cur_rgb != rgb {
        let r = fmt_rgb_unit(rgb.0);
        let g = fmt_rgb_unit(rgb.1);
        let b = fmt_rgb_unit(rgb.2);
        let _ = writeln!(content, "{r} {g} {b} rg {r} {g} {b} RG");
        *cur_rgb = rgb;
    }
}

fn emit_pdf_rect_stroke(
    content: &mut String,
    x_c: i64,
    y_bot_c: i64,
    w_c: i64,
    h_c: i64,
    t_c: i64,
) {
    let th = t_c.max(6).min(w_c.max(6)).min(h_c.max(6));
    // The line lies on the edge, half of it outside.
    let (x_c, y_bot_c, w_c, h_c) = (x_c - th / 2, y_bot_c - th / 2, w_c + th, h_c + th);
    for (rx, ry, rw, rh) in [
        (x_c, y_bot_c + h_c - th, w_c, th),
        (x_c, y_bot_c, w_c, th),
        (x_c, y_bot_c, th, h_c),
        (x_c + w_c - th, y_bot_c, th, h_c),
    ] {
        let _ = writeln!(
            content,
            "{} {} {} {} re f",
            fmt_centipt(rx),
            fmt_centipt(ry),
            fmt_centipt(rw),
            fmt_centipt(rh)
        );
    }
}

fn emit_pdf_poly_path(content: &mut String, pts: &[(i64, i64)], closed: bool) {
    if pts.is_empty() {
        return;
    }
    let _ = writeln!(
        content,
        "{} {} m",
        fmt_centipt(pts[0].0),
        fmt_centipt(pts[0].1)
    );
    for &(px, py) in &pts[1..] {
        let _ = writeln!(content, "{} {} l", fmt_centipt(px), fmt_centipt(py));
    }
    if closed {
        content.push_str("h\n");
    }
}

fn emit_pdf_raster(
    content: &mut String,
    x_c: i64,
    y_bot_c: i64,
    w_c: i64,
    h_c: i64,
    img_index: usize,
) {
    if w_c <= 0 || h_c <= 0 {
        return;
    }
    let _ = writeln!(
        content,
        "q\n{} 0 0 {} {} {} cm\n/Im{} Do\nQ",
        fmt_centipt(w_c),
        fmt_centipt(h_c),
        fmt_centipt(x_c),
        fmt_centipt(y_bot_c),
        img_index + 1
    );
}

#[allow(clippy::too_many_arguments)]
fn render_pdf_graphics_box(
    content: &mut String,
    gbox: &crate::layout::LayoutGraphicsBox,
    page_height_wpu: i32,
    registry: &FontRegistry,
    res_map: &BTreeMap<String, String>,
    page_images: &[usize],
    img_cursor: &mut usize,
    in_text: &mut bool,
    cur_font: &mut Option<(String, i64)>,
    cur_rgb: &mut (u8, u8, u8),
    cur_tr: &mut u8,
) {
    use crate::graphics::VectorPrimitive;
    use crate::layout::LayoutBoxContent;

    let close_text = |content: &mut String, in_text: &mut bool| {
        if *in_text {
            content.push_str("ET\n");
            *in_text = false;
        }
    };

    // 1. Background fill.
    if let (Some(fill), true) = (&gbox.fill_rect, gbox.fill_pattern.is_some()) {
        close_text(content, in_text);
        let (x, y, w, h) =
            rect_wpu_to_centipt(page_height_wpu, fill.x_wpu, fill.y_wpu, fill.width_wpu, fill.height_wpu);
        if let Some(index) = page_images.get(*img_cursor) {
            emit_pdf_raster(content, x, y, w, h, *index);
        }
        *img_cursor += 1;
    } else if let Some(fill) = &gbox.fill_rect {
        close_text(content, in_text);
        emit_pdf_rgb(content, cur_rgb, (fill.rgb[0], fill.rgb[1], fill.rgb[2]));
        let (x_c, y_c, w_c, h_c) =
            rect_wpu_to_centipt(page_height_wpu, fill.x_wpu, fill.y_wpu, fill.width_wpu, fill.height_wpu);
        let _ = writeln!(
            content,
            "{} {} {} {} re f",
            fmt_centipt(x_c),
            fmt_centipt(y_c),
            fmt_centipt(w_c),
            fmt_centipt(h_c)
        );
    }

    // 2. Content payload.
    let (ccx, ccy, ccw, cch) = rect_wpu_to_centipt(
        page_height_wpu,
        gbox.content_x_wpu,
        gbox.content_y_wpu,
        gbox.content_w_wpu,
        gbox.content_h_wpu,
    );
    let graphic = gbox.content.graphic();
    match (&gbox.content, graphic.as_deref()) {
        (LayoutBoxContent::Graphic(_), None) => {}
        (_, Some(DecodedGraphic::Raster(_))) => {
            close_text(content, in_text);
            if let Some(index) = page_images.get(*img_cursor) {
                emit_pdf_raster(content, ccx, ccy, ccw, cch, *index);
            }
            *img_cursor += 1;
        }
        (_, Some(DecodedGraphic::Vector(vg))) => {
            close_text(content, in_text);
            let saved_rgb = *cur_rgb;
            let saved_font = cur_font.clone();
            let saved_tr = *cur_tr;
            content.push_str("q\n");
            let _ = writeln!(
                content,
                "{} {} {} {} re W n",
                fmt_centipt(ccx),
                fmt_centipt(ccy),
                fmt_centipt(ccw),
                fmt_centipt(cch)
            );
            if let Some(bg) = vg.bg_rgb {
                emit_pdf_rgb(content, cur_rgb, (bg[0], bg[1], bg[2]));
                let _ = writeln!(
                    content,
                    "{} {} {} {} re f",
                    fmt_centipt(ccx),
                    fmt_centipt(ccy),
                    fmt_centipt(ccw),
                    fmt_centipt(cch)
                );
            }
            let vw = i64::from(vg.width_wpu.max(1));
            let vh = i64::from(vg.height_wpu.max(1));
            content.push_str("0 J 0 j\n");
            for prim in &vg.primitives {
                match prim {
                    VectorPrimitive::Line {
                        x0,
                        y0,
                        x1,
                        y1,
                        stroke_rgb,
                        stroke_wpu,
                        ..
                    } => {
                        close_text(content, in_text);
                        emit_pdf_rgb(content, cur_rgb, (stroke_rgb[0], stroke_rgb[1], stroke_rgb[2]));
                        let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                        let p0 = vec_pt_centipt(gbox, vw, vh, page_height_wpu, *x0, *y0);
                        let p1 = vec_pt_centipt(gbox, vw, vh, page_height_wpu, *x1, *y1);
                        let _ = writeln!(content, "{} w", fmt_centipt(lw));
                        emit_pdf_poly_path(content, &[p0, p1], false);
                        content.push_str("S\n");
                    }
                    VectorPrimitive::Rect {
                        x,
                        y,
                        w,
                        h,
                        radius_wpu,
                        fill_rgb,
                        stroke_rgb,
                        stroke_wpu,
                    } => {
                        close_text(content, in_text);
                        if *radius_wpu > 0 {
                            let pts: Vec<(i64, i64)> =
                                crate::graphics::rounded_rect_polygon_points(*x, *y, *w, *h, *radius_wpu)
                                    .into_iter()
                                    .map(|p| vec_pt_centipt(gbox, vw, vh, page_height_wpu, p[0], p[1]))
                                    .collect();
                            if let Some(rgb) = fill_rgb {
                                emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                                emit_pdf_poly_path(content, &pts, true);
                                content.push_str("f*\n");
                            }
                            if let Some(rgb) = stroke_rgb {
                                emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                                let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                                let _ = writeln!(content, "{} w", fmt_centipt(lw));
                                emit_pdf_poly_path(content, &pts, true);
                                content.push_str("S\n");
                            }
                        } else {
                            let p_tl = vec_pt_centipt(gbox, vw, vh, page_height_wpu, *x, *y);
                            let p_br = vec_pt_centipt(
                                gbox,
                                vw,
                                vh,
                                page_height_wpu,
                                x.saturating_add(*w),
                                y.saturating_add(*h),
                            );
                            let rx = p_tl.0.min(p_br.0);
                            let ry = p_tl.1.min(p_br.1);
                            let rw = (p_br.0 - p_tl.0).abs().max(0);
                            let rh = (p_tl.1 - p_br.1).abs().max(0);
                            if let Some(rgb) = fill_rgb {
                                emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                                let _ = writeln!(
                                    content,
                                    "{} {} {} {} re f",
                                    fmt_centipt(rx),
                                    fmt_centipt(ry),
                                    fmt_centipt(rw),
                                    fmt_centipt(rh)
                                );
                            }
                            if let Some(rgb) = stroke_rgb {
                                emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                                let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                                emit_pdf_rect_stroke(content, rx, ry, rw, rh, lw);
                            }
                        }
                    }
                    VectorPrimitive::Ellipse {
                        cx,
                        cy,
                        rx,
                        ry,
                        fill_rgb,
                        stroke_rgb,
                        stroke_wpu,
                    } => {
                        close_text(content, in_text);
                        let pts: Vec<(i64, i64)> =
                            crate::graphics::ellipse_polygon_points(*cx, *cy, *rx, *ry, 72)
                                .into_iter()
                                .map(|p| vec_pt_centipt(gbox, vw, vh, page_height_wpu, p[0], p[1]))
                                .collect();
                        if let Some(rgb) = fill_rgb {
                            emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                            emit_pdf_poly_path(content, &pts, true);
                            content.push_str("f*\n");
                        }
                        if let Some(rgb) = stroke_rgb {
                            emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                            let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                            let _ = writeln!(content, "{} w", fmt_centipt(lw));
                            emit_pdf_poly_path(content, &pts, true);
                            content.push_str("S\n");
                        }
                    }
                    VectorPrimitive::Polygon {
                        points,
                        closed,
                        fill_rgb,
                        stroke_rgb,
                        stroke_wpu,
                    } => {
                        close_text(content, in_text);
                        let pts: Vec<(i64, i64)> = points
                            .iter()
                            .map(|p| vec_pt_centipt(gbox, vw, vh, page_height_wpu, p[0], p[1]))
                            .collect();
                        if *closed {
                            if let Some(rgb) = fill_rgb {
                                emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                                emit_pdf_poly_path(content, &pts, true);
                                content.push_str("f*\n");
                            }
                        }
                        if let Some(rgb) = stroke_rgb {
                            emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                            let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                            let _ = writeln!(content, "{} w", fmt_centipt(lw));
                            emit_pdf_poly_path(content, &pts, *closed);
                            content.push_str("S\n");
                        }
                    }
                    VectorPrimitive::PolyCurve {
                        start,
                        segments,
                        closed,
                        fill_rgb,
                        stroke_rgb,
                        stroke_wpu,
                    } => {
                        close_text(content, in_text);
                        let mut pts =
                            vec![vec_pt_centipt(gbox, vw, vh, page_height_wpu, start[0], start[1])];
                        let mut cur = *start;
                        for seg in segments {
                            let p1 = [seg[0], seg[1]];
                            let p2 = [seg[2], seg[3]];
                            let p3 = [seg[4], seg[5]];
                            for p in crate::graphics::subdivide_cubic_bezier(cur, p1, p2, p3, 8) {
                                pts.push(vec_pt_centipt(gbox, vw, vh, page_height_wpu, p[0], p[1]));
                            }
                            cur = p3;
                        }
                        if *closed {
                            if let Some(rgb) = fill_rgb {
                                emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                                emit_pdf_poly_path(content, &pts, true);
                                content.push_str("f*\n");
                            }
                        }
                        if let Some(rgb) = stroke_rgb {
                            emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                            let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                            let _ = writeln!(content, "{} w", fmt_centipt(lw));
                            emit_pdf_poly_path(content, &pts, *closed);
                            content.push_str("S\n");
                        }
                    }
                    VectorPrimitive::Arc {
                        cx,
                        cy,
                        rx,
                        ry,
                        start_deg10,
                        end_deg10,
                        pie,
                        fill_rgb,
                        stroke_rgb,
                        stroke_wpu,
                    } => {
                        close_text(content, in_text);
                        let pts: Vec<(i64, i64)> = crate::graphics::arc_polygon_points(
                            *cx,
                            *cy,
                            *rx,
                            *ry,
                            *start_deg10,
                            *end_deg10,
                            *pie,
                        )
                        .into_iter()
                        .map(|p| vec_pt_centipt(gbox, vw, vh, page_height_wpu, p[0], p[1]))
                        .collect();
                        if let Some(rgb) = fill_rgb {
                            emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                            emit_pdf_poly_path(content, &pts, true);
                            content.push_str("f*\n");
                        }
                        if let Some(rgb) = stroke_rgb {
                            emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                            let lw = vec_stroke_centipt(gbox, vw, *stroke_wpu);
                            let _ = writeln!(content, "{} w", fmt_centipt(lw));
                            emit_pdf_poly_path(content, &pts, *pie);
                            content.push_str("S\n");
                        }
                    }
                    VectorPrimitive::Text {
                        x,
                        y,
                        text,
                        size_50pt,
                        rgb,
                        bold,
                        ..
                    } => {
                        let (style, _x_c, y_c, size_c, runs) =
                            vector_text_runs(gbox, vw, vh, page_height_wpu, *x, *y, text, *size_50pt, *bold);
                        if !*in_text {
                            content.push_str("BT\n");
                            *in_text = true;
                        }
                        if *cur_tr != 0 {
                            content.push_str("0 Tr\n");
                            *cur_tr = 0;
                        }
                        emit_pdf_rgb(content, cur_rgb, (rgb[0], rgb[1], rgb[2]));
                        for (is_sym, raw, rx_c) in runs {
                            let (font_name, lit) = if is_sym {
                                ("Symbol", raw)
                            } else {
                                (registry.font_name_for(&style), format_winansi_string(&raw))
                            };
                            if cur_font
                                .as_ref()
                                .is_none_or(|(fnm, sc)| fnm != font_name || *sc != size_c)
                            {
                                let res_name = &res_map[font_name];
                                let _ = writeln!(content, "/{res_name} {} Tf", fmt_centipt(size_c));
                                *cur_font = Some((font_name.to_string(), size_c));
                            }
                            let _ = writeln!(
                                content,
                                "1 0 0 1 {} {} Tm {lit} Tj",
                                fmt_centipt(rx_c),
                                fmt_centipt(y_c)
                            );
                        }
                    }
                    VectorPrimitive::Shaded { points, x, y, w, h, .. } => {
                        close_text(content, in_text);
                        let place = |[x, y]: [i32; 2]| vec_pt_centipt(gbox, vw, vh, page_height_wpu, x, y);
                        let points: Vec<_> = points.iter().map(|p| place(*p)).collect();
                        let (a, b) = (place([*x, *y]), place([x.saturating_add(*w), y.saturating_add(*h)]));
                        if let Some(index) = page_images.get(*img_cursor) {
                            content.push_str("q\n");
                            emit_pdf_poly_path(content, &points, true);
                            content.push_str("W* n\n");
                            emit_pdf_raster(content, a.0, b.1, b.0 - a.0, a.1 - b.1, *index);
                            content.push_str("Q\n");
                        }
                        *img_cursor += 1;
                    }
                    VectorPrimitive::Raster {
                        x,
                        y,
                        w,
                        h,
                        raster: _,
                    } => {
                        close_text(content, in_text);
                        let p_tl = vec_pt_centipt(gbox, vw, vh, page_height_wpu, *x, *y);
                        let p_br = vec_pt_centipt(
                            gbox,
                            vw,
                            vh,
                            page_height_wpu,
                            x.saturating_add(*w),
                            y.saturating_add(*h),
                        );
                        if let Some(index) = page_images.get(*img_cursor) {
                            emit_pdf_raster(
                                content,
                                p_tl.0.min(p_br.0),
                                p_tl.1.min(p_br.1),
                                (p_br.0 - p_tl.0).abs().max(0),
                                (p_tl.1 - p_br.1).abs().max(0),
                                *index,
                            );
                        }
                        *img_cursor += 1;
                    }
                }
            }
            close_text(content, in_text);
            content.push_str("Q\n");
            *cur_rgb = saved_rgb;
            *cur_font = saved_font;
            *cur_tr = saved_tr;
        }
        (LayoutBoxContent::TextBox { lines }, None) => {
            let saved = (*cur_rgb, cur_font.clone(), *cur_tr);
            let turned = gbox.text_turns & 3 != 0;
            if turned {
                close_text(content, in_text);
                let _ = writeln!(content, "q {} cm", turn_matrix(gbox.text_turns, ccx, ccy, ccw, cch));
            }
            render_pdf_lines(
                content,
                lines.iter(),
                page_height_wpu,
                registry,
                res_map,
                in_text,
                cur_font,
                cur_rgb,
                cur_tr,
            );
            if turned {
                close_text(content, in_text);
                content.push_str("Q\n");
                (*cur_rgb, *cur_font, *cur_tr) = saved;
            }
        }
        (LayoutBoxContent::Equation(eq), None) => {
            let (ox, oy) = crate::layout::equation_origin_wpu(gbox, eq);
            if !eq.rules.is_empty() || !eq.segments.is_empty() {
                close_text(content, in_text);
            }
            for rule in &eq.rules {
                let shifted = crate::layout::LayoutRule {
                    x0_wpu: ox + rule.x0_wpu,
                    y0_wpu: oy + rule.y0_wpu,
                    x1_wpu: ox + rule.x1_wpu,
                    y1_wpu: oy + rule.y1_wpu,
                    ..*rule
                };
                emit_pdf_rgb(content, cur_rgb, (shifted.rgb[0], shifted.rgb[1], shifted.rgb[2]));
                let (rx, ry, rw, rh) = rule_rect_centipt(page_height_wpu, &shifted);
                let _ = writeln!(
                    content,
                    "{} {} {} {} re f",
                    fmt_centipt(rx),
                    fmt_centipt(ry),
                    fmt_centipt(rw),
                    fmt_centipt(rh)
                );
            }
            if !eq.segments.is_empty() {
                let saved_rgb = *cur_rgb;
                content.push_str("q\n1 J 1 j\n");
                for seg in &eq.segments {
                    emit_pdf_rgb(content, cur_rgb, (seg.rgb[0], seg.rgb[1], seg.rgb[2]));
                    let lw = wpu_to_centipt(seg.thickness_wpu.max(4));
                    let x0 = wpu_to_centipt(ox + seg.x0_wpu);
                    let y0 = page_y_centipt(page_height_wpu, oy + seg.y0_wpu);
                    let x1 = wpu_to_centipt(ox + seg.x1_wpu);
                    let y1 = page_y_centipt(page_height_wpu, oy + seg.y1_wpu);
                    let _ = writeln!(content, "{} w", fmt_centipt(lw));
                    emit_pdf_poly_path(content, &[(x0, y0), (x1, y1)], false);
                    content.push_str("S\n");
                }
                content.push_str("Q\n");
                *cur_rgb = saved_rgb;
            }
            let eq_line = equation_as_layout_line(gbox, eq);
            render_pdf_lines(
                content,
                std::iter::once(&eq_line),
                page_height_wpu,
                registry,
                res_map,
                in_text,
                cur_font,
                cur_rgb,
                cur_tr,
            );
        }
    }

    // 3. Border rules.
    if !gbox.border_rules.is_empty() {
        close_text(content, in_text);
        for rule in gbox.border_rules.iter().flat_map(crate::layout::LayoutRule::pieces) {
            emit_pdf_rgb(content, cur_rgb, (rule.rgb[0], rule.rgb[1], rule.rgb[2]));
            let (rx, ry, rw, rh) = rule_rect_centipt(page_height_wpu, &rule);
            let _ = writeln!(
                content,
                "{} {} {} {} re f",
                fmt_centipt(rx),
                fmt_centipt(ry),
                fmt_centipt(rw),
                fmt_centipt(rh)
            );
        }
    }

    // 4. Optional captions.
    if !gbox.caption_lines.is_empty() {
        render_pdf_lines(
            content,
            gbox.caption_lines.iter(),
            page_height_wpu,
            registry,
            res_map,
            in_text,
            cur_font,
            cur_rgb,
            cur_tr,
        );
    }
}

fn for_each_box_in_zorder<'a>(
    layout: &'a PageLayout,
    mut f: impl FnMut(&'a crate::layout::LayoutGraphicsBox),
) {
    for gbox in &layout.graphics_boxes {
        if gbox.wrap == crate::codes::BoxWrapType::NoWrapBehind {
            f(gbox);
        }
    }
    for gbox in &layout.graphics_boxes {
        if gbox.wrap != crate::codes::BoxWrapType::NoWrapBehind
            && gbox.wrap != crate::codes::BoxWrapType::NoWrapInFront
        {
            f(gbox);
        }
    }
    for gbox in &layout.graphics_boxes {
        if gbox.wrap == crate::codes::BoxWrapType::NoWrapInFront {
            f(gbox);
        }
    }
}

/// Content stream with only the watermark of `layout`, which leaves the graphics state as it was.
fn render_pdf_watermark_stream(
    layout: &PageLayout,
    registry: &FontRegistry,
    res_map: &BTreeMap<String, String>,
) -> String {
    let mut content = String::from("q\n0 0 0 rg 0 0 0 RG\n");
    let mut in_text = false;
    render_pdf_lines(
        &mut content,
        layout.watermark_lines.iter(),
        layout.page_height_wpu,
        registry,
        res_map,
        &mut in_text,
        &mut None,
        &mut (0, 0, 0),
        &mut 0,
    );
    if in_text {
        content.push_str("ET\n");
    }
    content.push_str("Q\n");
    content
}

fn render_pdf_page_stream(
    layout: &PageLayout,
    registry: &FontRegistry,
    res_map: &BTreeMap<String, String>,
    page_images: &[usize],
    watermark_is_shared: bool,
) -> String {
    let mut content = String::new();
    let mut in_text = false;
    let mut cur_font: Option<(String, i64)> = None;
    let mut cur_rgb: (u8, u8, u8) = (0, 0, 0);
    let mut cur_tr: u8 = 0;
    let mut img_cursor = 0usize;

    content.push_str("0 0 0 rg 0 0 0 RG\n");
    if !watermark_is_shared && !layout.watermark_lines.is_empty() {
        render_pdf_lines(
            &mut content,
            layout.watermark_lines.iter(),
            layout.page_height_wpu,
            registry,
            res_map,
            &mut in_text,
            &mut cur_font,
            &mut cur_rgb,
            &mut cur_tr,
        );
        if in_text {
            content.push_str("ET\n");
            in_text = false;
        }
    }
    for gbox in &layout.graphics_boxes {
        if gbox.wrap == crate::codes::BoxWrapType::NoWrapBehind {
            render_pdf_graphics_box(
                &mut content,
                gbox,
                layout.page_height_wpu,
                registry,
                res_map,
                page_images,
                &mut img_cursor,
                &mut in_text,
                &mut cur_font,
                &mut cur_rgb,
                &mut cur_tr,
            );
        }
    }
    if in_text {
        content.push_str("ET\n");
        in_text = false;
    }
    for fill in &layout.table_fills {
        let rgb = (fill.rgb[0], fill.rgb[1], fill.rgb[2]);
        emit_pdf_rgb(&mut content, &mut cur_rgb, rgb);
        let x_c = wpu_to_centipt(fill.x_wpu);
        let y_c = page_y_centipt(layout.page_height_wpu, fill.y_wpu + fill.height_wpu);
        let w_c = wpu_to_centipt(fill.width_wpu.max(0));
        let h_c = wpu_to_centipt(fill.height_wpu.max(0));
        let _ = writeln!(
            content,
            "{} {} {} {} re f",
            fmt_centipt(x_c),
            fmt_centipt(y_c),
            fmt_centipt(w_c),
            fmt_centipt(h_c)
        );
    }
    for rule in layout.table_rules.iter().chain(layout.footnote_rules.iter()).flat_map(crate::layout::LayoutRule::pieces) {
        let rgb = (rule.rgb[0], rule.rgb[1], rule.rgb[2]);
        emit_pdf_rgb(&mut content, &mut cur_rgb, rgb);
        let (rx, ry, rw, rh) = rule_rect_centipt(layout.page_height_wpu, &rule);
        let _ = writeln!(
            content,
            "{} {} {} {} re f",
            fmt_centipt(rx),
            fmt_centipt(ry),
            fmt_centipt(rw),
            fmt_centipt(rh)
        );
    }

    for gbox in &layout.graphics_boxes {
        if gbox.wrap != crate::codes::BoxWrapType::NoWrapBehind
            && gbox.wrap != crate::codes::BoxWrapType::NoWrapInFront
        {
            render_pdf_graphics_box(
                &mut content,
                gbox,
                layout.page_height_wpu,
                registry,
                res_map,
                page_images,
                &mut img_cursor,
                &mut in_text,
                &mut cur_font,
                &mut cur_rgb,
                &mut cur_tr,
            );
        }
    }

    render_pdf_lines(
        &mut content,
        layout.all_drawable_lines().into_iter(),
        layout.page_height_wpu,
        registry,
        res_map,
        &mut in_text,
        &mut cur_font,
        &mut cur_rgb,
        &mut cur_tr,
    );

    for gbox in &layout.graphics_boxes {
        if gbox.wrap == crate::codes::BoxWrapType::NoWrapInFront {
            render_pdf_graphics_box(
                &mut content,
                gbox,
                layout.page_height_wpu,
                registry,
                res_map,
                page_images,
                &mut img_cursor,
                &mut in_text,
                &mut cur_font,
                &mut cur_rgb,
                &mut cur_tr,
            );
        }
    }
    if in_text {
        content.push_str("ET\n");
    }
    content
}

#[allow(clippy::too_many_arguments)]
fn render_pdf_lines<'a>(
    content: &mut String,
    lines: impl IntoIterator<Item = &'a crate::layout::LayoutLine>,
    page_height_wpu: i32,
    registry: &FontRegistry,
    res_map: &BTreeMap<String, String>,
    in_text: &mut bool,
    cur_font: &mut Option<(String, i64)>,
    cur_rgb: &mut (u8, u8, u8),
    cur_tr: &mut u8,
) {
    for line in lines {
        // 1. Merged highlight and reverse-video background boxes.
        let mut rev_boxes = Vec::new();
        for g in &line.glyphs {
            if g.reverse_video {
                let (bx, by, bw, bh) = reverse_box_centipt(page_height_wpu, g);
                rev_boxes.push((bx, by, bw, bh, (0, 0, 0)));
            } else if let Some([r, g_, b]) = g.highlight_rgb {
                rev_boxes.push(highlight_box_centipt(page_height_wpu, line, g, (r, g_, b)));
            }
        }
        let rev_merged = merge_horizontal_rects(rev_boxes);
        if !rev_merged.is_empty() {
            if *in_text {
                content.push_str("ET\n");
                *in_text = false;
            }
            for (bx, by, bw, bh, rgb) in rev_merged {
                emit_pdf_rgb(content, cur_rgb, rgb);
                let _ = writeln!(
                    content,
                    "{} {} {} {} re f",
                    fmt_centipt(bx),
                    fmt_centipt(by),
                    fmt_centipt(bw),
                    fmt_centipt(bh)
                );
            }
        }

        // 2. Non-space glyphs.
        for g in &line.glyphs {
            if g.is_space {
                continue;
            }
            let fg_rgb = glyph_fg_rgb(g);
            if is_box_drawing_char(g.ch) {
                if *in_text {
                    content.push_str("ET\n");
                    *in_text = false;
                }
                emit_pdf_rgb(content, cur_rgb, fg_rgb);
                for (bx, by, bw, bh) in box_drawing_rects_centipt(page_height_wpu, g) {
                    let _ = writeln!(
                        content,
                        "{} {} {} {} re f",
                        fmt_centipt(bx),
                        fmt_centipt(by),
                        fmt_centipt(bw),
                        fmt_centipt(bh)
                    );
                }
                continue;
            }
            let x_c = wpu_to_centipt(g.x_wpu);
            let y_c = page_y_centipt(page_height_wpu, g.baseline_y_wpu);
            let size_c = size_50pt_to_centipt(g.style.size_50pt);
            let missing = missing_character(g.ch);
            if let Some(Missing::Strokes(sign)) = &missing {
                if *in_text {
                    content.push_str("ET\n");
                    *in_text = false;
                }
                emit_pdf_rgb(content, cur_rgb, fg_rgb);
                content.push_str("q 1 J 1 j\n");
                for (points, pen, filled, paper) in stroke_lines(sign, x_c, y_c, size_c, g.style.bold || g.style.family.contains("Bold")) {
                    if paper {
                        content.push_str("q 1 g 1 G ");
                    }
                    let _ = write!(content, "{} w", fmt_centipt(pen));
                    for (i, (x, y)) in points.iter().enumerate() {
                        let op = if i == 0 { 'm' } else { 'l' };
                        let _ = write!(content, " {} {} {op}", fmt_centipt(*x), fmt_centipt(*y));
                    }
                    content.push_str(if filled { " b" } else { " S" });
                    content.push_str(if paper { " Q\n" } else { "\n" });
                }
                content.push_str("Q\n");
            }
            if !*in_text {
                content.push_str("BT\n");
                *in_text = true;
            }
            // What stands in for a character says which one it is, so that the text can be searched and copied.
            let shown = match missing {
                Some(Missing::Like(latin)) => latin,
                Some(Missing::Strokes(_)) => 'x',
                None => g.ch,
            };
            if missing.is_some() {
                let mut units = [0u16; 2];
                let text: String = g.ch.encode_utf16(&mut units).iter().map(|u| format!("{u:04X}")).collect();
                let _ = writeln!(content, "/Span <</ActualText <FEFF{text}>>> BDC");
                if shown == 'x' {
                    // As wide as the letter it stands for, so that words stay together.
                    let half_em = i64::from((g.style.size_50pt / 6).max(1));
                    let _ = writeln!(content, "{} Tz", (i64::from(g.advance_wpu) * 100 / half_em).clamp(10, 400));
                }
            }
            let (font_name, lit) = if let Some(sym_byte) = should_route_to_symbol(g.ch) {
                ("Symbol", format_byte_literal(sym_byte))
            } else {
                (registry.font_name_for(&g.style), format_text_glyph(shown, &g.style))
            };
            let matrix = registry.pdf_text_matrix(&g.style, g.ch);

            if cur_font
                .as_ref()
                .is_none_or(|(fnm, sc)| fnm != font_name || *sc != size_c)
            {
                let res_name = &res_map[font_name];
                let _ = writeln!(content, "/{res_name} {} Tf", fmt_centipt(size_c));
                *cur_font = Some((font_name.to_string(), size_c));
            }
            if g.shadow && !matches!(missing, Some(Missing::Strokes(_))) {
                if *cur_tr != 0 {
                    content.push_str("0 Tr\n");
                    *cur_tr = 0;
                }
                let off = shadow_offset_centipt(g);
                emit_pdf_rgb(content, cur_rgb, fg_rgb);
                let _ = writeln!(content, "{matrix} {} {} Tm {lit} Tj", fmt_centipt(x_c + off), fmt_centipt(y_c - off));
                emit_pdf_rgb(content, cur_rgb, (255, 255, 255));
                let _ = writeln!(content, "{matrix} {} {} Tm {lit} Tj", fmt_centipt(x_c), fmt_centipt(y_c));
            }
            // The letter under drawn strokes is not painted.
            let want_tr = if matches!(missing, Some(Missing::Strokes(_))) { 3 } else { u8::from(g.outline || g.shadow) };
            if *cur_tr != want_tr {
                if want_tr == 1 {
                    content.push_str("0.30 w\n");
                }
                let _ = writeln!(content, "{want_tr} Tr");
                *cur_tr = want_tr;
            }
            emit_pdf_rgb(content, cur_rgb, fg_rgb);
            let _ = writeln!(
                content,
                "{matrix} {} {} Tm {lit} Tj",
                fmt_centipt(x_c),
                fmt_centipt(y_c)
            );
            if missing.is_some() {
                content.push_str(if shown == 'x' { "100 Tz\nEMC\n" } else { "EMC\n" });
            }
        }

        // 3. Merged underline / double-underline / strikeout runs.
        let mut dec_runs = Vec::new();
        for g in &line.glyphs {
            let fg_rgb = glyph_fg_rgb(g);
            for (rx, ry, rw, rh) in decoration_rules_centipt(page_height_wpu, g) {
                dec_runs.push((rx, ry, rw, rh, fg_rgb));
            }
        }
        let dec_merged = merge_horizontal_rects(dec_runs);
        if !dec_merged.is_empty() {
            if *in_text {
                content.push_str("ET\n");
                *in_text = false;
            }
            for (rx, ry, rw, rh, rgb) in dec_merged {
                emit_pdf_rgb(content, cur_rgb, rgb);
                let _ = writeln!(
                    content,
                    "{} {} {} {} re f",
                    fmt_centipt(rx),
                    fmt_centipt(ry),
                    fmt_centipt(rw),
                    fmt_centipt(rh)
                );
            }
        }
    }
}

fn build_pdf_page_labels(pages: &[&PageLayout]) -> String {
    let mut nums = Vec::new();
    let mut prev: Option<(PageNumberMethod, u32)> = None;
    for (i, page) in pages.iter().enumerate() {
        let method = page.page_number_method;
        let disp = page.displayed_page_number.max(1);
        let need_entry = match prev {
            None => true,
            Some((pm, pd)) => pm != method || disp != pd.saturating_add(1),
        };
        if need_entry {
            let style_code = match method {
                PageNumberMethod::Arabic => "D",
                PageNumberMethod::LowerRoman => "r",
                PageNumberMethod::UpperRoman => "R",
                PageNumberMethod::LowerAlpha => "a",
                PageNumberMethod::UpperAlpha => "A",
            };
            nums.push(format!("{i} << /S /{style_code} /St {disp} >>"));
        }
        prev = Some((method, disp));
    }
    format!("<< /Nums [{}] >>", nums.join(" "))
}

fn build_tounicode_cmap() -> Vec<u8> {
    let mut entries = Vec::with_capacity(224);
    for b in 0x20u8..=0xFFu8 {
        let own = PRINTED_QUOTES.iter().find(|quote| quote.0 == b).map(|quote| quote.2);
        if let Some(ch) = own.or_else(|| winansi_to_unicode(b)) {
            entries.push((b, ch as u32));
        }
    }
    let mut cmap = String::new();
    cmap.push_str("/CIDInit /ProcSet findresource begin\n");
    cmap.push_str("12 dict begin\n");
    cmap.push_str("begincmap\n");
    cmap.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n");
    cmap.push_str("/CMapName /WEWinAnsiToUnicode def\n");
    cmap.push_str("/CMapType 2 def\n");
    cmap.push_str("1 begincodespacerange\n");
    cmap.push_str("<20> <FF>\n");
    cmap.push_str("endcodespacerange\n");
    // PDF specification limits each beginbfchar block to at most 100 entries.
    for chunk in entries.chunks(100) {
        let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
        for &(byte, cp) in chunk {
            let _ = writeln!(cmap, "<{byte:02X}> <{cp:04X}>");
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\n");
    cmap.push_str("CMapName currentdict /CMap defineresource pop\n");
    cmap.push_str("end\n");
    cmap.push_str("end\n");
    cmap.into_bytes()
}

fn build_symbol_tounicode_cmap() -> Vec<u8> {
    let mut entries: Vec<(u8, u32)> = ADOBE_SYMBOL_MAP
        .iter()
        .map(|&(byte, ch)| (byte, ch as u32))
        .collect();
    entries.sort_by_key(|&(b, _)| b);
    let mut cmap = String::new();
    cmap.push_str("/CIDInit /ProcSet findresource begin\n");
    cmap.push_str("12 dict begin\n");
    cmap.push_str("begincmap\n");
    cmap.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n");
    cmap.push_str("/CMapName /WESymbolToUnicode def\n");
    cmap.push_str("/CMapType 2 def\n");
    cmap.push_str("1 begincodespacerange\n");
    cmap.push_str("<20> <FF>\n");
    cmap.push_str("endcodespacerange\n");
    for chunk in entries.chunks(100) {
        let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
        for &(byte, cp) in chunk {
            let _ = writeln!(cmap, "<{byte:02X}> <{cp:04X}>");
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\n");
    cmap.push_str("CMapName currentdict /CMap defineresource pop\n");
    cmap.push_str("end\n");
    cmap.push_str("end\n");
    cmap.into_bytes()
}

fn export_pdf_pages(
    pages: &[&PageLayout],
    options: &ExportOptions,
    provider: Option<&dyn FontEmbedProvider>,
) -> Vec<u8> {
    let registry = FontRegistry::collect(pages, options, provider);
    let mut res_map: BTreeMap<String, String> = BTreeMap::new();
    for (idx, name) in registry.fonts.keys().enumerate() {
        res_map.insert(name.clone(), format!("F{}", idx + 1));
    }

    let n = pages.len();
    let mut next_id = 3 + 2 * n;
    let mut font_ids: BTreeMap<String, (usize, Option<(usize, usize, usize)>)> = BTreeMap::new();
    for (name, rf) in &registry.fonts {
        match rf {
            ResolvedFont::Base14(_) => {
                font_ids.insert(name.clone(), (next_id, Some((next_id + 1, 0, 0))));
                next_id += 2;
            }
            ResolvedFont::Base14Symbol => {
                font_ids.insert(name.clone(), (next_id, Some((next_id + 1, 0, 0))));
                next_id += 2;
            }
            ResolvedFont::Embedded { .. } => {
                font_ids.insert(name.clone(), (next_id, Some((next_id + 1, next_id + 2, next_id + 3))));
                next_id += 4;
            }
        }
    }
    let info_id = next_id;

    // Pre-allocate PDF Link annotation objects strictly AFTER info_id so non-hyperlink PDFs stay byte-identical.
    let has_any_links = pages.iter().any(|p| !p.hyperlinks.is_empty());
    let mut bookmark_dests: BTreeMap<String, (usize, i64)> = BTreeMap::new();
    let mut page_annot_ids: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut annot_objects: Vec<(usize, String)> = Vec::new();
    if has_any_links {
        for (i, layout) in pages.iter().enumerate() {
            let page_obj_id = 3 + 2 * i;
            for (bm_name, &y_wpu) in &layout.bookmark_targets {
                let y_c = page_y_centipt(layout.page_height_wpu, y_wpu);
                bookmark_dests
                    .entry(bm_name.to_ascii_lowercase())
                    .or_insert((page_obj_id, y_c));
            }
        }
        let mut next_annot_id = info_id + 1;
        for (i, layout) in pages.iter().enumerate() {
            for hl in &layout.hyperlinks {
                let aid = next_annot_id;
                next_annot_id += 1;
                page_annot_ids[i].push(aid);
                let x0 = fmt_centipt(wpu_to_centipt(hl.x0_wpu));
                let x1 = fmt_centipt(wpu_to_centipt(hl.x1_wpu));
                let y_bot = fmt_centipt(page_y_centipt(layout.page_height_wpu, hl.y1_wpu));
                let y_top = fmt_centipt(page_y_centipt(layout.page_height_wpu, hl.y0_wpu));
                let action_or_dest = if !hl.target.is_empty() {
                    format!(
                        "/A << /S /URI /URI {} >>",
                        format_pdf_literal_str(&hl.target)
                    )
                } else {
                    let key = hl.bookmark.to_ascii_lowercase();
                    if let Some(&(tgt_obj, y_c)) = bookmark_dests.get(&key) {
                        format!(
                            "/Dest [{tgt_obj} 0 R /XYZ null {} null]",
                            fmt_centipt(y_c)
                        )
                    } else {
                        "/Dest [3 0 R /Fit]".to_string()
                    }
                };
                annot_objects.push((
                    aid,
                    format!(
                        "<< /Type /Annot /Subtype /Link /Rect [{x0} {y_bot} {x1} {y_top}] /Border [0 0 0] {action_or_dest} >>"
                    ),
                ));
            }
        }
    }

    // Pre-allocate PDF Image XObjects strictly AFTER info_id and annot_objects.
    // A picture shown more than once is one object.
    let images = ExportImages::collect(pages, MAX_EXPORT_PIXELS);
    let first_img_id = info_id + 1 + annot_objects.len();
    let watermarks = SharedWatermarks::collect(pages);
    let first_watermark_id = first_img_id + images.images.len();
    let page_images = |i: usize| -> &[usize] {
        let end = images.page_start.get(i + 1).copied().unwrap_or(images.drawn.len());
        &images.drawn[images.page_start[i]..end]
    };

    // Assemble PDF 1.4 binary with exact byte-offset xref table.
    let mut pdf = Vec::<u8>::new();
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets = Vec::<usize>::new();
    let push_obj = |pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, id: usize, body: &[u8]| {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        if !body.ends_with(b"\n") {
            pdf.push(b'\n');
        }
        pdf.extend_from_slice(b"endobj\n");
    };

    // 1: Catalog
    let catalog_dict = if options.emit_page_labels && !pages.is_empty() {
        format!(
            "<< /Type /Catalog /Pages 2 0 R /PageLabels {} >>",
            build_pdf_page_labels(pages)
        )
    } else {
        "<< /Type /Catalog /Pages 2 0 R >>".to_string()
    };
    push_obj(&mut pdf, &mut offsets, 1, catalog_dict.as_bytes());

    // 2: Pages (Kids: 3, 5, ..., 3 + 2*(N-1))
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    let pages_dict = format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" "));
    push_obj(&mut pdf, &mut offsets, 2, pages_dict.as_bytes());

    let mut font_res = String::new();
    for name in registry.fonts.keys() {
        let obj_id = font_ids[name].0;
        let res_name = &res_map[name];
        let _ = write!(font_res, " /{res_name} {obj_id} 0 R");
    }

    // 3 + 2*i: Page dict, 4 + 2*i: Content stream
    for (i, layout) in pages.iter().enumerate() {
        let page_obj_id = 3 + 2 * i;
        let content_obj_id = 4 + 2 * i;
        let pw_c = wpu_to_centipt(layout.page_width_wpu);
        let ph_c = wpu_to_centipt(layout.page_height_wpu);
        let annots_part = if page_annot_ids[i].is_empty() {
            String::new()
        } else {
            let refs: Vec<String> = page_annot_ids[i]
                .iter()
                .map(|id| format!("{id} 0 R"))
                .collect();
            format!(" /Annots [{}]", refs.join(" "))
        };
        let xobj_part = if page_images(i).is_empty() {
            String::new()
        } else {
            let mut s = String::from(" /XObject <<");
            for k in page_images(i).iter().collect::<BTreeSet<_>>() {
                let _ = write!(s, " /Im{} {} 0 R", k + 1, first_img_id + k);
            }
            s.push_str(" >>");
            s
        };
        let contents = match watermarks.of_page[i] {
            Some(w) => format!("[{} 0 R {content_obj_id} 0 R]", first_watermark_id + w),
            None => format!("{content_obj_id} 0 R"),
        };
        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font <<{font_res} >>{xobj_part} >> /Contents {contents}{annots_part} >>",
            fmt_centipt(pw_c),
            fmt_centipt(ph_c)
        );
        push_obj(&mut pdf, &mut offsets, page_obj_id, page_dict.as_bytes());

        let content = render_pdf_page_stream(
            layout,
            &registry,
            &res_map,
            page_images(i),
            watermarks.of_page[i].is_some(),
        );
        let content_bytes = content.as_bytes();
        let mut stream_obj =
            format!("<< /Length {} >>\nstream\n", content_bytes.len()).into_bytes();
        stream_obj.extend_from_slice(content_bytes);
        stream_obj.extend_from_slice(b"endstream");
        push_obj(&mut pdf, &mut offsets, content_obj_id, &stream_obj);
    }

    // Font dictionaries (plus FontDescriptor, FontFile, and ToUnicode for embedded Type 1 faces).
    for (name, rf) in &registry.fonts {
        let (obj_id, extra) = font_ids[name];
        match (rf, extra) {
            (ResolvedFont::Base14(b14), Some((quotes_id, _, _))) => {
                let quotes: Vec<String> = base14_differences().map(|(code, glyph)| format!("{code} /{glyph}")).collect();
                let quotes = quotes.join(" ");
                let font_dict = format!(
                    "<< /Type /Font /Subtype /Type1 /BaseFont /{b14} /Encoding << /Type /Encoding /BaseEncoding /WinAnsiEncoding /Differences [{quotes}] >> /ToUnicode {quotes_id} 0 R >>"
                );
                push_obj(&mut pdf, &mut offsets, obj_id, font_dict.as_bytes());
                let cmap_obj = format!("<< /Length {} >>\nstream\n{QUOTES_TO_UNICODE}endstream", QUOTES_TO_UNICODE.len());
                push_obj(&mut pdf, &mut offsets, quotes_id, cmap_obj.as_bytes());
            }
            (ResolvedFont::Base14Symbol, Some((sym_tu_id, _, _))) => {
                let font_dict = format!(
                    "<< /Type /Font /Subtype /Type1 /BaseFont /Symbol /ToUnicode {sym_tu_id} 0 R >>"
                );
                push_obj(&mut pdf, &mut offsets, obj_id, font_dict.as_bytes());

                let cmap_bytes = build_symbol_tounicode_cmap();
                let mut cmap_obj =
                    format!("<< /Length {} >>\nstream\n", cmap_bytes.len()).into_bytes();
                cmap_obj.extend_from_slice(&cmap_bytes);
                cmap_obj.extend_from_slice(b"endstream");
                push_obj(&mut pdf, &mut offsets, sym_tu_id, &cmap_obj);
            }
            (
                ResolvedFont::Embedded {
                    ps_name,
                    afm,
                    segments,
                },
                Some((desc_id, fontfile_id, tounicode_id)),
            ) => {
                let overrides = pdf_overrides(afm);
                let widths: Vec<String> = (32u8..=255u8)
                    .map(|b| {
                        let own = overrides.iter().find(|o| o.0 == b).and_then(|o| afm.widths_by_name.get(o.1).copied());
                        let w = own
                            .or_else(|| winansi_to_unicode(b).map(|ch| afm.char_width_em(ch)))
                            .unwrap_or(afm.default_width);
                        w.to_string()
                    })
                    .collect();
                let encoding = if overrides.is_empty() {
                    "/WinAnsiEncoding".to_string()
                } else {
                    let diffs: Vec<String> = overrides
                        .iter()
                        .map(|(code, glyph)| format!("{code} /{glyph}"))
                        .collect();
                    format!(
                        "<< /Type /Encoding /BaseEncoding /WinAnsiEncoding /Differences [{}] >>",
                        diffs.join(" ")
                    )
                };
                let font_dict = format!(
                    "<< /Type /Font /Subtype /Type1 /BaseFont /{ps_name} /FirstChar 32 /LastChar 255 /Widths [{}] /Encoding {encoding} /FontDescriptor {desc_id} 0 R /ToUnicode {tounicode_id} 0 R >>",
                    widths.join(" ")
                );
                push_obj(&mut pdf, &mut offsets, obj_id, font_dict.as_bytes());

                let mut flags: u32 = 32; // Nonsymbolic (WinAnsiEncoding)
                if afm.is_fixed_pitch {
                    flags |= 1;
                }
                if afm.is_italic() {
                    flags |= 64;
                }
                let stem_v = if afm.is_bold() { 120 } else { 80 };
                let [llx, lly, urx, ury] = afm.font_bbox;
                let desc_dict = format!(
                    "<< /Type /FontDescriptor /FontName /{ps_name} /Flags {flags} /FontBBox [{llx} {lly} {urx} {ury}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV {stem_v} /FontFile {fontfile_id} 0 R >>",
                    fmt_angle_centideg(afm.italic_angle),
                    afm.ascender,
                    afm.descender,
                    afm.cap_height
                );
                push_obj(&mut pdf, &mut offsets, desc_id, desc_dict.as_bytes());

                let l1 = segments.ascii_header.len();
                let l2 = segments.binary_eexec.len();
                let l3 = segments.ascii_trailer.len();
                let total = l1 + l2 + l3;
                let mut ff_obj = format!(
                    "<< /Length {total} /Length1 {l1} /Length2 {l2} /Length3 {l3} >>\nstream\n"
                )
                .into_bytes();
                ff_obj.extend_from_slice(&segments.ascii_header);
                ff_obj.extend_from_slice(&segments.binary_eexec);
                ff_obj.extend_from_slice(&segments.ascii_trailer);
                ff_obj.extend_from_slice(b"\nendstream");
                push_obj(&mut pdf, &mut offsets, fontfile_id, &ff_obj);

                let cmap_bytes = build_tounicode_cmap();
                let mut cmap_obj =
                    format!("<< /Length {} >>\nstream\n", cmap_bytes.len()).into_bytes();
                cmap_obj.extend_from_slice(&cmap_bytes);
                cmap_obj.extend_from_slice(b"endstream");
                push_obj(&mut pdf, &mut offsets, tounicode_id, &cmap_obj);
            }
            _ => unreachable!("font ID allocation matches resolved variant"),
        }
    }

    // Deterministic /Info dictionary (zero timestamps, zero random IDs).
    let mut info = String::from("<< /Producer (wordexact) /Creator (wordexact)");
    if let Some(title) = options.metadata.title.as_deref().filter(|s| !s.is_empty()) {
        let _ = write!(info, " /Title {}", format_pdf_literal_str(title));
    }
    if let Some(author) = options.metadata.author.as_deref().filter(|s| !s.is_empty()) {
        let _ = write!(info, " /Author {}", format_pdf_literal_str(author));
    }
    if let Some(subject) = options.metadata.subject.as_deref().filter(|s| !s.is_empty()) {
        let _ = write!(info, " /Subject {}", format_pdf_literal_str(subject));
    }
    if let Some(keywords) = options.metadata.keywords.as_deref().filter(|s| !s.is_empty()) {
        let _ = write!(info, " /Keywords {}", format_pdf_literal_str(keywords));
    }
    info.push_str(" >>");
    push_obj(&mut pdf, &mut offsets, info_id, info.as_bytes());

    for (aid, body) in annot_objects {
        push_obj(&mut pdf, &mut offsets, aid, body.as_bytes());
    }
    // Exact, because growing by doubling could need twice the memory; the rest is the xref table.
    pdf.reserve_exact(images.output_len() + 512 * images.images.len() + 20 * offsets.len() + 1024);
    for (index, image) in images.images.iter().enumerate() {
        let (w, h, rgb) = images.pixels(image.raster(&image.graphic.decoded()));
        let mut hex = String::new();
        push_ascii_hex_rgb888(&mut hex, &rgb);
        drop(rgb);
        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{} 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n",
                first_img_id + index,
                hex.len()
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(hex.as_bytes());
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
    }
    for (index, page) in watermarks.first_pages.iter().enumerate() {
        let content = render_pdf_watermark_stream(page, &registry, &res_map);
        let body = format!("<< /Length {} >>\nstream\n{content}endstream", content.len());
        push_obj(&mut pdf, &mut offsets, first_watermark_id + index, body.as_bytes());
    }

    let xref_offset = pdf.len();
    let total_objs = offsets.len() + 1;
    pdf.extend_from_slice(format!("xref\n0 {total_objs}\n").as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    let trailer = format!(
        "trailer\n<< /Size {total_objs} /Root 1 0 R /Info {info_id} 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
    );
    pdf.extend_from_slice(trailer.as_bytes());
    pdf
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::{Attribute, PageNumberMethod, Token};
    use crate::document::Document;
    use crate::layout::{layout_document, layout_document_pages, FallbackMetrics, LayoutOptions};
    use crate::units::Wpu;

    fn assert_valid_pdf_xref(pdf: &[u8]) {
        let startxref_pos = pdf
            .windows(b"startxref\n".len())
            .rposition(|w| w == b"startxref\n")
            .expect("startxref");
        let after_startxref = std::str::from_utf8(&pdf[startxref_pos + 10..]).unwrap();
        let xref_off: usize = after_startxref
            .lines()
            .next()
            .unwrap()
            .parse()
            .expect("valid startxref offset");
        assert!(pdf[xref_off..].starts_with(b"xref\n"));

        let xref_section = std::str::from_utf8(&pdf[xref_off..startxref_pos]).unwrap();
        let xref_lines: Vec<&str> = xref_section.lines().collect();
        assert_eq!(xref_lines[0], "xref");
        let count: usize = xref_lines[1].split_whitespace().nth(1).unwrap().parse().unwrap();
        assert_eq!(xref_lines[2], "0000000000 65535 f ");
        for obj_id in 1..count {
            let entry = xref_lines[2 + obj_id];
            assert_eq!(entry.len(), 19, "xref entry must be 19 bytes (before LF)");
            let off: usize = entry[..10].parse().unwrap();
            let prefix = format!("{obj_id} 0 obj\n");
            assert!(
                pdf[off..].starts_with(prefix.as_bytes()),
                "xref obj {obj_id} offset {off} mismatch"
            );
        }
    }

    #[test]
    fn centipt_and_winansi_formatting_are_exact() {
        assert_eq!(fmt_centipt(0), "0.00");
        assert_eq!(fmt_centipt(5), "0.05");
        assert_eq!(fmt_centipt(7200), "72.00");
        assert_eq!(fmt_centipt(-150), "-1.50");
        assert_eq!(fmt_centipt(-7), "-0.07");

        assert_eq!(char_to_winansi('A'), b'A');
        assert_eq!(char_to_winansi('é'), 0xE9);
        assert_eq!(char_to_winansi('—'), 0x97);
        assert_eq!(char_to_winansi('€'), 0x80);
        assert_eq!(format_glyph_string('('), "(\\()");
        assert_eq!(format_glyph_string('\\'), "(\\\\)");
        assert_eq!(format_glyph_string('é'), "(\\351)");

        // All 27 defined CP1252 slots in 0x80..=0x9F round-trip exactly.
        let cp1252_defined: &[(u8, char)] = &[
            (0x80, '€'),
            (0x82, '‚'),
            (0x83, 'ƒ'),
            (0x84, '„'),
            (0x85, '…'),
            (0x86, '†'),
            (0x87, '‡'),
            (0x88, 'ˆ'),
            (0x89, '‰'),
            (0x8A, 'Š'),
            (0x8B, '‹'),
            (0x8C, 'Œ'),
            (0x8E, 'Ž'),
            (0x91, '‘'),
            (0x92, '’'),
            (0x93, '“'),
            (0x94, '”'),
            (0x95, '•'),
            (0x96, '–'),
            (0x97, '—'),
            (0x98, '˜'),
            (0x99, '™'),
            (0x9A, 'š'),
            (0x9B, '›'),
            (0x9C, 'œ'),
            (0x9E, 'ž'),
            (0x9F, 'Ÿ'),
        ];
        assert_eq!(cp1252_defined.len(), 27);
        for &(byte, ch) in cp1252_defined {
            assert_eq!(winansi_to_unicode(byte), Some(ch));
            assert_eq!(char_to_winansi(ch), byte);
        }
        for undef in [0x81u8, 0x8D, 0x8F, 0x90, 0x9D] {
            assert_eq!(winansi_to_unicode(undef), None);
        }
    }

    #[test]
    fn pfb_parser_and_pfa_conversion_handle_padding_and_errors() {
        let mut pfb = Vec::new();
        let hdr = b"%!PS-AdobeFont-1.0\r\n/FontName /Demo-Roman def\rcurrentfile eexec\r";
        pfb.extend_from_slice(&[0x80, 0x01]);
        pfb.extend_from_slice(&(hdr.len() as u32).to_le_bytes());
        pfb.extend_from_slice(hdr);

        let bin = vec![0xABu8; 40];
        pfb.extend_from_slice(&[0x80, 0x02]);
        pfb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        pfb.extend_from_slice(&bin);

        let trl = b"00000000\r\ncleartomark\r";
        pfb.extend_from_slice(&[0x80, 0x01]);
        pfb.extend_from_slice(&(trl.len() as u32).to_le_bytes());
        pfb.extend_from_slice(trl);

        pfb.extend_from_slice(&[0x80, 0x03]);
        // Simulate trailing 4-byte padding seen in 6 Corel .pfb files.
        pfb.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);

        let segs = parse_pfb_segments(&pfb).expect("valid PFB with EOF padding");
        assert!(segs.ascii_header.ends_with(b"currentfile eexec\n"));
        assert!(!segs.ascii_header.contains(&b'\r'));
        assert_eq!(segs.binary_eexec.len(), 40);
        assert!(segs.ascii_trailer.ends_with(b"cleartomark\n"));
        assert_eq!(
            extract_pfb_font_name(&segs.ascii_header).as_deref(),
            Some("Demo-Roman")
        );

        let pfa = pfb_to_pfa(&segs);
        let hex_lines: Vec<&str> = pfa
            .lines()
            .filter(|l| !l.is_empty() && l.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F')))
            .collect();
        assert_eq!(hex_lines[0].len(), 64);
        assert_eq!(hex_lines[1].len(), 16);

        assert!(parse_pfb_segments(b"bad").is_err());
        assert!(parse_pfb_segments(b"NO_MAGIC_HERE").is_err());
        assert!(parse_pfb_segments(&[0x80, 0x01, 0xFF, 0x00, 0x00, 0x00, b'A']).is_err());
    }

    #[test]
    fn page_subset_parse_and_selection_work() {
        assert_eq!(PageSubset::parse("").unwrap(), PageSubset::All);
        assert_eq!(PageSubset::parse("all").unwrap(), PageSubset::All);
        assert_eq!(PageSubset::parse("odd").unwrap(), PageSubset::OddOnly);
        assert_eq!(PageSubset::parse("even").unwrap(), PageSubset::EvenOnly);
        assert_eq!(PageSubset::parse("2-4").unwrap(), PageSubset::Range(2, 4));
        assert_eq!(
            PageSubset::parse("1,3-4,3").unwrap(),
            PageSubset::Pages(vec![1, 3, 4])
        );

        assert_eq!(PageSubset::All.select_indices(4, false).unwrap(), vec![0, 1, 2, 3]);
        assert_eq!(PageSubset::All.select_indices(4, true).unwrap(), vec![3, 2, 1, 0]);
        assert_eq!(PageSubset::OddOnly.select_indices(5, false).unwrap(), vec![0, 2, 4]);
        assert_eq!(PageSubset::EvenOnly.select_indices(5, false).unwrap(), vec![1, 3]);
        assert_eq!(PageSubset::Range(2, 3).select_indices(4, true).unwrap(), vec![2, 1]);
        assert_eq!(PageSubset::Range(9, 10).select_indices(3, false), Err(ExportError::EmptyPageSelection));
        assert!(PageSubset::parse("0").is_err());
        assert!(PageSubset::parse("4-2").is_err());
        assert!(PageSubset::parse("abc").is_err());
    }

    #[test]
    fn export_ps_and_pdf_are_valid_and_deterministic() {
        let mut doc = Document::new();
        doc.insert_str("Plain (paren) \\ ");
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str("Bold");
        doc.toggle_attribute(Attribute::Italic);
        doc.insert_str(" BI");
        doc.toggle_attribute(Attribute::Italic);
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str("\n");
        doc.toggle_attribute(Attribute::Underline);
        doc.insert_str("Und");
        doc.toggle_attribute(Attribute::Underline);
        doc.insert_str(" ");
        doc.toggle_attribute(Attribute::DoubleUnderline);
        doc.insert_str("Dbl");
        doc.toggle_attribute(Attribute::DoubleUnderline);
        doc.insert_str(" ");
        doc.toggle_attribute(Attribute::Strikeout);
        doc.insert_str("Stk");
        doc.toggle_attribute(Attribute::Strikeout);
        doc.insert_str(" ");
        doc.toggle_attribute(Attribute::Redline);
        doc.insert_str("Red");
        doc.toggle_attribute(Attribute::Redline);
        doc.insert_str(" ");
        doc.toggle_attribute(Attribute::ReverseVideo);
        doc.insert_str("Rev");
        doc.toggle_attribute(Attribute::ReverseVideo);
        doc.insert_str(" ");
        doc.toggle_attribute(Attribute::Outline);
        doc.insert_str("Out");
        doc.toggle_attribute(Attribute::Outline);
        doc.insert_str(" ");
        doc.toggle_attribute(Attribute::Shadow);
        doc.insert_str("Shd");
        doc.toggle_attribute(Attribute::Shadow);
        doc.insert_token(Token::Char('—'));
        doc.insert_token(Token::Char('©'));

        let layout = layout_document(&doc, &FallbackMetrics, &LayoutOptions::default());

        let ps1 = export_postscript(&layout);
        let ps2 = export_postscript(&layout);
        assert_eq!(ps1, ps2);
        let ps_text = String::from_utf8(ps1).expect("PS is ASCII");
        assert!(ps_text.starts_with("%!PS-Adobe-3.0\n"));
        assert!(ps_text.contains("%%BeginProlog\n"));
        assert!(ps_text.contains("dup 39 /quoteright put\n"));
        assert!(ps_text.contains("dup 45 /hyphen put\n"));
        assert!(ps_text.contains("dup 96 /quoteleft put\n"));
        assert!(ps_text.contains("dup 156 /oe put\n"));
        assert!(ps_text.contains("%%Page: 1 1\n"));
        assert!(ps_text.contains("%%PageOrientation: Portrait\n"));
        assert!(ps_text.contains("WE_Times-Roman"));
        assert!(ps_text.contains("WE_Times-BoldItalic"));
        assert!(ps_text.contains("(\\()"));
        assert!(ps_text.contains("(\\\\)"));
        assert!(ps_text.contains("(\\227)")); // emdash
        assert!(ps_text.contains("(\\251)")); // copyright
        assert!(ps_text.contains(" TF\n"));
        assert!(ps_text.ends_with("showpage\n%%Trailer\n%%EOF\n"));

        let pdf1 = export_pdf(&layout);
        let pdf2 = export_pdf(&layout);
        assert_eq!(pdf1, pdf2);
        assert!(pdf1.starts_with(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n"));
        assert!(pdf1.ends_with(b"%%EOF\n"));
        assert_valid_pdf_xref(&pdf1);
    }

    #[test]
    fn mixed_orientation_color_stretched_underline_metadata_and_page_labels() {
        let mut doc = Document::new();
        doc.insert_page_number_method(PageNumberMethod::LowerRoman);
        doc.insert_token(Token::RawVariable(crate::codes::RawVariableFunction::justification(1)));
        doc.insert_text_color(0x00, 0x33, 0x99);
        doc.toggle_attribute(Attribute::Underline);
        doc.insert_str("Stretched full justified underlined span crossing multiple words to force soft wrap across line boundary.");
        doc.toggle_attribute(Attribute::Underline);
        doc.insert_text_color(0x00, 0x00, 0x00);
        doc.insert_token(Token::HardPage);

        // Page 2: US Letter Landscape (11.0" x 8.5"), Arabic starting at 1.
        doc.insert_paper_size(Wpu(13_200), Wpu(10_200));
        doc.insert_page_number_method(PageNumberMethod::Arabic);
        doc.insert_new_page_number(1);
        doc.insert_str("Landscape page two");
        doc.insert_token(Token::HardPage);

        // Page 3: Back to US Letter Portrait (8.5" x 11.0").
        doc.insert_paper_size(Wpu(10_200), Wpu(13_200));
        doc.insert_str("Portrait page three");

        let dl = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl.page_count(), 3);
        assert_eq!((dl.pages[0].page_width_wpu, dl.pages[0].page_height_wpu), (10_200, 13_200));
        assert_eq!((dl.pages[1].page_width_wpu, dl.pages[1].page_height_wpu), (13_200, 10_200));
        assert_eq!((dl.pages[2].page_width_wpu, dl.pages[2].page_height_wpu), (10_200, 13_200));

        // Verify stretched space advance_wpu on line 0 exceeds unstretched space.
        let p0l0 = &dl.pages[0].lines[0];
        let stretched_space = p0l0.glyphs.iter().find(|g| g.is_space).expect("space on wrapped line");
        assert!(stretched_space.advance_wpu > 50, "expected stretched space, got {}", stretched_space.advance_wpu);
        assert_eq!(p0l0.glyphs[0].color_rgb, [0x00, 0x33, 0x99]);

        let opts = ExportOptions {
            font_embed_mode: FontEmbedMode::Base14,
            page_subset: PageSubset::All,
            reverse_order: false,
            booklet: None,
            emit_page_labels: true,
            metadata: ExportMetadata {
                title: Some("Phase 5 (M3) Test".to_string()),
                author: Some("wordexact".to_string()),
                subject: Some("Export".to_string()),
                keywords: Some("PS PDF".to_string()),
            },
        };
        let ps = String::from_utf8(export_postscript_with_options(&dl, &opts, None).unwrap()).unwrap();
        assert!(ps.contains("%%Title: Phase 5 (M3) Test\n"));
        assert!(ps.contains("%%PageBoundingBox: 0 0 612 792\n"));
        assert!(ps.contains("%%PageOrientation: Portrait\n"));
        assert!(ps.contains("%%PageBoundingBox: 0 0 792 612\n"));
        assert!(ps.contains("%%PageOrientation: Landscape\n"));
        assert!(ps.contains("<< /PageSize [792.00 612.00] >> setpagedevice\n"));
        assert!(ps.contains("<< /PageSize [612.00 792.00] >> setpagedevice\n"));
        assert!(ps.contains("0 0.20 0.60 setrgbcolor\n"));

        let pdf = export_pdf_with_options(&dl, &opts, None).unwrap();
        assert_valid_pdf_xref(&pdf);
        let pdf_text = String::from_utf8_lossy(&pdf);
        assert!(pdf_text.contains("/PageLabels << /Nums [0 << /S /r /St 1 >> 1 << /S /D /St 1 >>] >>"));
        assert!(pdf_text.contains("/MediaBox [0 0 612.00 792.00]"));
        assert!(pdf_text.contains("/MediaBox [0 0 792.00 612.00]"));
        assert!(pdf_text.contains("/Producer (wordexact) /Creator (wordexact) /Title (Phase 5 \\(M3\\) Test) /Author (wordexact) /Subject (Export) /Keywords (PS PDF)"));
        assert!(!pdf_text.contains("/CreationDate"));
        assert!(pdf_text.contains("0 0.20 0.60 rg 0 0.20 0.60 RG\n"));
    }

    #[test]
    fn box_drawing_vector_and_conditional_symbol_export() {
        // Plain ASCII doc must NOT include Base-14 Symbol resource.
        let mut ascii_doc = Document::new();
        ascii_doc.insert_str("Plain ASCII ° ± ×");
        let ascii_layout = layout_document(&ascii_doc, &FallbackMetrics, &LayoutOptions::default());
        let ascii_ps = String::from_utf8(export_postscript(&ascii_layout)).unwrap();
        let ascii_pdf = export_pdf(&ascii_layout);
        let ascii_pdf_text = String::from_utf8_lossy(&ascii_pdf);
        assert!(!ascii_ps.contains("/Symbol"));
        assert!(!ascii_pdf_text.contains("/BaseFont /Symbol"));
        assert_valid_pdf_xref(&ascii_pdf);

        // Doc with Box Drawing + Greek/Math emits vector rects and conditional Symbol + ToUnicode.
        let mut sym_doc = Document::new();
        sym_doc.insert_str("┌─┐ π∑≤∞");
        let sym_layout = layout_document(&sym_doc, &FallbackMetrics, &LayoutOptions::default());
        let sym_ps = String::from_utf8(export_postscript(&sym_layout)).unwrap();
        let sym_pdf = export_pdf(&sym_layout);
        let sym_pdf_text = String::from_utf8_lossy(&sym_pdf);

        assert!(sym_ps.contains("%%DocumentNeededResources: font Symbol"));
        assert!(!sym_ps.contains("/WE_Symbol"));
        assert!(sym_ps.contains("/Symbol SF"));
        assert!(sym_ps.contains(" TF\n"));

        assert_valid_pdf_xref(&sym_pdf);
        assert!(sym_pdf_text.contains("/BaseFont /Symbol /ToUnicode"));
        assert!(sym_pdf_text.contains("/CMapName /WESymbolToUnicode"));
        assert!(sym_pdf_text.contains(" re f\n"));
        assert_eq!(unicode_to_adobe_symbol('π'), Some(0x70));
        assert_eq!(adobe_symbol_to_unicode(0xE5), Some('∑'));
    }

    #[test]
    fn phase9_m2_export_watermarks_footnotes_comments_and_pdf_annots() {
        // Non-hyperlink PDF stays byte-identical with no /Annots or /Dest.
        let mut plain = Document::new();
        plain.insert_str("Plain doc without links");
        let pl = layout_document_pages(&plain, &FallbackMetrics, &LayoutOptions::default());
        let pdf_plain_a = export_pdf_document(&pl);
        let pdf_plain_b = export_pdf_document(&pl);
        assert_eq!(pdf_plain_a, pdf_plain_b);
        assert_valid_pdf_xref(&pdf_plain_a);
        let plain_s = String::from_utf8_lossy(&pdf_plain_a);
        assert!(!plain_s.contains("/Annots"));
        assert!(!plain_s.contains("/Subtype /Link"));

        // M2 doc: watermark, footnote rule, non-printing comment, external & internal hyperlinks.
        let mut doc = Document::new();
        doc.insert_watermark(
            crate::codes::WatermarkKind::WatermarkA,
            crate::codes::HeaderFooterOccurrence::Every,
            &[
                Token::Char('W'),
                Token::Char('M'),
                Token::Char('K'),
            ],
            Some(25),
        );
        doc.insert_comment(&[
            Token::Char('S'),
            Token::Char('E'),
            Token::Char('C'),
            Token::Char('R'),
            Token::Char('E'),
            Token::Char('T'),
        ]);
        doc.insert_str("Body ");
        doc.insert_footnote(&[Token::Char('F'), Token::Char('N'), Token::Char('1')]);
        doc.insert_str(" ");
        doc.insert_hyperlink(
            &crate::codes::HyperlinkDef {
                target: "https://example.org/spec".to_string(),
                bookmark: String::new(),
            },
            "SpecLink",
        );
        doc.insert_str(" ");
        doc.insert_hyperlink(
            &crate::codes::HyperlinkDef {
                target: String::new(),
                bookmark: "TargetBm".to_string(),
            },
            "Jump",
        );
        doc.insert_token(Token::HardPage);
        doc.insert_bookmark("TargetBm");
        doc.insert_str("Page two bookmark target");

        let dl = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl.page_count(), 2);
        assert!(!dl.pages[0].watermark_lines.is_empty());
        assert!(!dl.pages[0].footnote_rules.is_empty());
        assert_eq!(dl.pages[0].comments.len(), 1);
        assert_eq!(dl.pages[0].hyperlinks.len(), 2);
        assert!(dl.pages[1].bookmark_targets.contains_key("targetbm"));

        let ps_bytes = export_postscript_document(&dl);
        let ps = String::from_utf8(ps_bytes).expect("PS ASCII");
        // Watermark shading color (191/255 = 0.75) emitted strictly before body "B" glyph.
        let pos_wmk = ps.find("(W)").expect("watermark W in PS");
        let pos_body = ps.find("(B)").expect("body B in PS");
        assert!(pos_wmk < pos_body, "watermark must emit before foreground body");
        assert!(!ps.contains("SECRET"), "non-printing comment leaked into PS");

        let pdf_bytes = export_pdf_document(&dl);
        assert_valid_pdf_xref(&pdf_bytes);
        let pdf = String::from_utf8_lossy(&pdf_bytes);
        assert!(!pdf.contains("SECRET"), "non-printing comment leaked into PDF");
        assert!(pdf.contains("/Annots ["));
        assert!(pdf.contains("/Subtype /Link"));
        assert!(pdf.contains("/URI (https://example.org/spec)"));
        assert!(pdf.contains("/Dest [5 0 R /XYZ null "));
    }

    #[test]
    fn a_watermark_on_many_pages_is_written_once() {
        let mut doc = Document::new();
        let text: Vec<Token> = "Draft (only)".chars().map(Token::Char).collect();
        doc.insert_watermark(
            crate::codes::WatermarkKind::WatermarkA,
            crate::codes::HeaderFooterOccurrence::Every,
            &text,
            None,
        );
        for _ in 0..19 {
            doc.insert_str("Body");
            doc.insert_token(Token::HardPage);
        }
        let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(layout.pages.len(), 20);
        let pdf = export_pdf_document(&layout);
        assert_valid_pdf_xref(&pdf);
        let pdf = String::from_utf8_lossy(&pdf);
        assert_eq!(pdf.matches("(D) Tj").count(), 1);
        let shared = pdf.split("/Contents [").nth(1).unwrap().split(' ').next().unwrap();
        assert_eq!(pdf.matches(&format!("/Contents [{shared} 0 R ")).count(), 20);
        assert!(pdf.contains(&format!("\n{shared} 0 obj\n<< /Length ")));
        let ps = String::from_utf8(export_postscript_document(&layout)).unwrap();
        assert_eq!(ps.matches("(D) ").count(), 1);
        assert_eq!(ps.matches("gsave\nWE_Wm0_0\ngrestore\n").count(), 20);

        // On one page only it stays part of that page.
        let one = export_pdf_with_options(
            &layout,
            &ExportOptions { page_subset: PageSubset::parse("3").unwrap(), ..Default::default() },
            None,
        )
        .unwrap();
        let one = String::from_utf8_lossy(&one);
        assert!(!one.contains("/Contents [") && one.contains("(D) Tj"));
    }

    #[test]
    fn exported_images_are_reduced_to_the_pixel_limit() {
        let raster = DecodedRaster {
            width: 5,
            height: 3,
            rgba: (0..15u8).flat_map(|i| [i * 10, 0, 255, 255]).collect(),
        };
        let mut page = layout_document(&Document::new(), &FallbackMetrics, &LayoutOptions::default());
        let mut doc = Document::new();
        doc.insert_vector_box(
            &crate::chart::VectorScene {
                width_wpu: 100,
                height_wpu: 100,
                bg_rgb: None,
                shapes: Vec::new(),
            },
            crate::codes::GraphicsBoxDef::default(),
            None,
        );
        let mut gbox = layout_document(&doc, &FallbackMetrics, &LayoutOptions::default())
            .graphics_boxes
            .remove(0);
        gbox.content = crate::layout::LayoutBoxContent::Graphic(
            DecodedGraphic::Raster(raster.clone()).into(),
        );
        page.graphics_boxes = vec![gbox];

        let full = ExportImages::collect(&[&page], 15);
        assert_eq!((full.shrink, full.total_pixels()), (1, 15));
        let half = ExportImages::collect(&[&page], 14);
        let (w, h, rgb) = half.pixels(&raster);
        assert_eq!((half.shrink, half.total_pixels(), w, h), (2, 6, 3, 2));
        // 0, 10, 50, 60 -> 30; the last column and row merge fewer pixels.
        assert_eq!(rgb[..9], [30, 0, 255, 50, 0, 255, 65, 0, 255]);
        assert_eq!(rgb[9..], [105, 0, 255, 125, 0, 255, 140, 0, 255]);
    }

    #[test]
    fn phase9_m3_export_graphics_raster_vector_and_equation() {
        let mut doc = Document::new();
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[
                220, 40, 40, 255, 40, 180, 60, 255, 40, 60, 220, 255, 255, 255, 0, 128,
            ])
            .unwrap();
        }
        let img_def = crate::codes::GraphicsBoxDef {
            kind: crate::codes::GraphicsBoxKind::Image,
            anchor: crate::codes::BoxAnchor::Paragraph,
            horiz_align: crate::codes::BoxHorizAlign::Left,
            wrap: crate::codes::BoxWrapType::SquareLeft,
            width_wpu: 1200,
            height_wpu: 1200,
            caption_pos: crate::codes::CaptionPosition::BottomOutside,
            caption_label: "Fig 1".into(),
            ..Default::default()
        };
        let cap_toks: Vec<Token> = "Fig 1".chars().map(Token::Char).collect();
        doc.insert_image_box(&png_bytes, img_def, Some(&cap_toks)).unwrap();
        let vec_def = crate::codes::GraphicsBoxDef {
            kind: crate::codes::GraphicsBoxKind::VectorDrawing,
            anchor: crate::codes::BoxAnchor::Paragraph,
            horiz_align: crate::codes::BoxHorizAlign::Right,
            wrap: crate::codes::BoxWrapType::SquareRight,
            width_wpu: 1800,
            height_wpu: 1200,
            ..Default::default()
        };
        let scene = crate::chart::VectorScene {
            width_wpu: 1800,
            height_wpu: 1200,
            bg_rgb: Some([255, 255, 255]),
            shapes: vec![crate::chart::VectorShape::Rect {
                x: 100,
                y: 100,
                w: 600,
                h: 400,
                radius_wpu: 80,
                fill_rgb: Some([200, 220, 250]),
                stroke_rgb: Some([20, 40, 100]),
                stroke_wpu: 18,
                dash: 0,
            }],
        };
        doc.insert_vector_box(&scene, vec_def, None);
        doc.insert_equation_box(
            "x = {-b +- SQRT {b^2 - 4ac}} OVER {2a}",
            crate::codes::GraphicsBoxDef {
                kind: crate::codes::GraphicsBoxKind::Equation,
                anchor: crate::codes::BoxAnchor::Paragraph,
                width_wpu: 2400,
                height_wpu: 900,
                ..Default::default()
            },
            false,
            None,
        );

        let dl = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(dl.pages[0].graphics_boxes.len(), 3);

        let ps_bytes = export_postscript_document(&dl);
        let ps = String::from_utf8(ps_bytes).expect("PS UTF-8/ASCII");
        assert!(ps.contains("colorimage"));
        assert!(ps.contains("/ASCIIHexDecode filter"));
        assert!(ps.contains("rectclip"));
        assert!(ps.contains("eofill"));

        let pdf_bytes = export_pdf_document(&dl);
        assert_valid_pdf_xref(&pdf_bytes);
        let pdf = String::from_utf8_lossy(&pdf_bytes);
        assert!(pdf.contains("/XObject << /Im1 "));
        assert!(pdf.contains("/Subtype /Image"));
        assert!(pdf.contains("/Filter /ASCIIHexDecode"));
        assert!(pdf.contains("/Im1 Do"));
        assert!(pdf.contains("re W n"));
    }

    /// Letters no printer font has were printed as `?`.
    #[test]
    fn cyrillic_is_drawn_and_can_be_searched() {
        let mut doc = Document::new();
        doc.insert_str("Жук и ещё");
        let layout = crate::layout::layout_document_pages(&doc, &crate::layout::FallbackMetrics, &Default::default());
        let options = ExportOptions::default();
        let ps = String::from_utf8_lossy(&export_postscript_with_options(&layout, &options, None).unwrap()).into_owned();
        let pdf = String::from_utf8_lossy(&export_pdf_with_options(&layout, &options, None).unwrap()).into_owned();
        assert!(!ps.contains("(?)") && !pdf.contains("(?)"));
        assert_eq!(ps.matches("1 setlinecap").count(), 4, "Ж, к, и, щ");
        for unit in "Жукиещё".encode_utf16() {
            assert!(pdf.contains(&format!("/ActualText <FEFF{unit:04X}>")), "{unit:04X}");
        }
    }
}
