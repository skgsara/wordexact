//! Clean-room Adobe Font Metrics (`.afm`) parser and WP 8.1 integer WPU math.
//!
//! Zero GUI, FreeType, or OS-specific dependencies. Used by both headless layout
//! in `wp-core` and Type 1 rendering in `wp-render`.

use std::collections::BTreeMap;
use thiserror::Error;

/// Default WP 8.1 automatic line-height leading above the nominal font size (in WPU).
///
/// Empirically verified against live WordPerfect 8.1 (`xwp`, `Roman-WP` 12pt/14.4pt/18pt/24pt):
/// - 12pt (`200 WPU`) -> `224 WPU` (`0.1867"`)
/// - Large 14.4pt (`240 WPU`) -> `264 WPU` (`0.2200"`)
/// - Very Large 18pt (`300 WPU`) -> `324 WPU` (`0.2700"`)
/// - Extra Large 24pt (`400 WPU`) -> `424 WPU` (`0.3533"`)
pub const WP81_AUTO_LEADING_WPU: i32 = 24;

/// Errors produced when parsing an `.afm` font metrics file.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AfmError {
    #[error("AFM file is empty or missing StartFontMetrics header")]
    MissingHeader,
    #[error("AFM file is missing FontName")]
    MissingFontName,
    #[error("invalid AFM numeric field '{field}': '{value}'")]
    InvalidNumber { field: &'static str, value: String },
}

/// Lightweight AFM header metadata parsed without reading character metrics or kerning pairs.
#[derive(Debug, Clone, PartialEq)]
pub struct AfmHeader {
    pub font_name: String,
    pub full_name: String,
    pub family_name: String,
    pub weight: String,
    pub italic_angle: f32,
}

impl AfmHeader {
    /// Infer bold weight identically to `AfmMetrics::is_bold`.
    pub fn is_bold(&self) -> bool {
        infer_is_bold(&self.weight, &self.font_name, &self.full_name)
    }

    /// Infer italic/oblique slant identically to `AfmMetrics::is_italic`.
    pub fn is_italic(&self) -> bool {
        infer_is_italic(self.italic_angle, &self.font_name, &self.full_name)
    }
}

fn infer_is_bold(weight: &str, font_name: &str, full_name: &str) -> bool {
    let w = weight.to_ascii_lowercase();
    if w.contains("bold") || w.contains("black") || w.contains("heavy") || w.contains("demi") {
        return true;
    }
    let n = font_name.to_ascii_lowercase();
    let f = full_name.to_ascii_lowercase();
    n.contains("bold") || f.contains("bold")
}

fn infer_is_italic(italic_angle: f32, font_name: &str, full_name: &str) -> bool {
    if italic_angle.abs() > 0.1 {
        return true;
    }
    let n = font_name.to_ascii_lowercase();
    let f = full_name.to_ascii_lowercase();
    n.contains("italic") || n.contains("oblique") || f.contains("italic") || f.contains("oblique")
}

/// Parsed subset of Adobe Font Metrics (AFM v2/v3/v4.1) needed for WP 8.1 layout.
#[derive(Debug, Clone, PartialEq)]
pub struct AfmMetrics {
    pub font_name: String,
    pub full_name: String,
    pub family_name: String,
    pub weight: String,
    pub italic_angle: f32,
    pub is_fixed_pitch: bool,
    pub font_bbox: [i32; 4],
    pub ascender: i32,
    pub descender: i32,
    pub cap_height: i32,
    pub x_height: i32,
    pub underline_position: i32,
    pub underline_thickness: i32,
    pub units_per_em: i32,
    pub default_width: i32,
    pub widths_by_char: BTreeMap<char, i32>,
    pub widths_by_name: BTreeMap<String, i32>,
    pub kerning_pairs: BTreeMap<(char, char), i32>,
    /// Fast `O(1)` lookup cache for ASCII codepoints (`i32::MIN` = unmapped).
    ascii_widths: [i32; 128],
}

impl AfmMetrics {
    /// Parse only the AFM header from a buffered reader, stopping at `StartCharMetrics`
    /// or `EndFontMetrics` without allocating character/kerning maps.
    ///
    /// Performs the same header validation as `AfmMetrics::parse`.
    pub fn parse_header_from_reader<R: std::io::BufRead>(mut reader: R) -> Result<AfmHeader, AfmError> {
        let mut saw_header = false;
        let mut font_name = None;
        let mut full_name = None;
        let mut family_name = None;
        let mut weight = String::from("Normal");
        let mut italic_angle = 0.0f32;
        let mut line_buf = Vec::with_capacity(128);

        loop {
            line_buf.clear();
            let read_n = reader.read_until(b'\n', &mut line_buf).unwrap_or(0);
            if read_n == 0 {
                break;
            }
            let text = String::from_utf8_lossy(&line_buf);
            let line = text.trim();
            if line.is_empty() || line.starts_with("Comment") {
                continue;
            }
            if line.starts_with("StartFontMetrics") {
                saw_header = true;
                continue;
            }
            if line.starts_with("StartCharMetrics") || line.starts_with("EndFontMetrics") {
                break;
            }
            if let Some((key, rest)) = line.split_once(char::is_whitespace) {
                let val = rest.trim();
                match key {
                    "FontName" => font_name = Some(val.to_string()),
                    "FullName" => full_name = Some(val.to_string()),
                    "FamilyName" => family_name = Some(val.to_string()),
                    "Weight" => weight = val.to_string(),
                    "ItalicAngle" => {
                        italic_angle = val.parse::<f32>().unwrap_or(0.0);
                    }
                    "Ascender" => {
                        let _ = parse_afm_int(val, "Ascender")?;
                    }
                    "Descender" => {
                        let _ = parse_afm_int(val, "Descender")?;
                    }
                    "CapHeight" => {
                        let _ = parse_afm_int(val, "CapHeight")?;
                    }
                    "XHeight" => {
                        let _ = parse_afm_int(val, "XHeight")?;
                    }
                    "UnderlinePosition" => {
                        let _ = parse_afm_int(val, "UnderlinePosition")?;
                    }
                    "UnderlineThickness" => {
                        let _ = parse_afm_int(val, "UnderlineThickness")?;
                    }
                    _ => {}
                }
            }
        }

        if !saw_header {
            return Err(AfmError::MissingHeader);
        }
        let font_name = font_name.ok_or(AfmError::MissingFontName)?;
        let full_name = full_name.unwrap_or_else(|| font_name.clone());
        let family_name = family_name.unwrap_or_else(|| font_name.clone());
        Ok(AfmHeader {
            font_name,
            full_name,
            family_name,
            weight,
            italic_angle,
        })
    }

    /// Parse an Adobe Font Metrics document from UTF-8/ASCII text.
    pub fn parse(input: &str) -> Result<Self, AfmError> {
        let mut saw_header = false;
        let mut font_name = None;
        let mut full_name = None;
        let mut family_name = None;
        let mut weight = String::from("Normal");
        let mut italic_angle = 0.0f32;
        let mut is_fixed_pitch = false;
        let mut font_bbox = [0i32, -200, 1000, 800];
        let mut ascender = 700i32;
        let mut descender = -200i32;
        let mut cap_height = 680i32;
        let mut x_height = 450i32;
        let mut underline_position = -133i32;
        let mut underline_thickness = 50i32;
        let mut widths_by_char = BTreeMap::new();
        let mut widths_by_name = BTreeMap::new();
        let mut kerning_pairs = BTreeMap::new();

        let mut in_char_metrics = false;
        let mut in_kern_pairs = false;

        for raw_line in input.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with("Comment") {
                continue;
            }
            if line.starts_with("StartFontMetrics") {
                saw_header = true;
                continue;
            }
            if line.starts_with("EndFontMetrics") {
                break;
            }
            if line.starts_with("StartCharMetrics") {
                in_char_metrics = true;
                continue;
            }
            if line.starts_with("EndCharMetrics") {
                in_char_metrics = false;
                continue;
            }
            if line.starts_with("StartKernPairs") {
                in_kern_pairs = true;
                continue;
            }
            if line.starts_with("EndKernPairs") {
                in_kern_pairs = false;
                continue;
            }

            if in_char_metrics {
                parse_char_metric_line(line, &mut widths_by_char, &mut widths_by_name);
                continue;
            }
            if in_kern_pairs {
                parse_kern_pair_line(line, &mut kerning_pairs);
                continue;
            }

            if let Some((key, rest)) = line.split_once(char::is_whitespace) {
                let val = rest.trim();
                match key {
                    "FontName" => font_name = Some(val.to_string()),
                    "FullName" => full_name = Some(val.to_string()),
                    "FamilyName" => family_name = Some(val.to_string()),
                    "Weight" => weight = val.to_string(),
                    "ItalicAngle" => {
                        italic_angle = val.parse::<f32>().unwrap_or(0.0);
                    }
                    "IsFixedPitch" => {
                        is_fixed_pitch = val.eq_ignore_ascii_case("true");
                    }
                    "FontBBox" => {
                        let nums: Vec<i32> = val
                            .split_whitespace()
                            .filter_map(|s| s.parse::<f64>().ok().map(|v| v.round() as i32))
                            .collect();
                        if nums.len() == 4 {
                            font_bbox = [nums[0], nums[1], nums[2], nums[3]];
                        }
                    }
                    "Ascender" => ascender = parse_afm_int(val, "Ascender")?,
                    "Descender" => descender = parse_afm_int(val, "Descender")?,
                    "CapHeight" => cap_height = parse_afm_int(val, "CapHeight")?,
                    "XHeight" => x_height = parse_afm_int(val, "XHeight")?,
                    "UnderlinePosition" => {
                        underline_position = parse_afm_int(val, "UnderlinePosition")?;
                    }
                    "UnderlineThickness" => {
                        underline_thickness = parse_afm_int(val, "UnderlineThickness")?;
                    }
                    _ => {}
                }
            }
        }

        if !saw_header {
            return Err(AfmError::MissingHeader);
        }
        let font_name = font_name.ok_or(AfmError::MissingFontName)?;
        let full_name = full_name.unwrap_or_else(|| font_name.clone());
        let family_name = family_name.unwrap_or_else(|| font_name.clone());

        let default_width = widths_by_char
            .get(&' ')
            .or_else(|| widths_by_char.get(&'n'))
            .or_else(|| widths_by_char.get(&'x'))
            .copied()
            .unwrap_or(500);

        let mut ascii_widths = [i32::MIN; 128];
        for b in 0..128u8 {
            let ch = b as char;
            if let Some(&w) = widths_by_char.get(&ch) {
                ascii_widths[b as usize] = w;
            } else if let Some(name) = unicode_to_adobe_glyph_name(ch) {
                if let Some(&w) = widths_by_name.get(name) {
                    ascii_widths[b as usize] = w;
                }
            }
        }

        Ok(Self {
            font_name,
            full_name,
            family_name,
            weight,
            italic_angle,
            is_fixed_pitch,
            font_bbox,
            ascender,
            descender,
            cap_height,
            x_height,
            underline_position,
            underline_thickness,
            units_per_em: 1000,
            default_width,
            widths_by_char,
            widths_by_name,
            kerning_pairs,
            ascii_widths,
        })
    }

    /// Infer bold weight from AFM `Weight`, `FontName`, or `FullName`.
    ///
    /// Note: Corel's `GALIRDB.AFM` (`ITC-GalliardBold`) reports `Weight Normal`,
    /// so checking `FontName`/`FullName` is required.
    pub fn is_bold(&self) -> bool {
        infer_is_bold(&self.weight, &self.font_name, &self.full_name)
    }

    /// Infer italic/oblique slant from `ItalicAngle`, `FontName`, or `FullName`.
    ///
    /// Note: Corel's `wproi___.afm` (`Roman-WP-Italic`) reports `ItalicAngle 0`.
    pub fn is_italic(&self) -> bool {
        infer_is_italic(self.italic_angle, &self.font_name, &self.full_name)
    }

    /// Character advance width in AFM em units (1000 units per em).
    #[inline]
    pub fn char_width_em(&self, ch: char) -> i32 {
        if (ch as u32) < 128 {
            let cached = self.ascii_widths[ch as usize];
            return if cached != i32::MIN {
                cached
            } else {
                self.default_width
            };
        }
        if let Some(&w) = self.widths_by_char.get(&ch) {
            return w;
        }
        if let Some(name) = unicode_to_adobe_glyph_name(ch) {
            if let Some(&w) = self.widths_by_name.get(name) {
                return w;
            }
        }
        if ('\u{2500}'..='\u{259F}').contains(&ch) {
            return 600;
        }
        if ('\u{0370}'..='\u{03FF}').contains(&ch) || ('\u{2190}'..='\u{22FF}').contains(&ch) {
            return 580;
        }
        self.default_width
    }

    /// Kerning adjustment between two characters in AFM em units.
    pub fn kern_em(&self, left: char, right: char) -> i32 {
        if self.kerning_pairs.is_empty() {
            return 0;
        }
        self.kerning_pairs.get(&(left, right)).copied().unwrap_or(0)
    }

    /// Convert an AFM em-space value (1000/em) at WP 1/50pt font size into integer WPU (1200/in).
    ///
    /// Exact formula: `em * (size_50pt / 50) * (1200 / 72) / 1000 = em * size_50pt / 3000`,
    /// rounded half-away-from-zero.
    pub fn em_to_wpu(&self, em_units: i32, size_50pt: u32) -> i32 {
        let den = (self.units_per_em as i64) * 3;
        let num = (em_units as i64) * (size_50pt as i64);
        div_round_i64(num, den) as i32
    }

    /// Nominal font size in WPU for a WP 1/50th-point font size (`600` = 12pt = `200 WPU`).
    pub fn font_size_wpu(size_50pt: u32) -> i32 {
        div_round_i64(size_50pt as i64, 3) as i32
    }

    /// Character advance in WPU at a given WP 1/50pt size.
    pub fn char_advance_wpu(&self, ch: char, size_50pt: u32) -> i32 {
        self.em_to_wpu(self.char_width_em(ch), size_50pt)
    }

    /// Kerning adjustment in WPU at a given WP 1/50pt size.
    pub fn kern_wpu(&self, left: char, right: char, size_50pt: u32) -> i32 {
        self.em_to_wpu(self.kern_em(left, right), size_50pt)
    }

    /// WP 8.1 auto line height in WPU (`font_size_wpu + WP81_AUTO_LEADING_WPU` for proportional
    /// fonts; truncating `size_50pt / 3` with `0 WPU` auto leading for fixed-pitch fonts).
    pub fn auto_line_height_wpu(&self, size_50pt: u32) -> i32 {
        if self.is_fixed_pitch {
            (size_50pt / 3) as i32
        } else {
            Self::font_size_wpu(size_50pt) + WP81_AUTO_LEADING_WPU
        }
    }
}

fn div_round_i64(num: i64, den: i64) -> i64 {
    if den <= 0 {
        return 0;
    }
    if num >= 0 {
        (num + den / 2) / den
    } else {
        (num - den / 2) / den
    }
}

fn parse_afm_int(val: &str, field: &'static str) -> Result<i32, AfmError> {
    let first = val.split_whitespace().next().unwrap_or(val);
    first
        .parse::<f64>()
        .map(|v| v.round() as i32)
        .map_err(|_| AfmError::InvalidNumber {
            field,
            value: val.to_string(),
        })
}

fn parse_char_metric_line(
    line: &str,
    by_char: &mut BTreeMap<char, i32>,
    by_name: &mut BTreeMap<String, i32>,
) {
    let mut width: Option<i32> = None;
    let mut name: Option<&str> = None;
    let mut code: Option<i32> = None;

    for part in line.split(';') {
        let trimmed = part.trim();
        if let Some(rest) = trimmed.strip_prefix("WX ") {
            width = rest.trim().parse::<f64>().ok().map(|v| v.round() as i32);
        } else if let Some(rest) = trimmed.strip_prefix("W0X ") {
            if width.is_none() {
                width = rest.trim().parse::<f64>().ok().map(|v| v.round() as i32);
            }
        } else if let Some(rest) = trimmed.strip_prefix("N ") {
            name = rest.split_whitespace().next();
        } else if let Some(rest) = trimmed.strip_prefix("C ") {
            code = rest.trim().parse::<i32>().ok();
        }
    }

    let Some(w) = width else {
        return;
    };
    if let Some(glyph_name) = name {
        by_name.insert(glyph_name.to_string(), w);
        if let Some(ch) = adobe_glyph_name_to_unicode(glyph_name) {
            by_char.entry(ch).or_insert(w);
        }
    } else if let Some(c) = code {
        if (0x20..=0x7E).contains(&c) {
            if let Some(ch) = char::from_u32(c as u32) {
                by_char.entry(ch).or_insert(w);
            }
        }
    }
}

fn parse_kern_pair_line(line: &str, kerning_pairs: &mut BTreeMap<(char, char), i32>) {
    if !line.starts_with("KPX ") {
        return;
    }
    let mut parts = line.split_whitespace();
    let _ = parts.next(); // "KPX"
    let (Some(left_name), Some(right_name), Some(val_str)) =
        (parts.next(), parts.next(), parts.next())
    else {
        return;
    };
    let Ok(val) = val_str.parse::<f64>().map(|v| v.round() as i32) else {
        return;
    };
    if let (Some(lc), Some(rc)) = (
        adobe_glyph_name_to_unicode(left_name),
        adobe_glyph_name_to_unicode(right_name),
    ) {
        kerning_pairs.insert((lc, rc), val);
    }
}

/// Clean-room Adobe Glyph Name -> Unicode scalar mapping covering printable ASCII,
/// WP 6/7/8 international shorthands, extended typographic symbols, common ligatures,
/// and `uniXXXX` codepoint names.
pub fn adobe_glyph_name_to_unicode(name: &str) -> Option<char> {
    if name.len() == 1 {
        let ch = name.chars().next()?;
        if ch.is_ascii_graphic() {
            return Some(ch);
        }
    }
    if let Some(hex) = name.strip_prefix("uni") {
        if hex.len() == 4 {
            if let Ok(cp) = u32::from_str_radix(hex, 16) {
                return char::from_u32(cp);
            }
        }
    }
    match name {
        // ASCII whitespace and punctuation
        "space" | "nbspace" => Some(' '),
        "exclam" => Some('!'),
        "quotedbl" => Some('"'),
        "numbersign" => Some('#'),
        "dollar" => Some('$'),
        "percent" => Some('%'),
        "ampersand" => Some('&'),
        "quotesingle" => Some('\''),
        "parenleft" => Some('('),
        "parenright" => Some(')'),
        "asterisk" => Some('*'),
        "plus" => Some('+'),
        "comma" => Some(','),
        "hyphen" | "minus" | "sfthyphen" => Some('-'),
        "period" => Some('.'),
        "slash" => Some('/'),
        "zero" => Some('0'),
        "one" => Some('1'),
        "two" => Some('2'),
        "three" => Some('3'),
        "four" => Some('4'),
        "five" => Some('5'),
        "six" => Some('6'),
        "seven" => Some('7'),
        "eight" => Some('8'),
        "nine" => Some('9'),
        "colon" => Some(':'),
        "semicolon" => Some(';'),
        "less" => Some('<'),
        "equal" => Some('='),
        "greater" => Some('>'),
        "question" => Some('?'),
        "at" => Some('@'),
        "bracketleft" => Some('['),
        "backslash" => Some('\\'),
        "bracketright" => Some(']'),
        "asciicircum" => Some('^'),
        "underscore" => Some('_'),
        "grave" => Some('`'),
        "braceleft" => Some('{'),
        "bar" => Some('|'),
        "braceright" => Some('}'),
        "asciitilde" => Some('~'),

        // Multinational (matching WP_INTL_SHORTHANDS)
        "aring" => Some('å'),
        "Aring" => Some('Å'),
        "ae" => Some('æ'),
        "AE" => Some('Æ'),
        "adieresis" => Some('ä'),
        "Adieresis" => Some('Ä'),
        "aacute" => Some('á'),
        "Aacute" => Some('Á'),
        "agrave" => Some('à'),
        "Agrave" => Some('À'),
        "acircumflex" => Some('â'),
        "Acircumflex" => Some('Â'),
        "atilde" => Some('ã'),
        "Atilde" => Some('Ã'),
        "ccedilla" => Some('ç'),
        "Ccedilla" => Some('Ç'),
        "edieresis" => Some('ë'),
        "Edieresis" => Some('Ë'),
        "eacute" => Some('é'),
        "Eacute" => Some('É'),
        "egrave" => Some('è'),
        "Egrave" => Some('È'),
        "ecircumflex" => Some('ê'),
        "Ecircumflex" => Some('Ê'),
        "iacute" => Some('í'),
        "Iacute" => Some('Í'),
        "igrave" => Some('ì'),
        "icircumflex" => Some('î'),
        "idieresis" => Some('ï'),
        "ntilde" => Some('ñ'),
        "Ntilde" => Some('Ñ'),
        "oslash" => Some('ø'),
        "Oslash" => Some('Ø'),
        "otilde" => Some('õ'),
        "Otilde" => Some('Õ'),
        "odieresis" => Some('ö'),
        "Odieresis" => Some('Ö'),
        "oacute" => Some('ó'),
        "ograve" => Some('ò'),
        "ocircumflex" => Some('ô'),
        "udieresis" => Some('ü'),
        "Udieresis" => Some('Ü'),
        "uacute" => Some('ú'),
        "Uacute" => Some('Ú'),
        "ugrave" => Some('ù'),
        "Ugrave" => Some('Ù'),
        "ucircumflex" => Some('û'),
        "germandbls" => Some('ß'),
        "ydieresis" => Some('ÿ'),
        "yacute" => Some('ý'),
        "oe" => Some('œ'),
        "OE" => Some('Œ'),

        // Typographic symbols (matching wp_extended_char_to_unicode set 4)
        "bullet" => Some('•'),
        "periodcentered" => Some('·'),
        "paragraph" => Some('¶'),
        "section" => Some('§'),
        "exclamdown" => Some('¡'),
        "questiondown" => Some('¿'),
        "guillemotleft" => Some('«'),
        "guillemotright" => Some('»'),
        "sterling" => Some('£'),
        "yen" => Some('¥'),
        "cent" => Some('¢'),
        "registered" => Some('®'),
        "copyright" => Some('©'),
        "quoteleft" => Some('‘'),
        "quoteright" => Some('’'),
        "quotedblleft" => Some('“'),
        "quotedblright" => Some('”'),
        "quotesinglbase" => Some('‚'),
        "quotedblbase" => Some('„'),
        "endash" => Some('–'),
        "emdash" => Some('—'),
        "trademark" => Some('™'),
        "ellipsis" => Some('…'),
        "Euro" => Some('€'),
        "degree" => Some('°'),
        "plusminus" => Some('±'),
        "multiply" => Some('×'),
        "divide" => Some('÷'),
        "dagger" => Some('†'),
        "daggerdbl" => Some('‡'),
        "florin" => Some('ƒ'),
        "circumflex" => Some('ˆ'),
        "perthousand" => Some('‰'),
        "Scaron" => Some('Š'),
        "guilsinglleft" => Some('‹'),
        "Zcaron" => Some('Ž'),
        "tilde" => Some('˜'),
        "scaron" => Some('š'),
        "guilsinglright" => Some('›'),
        "zcaron" => Some('ž'),
        "Ydieresis" => Some('Ÿ'),
        "fi" => Some('ﬁ'),
        "fl" => Some('ﬂ'),
        "Lslash" => Some('Ł'),
        "lslash" => Some('ł'),
        "Eth" => Some('Ð'),
        "eth" => Some('ð'),
        "Thorn" => Some('Þ'),
        "thorn" => Some('þ'),
        "Yacute" => Some('Ý'),
        "Igrave" => Some('Ì'),
        "Icircumflex" => Some('Î'),
        "Idieresis" => Some('Ï'),
        "Ograve" => Some('Ò'),
        "Oacute" => Some('Ó'),
        "Ocircumflex" => Some('Ô'),
        "Ucircumflex" => Some('Û'),
        // Greek (Adobe Symbol / Type 1 standard names)
        "Alpha" => Some('Α'), "Beta" => Some('Β'), "Gamma" => Some('Γ'), "Delta" => Some('Δ'),
        "Epsilon" => Some('Ε'), "Zeta" => Some('Ζ'), "Eta" => Some('Η'), "Theta" => Some('Θ'),
        "Iota" => Some('Ι'), "Kappa" => Some('Κ'), "Lambda" => Some('Λ'), "Mu" => Some('Μ'),
        "Nu" => Some('Ν'), "Xi" => Some('Ξ'), "Omicron" => Some('Ο'), "Pi" => Some('Π'),
        "Rho" => Some('Ρ'), "Sigma" => Some('Σ'), "Tau" => Some('Τ'), "Upsilon" => Some('Υ'),
        "Phi" => Some('Φ'), "Chi" => Some('Χ'), "Psi" => Some('Ψ'), "Omega" => Some('Ω'),
        "alpha" => Some('α'), "beta" => Some('β'), "gamma" => Some('γ'), "delta" => Some('δ'),
        "epsilon" => Some('ε'), "zeta" => Some('ζ'), "eta" => Some('η'), "theta" => Some('θ'),
        "iota" => Some('ι'), "kappa" => Some('κ'), "lambda" => Some('λ'), "mu" => Some('μ'),
        "nu" => Some('ν'), "xi" => Some('ξ'), "omicron" => Some('ο'), "pi" => Some('π'),
        "rho" => Some('ρ'), "sigma1" => Some('ς'), "sigma" => Some('σ'), "tau" => Some('τ'),
        "upsilon" => Some('υ'), "phi" => Some('φ'), "chi" => Some('χ'), "psi" => Some('ψ'),
        "omega" => Some('ω'), "theta1" => Some('ϑ'), "phi1" => Some('ϕ'), "omega1" => Some('ϖ'),
        // Math / Scientific & Iconic
        "lessequal" => Some('≤'), "greaterequal" => Some('≥'),
        "notequal" => Some('≠'), "approxequal" => Some('≈'), "equivalence" => Some('≡'),
        "infinity" => Some('∞'), "partialdiff" => Some('∂'), "gradient" => Some('∇'),
        "radical" => Some('√'), "summation" => Some('∑'), "product" => Some('∏'),
        "integral" => Some('∫'), "element" => Some('∈'), "notelement" => Some('∉'),
        "suchthat" => Some('∋'), "propersubset" => Some('⊂'), "propersuperset" => Some('⊃'),
        "reflexsubset" => Some('⊆'), "reflexsuperset" => Some('⊇'), "notsubset" => Some('⊄'),
        "union" => Some('∪'), "intersection" => Some('∩'), "emptyset" => Some('∅'),
        "universal" => Some('∀'), "existential" => Some('∃'), "logicaland" => Some('∧'),
        "logicalor" => Some('∨'), "logicalnot" => Some('¬'), "proportional" => Some('∝'),
        "arrowleft" => Some('←'), "arrowright" => Some('→'), "arrowup" => Some('↑'),
        "arrowdown" => Some('↓'), "arrowboth" => Some('↔'), "arrowdblleft" => Some('⇐'),
        "arrowdblright" => Some('⇒'), "arrowdblup" => Some('⇑'), "arrowdbldown" => Some('⇓'),
        "arrowdblboth" => Some('⇔'), "therefore" => Some('∴'), "perpendicular" => Some('⊥'),
        "angle" => Some('∠'), "circleplus" => Some('⊕'), "circlemultiply" => Some('⊗'),
        "aleph" => Some('ℵ'), "Ifraktur" => Some('ℑ'), "Rfraktur" => Some('ℜ'),
        "weierstrass" => Some('℘'), "heart" => Some('♥'), "diamond" => Some('♦'),
        "club" => Some('♣'), "spade" => Some('♠'), "lozenge" => Some('◊'),
        "minute" => Some('′'), "second" => Some('″'), "similar" => Some('∼'),
        "congruent" => Some('≅'), "openbullet" => Some('◦'), "filledbox" => Some('▪'),
        _ => None,
    }
}

/// Map a Unicode character to its canonical Adobe Glyph Name when known.
pub fn unicode_to_adobe_glyph_name(ch: char) -> Option<&'static str> {
    match ch {
        ' ' => Some("space"),
        '!' => Some("exclam"),
        '"' => Some("quotedbl"),
        '#' => Some("numbersign"),
        '$' => Some("dollar"),
        '%' => Some("percent"),
        '&' => Some("ampersand"),
        '\'' => Some("quotesingle"),
        '(' => Some("parenleft"),
        ')' => Some("parenright"),
        '*' => Some("asterisk"),
        '+' => Some("plus"),
        ',' => Some("comma"),
        '-' => Some("hyphen"),
        '.' => Some("period"),
        '/' => Some("slash"),
        '0' => Some("zero"),
        '1' => Some("one"),
        '2' => Some("two"),
        '3' => Some("three"),
        '4' => Some("four"),
        '5' => Some("five"),
        '6' => Some("six"),
        '7' => Some("seven"),
        '8' => Some("eight"),
        '9' => Some("nine"),
        ':' => Some("colon"),
        ';' => Some("semicolon"),
        '<' => Some("less"),
        '=' => Some("equal"),
        '>' => Some("greater"),
        '?' => Some("question"),
        '@' => Some("at"),
        '[' => Some("bracketleft"),
        '\\' => Some("backslash"),
        ']' => Some("bracketright"),
        '^' => Some("asciicircum"),
        '_' => Some("underscore"),
        '`' => Some("grave"),
        '{' => Some("braceleft"),
        '|' => Some("bar"),
        '}' => Some("braceright"),
        '~' => Some("asciitilde"),
        'å' => Some("aring"),
        'Å' => Some("Aring"),
        'æ' => Some("ae"),
        'Æ' => Some("AE"),
        'ä' => Some("adieresis"),
        'Ä' => Some("Adieresis"),
        'á' => Some("aacute"),
        'Á' => Some("Aacute"),
        'à' => Some("agrave"),
        'À' => Some("Agrave"),
        'â' => Some("acircumflex"),
        'Â' => Some("Acircumflex"),
        'ã' => Some("atilde"),
        'Ã' => Some("Atilde"),
        'ç' => Some("ccedilla"),
        'Ç' => Some("Ccedilla"),
        'ë' => Some("edieresis"),
        'Ë' => Some("Edieresis"),
        'é' => Some("eacute"),
        'É' => Some("Eacute"),
        'è' => Some("egrave"),
        'È' => Some("Egrave"),
        'ê' => Some("ecircumflex"),
        'Ê' => Some("Ecircumflex"),
        'í' => Some("iacute"),
        'Í' => Some("Iacute"),
        'ñ' => Some("ntilde"),
        'Ñ' => Some("Ntilde"),
        'ø' => Some("oslash"),
        'Ø' => Some("Oslash"),
        'õ' => Some("otilde"),
        'Õ' => Some("Otilde"),
        'ö' => Some("odieresis"),
        'Ö' => Some("Odieresis"),
        'ü' => Some("udieresis"),
        'Ü' => Some("Udieresis"),
        'ú' => Some("uacute"),
        'Ú' => Some("Uacute"),
        'ù' => Some("ugrave"),
        'Ù' => Some("Ugrave"),
        'ß' => Some("germandbls"),
        '•' => Some("bullet"),
        '·' => Some("periodcentered"),
        '¶' => Some("paragraph"),
        '§' => Some("section"),
        '¡' => Some("exclamdown"),
        '¿' => Some("questiondown"),
        '«' => Some("guillemotleft"),
        '»' => Some("guillemotright"),
        '£' => Some("sterling"),
        '¥' => Some("yen"),
        '¢' => Some("cent"),
        '®' => Some("registered"),
        '©' => Some("copyright"),
        '‘' => Some("quoteleft"),
        '’' => Some("quoteright"),
        '“' => Some("quotedblleft"),
        '”' => Some("quotedblright"),
        '‚' => Some("quotesinglbase"),
        '„' => Some("quotedblbase"),
        '–' => Some("endash"),
        '—' => Some("emdash"),
        '™' => Some("trademark"),
        '…' => Some("ellipsis"),
        '€' => Some("Euro"),
        '°' => Some("degree"),
        '±' => Some("plusminus"),
        '×' => Some("multiply"),
        '÷' => Some("divide"),
        '†' => Some("dagger"),
        '‡' => Some("daggerdbl"),
        'ƒ' => Some("florin"),
        'ˆ' => Some("circumflex"),
        '‰' => Some("perthousand"),
        'Š' => Some("Scaron"),
        '‹' => Some("guilsinglleft"),
        'Œ' => Some("OE"),
        'Ž' => Some("Zcaron"),
        '˜' => Some("tilde"),
        'š' => Some("scaron"),
        '›' => Some("guilsinglright"),
        'œ' => Some("oe"),
        'ž' => Some("zcaron"),
        'Ÿ' => Some("Ydieresis"),
        'ﬁ' => Some("fi"),
        'ﬂ' => Some("fl"),
        'Ł' => Some("Lslash"),
        'ł' => Some("lslash"),
        'Ð' => Some("Eth"),
        'ð' => Some("eth"),
        'Þ' => Some("Thorn"),
        'þ' => Some("thorn"),
        'Ý' => Some("Yacute"),
        'Ì' => Some("Igrave"),
        'Î' => Some("Icircumflex"),
        'Ï' => Some("Idieresis"),
        'Ò' => Some("Ograve"),
        'Ó' => Some("Oacute"),
        'Ô' => Some("Ocircumflex"),
        'Û' => Some("Ucircumflex"),
        'Α' => Some("Alpha"), 'Β' => Some("Beta"), 'Γ' => Some("Gamma"), 'Δ' => Some("Delta"),
        'Ε' => Some("Epsilon"), 'Ζ' => Some("Zeta"), 'Η' => Some("Eta"), 'Θ' => Some("Theta"),
        'Ι' => Some("Iota"), 'Κ' => Some("Kappa"), 'Λ' => Some("Lambda"), 'Μ' => Some("Mu"),
        'Ν' => Some("Nu"), 'Ξ' => Some("Xi"), 'Ο' => Some("Omicron"), 'Π' => Some("Pi"),
        'Ρ' => Some("Rho"), 'Σ' => Some("Sigma"), 'Τ' => Some("Tau"), 'Υ' => Some("Upsilon"),
        'Φ' => Some("Phi"), 'Χ' => Some("Chi"), 'Ψ' => Some("Psi"), 'Ω' => Some("Omega"),
        'α' => Some("alpha"), 'β' => Some("beta"), 'γ' => Some("gamma"), 'δ' => Some("delta"),
        'ε' => Some("epsilon"), 'ζ' => Some("zeta"), 'η' => Some("eta"), 'θ' => Some("theta"),
        'ι' => Some("iota"), 'κ' => Some("kappa"), 'λ' => Some("lambda"), 'μ' => Some("mu"),
        'ν' => Some("nu"), 'ξ' => Some("xi"), 'ο' => Some("omicron"), 'π' => Some("pi"),
        'ρ' => Some("rho"), 'ς' => Some("sigma1"), 'σ' => Some("sigma"), 'τ' => Some("tau"),
        'υ' => Some("upsilon"), 'φ' => Some("phi"), 'χ' => Some("chi"), 'ψ' => Some("psi"),
        'ω' => Some("omega"), 'ϑ' => Some("theta1"), 'ϕ' => Some("phi1"), 'ϖ' => Some("omega1"),
        '−' => Some("minus"), '≤' => Some("lessequal"), '≥' => Some("greaterequal"),
        '≠' => Some("notequal"), '≈' => Some("approxequal"), '≡' => Some("equivalence"),
        '∞' => Some("infinity"), '∂' => Some("partialdiff"), '∇' => Some("gradient"),
        '√' => Some("radical"), '∑' => Some("summation"), '∏' => Some("product"),
        '∫' => Some("integral"), '∈' => Some("element"), '∉' => Some("notelement"),
        '∋' => Some("suchthat"), '⊂' => Some("propersubset"), '⊃' => Some("propersuperset"),
        '⊆' => Some("reflexsubset"), '⊇' => Some("reflexsuperset"), '⊄' => Some("notsubset"),
        '∪' => Some("union"), '∩' => Some("intersection"), '∅' => Some("emptyset"),
        '∀' => Some("universal"), '∃' => Some("existential"), '∧' => Some("logicaland"),
        '∨' => Some("logicalor"), '¬' => Some("logicalnot"), '∝' => Some("proportional"),
        '←' => Some("arrowleft"), '→' => Some("arrowright"), '↑' => Some("arrowup"),
        '↓' => Some("arrowdown"), '↔' => Some("arrowboth"), '⇐' => Some("arrowdblleft"),
        '⇒' => Some("arrowdblright"), '⇑' => Some("arrowdblup"), '⇓' => Some("arrowdbldown"),
        '⇔' => Some("arrowdblboth"), '∴' => Some("therefore"), '⊥' => Some("perpendicular"),
        '∠' => Some("angle"), '⊕' => Some("circleplus"), '⊗' => Some("circlemultiply"),
        'ℵ' => Some("aleph"), 'ℑ' => Some("Ifraktur"), 'ℜ' => Some("Rfraktur"),
        '℘' => Some("weierstrass"), '♥' => Some("heart"), '♦' => Some("diamond"),
        '♣' => Some("club"), '♠' => Some("spade"), '◊' => Some("lozenge"),
        '′' => Some("minute"), '″' => Some("second"), '∼' => Some("similar"),
        '≅' => Some("congruent"), '◦' => Some("openbullet"), '▪' => Some("filledbox"),
        'A'..='Z' | 'a'..='z' => {
            // Static slice lookup for ASCII letters.
            const UPPER: [&str; 26] = [
                "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P",
                "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
            ];
            const LOWER: [&str; 26] = [
                "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p",
                "q", "r", "s", "t", "u", "v", "w", "x", "y", "z",
            ];
            if ch.is_ascii_uppercase() {
                Some(UPPER[(ch as u8 - b'A') as usize])
            } else {
                Some(LOWER[(ch as u8 - b'a') as usize])
            }
        }
        _ => None,
    }
}
