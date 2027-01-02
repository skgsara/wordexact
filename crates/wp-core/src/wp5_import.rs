//! WordPerfect 4.2, 5.0 and 5.1 to WP 6-8 stream translator, plus the text of Mac WP 2 files.
//!
//! WP 8.1 ships its own converter (`shbin10/cvt`). This module writes the codes that converter
//! writes, as raw WP 6-8 bytes plus prefix packets, so an imported file goes through the same
//! decoder as a native one. The code table and its evidence are in
//! `docs/re/22-real-file-comparison.md`.

mod fonts;
mod graphics;
mod lists;
mod notes;

use fonts::{Font, Fonts};
use std::collections::BTreeMap;

use crate::codes::{
    HeaderFooterKind, HeaderFooterOccurrence, NoteKind, PageNumberPosition, RawVariableFunction,
};
use crate::wpd::prefix::{StyleKind, PACKET_BORDER_STYLE, PACKET_STYLE_DATA};
use crate::wpd::{encode_document_area, WpdPrefix};

const HRT: u8 = 0xCC;
const SRT: u8 = 0xCF;
const SPACE: u8 = 0x80;
/// Nested notes, headers and comments deeper than this are ignored (malformed input).
const MAX_DEPTH: u8 = 6;
/// Prefix packets are numbered with 16 bits; stop adding well before that.
const MAX_PACKETS: usize = 60_000;

/// One WP 5.x code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Code<'a> {
    Byte(u8),
    Fixed(u8, &'a [u8]),
    Var(u8, u8, &'a [u8]),
}

/// Total length of a WP 5.x fixed-length code, both gate bytes included.
fn fixed_len(code: u8) -> usize {
    match code {
        0xC0 => 4,
        0xC1 => 9,
        0xC2 => 11,
        0xC3 | 0xC4 => 3,
        0xC5 => 5,
        0xC6 => 6,
        0xC7 => 7,
        0xC8 => 4,
        0xC9 => 5,
        0xCA => 6,
        0xCB => 7,
        0xCC => 8,
        0xCD => 9,
        0xCE => 10,
        _ => 11,
    }
}

/// Read the code at the start of `s`. A code whose closing gate is wrong is skipped as one byte.
fn read_code(s: &[u8]) -> Option<(Code<'_>, usize)> {
    let &b = s.first()?;
    match b {
        0xC0..=0xCF => {
            let len = fixed_len(b);
            if s.get(len - 1) == Some(&b) {
                return Some((Code::Fixed(b, &s[1..len - 1]), len));
            }
            Some((Code::Byte(0), 1))
        }
        0xD0..=0xFF => {
            // <code> <sub> <u16 size> body <u16 size> <sub> <code>; size counts body + 4.
            if let (Some(&sub), Some(size)) = (s.get(1), word(s, 2)) {
                let end = 4 + usize::from(size);
                // The subcode is not checked at the end: files exist where it differs, and WP reads them.
                if size >= 4 && s.get(end - 1) == Some(&b) && word(s, end - 4) == Some(size) {
                    return Some((Code::Var(b, sub, &s[4..end - 4]), end));
                }
            }
            Some((Code::Byte(0), 1))
        }
        _ => Some((Code::Byte(b), 1)),
    }
}

fn word(s: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*s.get(at)?, *s.get(at + 1)?]))
}

/// The last `N` little-endian words of `s`. WP 5.x stores the old values first, then the new.
fn last_words<const N: usize>(s: &[u8]) -> Option<[u16; N]> {
    let start = s.len().checked_sub(N * 2)?;
    let mut out = [0; N];
    for (i, w) in out.iter_mut().enumerate() {
        *w = word(s, start + i * 2)?;
    }
    Some(out)
}

/// Append a WP 6-8 variable-length function: `body` is flags, prefix IDs, size word and data.
fn put_var(out: &mut Vec<u8>, group: u8, sub: u8, body: &[u8]) {
    let Ok(size) = u16::try_from(body.len() + 7) else {
        return;
    };
    out.extend_from_slice(&[group, sub]);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(&size.to_le_bytes());
    out.push(group);
}

/// Append a function without prefix IDs whose data is all non-deletable.
fn put_nd(out: &mut Vec<u8>, group: u8, sub: u8, nd: &[u8]) {
    let mut body = vec![0];
    body.extend_from_slice(&(nd.len() as u16).to_le_bytes());
    body.extend_from_slice(nd);
    put_var(out, group, sub, &body);
}

/// Append a function whose only content is one prefix ID and non-deletable data.
fn put_pid(out: &mut Vec<u8>, group: u8, sub: u8, flags: u8, pid: u16, nd: &[u8]) {
    let mut body = vec![flags, 1];
    body.extend_from_slice(&pid.to_le_bytes());
    body.extend_from_slice(&(nd.len() as u16).to_le_bytes());
    body.extend_from_slice(nd);
    put_var(out, group, sub, &body);
}

fn put_token(out: &mut Vec<u8>, f: RawVariableFunction) {
    put_var(out, f.group, f.subgroup, &f.body);
}

/// 8.8 fixed point (WP 5.x) to 16.16 (WP 6-8). WP goes by hundredths, so `0x01CD` is 1.80.
fn spacing_16_16(v: u16) -> u32 {
    let hundredths = (u32::from(v) * 100 + 128) / 256;
    // The fraction counts to 65,535: 0.78 is 0xC7AD.
    (hundredths / 100 << 16) + (hundredths % 100 * 65_535 + 50) / 100
}

/// Prefix data of a WP 5.x file.
struct Source<'a> {
    /// First packet of each type.
    packets: BTreeMap<u16, &'a [u8]>,
    fonts: Fonts,
    pictures: Vec<&'a [u8]>,
}

impl<'a> Source<'a> {
    /// Walk the chain of index blocks that starts at offset 16.
    fn parse(file: &'a [u8], doc_start: usize) -> Self {
        let mut packets: BTreeMap<u16, &'a [u8]> = BTreeMap::new();
        let mut pictures = Vec::new();
        let dword =
            |at: usize| Some(u32::from(word(file, at)?) | u32::from(word(file, at + 2)?) << 16);
        let mut pos = 16usize;
        for _ in 0..4096 {
            if pos < 16 || pos + 10 > doc_start.min(file.len()) || word(file, pos) != Some(0xFFFB) {
                break;
            }
            let count = usize::from(word(file, pos + 2).unwrap_or(0));
            for k in 0..count {
                let at = pos + 10 + k * 10;
                let (Some(kind), Some(size), Some(ptr)) =
                    (word(file, at), dword(at + 2), dword(at + 6))
                else {
                    break;
                };
                let data = usize::try_from(ptr).ok().and_then(|p| {
                    let end = p.checked_add(usize::try_from(size).ok()?)?;
                    file.get(p..end)
                });
                if let Some(d) = data.filter(|d| !d.is_empty()) {
                    if kind == 0x08 {
                        pictures = graphics::pictures(file, usize::try_from(ptr).unwrap_or(usize::MAX));
                    }
                    packets.entry(kind).or_insert(d);
                }
            }
            let Some(next) = dword(pos + 6).and_then(|n| usize::try_from(n).ok()) else {
                break;
            };
            if next <= pos {
                break;
            }
            pos = next;
        }
        let packet = |kind: u16| packets.get(&kind).copied().unwrap_or(&[]);
        let fonts = Fonts::parse(packet(0x07), packet(0x0F), packet(0x30));
        Self {
            packets,
            fonts,
            pictures,
        }
    }
}

/// Font size in 1/50 pt of a Font code (`0xD1 0x01`).
fn font_size(body: &[u8]) -> Option<u16> {
    if body.len() >= 31 {
        return word(body, 28).filter(|&s| s != 0);
    }
    // WP 5.0 keeps the height the printer reported; WP takes the next whole point (1/50 point units).
    let size = word(body, 1).filter(|&s| s != 0)?;
    Some(size.div_ceil(50).saturating_mul(50))
}

/// Automatic line height WP's converter assumes: 1/3 WPU per 1/50 point, 2 points more unless
/// the font is a fixed-pitch one.
fn line_height(metrics: &[u8], size: u16) -> u16 {
    let fixed_pitch = metrics.get(11) == Some(&0x40);
    (if fixed_pitch {
        size
    } else {
        size.saturating_add(100)
    }) / 3
}

/// Text up to the first NUL. Names and labels here are ASCII in every corpus file.
fn c_string(s: &[u8]) -> String {
    s.iter()
        .take_while(|&&b| b != 0)
        .filter(|b| (0x20..0x7F).contains(*b))
        .map(|&b| char::from(b))
        .collect()
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

struct TableRow {
    subgroup: u8,
    /// `(row height code, height)`.
    height: (u8, u16),
    /// Two attribute bytes per column: line styles left/right, then top/bottom.
    cells: Vec<[u8; 2]>,
    /// `true` until the row's first cell has been written.
    open: bool,
}

/// The space between the lines of a table and its text. WP 5.x counts it from the inside of the line, and WP 6
/// from the edge of the cell: WP's converter adds the lines, for every row the thickest above and below it, and for a
/// column the thickest at each side in any of its rows.
#[derive(Default)]
struct TableMargins {
    top: u16,
    bottom: u16,
    /// Where the left margin of every column was written, and the thickest lines so far.
    columns: Vec<(usize, [u16; 2])>,
    /// Header rows, which every page repeats, that have not begun yet.
    header_rows: u16,
}

impl TableMargins {
    /// A cell in columns `first..=last` has lines this thick at its left and right.
    fn widen(&mut self, first: usize, last: usize, lines: [u16; 2], out: &mut [u8]) {
        for (col, side) in [(first, 0), (last, 1)] {
            let Some((at, most)) = self.columns.get_mut(col) else { continue };
            let more = lines[side].saturating_sub(most[side]);
            if more == 0 {
                continue;
            }
            most[side] = lines[side];
            if let Some([lo, hi]) = out.get_mut(*at + side * 2..*at + side * 2 + 2) {
                [*lo, *hi] = u16::from_le_bytes([*lo, *hi]).saturating_add(more).to_le_bytes();
            }
        }
    }
}

struct Translator<'a> {
    src: &'a Source<'a>,
    prefix: WpdPrefix,
    styles: BTreeMap<Vec<u8>, u16>,
    borders: BTreeMap<(u8, u16), u16>,
    /// Widths of a single, double, dashed, dotted, thick and extra thick line.
    line_widths: [u16; 6],
    tables: u16,
    depth: u8,
    initial_line: u16,
    /// Formatting after Document Initial Codes, which every WP 6-8 subdocument starts from.
    initial: Format,
    /// The formatting where the last Footnote Options and Endnote Options codes stand, if there are any.
    note_format: [Option<Format>; 2],
    /// Options of footnotes and of endnotes.
    notes: [notes::NoteOptions; 2],
    /// Packet of the initial style.
    initial_style: u16,
    /// System styles by number and codes.
    system_styles: BTreeMap<(u8, Vec<u8>), u16>,
    /// Styles of paragraph numbers by the looks of their levels.
    outlines: Vec<(Vec<u8>, u16)>,
    box_options: [graphics::BoxOptions; 5],
}

/// The formatting a WP 5.x subdocument inherits from the place it is attached to.
#[derive(Clone)]
struct Format {
    size: u16,
    face: u16,
    left: u16,
    right: u16,
    spacing: u16,
    tabs: Vec<u8>,
    /// How often each attribute is on.
    hyphenation: bool,
    attrs: [u8; 16],
}

/// State that belongs to one stream: the document, a header, a note or a style.
struct Stream {
    format: Format,
    /// `0xC4` only counts for attributes that are on, except in the closing half of a style.
    any_off: bool,
    /// The number of the note this is the text of, as its options show it.
    number: Vec<u8>,
    /// Between `0xDB 0x00` and `0xDB 0x03`: the codes of a style, which WP 5.x repeats in the text.
    in_style: bool,
    /// Inside the text made from the definition of a list.
    in_list: bool,
    /// How often the end codes of the style that is ending switch each attribute off.
    ends_style: [u8; 16],
    column_def: Vec<u8>,
    /// Left edge of the first column, and the margin to go back to behind the columns.
    first_column: u16,
    behind_columns: u16,
    in_columns: bool,
    /// Which newspaper column the text is in, counted by the codes that end them.
    column: u8,
    row: Option<TableRow>,
    table: TableMargins,
    /// Top and bottom margin in force.
    top_and_bottom: [u16; 2],
    /// Something was printed on the current page.
    page_used: bool,
    /// Automatic line height of the current font in WPU.
    line: u16,
    /// The line height that is set, 0 for that of the font.
    fixed_line: u16,
    /// Which style half the next `0xDB 0x03` closes.
    style_half: u8,
}

impl Stream {
    fn new(format: &Format, line: u16) -> Self {
        Stream {
            format: format.clone(),
            any_off: false,
            number: Vec::new(),
            in_style: false,
            in_list: false,
            ends_style: [0; 16],
            column_def: Vec::new(),
            first_column: 0,
            behind_columns: 0,
            in_columns: false,
            column: 0,
            row: None,
            table: TableMargins::default(),
            top_and_bottom: [1200; 2],
            page_used: false,
            line,
            fixed_line: 0,
            style_half: 0,
        }
    }
}

/// Translate a decrypted WP 5.x file into a WP 6-8 prefix and document area.
pub(crate) fn translate(file: &[u8], doc_start: usize) -> (WpdPrefix, Vec<u8>) {
    let (prefix, _) = WpdPrefix::minimal_wp81();
    // The initial font packet holds a count, the font's packet number and its size.
    let font = prefix.packets.get(1).and_then(|p| last_words::<2>(&p.data));
    let [face, size] = font.unwrap_or([0, 600]);
    let src = Source::parse(file, doc_start);
    let mut t = Translator {
        src: &src,
        prefix,
        styles: BTreeMap::new(),
        borders: BTreeMap::new(),
        line_widths: [16, 16, 16, 16, 75, 150],
        tables: 0,
        depth: 0,
        initial_line: 233,
        initial: Format {
            size,
            face,
            left: 1200,
            right: 1200,
            spacing: 0x0100,
            tabs: half_inch_tabs(),
            hyphenation: false,
            attrs: [0; 16],
        },
        note_format: [None, None],
        notes: [notes::NoteOptions::of(NoteKind::Footnote), notes::NoteOptions::of(NoteKind::Endnote)],
        initial_style: 0,
        system_styles: BTreeMap::new(),
        outlines: Vec::new(),
        box_options: graphics::default_options(),
    };
    let mut out = Vec::new();
    t.initial_codes(&mut out);
    let mut st = Stream::new(&t.initial, t.initial_line);
    t.stream(file.get(doc_start..).unwrap_or(&[]), &mut st, &mut out);
    (t.prefix, out)
}

/// Translate a decrypted WP 4.2 file, which has no prefix: text mixed with single-byte codes and
/// codes from `0xC0` up that start and end with the same byte.
///
/// Positions are in columns of 1/10 inch and lines of 1/6 inch. Fonts are pitch and printer font
/// numbers that mean nothing without the printer; WP's converter keeps 12 point Courier for them.
pub(crate) fn translate_wp42(s: &[u8]) -> (WpdPrefix, Vec<u8>) {
    let (mut prefix, open_style) = WpdPrefix::minimal_wp81();
    let mut out = encode_document_area(&open_style);
    wp42_codes(s, &mut prefix, None, &mut out);
    (prefix, out)
}

/// The codes of a WP 4.2 text, or of a header or note (`note`) in it.
fn wp42_codes(s: &[u8], prefix: &mut WpdPrefix, part: Option<Option<NoteKind>>, out: &mut Vec<u8>) {
    let col = |c: u8| (u16::from(c) * 120).to_le_bytes();
    let mut i = 0;
    // Superscript and subscript hold for one character.
    let mut one_char = None;
    while let Some(&b) = s.get(i) {
        i += 1;
        if let (0x8D, Some(Some(kind))) = (b, part) {
            note_number(kind, out);
            continue;
        }
        if b < 0xC0 {
            wp42_byte(b, &mut one_char, out);
            continue;
        }
        let len = match b {
            // One letter, which can be the one with the number of the code itself.
            0xE1 if s.get(i + 1) == Some(&b) => Some(1),
            0xD1 | 0xE2 if part.is_none() => wp42_text_end(&s[i..], b),
            _ => s[i..].iter().take(128).position(|&x| x == b),
        };
        let Some(len) = len else {
            continue;
        };
        let body = &s[i..i + len];
        i += len + 1;
        match (b, body) {
            // Margins as the first and the last text column of a letter page.
            (0xC0, &[old_left, old_right, left, right]) => {
                if left != old_left {
                    put_nd(out, 0xD2, 0x00, &col(left));
                }
                if right != old_right {
                    let right = 85u8.saturating_sub(right).saturating_sub(1);
                    put_nd(out, 0xD2, 0x01, &col(right));
                }
            }
            // Header or footer: which one and where, its margins, the text, and the kind again.
            (0xD1, body) if body.len() >= 6 && part.is_none() => {
                let kind = [HeaderFooterKind::HeaderA, HeaderFooterKind::HeaderB, HeaderFooterKind::FooterA, HeaderFooterKind::FooterB]
                    [usize::from(body[0] & 3)];
                let occurrence = match body[0] >> 2 & 7 {
                    1 => HeaderFooterOccurrence::Every,
                    2 => HeaderFooterOccurrence::Odd,
                    3 => HeaderFooterOccurrence::Even,
                    _ => HeaderFooterOccurrence::Discontinue,
                };
                let text = body.get(6..body.len() - 3).unwrap_or(&[]);
                let pid = match occurrence {
                    HeaderFooterOccurrence::Discontinue => None,
                    _ => wp42_part(text, prefix, None),
                };
                if pid.is_some() || occurrence == HeaderFooterOccurrence::Discontinue {
                    put_token(out, RawVariableFunction::header_footer(kind, occurrence, pid));
                }
            }
            (0xE2, body) if body.len() >= 9 && part.is_none() => {
                let kind = if body[0] & 2 != 0 { NoteKind::Endnote } else { NoteKind::Footnote };
                if let Some(pid) = wp42_part(&body[9..], prefix, Some(kind)) {
                    put_note(prefix, kind, pid, out);
                }
            }
            // Date: a format of 30 bytes, filled up with zeros, in the digits of WP 5.
            (0xEB, body) => {
                let end = body.iter().position(|&c| c == 0).unwrap_or(body.len());
                put_date(&body[..end], prefix, out);
            }
            (0xC3, &[_, pos, old]) => put_tab(out, 0x40, col(pos), col(old)),
            (0xC4, &[_, pos, old]) => put_tab(out, 0xD0, col(pos), col(old)),
            // A letter: WP 8.1 writes Latin 1 and the signs of the PC below it.
            (0xE1, &[c]) => {
                let c = match c {
                    0xA0..=0xFF => char::from(c),
                    0x80..=0x9F => crate::exchange::codepage::letter(437, c),
                    0x07 => '\u{2022}',
                    _ => ' ',
                };
                if let Some((set, n)) = crate::wp_charsets::unicode_to_wp_extended_char(c) {
                    out.extend_from_slice(&[0xF0, n, set, 0xF0]);
                } else {
                    out.push(SPACE);
                }
            }
            (0xCC, &[_, pos]) => put_tab(out, 0x30, col(pos), col(pos)),
            // Page length: old and new form lines and half lines of text.
            (0xD0, &[_, _, lines, half_lines]) => {
                let height = u16::from(lines) * 200;
                let bottom = height.saturating_sub(1000 + u16::from(half_lines) * 100);
                put_nd(out, 0xD1, 0x00, &1000u16.to_le_bytes());
                put_nd(out, 0xD1, 0x01, &bottom.to_le_bytes());
                if height >= 1200 {
                    put_token(
                        out,
                        RawVariableFunction::paper_size(10_200, i32::from(height)),
                    );
                }
            }
            // Tab Set: old and new table, a bitmap of 160 columns in front of 32 type bytes.
            (0xF1, body) if body.len() == 104 => {
                let mut nd = vec![0, 0xFF, 0xFF, 0];
                for c in
                    (0..160u8).filter(|&c| body[52 + usize::from(c / 8)] >> (7 - c % 8) & 1 != 0)
                {
                    if nd[3] < 40 {
                        nd[3] += 1;
                        nd.push(0);
                        nd.extend_from_slice(&col(c));
                    }
                }
                put_nd(out, 0xD3, 0x04, &nd);
            }
            _ => {}
        }
    }
}

/// Where the text of a header (`D1`) or note (`E2`) ends. Letters and codes in it can hold the same byte.
fn wp42_text_end(s: &[u8], code: u8) -> Option<usize> {
    let mut i = if code == 0xD1 { 6 } else { 9 };
    while i < 60_000 {
        let b = *s.get(i)?;
        i += match b {
            _ if b == code => return Some(i),
            0xE1 => 3,
            0xC0..=0xFE => s[i + 1..].iter().take(128).position(|&x| x == b).map_or(1, |n| n + 2),
            _ => 1,
        };
    }
    None
}

/// The packet with the text of a WP 4.2 header or note.
fn wp42_part(s: &[u8], prefix: &mut WpdPrefix, note: Option<NoteKind>) -> Option<u16> {
    if prefix.packets.len() >= MAX_PACKETS {
        return None;
    }
    let mut inner = Vec::new();
    wp42_codes(s, prefix, Some(note), &mut inner);
    Some(prefix.append_packet(0x02, 0x08, 1, crate::wpd::prefix::PrefixPacket::make_subdocument_data(&inner)))
}

/// A Date Code with the text it shows today.
fn put_date(format: &[u8], prefix: &mut WpdPrefix, out: &mut Vec<u8>) {
    if prefix.packets.len() >= MAX_PACKETS {
        return;
    }
    let pid = prefix.append_packet(0, 0x65, 1, vec![0]);
    put_pid(out, 0xD4, 0x20, 0x83, pid, &[]);
    for b in date_text(format, today()).bytes() {
        plain_text(b, out);
    }
    put_var(out, 0xD4, 0x21, &[3, 0, 0]);
}

/// The codes of a note whose text is packet `pid`.
fn put_note(prefix: &mut WpdPrefix, kind: NoteKind, pid: u16, out: &mut Vec<u8>) {
    let style = prefix.ensure_note_ref_style(kind);
    put_token(out, RawVariableFunction::note_on_code(kind, pid));
    put_token(out, RawVariableFunction::note_ref_style_on(kind, style));
    note_number(kind, out);
    put_token(out, RawVariableFunction::note_ref_style_off());
    put_token(out, RawVariableFunction::note_off_code(kind));
}

/// One-byte WP 4.2 code, as `cvt` translates it.
fn wp42_byte(b: u8, one_char: &mut Option<u8>, out: &mut Vec<u8>) {
    match b {
        0x02 => page_number(out),
        0x09 => put_tab(out, 0x10, [0, 0], [0, 0]),
        0x0A | 0x8C => out.push(HRT),
        0x0B | 0x20 => out.push(SPACE),
        0x0C => out.push(0xC7),
        0x0D => out.push(SRT),
        0x21..=0x7E => out.push(b),
        0x81 | 0x82 => put_nd(out, 0xD3, 0x05, &[u8::from(b == 0x81)]),
        // End of centred, flush right or aligned text.
        0x83 | 0x84 => out.push(0x88),
        0x8A | 0x8B => put_nd(out, 0xD1, 0x06, &[u8::from(b == 0x8A)]),
        0x8F => out.push(0x89),
        0x90 | 0x92 | 0x94 | 0x96 | 0x9D | 0xB2 => {
            let attr = match b {
                0x90 => 0x0A,
                0x92 => 0x0D,
                0x94 => 0x0E,
                0x96 => 0x11,
                0x9D => 0x0C,
                _ => 0x08,
            };
            out.extend_from_slice(&[0xF2, attr, 0xF2]);
        }
        0x91 | 0x93 | 0x95 | 0x97 | 0x9C | 0xB3 => {
            let attr = match b {
                0x91 => 0x0A,
                0x93 => 0x0D,
                0x95 => 0x0E,
                0x97 => 0x11,
                0x9C => 0x0C,
                _ => 0x08,
            };
            out.extend_from_slice(&[0xF3, attr, 0xF3]);
        }
        0x9A => out.push(0x90),
        // Hyphenation off and on.
        0x9E | 0x9F => put_nd(out, 0xD3, 0x06, &[b & 1]),
        0xA0 => out.push(0x81),
        0xA1..=0xA6 => out.push(b - 0x10),
        0xA9 => out.push(0x84),
        0xAA => out.extend_from_slice(&[0x84, 0xBC]),
        0xAB => out.extend_from_slice(&[0x84, 0xBA]),
        0xAC => out.push(0x82),
        0xAD => out.extend_from_slice(&[0x83, 0xBC]),
        0xAE => out.extend_from_slice(&[0x83, 0xBA]),
        0xBC | 0xBD => {
            let attr = if b == 0xBC { 0x05 } else { 0x06 };
            out.extend_from_slice(&[0xF2, attr, 0xF2]);
            *one_char = Some(attr);
            return;
        }
        _ => return,
    }
    if (0x20..=0x7E).contains(&b) {
        if let Some(attr) = one_char.take() {
            out.extend_from_slice(&[0xF3, attr, 0xF3]);
        }
    }
}

/// Text, bold, italic and line ends of a Macintosh WP 2.x document area. WP 8.1 does not open these files, so
/// there is nothing to compare with; everything else in them is left out.
pub(crate) fn translate_mac_wp2(s: &[u8]) -> (WpdPrefix, Vec<u8>) {
    let (prefix, open_style) = WpdPrefix::minimal_wp81();
    let mut out = encode_document_area(&open_style);
    let mut i = 0;
    while let Some(&b) = s.get(i) {
        let mut len = 1;
        match b {
            0x20 => out.push(SPACE),
            0x21..=0x7E => out.push(b),
            0xC0..=0xCF => {
                if let Some(n) = s[i + 1..].iter().take(32).position(|&x| x == b) {
                    len = n + 2;
                }
                if let (0xC3, &[attr @ 0..=1, on]) = (b, &s[i + 1..i + len.max(2) - 1]) {
                    let gate = if on == 1 { 0xF2 } else { 0xF3 };
                    // Bold is 0 and italic 1 here, 0x0C and 0x08 in WP 5-8.
                    out.extend_from_slice(&[gate, if attr == 0 { 0x0C } else { 0x08 }, gate]);
                }
            }
            // `code sub size ... size sub code`, the size big-endian and counted after itself.
            0xD0..=0xFE => {
                let head = s.get(i + 1..i + 4);
                let size = head.map_or(0, |h| usize::from(u16::from_be_bytes([h[1], h[2]])));
                if size >= 4 && s.get(i + size + 3) == Some(&b) {
                    len = size + 4;
                    // End of line: 2 and 8 are typed by the user, the lower ones are not.
                    match s[i + 1] {
                        0x02 | 0x08 if b == 0xDC => out.push(HRT),
                        0x00 | 0x01 if b == 0xDC => out.push(SRT),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        i += len;
    }
    (prefix, out)
}

impl Translator<'_> {
    /// Document Initial Codes (prefix packet 3). WP 5.x starts fully justified; WP 6-8 does not.
    fn initial_codes(&mut self, out: &mut Vec<u8>) {
        let src = self.src;
        if let Some((font, metrics, size)) = src.fonts.first() {
            self.set_initial_font(&font, metrics, size);
        }
        let mut rest = src.packets.get(&3).copied().unwrap_or(&[]);
        let mut plain = Vec::new();
        let (mut justified, mut has_paper) = (false, false);
        while let Some((code, len)) = read_code(rest) {
            if let (Code::Var(0xD1, 0x01, body), true) = (&code, src.fonts.first().is_none()) {
                if let Some(size) = self.src.fonts.listed_size(body).or_else(|| font_size(body)) {
                    let font = self.src.fonts.of_code(body);
                    self.set_initial_font(&font, body.get(5..23).unwrap_or(&[]), size);
                }
            }
            // Of the single bytes only those for justification, hyphenation and Widow/Orphan.
            if matches!(code, Code::Var(..) | Code::Byte(0x81 | 0x82 | 0x8A | 0x9E | 0x9F)) {
                justified |= matches!(code, Code::Var(0xD0, 0x06, _) | Code::Byte(0x81 | 0x82));
                has_paper |= matches!(code, Code::Var(0xD0, 0x0B, _));
                plain.extend_from_slice(&rest[..len]);
            }
            rest = &rest[len..];
        }
        // WP puts the Document Initial Codes into the initial style, which headers and notes begin with too.
        // Without such codes the full justification of WP 5.x is a code of the text.
        let mut style = Vec::new();
        let has_codes = src.packets.contains_key(&3);
        // The binding offset is a setting of the document in WP 5.x and a code in WP 6-8.
        let offset = self.binding_offset();
        let mut first = Vec::new();
        if offset != 0 && !has_paper {
            let [low, high] = offset.to_le_bytes();
            put_nd(&mut first, 0xD1, 0x0F, &[0, low, high]);
        }
        let mut st = Stream::new(&self.initial, self.initial_line);
        self.stream(&plain, &mut st, &mut style);
        self.initial = st.format;
        self.initial_line = st.line;
        let justification = (!justified).then_some([1]);
        if has_codes {
            style.extend(first);
            if let Some(full) = justification {
                put_nd(&mut style, 0xD3, 0x05, &full);
            }
            first = Vec::new();
        }
        self.initial_style = self.prefix.packets.iter().find(|p| p.packet_type == PACKET_STYLE_DATA).map_or(0, |p| p.id);
        if let Some(packet) = self.prefix.packets.iter_mut().find(|p| p.packet_type == PACKET_STYLE_DATA) {
            // Size of its codes, the mark that WP has not opened it yet, and the codes.
            packet.data[14..18].copy_from_slice(&(style.len() as u32).to_le_bytes());
            packet.data[27..30].copy_from_slice(&[0x22, 0xFF, 0xFF]);
            packet.data.extend(style);
        }
        self.note_options_of_styles();
        self.open_initial_style(out);
        if !has_codes {
            if let Some(full) = justification {
                put_nd(out, 0xD3, 0x05, &full);
            }
            out.extend(first);
        }
    }

    /// WP 5.x keeps the binding offset with the settings of the document.
    fn binding_offset(&self) -> u16 {
        self.src.packets.get(&6).and_then(|d| word(d, 6)).unwrap_or(0)
    }

    fn set_initial_font(&mut self, font: &Font, metrics: &[u8], size: u16) {
        self.initial_line = line_height(metrics, size);
        self.initial.size = size;
        let pid = font.packet(&mut self.prefix);
        self.initial.face = pid;
        if let Some(pkt) = self.prefix.packets.get_mut(1) {
            pkt.data = [1u16, pid, size]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect();
        }
    }

    fn packet(&mut self, flags: u8, kind: u8, data: Vec<u8>) -> Option<u16> {
        (self.prefix.packets.len() < MAX_PACKETS)
            .then(|| self.prefix.append_packet(flags, kind, 1, data))
    }

    /// Translate a nested stream into its own Subdocument packet. In WP 5.x it goes on with the
    /// formatting `at` its place in the text, in WP 6-8 it has to repeat that.
    fn subdocument(&mut self, s: &[u8], at: &Format, part: Part) -> Option<u16> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let (mut inner, mut text) = (Vec::new(), s);
        let mut st = Stream::new(at, self.initial_line);
        st.format.attrs = [0; 16];
        match part {
            Part::Header(sub) => {
                self.open_header_style(sub, &mut inner);
                self.repeat_format(at, None, &mut inner);
            }
            Part::Box { caption } => {
                self.open_box_style(caption, &mut inner);
                self.repeat_format(at, None, &mut inner);
            }
            Part::Other => self.repeat_format(at, None, &mut inner),
            Part::Note(kind) => {
                st.number = self.number_in_note(kind);
                let spacing = self.notes[kind as usize].spacing;
                // WP's converter repeats the formatting of the place of the options code, or the initial one. Of
                // the place of the note it takes the tabs and hyphenation, and how often the attributes are on that were on
                // there (24 documents).
                let mut now = self.note_format[kind as usize].as_ref().unwrap_or(&self.initial).clone();
                for (there, &here) in now.attrs.iter_mut().zip(&at.attrs) {
                    *there = if *there > 0 { here } else { 0 };
                }
                if let Some(behind) = behind_bare_number(s) {
                    // The number and the formatting stand in a system style, without the tabs.
                    let mut format = Vec::new();
                    now.tabs = self.initial.tabs.clone();
                    now.hyphenation = self.initial.hyphenation;
                    self.repeat_format(&now, Some(spacing), &mut format);
                    self.open_note_style(kind, &format, &mut inner);
                    (now.tabs, now.hyphenation) = (at.tabs.clone(), at.hyphenation);
                    if now.hyphenation != self.initial.hyphenation {
                        put_nd(&mut inner, 0xD3, 0x06, &[u8::from(now.hyphenation)]);
                    }
                    if now.tabs != self.initial.tabs {
                        put_nd(&mut inner, 0xD3, 0x04, &now.tabs);
                    }
                    text = behind;
                } else {
                    (now.tabs, now.hyphenation) = (at.tabs.clone(), at.hyphenation);
                    self.open_initial_style(&mut inner);
                    self.repeat_format(&now, Some(spacing), &mut inner);
                }
                st.format = Format { attrs: [0; 16], ..now };
            }
        }
        self.stream(text, &mut st, &mut inner);
        self.depth -= 1;
        self.packet(
            0x02,
            0x08,
            crate::wpd::prefix::PrefixPacket::make_subdocument_data(&inner),
        )
    }

    fn repeat_format(&self, at: &Format, note_spacing: Option<u16>, out: &mut Vec<u8>) {
        let from = &self.initial;
        if at.size != from.size {
            put_token(out, RawVariableFunction::font_size(u32::from(at.size)));
        }
        if at.face != from.face {
            put_token(
                out,
                RawVariableFunction::font_face(at.face, u32::from(at.size)),
            );
        }
        if at.left != from.left {
            put_nd(out, 0xD2, 0x00, &at.left.to_le_bytes());
        }
        if at.right != from.right {
            put_nd(out, 0xD2, 0x01, &at.right.to_le_bytes());
        }
        if at.hyphenation != from.hyphenation {
            put_nd(out, 0xD3, 0x06, &[u8::from(at.hyphenation)]);
        }
        if at.tabs != from.tabs {
            put_nd(out, 0xD3, 0x04, &at.tabs);
        }
        // Not the attributes, and the spacing of notes is that of their options.
        for (attr, &n) in (0u8..).zip(&at.attrs) {
            for _ in 0..n {
                out.extend_from_slice(&[0xF3, attr, 0xF3]);
            }
        }
        if let Some(spacing) = note_spacing {
            put_nd(out, 0xD3, 0x01, &spacing_16_16(spacing).to_le_bytes());
        }
    }

    fn stream(&mut self, s: &[u8], st: &mut Stream, out: &mut Vec<u8>) {
        let mut rest = s;
        let mut late: Option<Code> = None;
        while let Some((code, len)) = read_code(rest) {
            rest = &rest[len..];
            // The first cell of a row belongs to the row code; anything else closes the row. WP puts the code of a
            // header between them in front of the row.
            if st.row.as_ref().is_some_and(|r| r.open)
                && !matches!(code, Code::Var(0xD4 | 0xD5 | 0xDC, ..))
            {
                self.table_cell(st, &[0x13, 0, 1, 1], out);
            }
            match code {
                // Soft page, hard page, hard return at the end of a page.
                Code::Byte(0x0B | 0x0C | 0x8C) => st.page_used = false,
                Code::Byte(0x0A | 0x0D | 0x20..=0x7E) | Code::Fixed(0xC0..=0xC2, _) => {
                    st.page_used = true
                }
                _ => {}
            }
            match code {
                Code::Byte(0x87) if st.column_def.first().is_some_and(|&kind| kind != 0) => {
                    // WP 6-8 has the empty lines between rows of parallel columns as their spacing.
                    if let Some(at) = end_of_columns(rest) {
                        st.column_def[3] = returns_at(&rest[at + 1..]).0;
                    }
                    single_byte(0x87, st, out);
                }
                Code::Byte(0x88 | 0xAF | 0xB0) if st.in_columns && st.column_def[0] != 0 => {
                    let (lines, end) = returns_at(rest);
                    rest = &rest[end..];
                    put_token(out, RawVariableFunction::terminating_hard_column());
                    put_nd(out, 0xD2, 0x02, &[st.column_def[0], 0, 0, lines, 0, 1]);
                    st.in_columns = false;
                    left_margin(st.behind_columns, st, out);
                }
                Code::Byte(0x9B) if std::mem::take(&mut st.in_list) => lists::generated_end(out),
                Code::Byte(b) => {
                    if matches!(b, 0x0B | 0x8C) && st.in_columns {
                        // A column that ended by itself.
                        st.column = (st.column + 1) % st.column_def[5].max(1);
                    }
                    single_byte(b, st, out);
                }
                Code::Fixed(b, body) => fixed(b, body, st, out),
                Code::Var(0xD7, 0x02, body) => st.in_list = self.list_definition(body, rest, out),
                // Conditional End of Page counts from the line behind it in WP 5.x and from its own in WP 6-8.
                Code::Var(0xD9, 0x01, _) => late = Some(code),
                Code::Var(group, sub, body) => self.variable(group, sub, body, st, out),
            }
            if let (Code::Byte(0x0A..=0x0D | 0x8C), Some(Code::Var(group, sub, body))) = (code, late) {
                self.variable(group, sub, body, st, out);
                late = None;
            }
        }
        if st.row.as_ref().is_some_and(|r| r.open) {
            self.table_cell(st, &[0x13, 0, 1, 1], out);
        }
    }

    fn variable(&mut self, group: u8, sub: u8, body: &[u8], st: &mut Stream, out: &mut Vec<u8>) {
        match (group, sub) {
            // ---- Page and line format ----
            (0xD0, 0x00) => {
                if let Some([w]) = last_words(body) {
                    st.fixed_line = w;
                    put_nd(out, 0xD3, 0x00, &w.to_le_bytes());
                }
            }
            (0xD0, 0x01 | 0x05) => {
                if let Some([a0, b0, a, b]) = last_words(body) {
                    let to = if sub == 0x01 { 0xD2 } else { 0xD1 };
                    let mut codes = Vec::new();
                    // The old values in the code can be out of date: text around it was moved or deleted.
                    let now = if sub == 0x01 { [st.format.left, st.format.right] } else { st.top_and_bottom };
                    // WP writes the top and bottom margins both, the sides only if they change.
                    if a != a0 || a != now[0] || sub == 0x05 {
                        put_nd(&mut codes, to, 0x00, &a.to_le_bytes());
                    }
                    if b != b0 || b != now[1] || sub == 0x05 {
                        put_nd(&mut codes, to, 0x01, &b.to_le_bytes());
                    }
                    if sub == 0x01 {
                        (st.format.left, st.format.right) = (a, b);
                    } else {
                        st.top_and_bottom = [a, b];
                    }
                    self.page_code(sub == 0x05, st, &codes, out);
                }
            }
            (0xD0, 0x02) => {
                if let Some([w]) = last_words(body).filter(|&[w]| w != 0) {
                    st.format.spacing = w;
                    put_nd(out, 0xD3, 0x01, &spacing_16_16(w).to_le_bytes());
                }
            }
            (0xD0, 0x03) if body.len() >= 4 => {
                put_nd(out, 0xD3, 0x02, &body[2..3]);
                put_nd(out, 0xD3, 0x03, &body[3..4]);
            }
            (0xD0, 0x04) => {
                if let Some(nd) = tab_set(body) {
                    put_nd(out, 0xD3, 0x04, &nd);
                    st.format.tabs = nd;
                }
            }
            (0xD2, 0x02) => self.outline_definition(body, out),
            // Line numbering: the old settings in 5 bytes, then the new: bit 7 on, bit 6 from the margin, bit 5
            // a new start on each page, the rest the interval; position; first number.
            (0xD3, 0x05) => {
                if let Some(&[how, pos0, pos1, first0, first1]) = body.get(5..10) {
                    let (on, interval) = (how >> 7, how & 0x1F);
                    // WP leaves the code out if it numbers no line.
                    if on == 0 || interval != 0 {
                        let flags = on | (how >> 4 & 2) | u8::from(how & 0x40 == 0) << 2;
                        let [f0, f1] = st.format.face.to_le_bytes();
                        let [s0, s1] = st.format.size.to_le_bytes();
                        put_nd(out, 0xD8, 0x09, &[1, 0, first0, first1]);
                        let mut nd = [0u8; 25];
                        let [n0, n1] = if on == 1 { [first0, first1] } else { [0, 0] };
                        nd[2..13].copy_from_slice(&[1, f0, f1, s0, s1, flags, pos0, pos1, n0, n1, interval]);
                        nd[24] = 100;
                        put_pid(out, 0xD3, 0x12, 0x80, st.format.face, &nd);
                    }
                }
            }
            (0xD9, 0x03) if body.len() >= 2 => put_nd(out, 0xD4, 0x16, &body[1..2]),
            (0xD0, 0x06) if body.len() >= 2 => put_nd(out, 0xD3, 0x05, &body[1..2]),
            (0xD0, 0x07) if body.len() >= 2 => put_nd(out, 0xD1, 0x02, &body[1..2]),
            (0xD0, 0x08) if body.len() >= 4 => {
                if let Some(pos) = PageNumberPosition::from_wpd_code(body[3]) {
                    // The number is printed in the font of this place.
                    let mut code = RawVariableFunction::page_number_pos(pos, u32::from(st.format.size));
                    code.body[2..4].copy_from_slice(&st.format.face.to_le_bytes());
                    code.body[9..11].copy_from_slice(&st.format.face.to_le_bytes());
                    code.body[11..13].copy_from_slice(&st.format.size.to_le_bytes());
                    let mut codes = Vec::new();
                    put_token(&mut codes, code);
                    self.page_code(true, st, &codes, out);
                }
            }
            (0xD0, 0x0B) => {
                // The old form comes first, then the new one, each of them twice. The height stands
                // before the width. An undefined form (size 0) is the standard letter page.
                let form = |at| (word(body, at), word(body, at + 2));
                let (h, w) = match form(95) {
                    (Some(h), Some(w)) if w >= 1200 && h >= 1200 => (h, w),
                    _ => (13_200, 10_200),
                };
                let mut codes = Vec::new();
                // The binding offset counts from the top of a landscape page.
                let [low, high] = self.binding_offset().to_le_bytes();
                put_nd(&mut codes, 0xD1, 0x0F, &[if w > h { 2 } else { 0 }, low, high]);
                put_nd(&mut codes, 0xD1, 0x13, &[0]);
                put_token(&mut codes, RawVariableFunction::paper_size(i32::from(w), i32::from(h)));
                self.page_code(true, st, &codes, out);
            }
            // ---- Font ----
            (0xD1, 0x00) if body.len() >= 6 => put_nd(out, 0xD4, 0x18, &body[3..6]),
            (0xD1, 0x01) => {
                if let Some(size) = self.src.fonts.listed_size(body).or_else(|| font_size(body)) {
                    let pid = self.src.fonts.of_code(body).packet(&mut self.prefix);
                    st.line = line_height(body.get(5..23).unwrap_or(&[]), size);
                    (st.format.size, st.format.face) = (size, pid);
                    put_token(out, RawVariableFunction::font_size(u32::from(size)));
                    put_token(out, RawVariableFunction::font_face(pid, u32::from(size)));
                }
            }
            // ---- Definitions ----
            (0xD2, 0x01) => {
                st.column_def = column_def(body);
                st.first_column = word(body, body.len() / 2 + 1).unwrap_or(0);
            }
            // Footnote and endnote options: the old ones in 78 bytes, then the new ones, which
            // start with the line spacing and the space between notes.
            (0xD2, 0x03 | 0x04) => {
                self.note_format[usize::from(sub - 3)] = Some(st.format.clone());
                self.notes[usize::from(sub - 3)].read(body);
                self.note_options(if sub == 3 { NoteKind::Footnote } else { NoteKind::Endnote }, out);
            }
            (0xD2, 0x0B) => {
                st.table = self.table_def(body, out);
                st.row = None;
            }
            // ---- Set codes ----
            (0xD3, 0x01) if body.len() >= 2 => {
                put_nd(out, 0xD4, 0x02, &[body[1] & 1]);
                put_nd(out, 0xD4, 0x03, &[body[1] >> 1 & 1]);
            }
            (0xD3, 0x04) => {
                if let Some(new) = word(body, 2) {
                    let method = if new & 0x8000 != 0 { 3 } else { 0 };
                    put_nd(out, 0xD9, 0x02, &[0, method]);
                    let [lo, hi] = (new & 0x7FFF).to_le_bytes();
                    put_nd(out, 0xD8, 0x02, &[1, 0, lo, hi]);
                }
            }
            // Advance: bit 0 from the edge of the paper, bit 1 to the side. WP 8.1 leaves one with
            // bit 7 out.
            (0xD3, 0x06) if body.len() >= 5 && body[0] & 0x80 == 0 => {
                let sub = if body[0] & 2 != 0 { 0x04 } else { 0x05 };
                put_nd(out, 0xD4, sub, &[body[0] & 1, body[3], body[4]])
            }
            (0xD3, 0x07) if body.len() >= 3 => put_nd(out, 0xD3, 0x13, &body[2..3]),
            (0xD3, 0x0A) if body.len() >= 4 => put_nd(out, 0xD4, 0x23, &body[body.len() - 4..]),
            (0xD3, 0x11) if body.len() >= 4 => put_nd(out, 0xD4, 0x1C, &body[body.len() - 2..]),
            // ---- Headers, footers, notes ----
            (0xD5, 0x00..=0x03) => {
                let Some(kind) = HeaderFooterKind::from_wpd_subgroup(sub) else {
                    return;
                };
                let occ = match body.get(7) {
                    Some(1) => HeaderFooterOccurrence::Every,
                    Some(2) => HeaderFooterOccurrence::Odd,
                    Some(4) => HeaderFooterOccurrence::Even,
                    _ => HeaderFooterOccurrence::Discontinue,
                };
                let pid = match occ {
                    HeaderFooterOccurrence::Discontinue => None,
                    _ => self.subdocument(body.get(18..).unwrap_or(&[]), &st.format, Part::Header(sub)),
                };
                let mut codes = Vec::new();
                put_token(
                    &mut codes,
                    RawVariableFunction::header_footer(kind, occ, pid),
                );
                self.page_code(true, st, &codes, out);
            }
            (0xD6, 0x00 | 0x01) => {
                let (kind, skip) = if sub == 0 {
                    // One more word for every page the footnote runs on to.
                    (
                        NoteKind::Footnote,
                        15 + 2 * usize::from(body.get(3).copied().unwrap_or(0)),
                    )
                } else {
                    (NoteKind::Endnote, 7)
                };
                let text = body.get(skip..).unwrap_or(&[]);
                let at = st.format.clone();
                if let Some(pid) = self.subdocument(text, &at, Part::Note(kind)) {
                    self.note_reference(kind, pid, out);
                }
            }
            // A number for the next footnote or endnote: the old and the new number of the note before.
            (0xD3, 0x02 | 0x03) => {
                if let Some(last) = word(body, 2) {
                    let [lo, hi] = last.saturating_add(1).to_le_bytes();
                    put_nd(out, 0xD8, 0x07 + sub - 2, &[1, 0, lo, hi]);
                }
            }
            // ---- Marks ----
            (0xD7, 0x00 | 0x01) => {
                // Table of contents level; from 0x20 on, list number.
                match body.first() {
                    Some(&n @ 0..=0x1F) => put_var(out, 0xD4, 0x0A + sub, &[1, 3, 0, n, 0, 0]),
                    Some(&n) => put_var(
                        out,
                        0xD4,
                        0x0C + sub,
                        &[1, 4, 0, n.wrapping_add(0x11), 0, 0, 0],
                    ),
                    None => {}
                }
            }
            (0xD7, 0x03) => {
                let mut parts = body.split(|&b| b == 0).map(c_string);
                let mut data = vec![0, 0];
                data.extend(utf16z(&parts.next().unwrap_or_default()));
                data.extend(utf16z(&parts.next().unwrap_or_default()));
                if let Some(pid) = self.packet(0, 0x0E, data) {
                    put_pid(out, 0xD4, 0x06, 0x80, pid, &[]);
                }
            }
            (0xD7, 0x08) => {
                if let Some(pid) = self.packet(0, 0x0F, utf16z(&c_string(body))) {
                    put_pid(out, 0xD4, 0x08, 0x80, pid, &[]);
                }
            }
            // Cross-reference: kind, target name, text. Only kind 1 (paragraph number) was seen.
            (0xD7, 0x07) if !body.is_empty() => {
                let mut parts = body[1..].splitn(3, |&b| b == 0);
                let name = utf16z(&c_string(parts.next().unwrap_or(&[])));
                let seen = body[0] == 1;
                if seen {
                    let mut data = vec![3];
                    data.extend_from_slice(&(name.len() as u16).to_le_bytes());
                    data.extend_from_slice(&name);
                    put_var(out, 0xD5, 0x0C, &data);
                }
                for &b in parts.next().unwrap_or(&[]) {
                    plain_text(b, out);
                }
                if seen {
                    put_var(out, 0xD5, 0x0D, &[3, 0, 0]);
                }
            }
            // ---- Display ----
            (0xD8, 0x00) => self.date(body, out),
            (0xD8, 0x03) => {
                for code in [0x40, 0x41] {
                    put_var(out, 0xD4, code, &[3, 0, 0]);
                }
            }
            // Page number style: the old and the new text of 30 letters, in which 2 is the number.
            (0xD3, 0x12) if body.len() >= 60 => {
                let text = body[30..60].iter().take_while(|&&c| c != 0);
                let units = text.map(|&c| if c == 2 { 0xF920 } else { u16::from(c) }).chain([0]);
                if let Some(pid) = self.packet(0, 0x62, units.flat_map(u16::to_le_bytes).collect()) {
                    let mut code = Vec::new();
                    put_pid(&mut code, 0xD1, 0x18, 0x80, pid, &[]);
                    self.page_code(true, st, &code, out);
                }
            }
            (0xD8, 0x01) if body.len() >= 5 => {
                let level = body[0] & 0x7F;
                put_var(out, 0xD4, 0x32, &[3, 4, 0, 0, 0, level, body[0] >> 7]);
                for &b in body.get(17..).unwrap_or(&[]) {
                    plain_text(b, out);
                }
                put_var(out, 0xD4, 0x33, &[3, 0, 0]);
            }
            // ---- Miscellaneous ----
            (0xD9, 0x01) if !body.is_empty() => put_nd(out, 0xD4, 0x1F, &body[..1]),
            (0xD9, 0x02) => {
                let plain = self.initial.clone();
                if let Some(pid) = self.subdocument(body.get(3..).unwrap_or(&[]), &plain, Part::Other) {
                    if self.prefix.packets.len() < MAX_PACKETS {
                        let pid = self.prefix.add_comment_ref_packet(pid);
                        put_pid(out, 0xD4, 0x1D, 0x80, pid, &[]);
                    }
                }
            }
            (0xD9, 0x05) => {
                // Leading added after a hard return, which WP 6-8 has as paragraph spacing.
                if let Some([extra]) = last_words(body) {
                    let line = u32::from(if st.fixed_line > 0 { st.fixed_line } else { st.line }.max(16));
                    let ratio = (u32::from(extra) * 65_536 + line / 2) / line;
                    put_nd(out, 0xD3, 0x07, &[0, 0]);
                    put_nd(
                        out,
                        0xD3,
                        0x0A,
                        &(65_536 + ratio.min(9 << 16)).to_le_bytes(),
                    );
                }
            }
            // ---- Graphics ----
            (0xD2, 0x05..=0x09) => self.box_options(sub, body),
            // Widths of the line styles: 26 old bytes and 26 new, a width and a shade for each of six styles.
            (0xD2, 0x11) => {
                for (i, width) in self.line_widths.iter_mut().enumerate() {
                    *width = word(body, 27 + 3 * i).filter(|&w| w != 0).unwrap_or(*width);
                }
            }
            (0xDA, _) => self.graphics(sub, body, st, out),
            // ---- Styles ----
            (0xDB, 0x00..=0x02) => {
                st.style_half = sub;
                let (at, name_at) = if sub == 1 { (15, 18) } else { (9, 12) };
                let pid = self.style(body.get(at).copied(), body.get(name_at..).unwrap_or(&[]));
                let number = body.get(at).copied();
                if sub == 0 {
                    st.in_style = true;
                    for (n, more) in st.format.attrs.iter_mut().zip(self.style_attributes(number, true)) {
                        *n = n.saturating_add(more);
                    }
                } else if sub == 1 {
                    st.ends_style = self.style_attributes(number, false);
                }
                let [p0, p1] = pid.to_le_bytes();
                match sub {
                    0 => put_var(out, 0xDD, 0x00, &[0x82, 1, p0, p1, 3, 0, 0, 0, 0xFF]),
                    1 => put_var(out, 0xDD, 0x02, &[0x82, 1, p0, p1, 3, 0, 0, 0, 0xFF]),
                    _ => put_var(out, 0xDD, 0x0A, &[0x83, 1, p0, p1, 3, 0, 0, 0, 0xFF]),
                }
            }
            (0xDB, 0x03) => {
                let sub = [0x01, 0x03, 0x0B][usize::from(st.style_half.min(2))];
                put_var(out, 0xDD, sub, &[3, 0, 0]);
                st.in_style = false;
                for (n, less) in st.format.attrs.iter_mut().zip(std::mem::take(&mut st.ends_style)) {
                    *n = n.saturating_sub(less);
                }
            }
            // ---- Tables ----
            (0xDC, 0x01) | (0xDD, 0x01 | 0x03) => {
                let sub = if (group, sub) == (0xDD, 0x03) {
                    0x10
                } else {
                    0x0B
                };
                let mut row = table_row(sub, body);
                if st.table.header_rows > 0 {
                    st.table.header_rows -= 1;
                    row.height.0 |= 4;
                }
                st.row = Some(row);
            }
            (0xDC, 0x00) => self.table_cell(st, body, out),
            (0xDC, 0x02) => {
                st.row = None;
                put_token(out, RawVariableFunction::table_off());
            }
            _ => {}
        }
    }

    /// A page format code after the first text of a page waits for the next page. WP 6-8 says
    /// so with Delay Codes, which hold the waiting codes in a packet.
    fn page_code(&mut self, waits: bool, st: &Stream, codes: &[u8], out: &mut Vec<u8>) {
        if waits && st.page_used && self.depth == 0 && !codes.is_empty() {
            let data = crate::wpd::PrefixPacket::make_subdocument_data(codes);
            if let Some(pid) = self.packet(0x02, 0x08, data) {
                put_pid(out, 0xD1, 0x15, 0x80, pid, &[0, 0, 1, 0]);
            }
        } else {
            out.extend_from_slice(codes);
        }
    }

    /// Date Code: a format string whose digits stand for the parts of today's date.
    fn date(&mut self, format: &[u8], out: &mut Vec<u8>) {
        put_date(format, &mut self.prefix, out);
    }

    /// Footnote and endnote options in the definitions of the styles. WP's converter reads these after the
    /// initial codes and then takes them for those of the document, without writing what changed.
    fn note_options_of_styles(&mut self) {
        let src = self.src;
        for (_, def) in src.packets.range(0x100..0x200) {
            let size = |at: usize| usize::from(word(def, at).unwrap_or(0));
            let mut rest = def.get(88..88 + size(78) + size(82)).unwrap_or(&[]);
            while let Some((code, len)) = read_code(rest) {
                rest = &rest[len..];
                if let Code::Var(0xD2, sub @ (0x03 | 0x04), body) = code {
                    let options = &mut self.notes[usize::from(sub - 3)];
                    options.read(body);
                    options.leave_out_changes();
                }
            }
        }
    }

    /// How often the start codes of style `number` switch each attribute on, or its end codes off. WP
    /// counts these, and not the codes in the text that repeat them, which leave out what was on already.
    fn style_attributes(&self, number: Option<u8>, start: bool) -> [u8; 16] {
        let mut counts = [0u8; 16];
        let def = self.src.packets.get(&(0x100 | u16::from(number.unwrap_or(0)))).copied().unwrap_or(&[]);
        let size = |at: usize| usize::from(word(def, at).unwrap_or(0));
        let range = if start { 88..88 + size(78) } else { 88 + size(78)..88 + size(78) + size(82) };
        let mut rest = def.get(range).unwrap_or(&[]);
        let gate = if start { 0xC3 } else { 0xC4 };
        while let Some((code, len)) = read_code(rest) {
            rest = &rest[len..];
            if let Code::Fixed(b, &[attr]) = code {
                if b == gate && attr < 16 {
                    counts[usize::from(attr)] = counts[usize::from(attr)].saturating_add(1);
                }
            }
        }
        counts
    }

    /// Prefix ID of the WP 6-8 style for a WP 5.x style, by the number and name its code gives.
    fn style(&mut self, number: Option<u8>, raw_name: &[u8]) -> u16 {
        let name = c_string(raw_name);
        let mut key = vec![number.unwrap_or(0)];
        key.extend_from_slice(name.as_bytes());
        if let Some(&pid) = self.styles.get(&key) {
            return pid;
        }
        if self.prefix.packets.len() + 1 >= MAX_PACKETS {
            return 0;
        }
        // Style packet: name[20], type name, description, number, on/off sizes, codes at 88.
        let def = self
            .src
            .packets
            .get(&(0x100 | u16::from(key[0])))
            .copied()
            .unwrap_or(&[]);
        let part = |at: usize, len_at: usize| {
            let len = usize::from(word(def, len_at).unwrap_or(0));
            (def.get(at..at + len).unwrap_or(&[]), at + len)
        };
        let (on, off_at) = part(88, 78);
        let (off, _) = part(off_at, 82);
        let (mut on_codes, mut off_codes) = (Vec::new(), Vec::new());
        if self.depth < MAX_DEPTH {
            self.depth += 1;
            self.stream(
                on,
                &mut Stream::new(&self.initial, self.initial_line),
                &mut on_codes,
            );
            let mut st = Stream::new(&self.initial, self.initial_line);
            st.any_off = true;
            self.stream(off, &mut st, &mut off_codes);
            self.depth -= 1;
        }
        let decode = |b: &[u8]| crate::wpd::decode_document_area(b).unwrap_or_default();
        let shown = if name.is_empty() {
            format!("Style {}", key[0])
        } else {
            name
        };
        let (pid, _) = self.prefix.add_style_data_packet(
            &shown,
            StyleKind::Character,
            &[],
            &decode(&on_codes),
            &decode(&off_codes),
            &[],
        );
        // The end of the style brings back what was in force before it.
        if let Some(packet) = self.prefix.packets.iter_mut().find(|p| p.id == pid) {
            packet.data[27] = 0;
        }
        self.styles.insert(key, pid);
        pid
    }

    /// Thickness of a WP 5.x line style as `border` writes it.
    fn line_thickness(&self, line: u8) -> u16 {
        match line {
            0 => 0,
            2 => 48,
            _ => self.line_widths.get(usize::from(line) - 1).copied().unwrap_or(16),
        }
    }

    /// Border packet for a WP 5.x line style: 1 single, 2 double, 3 dashed, 4 dotted, ...
    fn border(&mut self, line: u8) -> u16 {
        let width = self.line_thickness(line);
        if let Some(&pid) = self.borders.get(&(line, width)) {
            return pid;
        }
        let data: &[u8] = match line {
            0 => return 0,
            2 => &[
                0, 0, 0x26, 0, 4, 0, 0, 0, 0xFF, 0xFF, 0x1E, 0, 0, 0x30, 0, 2, 0x0B, 0, 0, 0x10, 0,
                0x10, 0, 0, 0, 0, 0x64, 0, 0, 0x0B, 0, 0, 0x10, 0, 0, 0, 0, 0, 0, 0x64, 0, 0,
            ],
            _ => &[
                0, 0, 0x19, 0, 4, 0, 0, 0, 0, 0, 0x11, 0, 0, 0x10, 0, 1, 0x0B, 0, 0, 0x10, 0, 0, 0,
                0, 0, 0, 0x64, 0, 0,
            ],
        };
        let mut data = data.to_vec();
        if line != 2 {
            // WP's own thick and extra thick lines have a number, and the width stands twice.
            let id = match line { 5 => -4i16, 6 => -5, _ => 0 };
            data[8..10].copy_from_slice(&id.to_le_bytes());
            data[13..15].copy_from_slice(&width.to_le_bytes());
            data[19..21].copy_from_slice(&width.to_le_bytes());
        }
        let pid = self
            .packet(0x09, PACKET_BORDER_STYLE, data)
            .unwrap_or(0);
        self.borders.insert((line, width), pid);
        pid
    }

    /// Table Definition: two 24-byte headers with column arrays, the second one current.
    fn table_def(&mut self, body: &[u8], out: &mut Vec<u8>) -> TableMargins {
        let mut margins = TableMargins::default();
        let first = usize::from(word(body, 2).unwrap_or(0));
        let Some(def) = body.get(24 + first * 5..) else {
            return margins;
        };
        let cols = usize::from(word(def, 2).unwrap_or(0));
        if cols == 0 || cols > 32 || def.len() < 24 + cols * 5 {
            return margins;
        }
        // WP numbers tables (`0x66`) and names them (`0x61`, total length then "Table_A").
        let index = self.tables;
        self.tables = self.tables.saturating_add(1);
        let label = utf16z(&format!("Table_{}", table_letters(index)));
        let mut name = (label.len() as u32 + 4).to_le_bytes().to_vec();
        name.extend(label);
        let (Some(number), Some(name)) = (
            self.packet(0, 0x66, index.to_le_bytes().to_vec()),
            self.packet(0, 0x61, name),
        ) else {
            return margins;
        };
        let mut head = vec![0x83, 4];
        for pid in [number, 0, 0, name] {
            head.extend_from_slice(&pid.to_le_bytes());
        }
        head.extend_from_slice(&[
            12, 0, 0, def[0], def[22], def[23], 0, 0, 0, 0x64, 2, 0, 0, 0,
        ]);
        put_var(out, 0xD4, 0x2A, &head);
        for c in 0..cols {
            let w = 24 + c * 2;
            let mut nd = [0u8; 17];
            nd[1..3].copy_from_slice(&def[w..w + 2]);
            nd[3..7].copy_from_slice(&def[8..12]);
            nd[12] = def[24 + cols * 4 + c];
            // Group, subgroup, size, flags and size of the data come first.
            margins.columns.push((out.len() + 7 + 3, [0; 2]));
            put_nd(out, 0xD4, 0x2C, &nd);
        }
        put_var(out, 0xD4, 0x2B, &[3, 0, 0]);
        margins.header_rows = word(def, 16).unwrap_or(0);
        (margins.top, margins.bottom) = (word(def, 12).unwrap_or(0), word(def, 14).unwrap_or(0));
        margins
    }

    fn table_cell(&mut self, st: &mut Stream, body: &[u8], out: &mut Vec<u8>) {
        let Some(row) = st.row.as_mut() else {
            return;
        };
        let first = std::mem::replace(&mut row.open, false);
        let col = usize::from(body.get(1).copied().unwrap_or(0));
        let attr = row.cells.get(col).copied().unwrap_or([0, 0]);
        let (subgroup, height) = (row.subgroup, row.height);
        let most = |side: usize| row.cells.iter().map(|c| self.line_thickness(c[side] & 7)).max().unwrap_or(0);
        let edges = [st.table.top.saturating_add(most(0)), st.table.bottom.saturating_add(most(1))];
        let flags = body.first().copied().unwrap_or(0);
        let (cs, rs) = match body.get(2..4) {
            Some(&[c, r]) => (c, r),
            _ => (1, 1),
        };
        let sides = attr.map(|a| self.line_thickness(a >> 3 & 7));
        st.table.widen(col, col + usize::from(cs.max(1)) - 1, sides, out);
        let mut nd = vec![0, 0];
        if first {
            let [h0, h1] = height.1.to_le_bytes();
            nd.extend_from_slice(&[0x80, height.0, h0, h1, 0x80]);
            let [t0, t1] = edges[0].to_le_bytes();
            let [b0, b1] = edges[1].to_le_bytes();
            nd.extend_from_slice(&[0x82, t0, t1, 0x82, 0x83, b0, b1, 0x83]);
        }
        let just = body.get(9).copied().unwrap_or(0) & 7;
        nd.extend_from_slice(&[
            0x84,
            flags & 0x0F | (flags & 0x10) << 2,
            just,
            0,
            0,
            0,
            0,
            0,
            0x84,
        ]);
        if cs > 1 || rs > 1 {
            nd.extend_from_slice(&[0x85, cs, rs, 0x85]);
        }
        let mut lines = vec![attr[0] & 7, attr[0] >> 3 & 7, attr[1] & 7, attr[1] >> 3 & 7];
        while lines.last() == Some(&0) {
            lines.pop();
        }
        let mut f = vec![if lines.is_empty() { 0 } else { 0x80 }];
        if !lines.is_empty() {
            f.push(lines.len() as u8);
            for l in lines {
                f.extend_from_slice(&self.border(l).to_le_bytes());
            }
        }
        f.extend_from_slice(&(nd.len() as u16).to_le_bytes());
        f.extend_from_slice(&nd);
        put_var(out, 0xD0, if first { subgroup } else { 0x0A }, &f);
    }
}

/// `[Superscript On] number [Superscript Off]` as WP displays a note number.
fn note_number(kind: NoteKind, out: &mut Vec<u8>) {
    let num = kind.inline_number();
    out.extend_from_slice(&[0xF2, 5, 0xF2]);
    put_token(out, RawVariableFunction::inline_number_on_code(num));
    put_token(out, RawVariableFunction::inline_number_off_code(num));
    out.extend_from_slice(&[0xF3, 5, 0xF3]);
}

/// Page number display.
fn page_number(out: &mut Vec<u8>) {
    put_var(out, 0xDA, 0x04, &[3, 1, 0, 0]);
    put_var(out, 0xDA, 0x05, &[3, 0, 0]);
}

/// The day that Date codes of imported WP 4.2/5.x files show, as a day number counted from
/// 1970-01-01; `i64::MIN` for today.
static IMPORT_DAY: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(i64::MIN);

/// Let Date codes of files imported from now on show this date in place of today's, so that
/// a conversion gives the same file on every day (`wp-cli convert --fixed-date`). `None`
/// brings today back.
pub fn set_import_date(date: Option<(i64, u8, u8)>) {
    let day = date.map_or(i64::MIN, |(year, month, day)| {
        // Day number of a Gregorian date, the inverse of `civil_date`.
        let (m, y) = if month > 2 { (i64::from(month) - 3, year) } else { (i64::from(month) + 9, year - 1) };
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let doy = (153 * m + 2) / 5 + i64::from(day) - 1;
        era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
    });
    IMPORT_DAY.store(day, std::sync::atomic::Ordering::Relaxed);
}

/// `(year, month, day, weekday)` in UTC; Sunday is 0.
fn today() -> (i64, usize, i64, usize) {
    let fixed = IMPORT_DAY.load(std::sync::atomic::Ordering::Relaxed);
    if fixed != i64::MIN {
        return civil_date(fixed);
    }
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| (d.as_secs() / 86_400) as i64);
    civil_date(days)
}

/// Gregorian date of a day number counted from 1970-01-01.
pub(crate) fn civil_date(days: i64) -> (i64, usize, i64, usize) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let weekday = (days + 4).rem_euclid(7);
    (
        year,
        month as usize,
        doy - (153 * mp + 2) / 5 + 1,
        weekday as usize,
    )
}

/// WP 5.x date format: 1 day, 2 month, 3 month name, 4 year, 5 two-digit year, 6 weekday name;
/// `%` before a number pads it to two digits.
fn date_text(format: &[u8], (year, month, day, weekday): (i64, usize, i64, usize)) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const DAYS: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    let mut out = String::new();
    let mut pad = false;
    for &b in format.iter().take_while(|&&b| b != 0) {
        let width = if pad { 2 } else { 1 };
        match b {
            b'%' | b'$' => {
                pad = true;
                continue;
            }
            b'1' => out += &format!("{day:0width$}"),
            b'2' => out += &format!("{month:0width$}"),
            b'3' => out += MONTHS[month - 1],
            b'4' => out += &year.to_string(),
            b'5' => out += &format!("{:02}", year % 100),
            b'6' => out += DAYS[weekday],
            0x20..=0x7E => out.push(char::from(b)),
            _ => {}
        }
        pad = false;
    }
    out
}

fn plain_text(b: u8, out: &mut Vec<u8>) {
    match b {
        0x20 => out.push(SPACE),
        0x21..=0x7E => out.push(b),
        _ => {}
    }
}

fn single_byte(b: u8, st: &mut Stream, out: &mut Vec<u8>) {
    match b {
        0x21..=0x7E => out.push(b),
        0x20 | 0x0B => out.push(SPACE),
        0x0A | 0x8C => out.push(HRT),
        0x0D => out.push(SRT),
        0x02 => page_number(out),
        // The code that ends the last newspaper column ends the page.
        0x0C if st.in_columns && (st.column_def[0] != 0 || st.column + 1 < st.column_def[5]) => {
            st.column += 1;
            put_token(out, RawVariableFunction::hard_column());
        }
        0x0C if st.in_columns => {
            st.column = 0;
            out.push(0xC7);
        }
        0x0C => out.push(0xC7),
        0x81 | 0x82 => put_nd(out, 0xD3, 0x05, &[u8::from(b == 0x81)]),
        0x83 => out.push(0x88),
        0x86 => put_nd(out, 0xD1, 0x04, &[1]),
        0x87 => {
            if !st.column_def.is_empty() {
                // In WP 6-8 columns begin at the left margin.
                st.behind_columns = st.format.left;
                left_margin(st.first_column, st, out);
                put_nd(out, 0xD2, 0x02, &st.column_def);
                st.in_columns = true;
                st.column = 0;
            }
        }
        0x88 | 0xAF | 0xB0 => {
            // Newspaper columns (type 0) simply stop; parallel ones first end their last column.
            let kind = st.column_def.first().copied().unwrap_or(0);
            let were_on = std::mem::take(&mut st.in_columns);
            if were_on && kind != 0 {
                put_token(out, RawVariableFunction::terminating_hard_column());
            }
            put_nd(out, 0xD2, 0x02, &[kind, 0, 0, 0, 0, 1]);
            if were_on {
                left_margin(st.behind_columns, st, out);
            }
        }
        0x8A => put_nd(out, 0xD1, 0x06, &[1]),
        // Note number inside a footnote or endnote.
        0x8D => out.extend_from_slice(&st.number),
        0x90 => out.push(0xBC),
        0x92 => out.push(0xB4),
        0x93 => out.push(0x86),
        0x99 => out.push(0x87),
        0x94 => out.extend_from_slice(&[0x86, 0xBC]),
        0x9A => out.push(0x90),
        // Hyphenation off and on.
        0x9E | 0x9F => {
            st.format.hyphenation = b == 0x9F;
            put_nd(out, 0xD3, 0x06, &[b & 1]);
        }
        0xA0 => out.push(0x81),
        0xA9 => out.push(0x84),
        0xAA => out.extend_from_slice(&[0x84, 0xBC]),
        0xAB => out.extend_from_slice(&[0x84, 0xBA]),
        0xAC => out.push(0x82),
        0xAD => out.extend_from_slice(&[0x83, 0xBC]),
        _ => {}
    }
}

/// Characters WP 6 moved: (set, first, last, new set, new first).
#[rustfmt::skip]
const MOVED_CHARACTERS: [(u8, u8, u8, u8, u8); 102] = [
    (1, 24, 24, 1, 239), (2, 1, 1, 2, 32), (2, 2, 2, 2, 27), (2, 3, 3, 2, 26), (2, 4, 4, 2, 5),
    (2, 5, 5, 2, 28), (2, 6, 6, 2, 47), (2, 7, 7, 2, 46), (2, 8, 8, 1, 24), (2, 9, 9, 2, 13),
    (2, 10, 10, 2, 48), (2, 11, 12, 2, 2), (2, 13, 13, 2, 6), (2, 14, 15, 2, 49),
    (2, 16, 17, 2, 38), (2, 18, 18, 2, 52), (2, 19, 19, 2, 51), (2, 20, 20, 2, 22),
    (2, 21, 21, 2, 4), (2, 22, 22, 2, 8), (2, 23, 23, 2, 7), (2, 24, 24, 2, 45), (2, 25, 25, 2, 9),
    (2, 26, 27, 2, 0), (5, 1, 1, 5, 169), (5, 2, 2, 5, 168), (5, 3, 3, 5, 171), (5, 21, 21, 5, 43),
    (5, 23, 23, 5, 51), (5, 30, 30, 5, 37), (5, 33, 33, 5, 21), (5, 34, 34, 5, 23),
    (8, 52, 52, 8, 53), (8, 53, 53, 8, 55), (8, 54, 54, 8, 57), (8, 55, 55, 8, 59),
    (8, 56, 56, 8, 61), (8, 57, 57, 8, 63), (8, 58, 58, 8, 65), (8, 59, 59, 8, 67),
    (8, 60, 65, 8, 69), (8, 66, 70, 8, 76), (8, 71, 100, 8, 83), (8, 101, 107, 8, 114),
    (8, 108, 114, 8, 122), (8, 115, 134, 8, 130), (8, 135, 141, 8, 151), (8, 142, 161, 8, 159),
    (8, 162, 185, 8, 181), (8, 186, 192, 8, 206), (8, 193, 193, 8, 214), (8, 194, 195, 8, 81),
    (8, 196, 199, 8, 215), (8, 200, 200, 8, 52), (8, 201, 201, 8, 54), (8, 202, 202, 8, 56),
    (8, 203, 203, 8, 58), (8, 204, 204, 8, 62), (8, 205, 205, 8, 64), (8, 206, 206, 8, 68),
    (8, 207, 207, 8, 60), (8, 208, 208, 8, 66), (8, 209, 209, 8, 179), (9, 52, 84, 9, 53),
    (9, 85, 93, 9, 87), (9, 94, 107, 9, 97), (9, 108, 114, 9, 112), (9, 115, 115, 9, 86),
    (9, 116, 116, 9, 111), (9, 117, 117, 9, 52), (9, 118, 118, 9, 96), (9, 119, 251, 9, 123),
    (10, 66, 67, 10, 70), (10, 68, 69, 10, 74), (10, 70, 71, 10, 68), (10, 72, 73, 10, 78),
    (10, 74, 75, 10, 82), (10, 76, 79, 10, 88), (10, 80, 81, 10, 94), (10, 82, 83, 10, 104),
    (10, 84, 85, 10, 108), (10, 86, 87, 10, 114), (10, 88, 89, 10, 96), (10, 90, 91, 10, 116),
    (10, 92, 93, 10, 134), (10, 94, 95, 10, 142), (10, 96, 99, 10, 152), (10, 100, 101, 10, 146),
    (10, 102, 103, 10, 84), (10, 104, 105, 10, 140), (10, 106, 107, 10, 92),
    (10, 108, 109, 10, 144), (10, 110, 113, 10, 156), (10, 114, 115, 10, 162),
    (10, 116, 149, 10, 168), (13, 37, 40, 13, 38), (13, 41, 154, 13, 47), (13, 155, 170, 13, 163),
    (13, 171, 171, 13, 37), (13, 172, 186, 13, 181), (13, 187, 188, 13, 179),
    (13, 189, 193, 13, 42),
];

/// Character number in WP 6-8 of a WP 5.x character.
fn wp6_character(set: u8, ch: u8) -> (u8, u8) {
    MOVED_CHARACTERS
        .iter()
        .find(|&&(s, first, last, ..)| s == set && (first..=last).contains(&ch))
        .map_or((set, ch), |&(_, first, _, to, at)| (to, at + (ch - first)))
}

/// The place of a WP 6-8 character in WP 5.x.
pub(crate) fn wp5_character(set: u8, ch: u8) -> (u8, u8) {
    MOVED_CHARACTERS
        .iter()
        .find(|&&(_, first, last, to, at)| to == set && (at..=at + (last - first)).contains(&ch))
        .map_or((set, ch), |&(s, first, _, _, at)| (s, first + (ch - at)))
}

/// Tab class of a WP 5.x tab: the upper bits say which kind, 0x10 adds dot leaders.
fn tab_subgroup(flags: u8) -> u8 {
    let dots = flags >> 3 & 2;
    let both = dots | flags >> 1 & 1;
    match (flags >> 5, flags & 8 != 0) {
        (0, false) => 0x10 | both,
        (2, false) => 0xD0 | both,
        (2, true) => 0x90 | both,
        (3, _) => 0x80 | dots,
        (4, false) => dots,
        (6, false) => 0x48 | both,
        (6, true) => 0x50 | both,
        (7, false) => 0x40 | dots,
        _ => both,
    }
}

fn fixed(b: u8, body: &[u8], st: &mut Stream, out: &mut Vec<u8>) {
    match (b, body) {
        (0xC0, &[ch, set]) => match (set, ch) {
            (0, 0x21..=0x7E) => out.push(ch),
            (0, 0x20) => out.push(SPACE),
            _ => {
                let (set, ch) = wp6_character(set, ch);
                out.extend_from_slice(&[0xF0, ch, set, 0xF0]);
            }
        },
        (0xC1, &[flags, old0, old1, pos0, pos1, ..]) => {
            let sub = tab_subgroup(flags);
            put_tab(out, sub, [pos0, pos1], [old0, old1]);
        }
        (0xC2, &[flags, _, _, old0, old1, pos0, pos1, ..]) => {
            let sub = if flags & 1 != 0 { 0x38 } else { 0x30 };
            put_tab(out, sub, [pos0, pos1], [old0, old1]);
        }
        (0xC3, &[attr]) if attr < 16 => {
            if !st.in_style {
                let n = &mut st.format.attrs[usize::from(attr)];
                *n = n.saturating_add(1);
            }
            out.extend_from_slice(&[0xF2, attr, 0xF2]);
        }
        (0xC4, &[attr]) if attr < 16 => {
            let n = &mut st.format.attrs[usize::from(attr)];
            // One Off ends the attribute here; WP 6 counts, and needs an Off for every On.
            for _ in 0..(*n).max(u8::from(st.any_off)) {
                out.extend_from_slice(&[0xF3, attr, 0xF3]);
            }
            *n = 0;
        }
        // Block Protect.
        (0xC5, &[off, ..]) => {
            put_var(
                out,
                0xD4,
                if off == 0 { 0x26 } else { 0x27 },
                &[1, 2, 0, 0, 0],
            );
        }
        _ => {}
    }
}

/// Tab-class function `0xE0`, all of whose data is deletable: position, alignment characters.
fn put_tab(out: &mut Vec<u8>, sub: u8, pos: [u8; 2], old: [u8; 2]) {
    let body = [0, 0, 0, pos[0], pos[1], 0x2E, 0, 0x2E, 0, 1, old[0], old[1]];
    put_var(out, 0xE0, sub, &body);
}

/// Tab Set: the old tabs, then the new ones (40 positions and 40 four-bit types each). WP 5.1
/// adds the old and new left margins that relative tabs count from.
fn tab_set(body: &[u8]) -> Option<Vec<u8>> {
    if body.len() < 200 {
        return None;
    }
    let base = if body.len() >= 204 {
        word(body, 202)
    } else {
        None
    }
    .unwrap_or(0xFFFF);
    let mut nd = vec![u8::from(base != 0xFFFF)];
    nd.extend_from_slice(&base.to_le_bytes());
    nd.push(0);
    let mut count = 0;
    for i in 0..40 {
        let pos = [body[100 + i * 2], body[101 + i * 2]];
        if pos == [0xFF, 0xFF] {
            break;
        }
        let t = body[180 + i / 2] >> (if i % 2 == 0 { 4 } else { 0 });
        nd.extend_from_slice(&[t & 3 | (t & 4) << 2, pos[0], pos[1]]);
        count += 1;
    }
    nd[3] = count;
    Some(nd)
}

/// `A` .. `Z`, `AA`, ... for the zero-based table `index`.
fn table_letters(index: u16) -> String {
    let mut n = u32::from(index) + 1;
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(char::from(b'A' + (n % 26) as u8));
        n /= 26;
    }
    out.iter().rev().collect()
}

/// Write a left margin if it is not the one in force.
fn left_margin(to: u16, st: &mut Stream, out: &mut Vec<u8>) {
    if st.format.left != to {
        st.format.left = to;
        put_nd(out, 0xD2, 0x00, &to.to_le_bytes());
    }
}

/// Column Definition data of `0xD2 0x02` from the current half of a WP 5.x `0xD2 0x01`.
fn column_def(body: &[u8]) -> Vec<u8> {
    let Some(def) = body.get(body.len() / 2..).filter(|d| d.len() >= 9) else {
        return Vec::new();
    };
    let cols = usize::from(def[0] & 0x1F);
    let kind = match def[0] >> 6 {
        0 => 0,
        1 => 2,
        _ => 3,
    };
    let edges: Vec<u16> = (0..cols * 2).map_while(|i| word(def, 1 + i * 2)).collect();
    if cols < 2 || edges.len() < cols * 2 {
        return Vec::new();
    }
    let mut nd = vec![kind, 0, 0, 0, 0, cols as u8];
    for pair in edges.windows(2) {
        nd.push(1);
        nd.extend_from_slice(&pair[1].saturating_sub(pair[0]).to_le_bytes());
    }
    nd
}

/// Table row code: two copies of `flags, height, 0x80 | len, cell lines`, the second one current.
/// Cell lines are two bytes per column; `n 0x80 a b` repeats the pair `a b` `n` times.
fn table_row(subgroup: u8, body: &[u8]) -> TableRow {
    let skip = 4 + usize::from(body.get(3).copied().unwrap_or(0) & 0x7F);
    let cur = body.get(skip..).unwrap_or(&[]);
    let len = usize::from(cur.get(3).copied().unwrap_or(0) & 0x7F);
    let mut lines = cur.get(4..4 + len).unwrap_or(&[]);
    let mut cells = Vec::new();
    while let [a, b, rest @ ..] = lines {
        if let (0x80, [x, y, tail @ ..]) = (*b, rest) {
            cells.extend(std::iter::repeat_n([*x, *y], usize::from(*a)));
            lines = tail;
        } else {
            cells.push([*a, *b]);
            lines = rest;
        }
    }
    let height = word(cur, 1).unwrap_or(0);
    let code = if cur.first().is_some_and(|f| f & 3 == 1) {
        2
    } else {
        0
    };
    TableRow {
        subgroup,
        height: (code, height),
        cells,
        open: true,
    }
}

/// WP's initial tabs: every half inch, relative to the left margin (body of `D3 04`).
fn half_inch_tabs() -> Vec<u8> {
    let mut body = vec![1, 0xB0, 0x04, 29];
    for n in 0..29u16 {
        body.push(0);
        body.extend_from_slice(&(n * 600).to_le_bytes());
    }
    body
}

/// The rest of a note that begins, after its line format (`D4`), with its bare number.
fn behind_bare_number(mut s: &[u8]) -> Option<&[u8]> {
    while let Some((Code::Var(0xD4, ..), len)) = read_code(s) {
        s = &s[len..];
    }
    s.strip_prefix(&[0x8D])
}

/// Place of the code that ends the columns in force at the start of `s`, if no others begin before it.
fn end_of_columns(s: &[u8]) -> Option<usize> {
    let mut at = 0;
    while let Some((code, len)) = read_code(&s[at..]) {
        if matches!(code, Code::Byte(0x88 | 0xAF | 0xB0)) {
            return Some(at);
        }
        if matches!(code, Code::Byte(0x87)) {
            break;
        }
        at += len;
    }
    None
}

/// How many hard returns `s` begins with, also at the end of a page, and how long that is.
fn returns_at(s: &[u8]) -> (u8, usize) {
    let (mut count, mut end, mut at) = (0u8, 0, 0);
    while let Some((code, len)) = read_code(&s[at..]) {
        at += len;
        match code {
            Code::Byte(0x0A | 0x8C) if count < u8::MAX => (count, end) = (count + 1, at),
            // What WP 5.x notes about pages.
            Code::Var(0xD4, ..) => {}
            _ => break,
        }
    }
    (count, end)
}

/// What a nested text is.
#[derive(Clone, Copy)]
enum Part {
    /// Header or footer, with the subcode of `0xD5`.
    Header(u8),
    Note(NoteKind),
    /// Text of a graphics box, or its caption.
    Box {
        caption: bool,
    },
    Other,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::Token;
    use crate::convert::{detect_format, import_wp42, import_wp5, DocumentFormat};
    use crate::document::Document;
    use std::path::Path;

    /// `<code> <sub> <size> body <size> <sub> <code>`
    fn var(code: u8, sub: u8, body: &[u8]) -> Vec<u8> {
        let size = (body.len() as u16 + 4).to_le_bytes();
        [&[code, sub], &size[..], body, &size[..], &[sub, code]].concat()
    }

    fn words(w: &[u16]) -> Vec<u8> {
        w.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// WP 5.1 file with an empty prefix.
    fn wp51(area: &[u8]) -> Vec<u8> {
        let mut f = vec![0xFF, b'W', b'P', b'C', 26, 0, 0, 0, 1, 10, 0, 1, 0, 0, 0, 0];
        f.extend_from_slice(&[0xFB, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0]);
        f.extend_from_slice(area);
        f
    }

    fn import(area: &[u8]) -> Document {
        import_wp5(&wp51(area), None).expect("import")
    }

    /// Document area the translator writes, without the opening style and justification.
    fn translated(area: &[u8]) -> Vec<u8> {
        let file = wp51(area);
        let empty = translate(&wp51(&[]), 26).1.len();
        translate(&file, 26).1[empty..].to_vec()
    }

    /// `wp-cli convert --fixed-date` and the comparison with WP's converter rely on this: the
    /// same file on every day.
    #[test]
    fn a_date_code_shows_the_fixed_date_of_the_import() {
        let code = b"Dated \xD8\x00\x0A\x003 1, 4\x0A\x00\x00\xD8.";
        set_import_date(Some((2026, 12, 31)));
        let fixed = import(code).plain_text();
        set_import_date(Some((2000, 2, 29)));
        let leap = import(code).plain_text();
        set_import_date(None);
        assert_eq!(fixed.trim_end(), "Dated December 31, 2026.");
        assert_eq!(leap.trim_end(), "Dated February 29, 2000.");
    }

    #[test]
    fn centred_titles_and_flush_right_text_keep_their_place() {
        let doc = import(b"\xC1\xE0\x60\x09\xB0\x04\0\0\xC1Title\x0A\xC1\x60\0\0\0\0\0\0\xC1right");
        let codes = doc.reveal_codes_string();
        assert!(codes.contains("[Hd Center on Marg]Title"), "{codes}");
        assert!(codes.contains("[Hd Flush Right]right"), "{codes}");
        // Column position moves from bytes 3-4 to the deletable data.
        assert_eq!(
            translated(b"\xC1\xE0\x60\x09\xB0\x04\0\0\xC1"),
            [0xE0, 0x40, 19, 0, 0, 0, 0, 0xB0, 4, 0x2E, 0, 0x2E, 0, 1, 0x60, 9, 19, 0, 0xE0]
        );
    }

    #[test]
    fn font_code_is_a_font_and_paper_code_is_the_paper() {
        // A font code body once read as a paper size of 27912 WPU (23.26 inches).
        let mut font = vec![0u8; 31];
        font[1..3].copy_from_slice(&600u16.to_le_bytes());
        font[5..7].copy_from_slice(&27_912u16.to_le_bytes());
        font[28..30].copy_from_slice(&500u16.to_le_bytes());
        let mut area = var(0xD1, 0x01, &font);
        area.extend_from_slice(b"text");
        let doc = import(&area);
        assert_eq!(doc.reveal_codes_string().matches("Paper").count(), 0);
        assert!(doc.reveal_codes_string().contains("[Font Size:10pt]"));

        let mut paper = words(&[13_200, 10_200]);
        paper.resize(95, 0);
        paper.extend(words(&[16_800, 10_200]));
        paper.resize(190, 0);
        let doc = import(&var(0xD0, 0x0B, &paper));
        assert!(
            doc.reveal_codes_string().contains("[Paper:8.50\"x14.00\"]"),
            "{}",
            doc.reveal_codes_string()
        );
    }

    /// WP 5.1 file whose prefix holds `packets` (type, data).
    fn wp51_with(packets: &[(u16, Vec<u8>)], area: &[u8]) -> Vec<u8> {
        let index = 10 * (packets.len() + 1);
        let area_at = 16 + index + packets.iter().map(|p| p.1.len()).sum::<usize>();
        let mut f = vec![0xFF, b'W', b'P', b'C'];
        f.extend_from_slice(&(area_at as u32).to_le_bytes());
        f.extend_from_slice(&[1, 10, 0, 1, 0, 0, 0, 0, 0xFB, 0xFF]);
        f.extend_from_slice(&(packets.len() as u16 + 1).to_le_bytes());
        f.extend_from_slice(&(index as u16).to_le_bytes());
        f.extend_from_slice(&[0; 4]);
        let mut at = 16 + index;
        for (kind, data) in packets {
            f.extend_from_slice(&kind.to_le_bytes());
            f.extend_from_slice(&(data.len() as u32).to_le_bytes());
            f.extend_from_slice(&(at as u32).to_le_bytes());
            at += data.len();
        }
        packets.iter().for_each(|p| f.extend_from_slice(&p.1));
        f.extend_from_slice(area);
        f
    }

    #[test]
    fn a_text_without_font_codes_has_the_first_font_of_the_list() {
        let mut dos = vec![0u8; 86];
        dos[27 + 9] = 0x04;
        dos[47..49].copy_from_slice(&500u16.to_le_bytes());
        let file = wp51_with(&[(0x07, b"Courier 10cpi\0".to_vec()), (0x0F, dos)], b"text");
        let doc = import_wp5(&file, None).expect("import");
        let prefix = doc.wpd_prefix().expect("prefix");
        assert_eq!(prefix.initial_font(), Some(("Courier 10cpi".to_owned(), 500)));
        assert_eq!(prefix.initial_layout_face(), Some(("Printer Courier".into(), 500)));

        let mut windows = vec![0u8; 171];
        windows[26..28].copy_from_slice(&550u16.to_le_bytes());
        windows[53..53 + 9].copy_from_slice(b"CG Times\0");
        let doc = import_wp5(&wp51_with(&[(0x30, windows)], b"text"), None).expect("import");
        let font = doc.wpd_prefix().and_then(WpdPrefix::initial_font);
        assert_eq!(font, Some(("CG Times".to_owned(), 550)));
    }

    #[test]
    fn one_off_code_ends_an_attribute_that_is_on_twice() {
        // WP 6-8 counts, WP 5.x does not, so WP writes an Off for every On.
        let doc = import(b"\xC3\x0C\xC3\xC3\x0C\xC3aa\xC4\x0C\xC4bb");
        let codes = doc.reveal_codes_string();
        let (on, off) = codes.split_once("aa").expect("text");
        assert_eq!((on.matches("[Bold").count(), off.matches("[Bold Off]").count()), (2, 2), "{codes}");
        assert!(off.ends_with("bb"), "{codes}");
    }

    #[test]
    fn note_options_set_the_space_between_notes() {
        let options = |space: u16| {
            let new = [words(&[256, space, 600]), vec![0; 72]].concat();
            var(0xD2, 0x03, &[vec![0; 78], new].concat())
        };
        let note = || var(0xD6, 0x00, &[&[0; 3][..], b"note"].concat());
        let spaces = |space: u16| {
            let doc = import(&[options(space), b"x".to_vec(), note()].concat());
            let codes: Vec<_> = doc.tokens().iter().cloned().collect();
            codes
                .iter()
                .filter_map(|t| match t {
                    Token::RawVariable(v) if (v.group, v.subgroup) == (0xD1, 0x07) => Some(v.body[3..5].to_vec()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(spaces(100), [100u16.to_le_bytes().to_vec()]);
        assert!(spaces(200).is_empty(), "200 is what WP 8.1 has anyway");
    }

    #[test]
    fn page_numbers_have_the_font_of_the_place_of_their_code() {
        let mut font = vec![0u8; 31];
        font[28..30].copy_from_slice(&450u16.to_le_bytes());
        let doc = import(&[var(0xD1, 0x01, &font), var(0xD0, 0x08, &[0, 0, 0, 6]), b"x".to_vec()].concat());
        let size = doc.tokens().iter().find_map(|t| match t {
            Token::RawVariable(v) => v.page_number_position().and_then(|p| p.2),
            _ => None,
        });
        assert_eq!(size, Some(450));
    }

    #[test]
    fn margins_write_only_the_side_that_changed() {
        assert_eq!(
            translated(&var(0xD0, 0x01, &words(&[1200, 1200, 1200, 1500]))),
            [0xD2, 0x01, 12, 0, 0, 2, 0, 0xDC, 5, 12, 0, 0xD2]
        );
    }

    /// WP's converter writes the definition of a table of contents with styles for its levels, and marks the
    /// text made from it only if there is any.
    #[test]
    fn lists_come_over_with_the_text_made_from_them() {
        let define = var(0xD7, 0x02, &[1, 4, 4, 0, 0, 0]);
        let made = translated(&[&define[..], b"Entry", &[0x9B], b"text"].concat());
        let at = |codes: &[u8], sub: u8| codes.windows(2).position(|w| w == [0xD3, sub]);
        assert_eq!(at(&made, 0x16), Some(0));
        assert!(at(&made, 0x08) < made.windows(5).position(|w| w == b"Entry"));
        assert!(at(&made, 0x09) > at(&made, 0x08));
        let (prefix, _) = translate(&wp51(&define), 26);
        let packet = prefix.packets.iter().find(|p| p.packet_type == 0x0B).expect("definition");
        assert_eq!(packet.data[..2], [3, 0], "two levels and an empty one");
        assert_eq!(packet.data[8..], [0, 4, 4, 0, 0, 0]);
        assert_eq!(at(&translated(&define), 0x08), None);
    }

    /// Conditional End of Page goes behind the line it stands in front of, whatever ends that (15 documents
    /// run through WP's converter).
    #[test]
    fn conditional_end_of_page_goes_behind_its_line() {
        let keep = var(0xD9, 0x01, &[4]);
        for (end, code) in [(0x0A, 0xCC), (0x8C, 0xCC), (0x0D, 0xCF), (0x0C, 0xC7)] {
            let made = translated(&[&keep[..], b"ab", &[end], b"c"].concat());
            assert_eq!(made[..5], [b'a', b'b', code, 0xD4, 0x1F], "{end:02x}");
        }
    }

    /// Options of notes as WP's converter writes them: where their code stands, and only what changed.
    #[test]
    fn note_options_are_written_where_they_stand() {
        let options = |how: u8, characters: &[u8], between: u16| {
            let mut body = vec![0u8; 78];
            body.extend(words(&[0x0100, between, 600]));
            body.extend([how, characters.len() as u8]);
            body.extend_from_slice(characters);
            body.resize(156, 0);
            var(0xD2, 0x03, &body)
        };
        let codes = |area: &[u8]| {
            import(area).tokens().iter().filter_map(|t| match t {
                Token::RawVariable(v) if matches!(v.group, 0xD1 | 0xD9) => {
                    Some((v.group, v.subgroup, v.non_deletable_and_deletable().unwrap().0.to_vec()))
                }
                Token::Char(c) => Some((0, *c as u8, vec![])),
                _ => None,
            }).collect::<Vec<_>>()
        };
        assert_eq!(codes(&options(0x30, &[], 200)), []);
        let area = [options(0x0D, b"*+", 100), b"a".to_vec(), options(0x30, &[], 200)].concat();
        assert_eq!(codes(&area), [
            (0xD1, 0x0B, vec![1]),
            (0xD1, 0x0C, vec![1]),
            (0xD1, 0x0D, vec![1]),
            (0xD1, 0x0E, vec![0xC8, 0, 0xC8, 0, 0, 0x60, 9, 0, 0]),
            (0xD1, 0x07, vec![100, 0]),
            (0xD9, 0x07, vec![0, 5, b'*', b'+', 0, 0, 0, 0]),
            (0, b'a', vec![]),
            (0xD1, 0x0B, vec![0]),
            (0xD1, 0x0C, vec![0]),
            (0xD1, 0x0D, vec![0]),
            (0xD1, 0x0E, vec![0xC0, 0, 0xC0, 0, 0, 0x60, 9, 0, 0]),
            (0xD1, 0x07, vec![200, 0]),
            (0xD9, 0x07, vec![0, 0]),
        ]);
    }

    /// The code that ends the last of several newspaper columns is a hard page for WP's converter.
    #[test]
    fn the_last_newspaper_column_ends_the_page() {
        let mut def = vec![0u8; 120];
        def[60] = 3;
        def[61..73].copy_from_slice(&words(&[1200, 3500, 3800, 6100, 6400, 8700]));
        let made = |text: &[u8]| translated(&[&var(0xD2, 0x01, &def)[..], &[0x87], text].concat());
        let pages = |text: &[u8]| made(text).iter().filter(|&&b| b == 0xC7).count();
        assert_eq!((pages(b"a\x0Cb\x0Cc"), pages(b"a\x0Cb\x0Cc\x0Cd"), pages(b"a\x0Bb\x0Cc\x0Cd")), (0, 1, 1));
    }

    /// Definition of paragraph numbers as WP's converter writes it.
    #[test]
    fn paragraph_number_definitions_come_over() {
        let mut body = vec![0u8; 136];
        body[40..64].copy_from_slice(&[b" I. A.(1)[i]".as_slice(), &[0, 3, 4].repeat(4)].concat());
        body[64] = 3;
        let define = var(0xD2, 0x02, &body);
        let (prefix, codes) = translate(&wp51(&[&define[..], &define].concat()), 26);
        let packets: Vec<_> = prefix.packets.iter().filter(|p| p.packet_type == 0x31).collect();
        assert_eq!(packets.len(), 1, "the same definition has one packet");
        let data = &packets[0].data;
        assert_eq!(data[21..29], [4, 2, 0, 3, 0, 0, 0, 0]);
        let text = |level: usize| {
            let at = usize::from(u16::from_le_bytes([data[31 + 2 * level], data[32 + 2 * level]]));
            data[at..].as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).take_while(|&c| c != 0).collect::<Vec<_>>()
        };
        assert_eq!((text(0), text(2)), (vec![b'I'.into(), b'.'.into()], vec![b'('.into(), b'1'.into(), b')'.into()]));
        assert_eq!(text(7), [0x0403]);
        let at = codes.windows(2).position(|w| w == [0xD3, 0x0E]).expect("code");
        assert_eq!(codes[at + 26..at + 37], [0, 0, 4, 2, 0, 3, 0, 0, 0, 0, 0x24]);
        assert!(codes.windows(7).any(|w| w == [0xD8, 0x06, 28, 0, 0, 18, 0]));
    }

    /// Notes repeat the formatting of the place of their options code, and not that of their own.
    #[test]
    fn notes_take_the_format_of_their_options() {
        let options = var(0xD2, 0x03, &[0u8; 156]);
        let margins = var(0xD0, 0x01, &words(&[1200, 1200, 1500, 1600]));
        let bold = [0xC3, 12, 0xC3];
        let note = |sub: u8| var(0xD6, sub, &[&vec![0u8; if sub == 0 { 15 } else { 7 }][..], b"  text"].concat());
        let inner = |area: &[&[u8]]| {
            let doc = import(&area.concat());
            let pid = doc.tokens().iter().find_map(|t| match t {
                Token::RawVariable(v) if v.group == 0xD7 && matches!(v.subgroup, 0x00 | 0x02) => v.prefix_ids().last().copied(),
                _ => None,
            });
            let codes = doc.subdocument_tokens(pid.expect("note")).unwrap();
            let count = |is: fn(&Token) -> bool| codes.iter().filter(|t| is(t)).count();
            let off = |t: &Token| matches!(t, Token::AttrOff(crate::codes::Attribute::Bold));
            (count(|t| matches!(t, Token::MarginLeft(_) | Token::MarginRight(_))), count(off))
        };
        assert_eq!(inner(&[&margins, &bold, b"a", &note(0)]), (0, 0));
        assert_eq!(inner(&[&options, &margins, &bold, b"a", &note(0)]), (0, 0));
        assert_eq!(inner(&[&margins, &bold, &options, b"a", &note(0)]), (2, 1));
        assert_eq!(inner(&[&margins, &bold, &options, b"a", &bold, &note(0)]), (2, 2));
        // The options of endnotes are others.
        assert_eq!(inner(&[&margins, &bold, &options, b"a", &note(1)]), (0, 0));
    }

    /// Columns that do not begin at the left margin move it there, and back behind them (6 files run through
    /// WP's converter).
    #[test]
    fn columns_take_the_left_margin_with_them() {
        let mut def = vec![0u8; 120];
        def[60] = 2;
        def[61..69].copy_from_slice(&words(&[1500, 3800, 4100, 6400]));
        let left = |area: &[u8]| {
            let doc = import(&[&var(0xD2, 0x01, &def)[..], area].concat());
            doc.tokens().iter().filter_map(|t| if let Token::MarginLeft(w) = t { Some(w.0) } else { None }).collect::<Vec<_>>()
        };
        assert_eq!(left(b"\x87a\x0Cb\x88c"), [1500, 1200]);
        let margins = var(0xD0, 0x01, &words(&[1200, 1200, 1500, 1200]));
        assert_eq!(left(&[&margins[..], b"\x87a\x0Cb\x88c"].concat()), [1500]);
        assert!(left(b"c\x88").is_empty());
    }

    #[test]
    fn a_table_of_authorities_keeps_its_section() {
        let area = [&var(0xD7, 0x02, &[0x31, 3, 0, 0, 0, 0])[..], b"x\x9By"].concat();
        let (prefix, _) = translate(&wp51(&area), 26);
        let packet = prefix.packets.iter().find(|p| p.packet_type == 0x0B).expect("definition");
        assert_eq!((&packet.data[..4], &packet.data[6..]), (&[2, 0, 0, 0][..], &[3, 4, 3, b'2', 0, 0, 0][..]));
        // Without a definition in front of it the end of a generated text says nothing.
        assert_eq!(translated(b"q\x9Br"), b"qr");
    }

    /// An imported file that is saved and opened again has the codes it was saved with. A style whose end switches
    /// Block Protect off got one more code for that each time.
    #[test]
    fn imported_files_do_not_grow() {
        let text = [&[0x0A][..], b"a", &var(0xD0, 0x06, &[0, 2]), b"b", &[0xC3, 12, 0xC3, 0xC4, 12, 0xC4], b"c"].concat();
        let first = import(&text).to_wpd_bytes();
        let second = Document::from_wpd_bytes(&first).unwrap();
        assert!(second.tokens().first().is_some_and(|t| matches!(t, Token::RawVariable(v) if v.style_pid_and_hash().unwrap().1 != 0)));
        assert_eq!(second.to_wpd_bytes(), first);
    }

    /// Every start of columns read on to the end of the file.
    #[test]
    fn many_starts_of_columns_do_not_take_long() {
        let mut def = vec![0u8; 120];
        def[60] = 0x42; // two parallel columns
        let area = [&var(0xD2, 0x01, &def)[..], &[0x87; 300_000]].concat();
        let start = std::time::Instant::now();
        translated(&area);
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }

    #[test]
    fn leading_goes_by_the_line_height_that_is_set() {
        let spacing = |before: &[u8]| {
            let leading = var(0xD9, 0x05, &words(&[0, 0, 0, 200]));
            let made = translated(&[before, &leading].concat());
            let at = made.windows(2).position(|w| w == [0xD3, 0x0A]).expect("paragraph spacing");
            u32::from_le_bytes(made[at + 7..at + 11].try_into().unwrap())
        };
        assert_eq!(spacing(&var(0xD0, 0x00, &words(&[0, 200]))), 2 << 16);
        assert!(spacing(&[]) < 2 << 16);
    }

    #[test]
    fn page_codes_after_text_wait_for_the_next_page() {
        let margins = var(0xD0, 0x05, &words(&[1200, 1200, 1200, 600]));
        let at_top = translated(&margins);
        // WP writes both margins, also the one that did not change.
        assert_eq!(at_top[..2], [0xD1, 0x00]);
        assert_eq!(at_top[12..14], [0xD1, 0x01]);
        let mut area = b"text".to_vec();
        area.extend_from_slice(&margins);
        assert_eq!(translated(&area)[4..6], [0xD1, 0x15]);
        area = b"text\x0C".to_vec();
        area.extend_from_slice(&margins);
        assert_eq!(translated(&area)[5..7], [0xD1, 0x00]);
    }

    #[test]
    fn notes_keep_their_text_and_not_the_margins_in_force() {
        // One extra page: two more bytes of header before the text.
        let mut note = vec![0, 1, 0, 1];
        note.resize(17, 0x7C);
        note.extend_from_slice(b"\xC3\x05\xC3\x8D\xC4\x05\xC4 note text");
        let mut area = var(0xD0, 0x01, &words(&[1200, 1200, 1800, 1200]));
        area.extend_from_slice(b"body");
        area.extend_from_slice(&var(0xD6, 0x00, &note));
        let doc = import(&area);
        let pid = doc
            .tokens()
            .iter()
            .find_map(|t| match t {
                crate::codes::Token::RawVariable(v) => v.note_on(),
                _ => None,
            })
            .expect("footnote")
            .1;
        let inner = doc.subdocument_tokens(pid).expect("note text");
        let text: String = inner.iter().filter_map(|t| t.to_plain_text()).collect();
        assert!(
            text.ends_with("note text") && !text.contains('|'),
            "{text:?}"
        );
        // The margins are those of the options code, of which there is none (checked with WP's converter).
        let left = inner.contains(&crate::codes::Token::MarginLeft(crate::Wpu(1800)));
        assert!(!left, "{inner:?}");
    }

    #[test]
    fn notes_take_the_font_of_the_options_code() {
        let font = |size: u16| {
            let mut body = vec![0u8; 31];
            body[28..30].copy_from_slice(&size.to_le_bytes());
            var(0xD1, 0x01, &body)
        };
        let mut note = vec![0; 15];
        note.extend_from_slice(b"\x8Dnote");
        let note = var(0xD6, 0x00, &note);
        let area = [font(450), var(0xD2, 0x03, &[0; 156]), font(550), note].concat();
        let doc = import(&area);
        let pid = doc.tokens().iter().find_map(|t| match t {
            crate::codes::Token::RawVariable(v) => v.note_on(),
            _ => None,
        });
        let inner = doc.subdocument_tokens(pid.expect("footnote").1).unwrap();
        let sizes: String = inner.iter().map(|t| t.to_string()).collect();
        // The format and the number stand in the system style of footnotes, as WP writes them.
        assert!(sizes.starts_with("[Open Style][Font Size:9pt]"), "{sizes}");
        assert!(!sizes.contains("11pt"), "{sizes}");
    }

    #[test]
    fn undecoded_codes_have_the_names_wp_shows() {
        let area = [var(0xD7, 0x00, &[1]), var(0xD7, 0x01, &[1, 0, 0])].concat();
        let codes = import(&area).reveal_codes_string();
        assert!(codes.contains("[Mrk Txt ToC"), "{codes}");
        assert!(!codes.contains("[Var:"), "{codes}");
    }

    #[test]
    fn moved_characters_and_cross_references() {
        // Greek small mu is 8,24 before and after, 8,54 became 8,57, 5,23 became 5,51.
        assert_eq!(wp6_character(8, 24), (8, 24));
        assert_eq!(wp6_character(8, 54), (8, 57));
        assert_eq!(wp6_character(5, 23), (5, 51));
        assert_eq!(wp6_character(10, 113), (10, 159));
        let mut area = b"see ".to_vec();
        area.extend_from_slice(&var(0xD7, 0x07, b"\x01ACCTG\x0037"));
        assert_eq!(import(&area).plain_text(), "see 37");
    }

    #[test]
    fn closing_subcode_may_differ_and_unmatched_attribute_ends_are_dropped() {
        let mut bad = var(0xD2, 0x11, &[0; 6]);
        let n = bad.len();
        bad[n - 2] = 0x0E;
        bad.extend_from_slice(b"ok\xC4\x0C\xC4");
        assert_eq!(translated(&bad), b"ok");
    }

    #[test]
    fn tab_flags_select_the_tab_class() {
        for (flags, sub) in [
            (0x00, 0x10),
            (0x02, 0x11),
            (0x12, 0x13),
            (0x40, 0xD0),
            (0x42, 0xD1),
            (0x4A, 0x91),
            (0x60, 0x80),
            (0x70, 0x82),
            (0x80, 0x00),
            (0xCA, 0x51),
            (0xE0, 0x40),
            (0xF0, 0x42),
        ] {
            assert_eq!(tab_subgroup(flags), sub, "{flags:02x}");
        }
    }

    #[test]
    fn dates() {
        assert_eq!(civil_date(0), (1970, 1, 1, 4));
        assert_eq!(civil_date(11_016), (2000, 2, 29, 2));
        assert_eq!(civil_date(20_817), (2026, 12, 30, 3));
        assert_eq!(
            date_text(b"3 1, 4\0", civil_date(20_817)),
            "December 30, 2026"
        );
        assert_eq!(date_text(b"%2/%1/5", (2027, 3, 4, 4)), "03/04/27");
    }

    #[test]
    fn wp42_codes() {
        let file =
            b"\xCB\x0A\x01\xF6\x01\xCB\xC0\x0A\x4A\x14\x40\xC0\xC3\0\x29\x17\xC3Title\x83\x0A\
                     \x9Dbold\x9C \x94under\x95 x\xBC2y";
        assert_eq!(
            detect_format(file, Some(Path::new("letter.wp"))),
            DocumentFormat::Wp42
        );
        let doc = import_wp42(file, None).expect("import");
        let codes = doc.reveal_codes_string();
        assert!(codes.contains("[Hd Center on Marg]Title"), "{codes}");
        assert!(codes.contains("[Bold On]bold[Bold Off]"), "{codes}");
        assert!(codes.contains("[Und On]under[Und Off]"), "{codes}");
        assert_eq!(doc.plain_text(), "Title\nbold under x2y");
        // Text columns 20 to 64 of a letter page: 2 and 2 inches.
        let (_, area) = translate_wp42(b"\xC0\x0A\x4A\x14\x40\xC0");
        assert!(area.ends_with(&[
            0xD2, 0, 12, 0, 0, 2, 0, 0x60, 9, 12, 0, 0xD2, 0xD2, 1, 12, 0, 0, 2, 0, 0x60, 9, 12, 0,
            0xD2
        ]));
    }

    #[test]
    fn mac_wp2_text() {
        let mut file = vec![0xFF, b'W', b'P', b'C', 16, 0, 0, 0, 1, 44, 2, 2, 0, 0, 0, 0];
        file.extend_from_slice(
            b"One\xDC\x02\x00\x04\x00\x04\x02\xDC\xC3\0\x01\xC3two\xC3\0\x80\xC3",
        );
        let doc = import_wp42(&file, None).expect("import");
        assert_eq!(doc.plain_text(), "One\ntwo");
        assert!(doc.reveal_codes_string().contains("[Bold On]two[Bold Off]"));
    }

    /// Older and converted WP 6-8 files, read the way they are stored.
    #[test]
    fn native_files_from_converters_and_with_undo() {
        // WP's converter leaves the index pointer of the header 0: the index then starts at 16.
        let (mut prefix, _) = WpdPrefix::minimal_wp81();
        prefix.header.index_area_ptr = 0;
        prefix.extended_header.clear();
        let file = prefix.serialize_with_doc_area(b"desi\xF1\0W\n\xF1c\xF1\x01W\n\xF1red");
        assert_eq!(&file[14..16], &[0, 0]);
        let doc = Document::from_wpd_bytes(&file).expect("index at offset 16");
        // `c` was deleted and is only kept for Undo.
        assert_eq!(doc.plain_text(), "desired");
        assert_eq!(doc.plain_text_range(0, usize::MAX), "desired");
        assert_eq!(&doc.to_wpd_bytes()[14..16], &[0, 0]);
    }

    /// A definition of two columns with margins of 100, 100, 120 and 10, and a row whose cells have lines: double
    /// above and at the left of the first, single below.
    fn table(between: &[u8]) -> Vec<u8> {
        let one: Vec<u8> = [words(&[0, 2, 0, 1200, 100, 100, 120, 10]), vec![0; 8], words(&[3000, 3000]), vec![0; 6]].concat();
        let mut half = one.clone();
        half[12..16].fill(0);
        let row = [vec![0, 0, 0, 0], vec![0, 0, 0, 0x84], vec![2 | 2 << 3, 1, 2, 1]].concat();
        let cell = |col: u8| var(0xDC, 0x00, &[0, col, 1, 1, 0, 0, 0, 0, 0, 0]);
        [var(0xD2, 0x0B, &[half, one].concat()), var(0xDC, 0x01, &row), between.to_vec(), cell(0), b"a".to_vec(), cell(1), b"b".to_vec()].concat()
    }

    /// The numbers `cvt` writes for such tables: 16 for a single and 48 for a double line.
    #[test]
    fn cell_margins_of_wp5_count_from_the_line() {
        let doc = import(&table(b""));
        let columns: Vec<Vec<u8>> = doc
            .tokens()
            .iter()
            .filter_map(|t| match t {
                Token::RawVariable(v) if (v.group, v.subgroup) == (0xD4, 0x2C) => Some(v.body[6..10].to_vec()),
                _ => None,
            })
            .collect();
        assert_eq!(columns, [words(&[148, 100]), words(&[100, 100])]);
        let row = doc.tokens().iter().find_map(|t| match t {
            Token::RawVariable(v) if (v.group, v.subgroup) == (0xD0, 0x0B) => Some(v.body.clone()),
            _ => None,
        });
        let row = row.expect("a row");
        let at = row.iter().position(|&b| b == 0x82).expect("margins");
        assert_eq!(row[at + 1..at + 3], words(&[168]));
        assert_eq!(row[at + 5..at + 7], words(&[26]));
    }

    #[test]
    fn margins_with_old_values_out_of_date_still_change() {
        let area = [var(0xD0, 0x05, &words(&[1200, 1200, 960, 960])), var(0xD0, 0x05, &words(&[1200, 1200, 1200, 960]))].concat();
        let codes: Vec<(u8, u16)> = translated(&area).chunks(12).map(|c| (c[1], u16::from_le_bytes([c[7], c[8]]))).collect();
        assert_eq!(codes, [(0, 960), (1, 960), (0, 1200), (1, 960)]);
    }

    #[test]
    fn page_numbers_keep_the_text_around_them() {
        let mut format = vec![0u8; 60];
        format[30..33].copy_from_slice(b"B-\x02");
        let doc = import(&[var(0xD3, 0x12, &format), b"See ".to_vec(), var(0xD8, 0x03, b"B-\x02\0")].concat());
        let layout = crate::layout::layout_document_pages(&doc, &crate::layout::FallbackMetrics, &Default::default());
        assert_eq!(layout.pages[0].lines[0].text(), "See B-1");
        assert!(doc.reveal_codes_string().contains("[Formatted Pg Num"), "{}", doc.reveal_codes_string());
    }

    #[test]
    fn cell_spans_without_inner_block() {
        // Cell of a WP 6.0 or converted table: no inner block, border gate, then 3 columns by 2 rows.
        let cell = RawVariableFunction::new(
            0xD0,
            0x0A,
            vec![0, 9, 0, 0, 0, 0x80, 1, 0x80, 0x85, 3, 2, 0x85, 0, 0],
        );
        let span = cell.table_cell_meta().span;
        assert_eq!((span.col_span, span.row_span), (3, 2));
    }

    #[test]
    fn damaged_files_do_not_panic() {
        let mut table = vec![0u8; 24];
        table[2] = 200;
        let mut area = var(0xD2, 0x0B, &table);
        for sub in 0..=0x12 {
            for code in 0xD0..=0xDF {
                area.extend_from_slice(&var(code, sub, &[0xFF; 5]));
                area.extend_from_slice(&var(code, sub, &[]));
            }
        }
        for b in 0..=0xFF {
            area.extend_from_slice(&[b, 0xFF, 0xFF, 0xFF, 0xFF]);
        }
        for end in (0..area.len()).step_by(7) {
            translate(&wp51(&area[..end]), 26);
            translate_wp42(&area[..end]);
            translate_mac_wp2(&area[..end]);
        }
    }
}
