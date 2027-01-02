//! WordPerfect 6/7/8 prefix area, extended header, index records, and packets.

/// Stand for the secondary page, chapter and volume number in a page number format; `U+F920` stands
/// for the page number.
pub const FORMAT_PARTS: [char; 3] = ['\u{F921}', '\u{F922}', '\u{F923}'];
/// Stand for the number of pages. Early versions of this program wrote the second one.
pub const FORMAT_TOTAL_PAGES: [char; 2] = ['\u{F926}', '\u{F924}'];

use crate::layout::FontName;
use super::header::{
    parse_header, write_header, WpdHeader, WPD_DEFAULT_INDEX_AREA_PTR, WPD_FILE_SIZE_OFFSET,
    WPD_HEADER_LEN,
};
use super::WpdError;
use crate::codes::{NoteKind, RawVariableFunction, Token};
use crate::refs::PACKET_SUBDOC_PATH;
pub use crate::outline::OutlineStylePacket;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// OLE Compound Document magic bytes (`D0 CF 11 E0`).
pub const OLE_COMPOUND_MAGIC: [u8; 4] = [0xD0, 0xCF, 0x11, 0xE0];

/// Fixed size of both the index header and each packet index record.
pub const WPD_INDEX_ENTRY_LEN: usize = 14;

/// Common WP 6/7/8 prefix packet type identifiers.
pub const PACKET_DOCUMENT_SETTINGS: u8 = 0x02;
/// Settings that WP gives a new document.
pub(crate) const DOCUMENT_SETTINGS: [u8; 15] =
    [0x00, 0x33, 0x7C, 0x00, 0x78, 0x00, 0x01, 0x02, 0, 0, 0, 0, 0, 0, 0x03];
/// Kind of merge file, and the file it is merged with.
pub const PACKET_MERGE_FILE_KIND: u8 = 0x56;
pub const PACKET_MERGE_ASSOCIATED_FILE: u8 = 0x59;
pub const PACKET_SUBDOCUMENT: u8 = 0x08;
pub const PACKET_BOOKMARK_DATA: u8 = 0x09;
pub const PACKET_PAGE_COUNT: u8 = 0x10;
pub const PACKET_COUNTERS_DATA: u8 = 0x11;
pub const PACKET_EXTENDED_DOC_SUMMARY: u8 = 0x12;
pub const PACKET_COMMENT_REF: u8 = 0x1B;
pub const PACKET_PRINTER_SELECTION: u8 = 0x23;
pub const PACKET_INITIAL_FONT: u8 = 0x25;
pub const PACKET_STYLE_DATA: u8 = 0x30;
pub const PACKET_OUTLINE_STYLE: u8 = 0x31;
pub const PACKET_DOCUMENT_DATES: u8 = 0x34;
pub const PACKET_GRAPHICS_BOX_STYLE: u8 = 0x40;
pub const PACKET_BORDER_STYLE: u8 = 0x42;
pub const PACKET_FILL_STYLE: u8 = 0x43;
pub const PACKET_DESIRED_FONT: u8 = 0x55;
pub const PACKET_GRAPHICS_BOX_POS: u8 = 0x59;
pub const PACKET_PREFIX_TIMESTAMP: u8 = 0x5E;
pub const PACKET_PAGE_NUM_FORMAT: u8 = 0x62;
pub const PACKET_GRAPHICS_DATA: u8 = 0x6F;
pub const PACKET_FORMATTER_UNDO_STATE: u8 = 0x77;

/// WordPerfect 6/7/8 style kind (`0x30` Style Data byte 26).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum StyleKind {
    Open = 1,
    Character = 2,
    Paragraph = 3,
}

impl StyleKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Open),
            2 => Some(Self::Character),
            3 => Some(Self::Paragraph),
            _ => None,
        }
    }

    pub fn default_flags(self) -> u8 {
        match self {
            Self::Open => 0x12,
            Self::Character => 0x1C,
            Self::Paragraph => 0x0C,
        }
    }
}

/// Decoded WordPerfect 6/7/8 Style Data (`0x30`) packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleDefinition {
    pub pid: u16,
    pub name: String,
    pub system_id: Option<u32>,
    pub kind: StyleKind,
    pub hash: u16,
    pub on_part1: Vec<Token>,
    pub on_part2: Vec<Token>,
    pub off_part1: Vec<Token>,
    pub off_part2: Vec<Token>,
}

/// Compute a deterministic non-zero 16-bit style hash from a style name.
pub fn compute_style_hash(name: &str) -> u16 {
    let mut h: u32 = 0x811C;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0101);
    }
    let out = (h & 0xFFFF) as u16;
    if out == 0 {
        1
    } else {
        out
    }
}

/// Copies of notes, boxes and comments get packets of their own up to this number of packets.
const MAX_COPIED_PACKETS: usize = 60_000;

/// All prefix IDs that `tokens` refer to.
fn token_prefix_ids(tokens: &[Token]) -> impl Iterator<Item = u16> + '_ {
    tokens.iter().flat_map(|t| match t {
        Token::RawVariable(v) => v.prefix_ids(),
        _ => Vec::new(),
    })
}

/// Name of the paragraph style that carries bullets of 1-based `level`.
pub fn bullet_style_name(level: u8) -> String {
    format!("Bullet {}", level.clamp(1, 8))
}

/// WP's own outline definitions, system IDs `0xAD` to `0xB3`.
const WP_OUTLINES: [&str; 7] = ["Paragraph", "Outline", "Legal", "Bullets", "Headings", "Legal 2", "Numbers"];

/// WP's own paragraph styles of the items of an outline, system IDs `0xB4` to `0xBB`.
/// Those of the definitions Legal and Legal 2 are `0xBC` to `0xC3`, and the last three levels of
/// Headings `0xC9` to `0xCB`.
const LEVEL_STYLES: [(u32, [&str; 8]); 3] = [
    (0xB4, ["Level 1", "Level 2", "Level 3", "Level 4", "Level 5", "Level 6", "Level 7", "Level 8"]),
    (0xBC, ["Legal 1", "Legal 2", "Legal 3", "Legal 4", "Legal 5", "Legal 6", "Legal 7", "Legal 8"]),
    (0xC4, ["Heading 1", "Heading 2", "Heading 3", "Heading 4", "Heading 5", "Heading 6", "Heading 7", "Heading 8"]),
];

/// Map WP 6/7/8 built-in style system IDs (`0x30` bytes 32..36 when `name_end_off == 0x24`).
pub fn system_style_name(sys_id: u32) -> Option<&'static str> {
    match sys_id {
        0x00A1 => Some("InitialStyle"),
        0x00B4..=0x00CB => LEVEL_STYLES.iter().find_map(|(id, names)| names.get(sys_id.checked_sub(*id)? as usize)).copied(),
        _ => crate::refs::system_style_name(sys_id),
    }
}

/// Reverse lookup from built-in heading/initial style name to WP system ID.
pub fn system_style_id_for_name(name: &str) -> Option<u32> {
    match name {
        "InitialStyle" => Some(0x00A1),
        "Heading 1" => Some(0x00C4),
        "Heading 2" => Some(0x00C5),
        "Heading 3" => Some(0x00C6),
        "Heading 4" => Some(0x00C7),
        "Heading 5" => Some(0x00C8),
        _ => LEVEL_STYLES.iter().find_map(|(id, names)| Some(id + names.iter().position(|n| *n == name)? as u32)),
    }
}

/// Date/time stored inside a WP 6/7/8 Extended Document Summary (`0x12`) record.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl SummaryDate {
    /// Format as `YYYY-MM-DD HH:MM:SS` (deterministic, locale-independent).
    pub fn format_iso(&self) -> String {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// Decoded WP 6/7/8 Extended Document Summary (`0x12`) packet fields.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentSummary {
    pub descriptive_name: String,
    pub descriptive_type: String,
    pub creation_date: Option<SummaryDate>,
    pub revision_date: Option<SummaryDate>,
    pub author: String,
    pub typist: String,
    pub subject: String,
    pub account: String,
    pub keywords: String,
    pub abstract_text: String,
}

fn decode_utf16le_nul_terminated(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.chunks_exact(2) {
        let u = u16::from_le_bytes([chunk[0], chunk[1]]);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    String::from_utf16_lossy(&units)
}

fn push_summary_utf16_record(out: &mut Vec<u8>, tag: u16, rtype: u16, text: &str, fixed_payload_len: Option<usize>) {
    let mut payload = Vec::new();
    for unit in text.encode_utf16() {
        payload.extend_from_slice(&unit.to_le_bytes());
    }
    if let Some(fixed_len) = fixed_payload_len {
        let max_bytes = fixed_len.saturating_sub(2);
        if payload.len() > max_bytes {
            // Keep UTF-16 code-unit boundary aligned.
            payload.truncate(max_bytes & !1);
        }
        payload.resize(fixed_len, 0);
    } else {
        payload.extend_from_slice(&[0u8, 0u8]);
    }
    let rec_len = (8 + payload.len()) as u16;
    out.extend_from_slice(&rec_len.to_le_bytes());
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&rtype.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&payload);
}

fn push_summary_date_record(out: &mut Vec<u8>, tag: u16, rtype: u16, date: Option<SummaryDate>) {
    if let Some(d) = date {
        let [y0, y1] = d.year.to_le_bytes();
        let payload = [y0, y1, d.month, d.day, d.hour, d.minute, d.second, 0x00, 0x00, 0xFF];
        let rec_len = (8 + payload.len()) as u16;
        out.extend_from_slice(&rec_len.to_le_bytes());
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&rtype.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&payload);
    } else {
        let rec_len = 10u16;
        out.extend_from_slice(&rec_len.to_le_bytes());
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&rtype.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&[0u8, 0u8]);
    }
}

/// `(tag, whole record)` of each record in Extended Document Summary data.
fn summary_records(data: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let len = usize::from(u16::from_le_bytes([*rest.first()?, *rest.get(1)?]));
        if len < 8 || len > rest.len() {
            return None;
        }
        let (record, tail) = rest.split_at(len);
        rest = tail;
        Some((u16::from_le_bytes([record[2], record[3]]), record))
    })
}

fn parse_summary_date_payload(payload: &[u8]) -> Option<SummaryDate> {
    if payload.len() < 7 {
        return None;
    }
    let year = u16::from_le_bytes([payload[0], payload[1]]);
    if year == 0 {
        return None;
    }
    Some(SummaryDate {
        year,
        month: payload[2],
        day: payload[3],
        hour: payload[4],
        minute: payload[5],
        second: payload[6],
    })
}

/// A single entry in the WP prefix index table together with its raw payload bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefixPacket {
    /// 1-based prefix ID (slot index in the index table).
    pub id: u16,
    /// Index entry flags byte (bit 0 = child PIDs, bit 1 = WP text blocks).
    pub flags: u8,
    /// Packet type identifier (e.g., `0x55` Desired Font, `0x30` Style Data).
    pub packet_type: u8,
    /// Number of document/packet references to this packet.
    pub use_count: u16,
    /// Number of hidden/deleted references to this packet.
    pub hidden_count: u16,
    /// Raw packet payload bytes (empty for unused/deleted index slots).
    pub data: Vec<u8>,
}

impl PrefixPacket {
    /// Child prefix IDs stored at the start of this packet when `flags & 0x01 != 0`.
    pub fn child_ids(&self) -> Option<Vec<u16>> {
        if self.flags & 0x01 == 0 || self.data.len() < 2 {
            return None;
        }
        let count = u16::from_le_bytes([self.data[0], self.data[1]]) as usize;
        let end = 2usize.checked_add(count.checked_mul(2)?)?;
        if end > self.data.len() {
            return None;
        }
        let mut ids = Vec::with_capacity(count);
        for i in 0..count {
            let off = 2 + i * 2;
            ids.push(u16::from_le_bytes([self.data[off], self.data[off + 1]]));
        }
        Some(ids)
    }

    /// Byte ranges of the token streams inside this packet (notes, headers, style contents).
    fn stream_ranges(&self) -> Vec<std::ops::Range<usize>> {
        if let Some(stream) = self.subdocument_stream_bytes() {
            let start = u32::from_le_bytes([self.data[2], self.data[3], self.data[4], self.data[5]]);
            return vec![start as usize..start as usize + stream.len()];
        }
        if self.parse_style_data().is_none() {
            return Vec::new();
        }
        let field = |o: usize| {
            u32::from_le_bytes([self.data[o], self.data[o + 1], self.data[o + 2], self.data[o + 3]])
                as usize
        };
        let mut start = field(6);
        [10, 14, 18, 22]
            .map(|o| {
                let range = start..start + field(o);
                start = range.end;
                range
            })
            .to_vec()
    }

    /// Prefix IDs this packet refers to, in its child list or from codes in its token streams.
    fn referenced_ids(&self) -> Vec<u16> {
        let mut ids = self.child_ids().unwrap_or_default();
        ids.extend(self.comment_subdoc_pid());
        for range in self.stream_ranges() {
            if let Ok(tokens) = super::stream::decode_document_area(&self.data[range]) {
                ids.extend(token_prefix_ids(&tokens));
            }
        }
        ids.retain(|&id| id != 0);
        ids
    }

    /// Human-readable name for common packet types.
    pub fn packet_type_name(&self) -> &'static str {
        match self.packet_type {
            0x00 => "Empty/Unused",
            0x01 => "Document Flags/General",
            PACKET_DOCUMENT_SETTINGS => "Document Settings",
            PACKET_SUBDOCUMENT => "Subdocument",
            PACKET_BOOKMARK_DATA => "Bookmark Data",
            PACKET_PAGE_COUNT => "Page Count",
            PACKET_COUNTERS_DATA => "Counters Data",
            PACKET_EXTENDED_DOC_SUMMARY => "Extended Document Summary",
            PACKET_COMMENT_REF => "Comment Reference",
            0x20 => "Matched Font Descriptor",
            0x21 => "Printer Font Table",
            0x22 => "Typeface Selection",
            PACKET_PRINTER_SELECTION => "Printer Selection",
            PACKET_INITIAL_FONT => "Initial Font",
            PACKET_STYLE_DATA => "Style Data",
            PACKET_OUTLINE_STYLE => "Outline Style",
            PACKET_DOCUMENT_DATES => "Shared/Personal File Dates",
            0x40 => "Graphics Data Reference",
            0x42 => "Line/Border Style",
            0x43 => "Fill Style",
            0x44 => "Border Overrides",
            0x4E => "Check As You Go State",
            PACKET_DESIRED_FONT => "Desired Font Descriptor",
            0x56 => "Font/Style Map",
            0x59 => "Graphics Box Position",
            PACKET_PREFIX_TIMESTAMP => "Prefix Time Stamp",
            PACKET_PAGE_NUM_FORMAT => "Page Number Format",
            0x6D => "World Wide Web Settings",
            0x6F => "Graphics Data",
            PACKET_FORMATTER_UNDO_STATE => "Formatter Undo State",
            _ => "Unknown",
        }
    }

    /// Return the inner WP token stream byte slice for a type-`0x08` Subdocument packet.
    ///
    /// Verified on 1,258/1,258 corpus packets: 10-byte header `<count: u16, inner_off: u32, inner_len: u32>`.
    pub fn subdocument_stream_bytes(&self) -> Option<&[u8]> {
        if self.packet_type != PACKET_SUBDOCUMENT || self.data.len() < 10 {
            return None;
        }
        let inner_off = usize::try_from(u32::from_le_bytes([
            self.data[2],
            self.data[3],
            self.data[4],
            self.data[5],
        ]))
        .ok()?;
        let inner_len = usize::try_from(u32::from_le_bytes([
            self.data[6],
            self.data[7],
            self.data[8],
            self.data[9],
        ]))
        .ok()?;
        if inner_off < 10 {
            return None;
        }
        let end = inner_off.checked_add(inner_len)?;
        if end > self.data.len() {
            return None;
        }
        Some(&self.data[inner_off..end])
    }

    /// Wrap an encoded WP token stream in a type-`0x08` Subdocument packet payload.
    pub fn make_subdocument_data(inner_stream: &[u8]) -> Vec<u8> {
        let len_u32 = u32::try_from(inner_stream.len()).expect("subdocument stream exceeds u32::MAX");
        let total = 10usize
            .checked_add(inner_stream.len())
            .expect("subdocument packet size overflow");
        let mut data = Vec::with_capacity(total);
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&10u32.to_le_bytes());
        data.extend_from_slice(&len_u32.to_le_bytes());
        data.extend_from_slice(inner_stream);
        data
    }

    /// Decode the UTF-16LE format string from a type-`0x62` Page Number Format packet.
    ///
    /// Preserves WP placeholders (`'\u{F920}'` = `[Pg #]`, `'\u{F924}'` = `[Total Pgs]`).
    pub fn page_num_format_string(&self) -> Option<String> {
        if self.packet_type != PACKET_PAGE_NUM_FORMAT || self.data.len() < 2 {
            return None;
        }
        let mut units = Vec::with_capacity(self.data.len() / 2);
        for chunk in self.data.as_chunks::<2>().0 {
            let unit = u16::from_le_bytes(*chunk);
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        String::from_utf16(&units).ok()
    }

    /// Encode a format string as a null-terminated UTF-16LE type-`0x62` packet payload.
    pub fn make_page_num_format_data(fmt: &str) -> Vec<u8> {
        let cap = fmt
            .len()
            .checked_add(1)
            .and_then(|n| n.checked_mul(2))
            .expect("page number format packet size overflow");
        let mut data = Vec::with_capacity(cap);
        for unit in fmt.encode_utf16() {
            data.extend_from_slice(&unit.to_le_bytes());
        }
        data.extend_from_slice(&0u16.to_le_bytes());
        data
    }

    /// The description of a style, which is empty for WP's own.
    pub fn style_description(&self) -> String {
        let end = |i: usize| self.data.get(i..i + 2).map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])));
        if self.packet_type != PACKET_STYLE_DATA || self.data.get(32..36) == self.data.get(36..40) {
            return String::new();
        }
        let bytes = self.data.get(end(30)..end(6)).unwrap_or_default();
        decode_utf16le_nul_terminated(bytes)
    }

    fn set_style_description(&mut self, text: &str) {
        let end = |i: usize| self.data.get(i..i + 2).map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])));
        let (from, to) = (end(30), end(6));
        if self.packet_type != PACKET_STYLE_DATA || self.data.get(32..36) == self.data.get(36..40) || from > to || to > self.data.len() {
            return;
        }
        let mut bytes: Vec<u8> = text.encode_utf16().take(120).flat_map(u16::to_le_bytes).collect();
        bytes.extend([0, 0]);
        let codes = (from + bytes.len()) as u32;
        self.data.splice(from..to, bytes);
        self.data[6..10].copy_from_slice(&codes.to_le_bytes());
    }

    /// Decode a type-`0x30` Style Data packet. Returns `None` for empty/deleted slots (`02 00 ff ff`).
    pub fn parse_style_data(&self) -> Option<StyleDefinition> {
        if self.packet_type != PACKET_STYLE_DATA || self.data.len() < 36 {
            return None;
        }
        // Bytes 2 and 3 name the style the Enter key goes on with.
        if self.data[0..2] != [1, 0] || self.data[4..6] != [4, 0] {
            return None;
        }
        let off_codes = usize::try_from(u32::from_le_bytes(self.data[6..10].try_into().ok()?)).ok()?;
        let len_on1 = usize::try_from(u32::from_le_bytes(self.data[10..14].try_into().ok()?)).ok()?;
        let len_on2 = usize::try_from(u32::from_le_bytes(self.data[14..18].try_into().ok()?)).ok()?;
        let len_off1 = usize::try_from(u32::from_le_bytes(self.data[18..22].try_into().ok()?)).ok()?;
        let len_off2 = usize::try_from(u32::from_le_bytes(self.data[22..26].try_into().ok()?)).ok()?;
        if off_codes < 36 || off_codes > self.data.len() {
            return None;
        }
        let total_codes = len_on1
            .checked_add(len_on2)?
            .checked_add(len_off1)?
            .checked_add(len_off2)?;
        if off_codes.checked_add(total_codes)? > self.data.len() {
            return None;
        }
        let kind = StyleKind::from_u8(self.data[26])?;
        let hash = u16::from_le_bytes([self.data[28], self.data[29]]);
        let name_end = u16::from_le_bytes([self.data[30], self.data[31]]) as usize;
        // WP's own styles have a number there. A name of one letter ends at the same place, and no letter has such
        // a number: WP writes those from 0x80 on with their character set.
        let sys_id = u32::from_le_bytes(self.data[32..36].try_into().ok()?);
        let (name, system_id) = if name_end == 0x24 && (0x80..0x100).contains(&sys_id) {
            let nm = system_style_name(sys_id)
                .map(str::to_string)
                .unwrap_or_else(|| format!("Style_0x{sys_id:X}"));
            (nm, Some(sys_id))
        } else if name_end >= 34 && name_end <= off_codes {
            let name_bytes = &self.data[32..name_end];
            let mut units = Vec::with_capacity(name_bytes.len() / 2);
            for chunk in name_bytes.as_chunks::<2>().0 {
                let u = u16::from_le_bytes(*chunk);
                if u == 0 {
                    break;
                }
                units.push(u);
            }
            let mut name = String::with_capacity(units.len());
            for c in char::decode_utf16(units) {
                let c = c.ok()?;
                let wp = u16::try_from(u32::from(c)).ok().map(u16::to_le_bytes).filter(|b| (1..=15).contains(&b[1]));
                let shown = wp.and_then(|[n, set]| crate::wp_charsets::wp_extended_char_to_unicode(set, n));
                name.push(shown.unwrap_or(c));
            }
            (name, None)
        } else {
            return None;
        };

        let s1 = off_codes;
        let s2 = s1.checked_add(len_on1)?;
        let s3 = s2.checked_add(len_on2)?;
        let s4 = s3.checked_add(len_off1)?;
        let s5 = s4.checked_add(len_off2)?;
        let decode = |slice: &[u8]| {
            if slice.is_empty() {
                Vec::new()
            } else {
                super::stream::decode_document_area(slice).unwrap_or_default()
            }
        };

        Some(StyleDefinition {
            pid: self.id,
            name,
            system_id,
            kind,
            hash,
            on_part1: decode(&self.data[s1..s2]),
            on_part2: decode(&self.data[s2..s3]),
            off_part1: decode(&self.data[s3..s4]),
            off_part2: decode(&self.data[s4..s5]),
        })
    }

    /// Encode a Style Data (`0x30`) packet payload matching live WP 8.1 binary layout.
    pub fn make_style_data(
        name: &str,
        kind: StyleKind,
        hash: u16,
        on_part1: &[Token],
        on_part2: &[Token],
        off_part1: &[Token],
        off_part2: &[Token],
    ) -> Vec<u8> {
        let b_on1 = super::stream::encode_document_area(on_part1);
        let b_on2 = super::stream::encode_document_area(on_part2);
        let b_off1 = super::stream::encode_document_area(off_part1);
        let b_off2 = super::stream::encode_document_area(off_part2);

        let sys_id = system_style_id_for_name(name);
        let (name_end_off, off_codes, name_bytes) = if let Some(sid) = sys_id {
            let mut nb = Vec::with_capacity(8);
            nb.extend_from_slice(&sid.to_le_bytes());
            nb.extend_from_slice(&sid.to_le_bytes());
            (0x24u16, 40usize, nb)
        } else {
            let mut nb = Vec::new();
            for c in name.chars() {
                // Other characters than those of ASCII stand there as set and number.
                let wp = crate::wp_charsets::unicode_to_wp_extended_char(c).filter(|_| !c.is_ascii());
                match wp {
                    Some((set, n)) => nb.extend_from_slice(&[n, set]),
                    None => c.encode_utf16(&mut [0; 2]).iter().for_each(|u| nb.extend_from_slice(&u.to_le_bytes())),
                }
            }
            nb.extend_from_slice(&0u16.to_le_bytes());
            let name_end = 32 + nb.len();
            nb.extend_from_slice(&0u16.to_le_bytes()); // 2-byte zero pad before off_codes
            (name_end as u16, 32 + nb.len(), nb)
        };

        let mut out = Vec::with_capacity(off_codes + b_on1.len() + b_on2.len() + b_off1.len() + b_off2.len());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&(off_codes as u32).to_le_bytes());
        out.extend_from_slice(&(b_on1.len() as u32).to_le_bytes());
        out.extend_from_slice(&(b_on2.len() as u32).to_le_bytes());
        out.extend_from_slice(&(b_off1.len() as u32).to_le_bytes());
        out.extend_from_slice(&(b_off2.len() as u32).to_le_bytes());
        out.push(kind as u8);
        out.push(kind.default_flags());
        out.extend_from_slice(&hash.to_le_bytes());
        out.extend_from_slice(&name_end_off.to_le_bytes());
        out.extend_from_slice(&name_bytes);
        out.extend_from_slice(&b_on1);
        out.extend_from_slice(&b_on2);
        out.extend_from_slice(&b_off1);
        out.extend_from_slice(&b_off2);
        out
    }

    /// Extract the UTF-16LE font face name from a Desired Font (`0x55`) packet, if valid.
    pub fn desired_font_name(&self) -> Option<String> {
        if self.packet_type != PACKET_DESIRED_FONT || self.data.len() < 26 {
            return None;
        }
        let name_bytes = &self.data[24..];
        let mut units = Vec::with_capacity(name_bytes.len() / 2);
        for chunk in name_bytes.as_chunks::<2>().0 {
            let unit = u16::from_le_bytes(*chunk);
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        if units.is_empty() {
            return None;
        }
        String::from_utf16(&units).ok()
    }

    /// Full name of the installed face that WP 8.1 lays text out with for a Desired Font (`0x55`).
    pub fn layout_face(&self) -> Option<FontName> {
        if self.packet_type != PACKET_DESIRED_FONT {
            return None;
        }
        let name = self.desired_font_name();
        let face = crate::font_choice::layout_face(&self.data, name.as_deref())?;
        Some(FontName::drawn_in(&face, crate::font_choice::screen_face(&self.data, name.as_deref(), &face)))
    }
}

fn font_descriptor(start: &[u8], font_name: &str) -> Vec<u8> {
    // Name with the end WP 8.1 writes for the fonts in its own list.
    let mut tail: Vec<u8> = font_name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    tail.extend_from_slice(&[0; 8]);
    let mut data = start.to_vec();
    data.extend_from_slice(&u16::try_from(tail.len()).unwrap_or(u16::MAX).to_le_bytes());
    data.extend_from_slice(&tail);
    data
}

/// Complete parsed prefix area of a WordPerfect 6/7/8 document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WpdPrefix {
    pub header: WpdHeader,
    /// Bytes between offset 16 and `header.index_area_ptr` (496 bytes on standard WP 6/7/8 files).
    pub extended_header: Vec<u8>,
    pub index_header_flags: u8,
    pub index_header_reserved1: u8,
    pub index_header_reserved: [u8; 10],
    /// Ordered 1-based prefix packet slots (empty slots are preserved to keep PIDs intact).
    pub packets: Vec<PrefixPacket>,
    /// File details without meaning, kept so that an unedited document is saved unchanged.
    #[serde(default)]
    pub leftovers: FileLeftovers,
    /// `true` until the document is loaded from a file. WP ends a new prefix with packets about
    /// the whole document; they are added on saving so that packets created while editing keep
    /// the prefix IDs that WP gives them.
    #[serde(default)]
    pub new_document: bool,
}

/// What a file holds beyond packets and document text. All of it is empty for nearly all files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileLeftovers {
    /// Prefix IDs of empty slots whose data offset is not the usual one (see [`EmptySlotOffset`]).
    pub odd_empty_slots: Vec<(u16, EmptySlotOffset)>,
    /// Bytes after the file size recorded in the extended header.
    pub trailing: Vec<u8>,
    /// SHA-256 of the document area, if the file stores lower use counts than its codes need.
    /// The counts are corrected once the text differs.
    #[serde(default)]
    pub low_counts_area: Option<String>,
    /// Packets for which WP itself stored lower use counts than the codes need: ID, shown and
    /// hidden uses when the file was loaded. These counts stay until an edit adds uses.
    #[serde(default)]
    pub low_counts: Vec<(u16, u16, u16)>,
}

/// Data offset stored in the index entry of a packet without data. WP repeats the offset of the
/// previous packet for unused slots (type 0) and stores the next free offset for other types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmptySlotOffset {
    Zero,
    Previous,
    Next,
}

impl EmptySlotOffset {
    fn usual(packet_type: u8) -> Self {
        if packet_type == 0 {
            Self::Previous
        } else {
            Self::Next
        }
    }
}

impl WpdPrefix {
    /// Parse the header, extended header, index table, and all prefix packets from a `.wpd` buffer.
    pub fn parse(bytes: &[u8]) -> Result<Self, WpdError> {
        if bytes.len() >= 4 && bytes[0..4] == OLE_COMPOUND_MAGIC {
            return Err(WpdError::UnsupportedContainer(
                "OLE compound document wrapper is not yet supported".to_string(),
            ));
        }

        let header = parse_header(bytes)?;
        if header.encryption_key != 0 {
            return Err(WpdError::EncryptedDocument(header.encryption_key));
        }
        if header.product_type != 1 || header.file_type != 10 || header.major_version != 2 {
            return Err(WpdError::UnsupportedVersion {
                product_type: header.product_type,
                file_type: header.file_type,
                major_version: header.major_version,
                minor_version: header.minor_version,
            });
        }

        // WP 8.1's `cvt` writes 0 here: no extended header, index table straight after the header.
        let index_start = match header.index_area_ptr {
            0 => WPD_HEADER_LEN,
            ptr => usize::from(ptr),
        };
        if index_start < WPD_HEADER_LEN
            || index_start
                .checked_add(WPD_INDEX_ENTRY_LEN)
                .is_none_or(|end| end > bytes.len())
        {
            return Err(WpdError::InvalidIndexArea {
                offset: index_start,
                file_len: bytes.len(),
            });
        }

        let doc_area_ptr = usize::try_from(header.doc_area_ptr).map_err(|_| {
            WpdError::InvalidDocAreaOffset {
                offset: usize::MAX,
                file_len: bytes.len(),
            }
        })?;
        if doc_area_ptr > bytes.len() || doc_area_ptr < index_start + WPD_INDEX_ENTRY_LEN {
            return Err(WpdError::InvalidDocAreaOffset {
                offset: doc_area_ptr,
                file_len: bytes.len(),
            });
        }

        let extended_header = bytes[WPD_HEADER_LEN..index_start].to_vec();

        let index_header_flags = bytes[index_start];
        let index_header_reserved1 = bytes[index_start + 1];
        let num_indices =
            u16::from_le_bytes([bytes[index_start + 2], bytes[index_start + 3]]) as usize;
        let mut index_header_reserved = [0u8; 10];
        index_header_reserved.copy_from_slice(&bytes[index_start + 4..index_start + 14]);

        let index_table_end = index_start
            .checked_add(num_indices.checked_mul(WPD_INDEX_ENTRY_LEN).ok_or(
                WpdError::InvalidIndexArea {
                    offset: index_start,
                    file_len: bytes.len(),
                },
            )?)
            .ok_or(WpdError::InvalidIndexArea {
                offset: index_start,
                file_len: bytes.len(),
            })?;
        if index_table_end > bytes.len() {
            return Err(WpdError::InvalidIndexArea {
                offset: index_table_end,
                file_len: bytes.len(),
            });
        }

        let slot_count = num_indices.saturating_sub(1);
        let mut packets = Vec::with_capacity(slot_count);
        let mut leftovers = FileLeftovers::default();
        let (mut previous_offset, mut next_offset) = (0usize, index_table_end);
        for slot in 1..=slot_count {
            let slot_id = u16::try_from(slot).map_err(|_| WpdError::InvalidIndexArea {
                offset: index_start,
                file_len: bytes.len(),
            })?;
            let off = slot
                .checked_mul(WPD_INDEX_ENTRY_LEN)
                .and_then(|o| index_start.checked_add(o))
                .ok_or(WpdError::InvalidIndexArea {
                    offset: index_start,
                    file_len: bytes.len(),
                })?;
            let flags = bytes[off];
            let packet_type = bytes[off + 1];
            let use_count = u16::from_le_bytes([bytes[off + 2], bytes[off + 3]]);
            let hidden_count = u16::from_le_bytes([bytes[off + 4], bytes[off + 5]]);
            let raw_data_size = u32::from_le_bytes([
                bytes[off + 6],
                bytes[off + 7],
                bytes[off + 8],
                bytes[off + 9],
            ]);
            let raw_data_offset = u32::from_le_bytes([
                bytes[off + 10],
                bytes[off + 11],
                bytes[off + 12],
                bytes[off + 13],
            ]);
            let data_size = usize::try_from(raw_data_size).map_err(|_| {
                WpdError::InvalidPacketBounds {
                    id: slot_id,
                    offset: usize::MAX,
                    size: usize::MAX,
                    limit: bytes.len(),
                }
            })?;
            let data_offset = usize::try_from(raw_data_offset).map_err(|_| {
                WpdError::InvalidPacketBounds {
                    id: slot_id,
                    offset: usize::MAX,
                    size: data_size,
                    limit: bytes.len(),
                }
            })?;

            let data = if data_size == 0 {
                let usual = EmptySlotOffset::usual(packet_type);
                let candidates = [
                    (EmptySlotOffset::Previous, previous_offset),
                    (EmptySlotOffset::Next, next_offset),
                    (EmptySlotOffset::Zero, 0),
                ];
                if !candidates.contains(&(usual, data_offset)) {
                    let odd = candidates.iter().find(|(_, off)| *off == data_offset);
                    leftovers.odd_empty_slots.extend(odd.map(|(kind, _)| (slot_id, *kind)));
                }
                previous_offset = data_offset;
                Vec::new()
            } else {
                let end = data_offset
                    .checked_add(data_size)
                    .ok_or(WpdError::InvalidPacketBounds {
                        id: slot_id,
                        offset: data_offset,
                        size: data_size,
                        limit: bytes.len(),
                    })?;
                if end > bytes.len() {
                    return Err(WpdError::InvalidPacketBounds {
                        id: slot_id,
                        offset: data_offset,
                        size: data_size,
                        limit: bytes.len(),
                    });
                }
                previous_offset = data_offset;
                next_offset = end;
                bytes[data_offset..end].to_vec()
            };

            packets.push(PrefixPacket {
                id: slot_id,
                flags,
                packet_type,
                use_count,
                hidden_count,
                data,
            });
        }

        let mut prefix = Self {
            header,
            extended_header,
            index_header_flags,
            index_header_reserved1,
            index_header_reserved,
            packets,
            leftovers,
            new_document: false,
        };
        let doc_area_end = doc_area_ptr + prefix.doc_area_slice(bytes)?.len();
        prefix.leftovers.trailing = bytes[doc_area_end..].to_vec();
        Ok(prefix)
    }

    /// Look up a prefix packet by its 1-based prefix ID.
    pub fn packet_by_id(&self, id: u16) -> Option<&PrefixPacket> {
        if id == 0 {
            return None;
        }
        self.packets.get((id - 1) as usize)
    }

    /// Prefix ID and size of the initial font as stored in the Initial Font (`0x25`) packet.
    pub(crate) fn initial_font_id_and_size(&self) -> (u16, u16) {
        self.packets
            .iter()
            .filter(|p| p.packet_type == PACKET_INITIAL_FONT)
            .find_map(|p| match p.data[..] {
                [_, _, a, b, c, d, ..] => Some((u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]))),
                _ => None,
            })
            .unwrap_or((1, 600))
    }

    /// Return the document's initial font `(face_name, size_50pt)` from packet `0x25`.
    ///
    /// WP 6/7/8 stores the Initial Font packet payload as `[count_u16, font_pid_u16, size_50pt_u16]`,
    /// where `size_50pt = 600` represents `12.0 pt`.
    pub fn initial_font(&self) -> Option<(String, u32)> {
        let (font_pkt, size_50pt) = self.initial_font_packet()?;
        Some((font_pkt.desired_font_name()?, size_50pt))
    }

    /// The face that WP 8.1 lays out the initial font with, and its size.
    pub fn initial_layout_face(&self) -> Option<(FontName, u32)> {
        let (font_pkt, size_50pt) = self.initial_font_packet()?;
        Some((font_pkt.layout_face()?, size_50pt))
    }

    fn initial_font_packet(&self) -> Option<(&PrefixPacket, u32)> {
        let pkt = self
            .packets
            .iter()
            .find(|p| p.packet_type == PACKET_INITIAL_FONT && p.data.len() >= 6)?;
        let font_pid = u16::from_le_bytes([pkt.data[2], pkt.data[3]]);
        let size_50pt = u16::from_le_bytes([pkt.data[4], pkt.data[5]]) as u32;
        if size_50pt == 0 {
            return None;
        }
        Some((self.packet_by_id(font_pid)?, size_50pt))
    }

    /// Slice the document area from `bytes`, honoring the extended header `file_size` when valid.
    pub fn doc_area_slice<'a>(&self, bytes: &'a [u8]) -> Result<&'a [u8], WpdError> {
        let start = usize::try_from(self.header.doc_area_ptr).map_err(|_| {
            WpdError::InvalidDocAreaOffset {
                offset: usize::MAX,
                file_len: bytes.len(),
            }
        })?;
        if start > bytes.len() {
            return Err(WpdError::InvalidDocAreaOffset {
                offset: start,
                file_len: bytes.len(),
            });
        }
        let end = if self.extended_header.len() >= 8 {
            let file_size = usize::try_from(u32::from_le_bytes([
                self.extended_header[4],
                self.extended_header[5],
                self.extended_header[6],
                self.extended_header[7],
            ]))
            .ok();
            match file_size {
                Some(fs) if fs >= start && fs <= bytes.len() => fs,
                _ => bytes.len(),
            }
        } else {
            bytes.len()
        };
        Ok(&bytes[start..end])
    }

    /// Serialize this prefix together with an encoded document area, recomputing
    /// `index_area_ptr`, packet offsets, `doc_area_ptr`, and the extended header `file_size`.
    pub fn serialize_with_doc_area(&self, doc_area: &[u8]) -> Vec<u8> {
        self.serialize_with_page_count(doc_area, None)
    }

    /// Like [`Self::serialize_with_doc_area`]; a new document also gets the closing packets that
    /// WP 8.1 writes when undo items are not saved with the document. Without a known page count
    /// it is taken from the hard pages.
    pub(crate) fn serialize_with_page_count(&self, doc_area: &[u8], page_count: Option<usize>) -> Vec<u8> {
        let tokens = super::stream::decode_codes(doc_area).unwrap_or_default();
        if !self.new_document {
            let low = self.low_use_counts(&tokens);
            let as_loaded = |sum: &String| *sum == crate::sha256_hex(doc_area);
            if low.is_empty() || self.leftovers.low_counts_area.as_ref().is_some_and(as_loaded) {
                return self.serialize_packets(doc_area);
            }
            let mut full = self.clone();
            full.raise_use_counts(&low);
            return full.serialize_packets(doc_area);
        }
        let mut full = self.clone();
        let mut hard_pages = 0usize;
        let mut font_uses = std::collections::BTreeMap::<u16, u16>::new();
        for tok in &tokens {
            match tok {
                Token::RawVariable(v) if v.group == 0xD4 && matches!(v.subgroup, 0x1A | 0x1B) => {
                    let uses = font_uses.entry(v.prefix_ids().first().copied().unwrap_or(0)).or_default();
                    *uses = uses.saturating_add(1);
                }
                _ if matches!(*tok.typed(), Token::HardPage) => hard_pages += 1,
                _ => {}
            }
        }
        // WP counts one use for the initial font and one for every code naming a font.
        for p in full.packets.iter_mut().filter(|p| p.packet_type == PACKET_DESIRED_FONT) {
            if let Some(uses) = font_uses.get(&p.id) {
                p.use_count = uses.saturating_add(u16::from(p.id == 1));
            }
        }
        let low = full.low_use_counts(&tokens);
        full.raise_use_counts(&low);
        let page_count = page_count.unwrap_or(hard_pages + 1);
        let pages = u16::try_from(page_count).unwrap_or(u16::MAX);
        full.append_packet(0x08, PACKET_FORMATTER_UNDO_STATE, 1, vec![0; 4]);
        // WP leaves memory remains in bytes 8..20, different on every run.
        full.append_packet(0x08, PACKET_DOCUMENT_DATES, 1, vec![0; 20]);
        if !full.packets.iter().any(|p| p.packet_type == PACKET_DOCUMENT_SETTINGS) {
            full.append_packet(0x08, PACKET_DOCUMENT_SETTINGS, 1, DOCUMENT_SETTINGS.to_vec());
        }
        full.append_packet(0x08, PACKET_PAGE_COUNT, 1, pages.to_le_bytes().to_vec());
        if !full.packets.iter().any(|p| p.packet_type == 0x6D) {
            full.append_packet(0x09, 0x6D, 1, crate::web_page::web_settings());
        }
        full.serialize_packets(doc_area)
    }

    /// Uses of every packet as WP 8.1 counts them: the codes in `tokens` and in the packets, and
    /// the child lists of packets. The second number counts codes that are kept only for Undo.
    fn packet_uses(&self, tokens: &[Token]) -> Vec<(u16, u16)> {
        fn add(uses: &mut [(u16, u16)], pid: u16, hidden: bool) {
            if let Some((shown, undone)) = usize::from(pid).checked_sub(1).and_then(|i| uses.get_mut(i)) {
                let count = if hidden { undone } else { shown };
                *count = count.saturating_add(1);
            }
        }
        fn add_codes(uses: &mut [(u16, u16)], tokens: &[Token]) {
            let mut undone = 0usize;
            for t in tokens {
                match t {
                    Token::RawFixed { code: 0xF1, payload } => match payload.first() {
                        Some(0) => undone += 1,
                        Some(1) => undone = undone.saturating_sub(1),
                        _ => {}
                    },
                    Token::RawVariable(v) => {
                        v.prefix_ids().into_iter().for_each(|pid| add(uses, pid, undone > 0));
                    }
                    _ => {}
                }
            }
        }
        let mut uses = vec![(0, 0); self.packets.len()];
        add_codes(&mut uses, tokens);
        for p in &self.packets {
            p.child_ids().unwrap_or_default().into_iter().for_each(|pid| add(&mut uses, pid, false));
            if let Some(pid) = p.comment_subdoc_pid().filter(|_| p.flags & 1 == 0) {
                add(&mut uses, pid, false);
            }
            for range in p.stream_ranges() {
                if let Ok(tokens) = super::stream::decode_codes(&p.data[range]) {
                    add_codes(&mut uses, &tokens);
                }
            }
        }
        uses
    }

    /// Packets whose stored use counts are too low for `tokens`, with the counts they need.
    /// WP 8.1 frees a packet when its count reaches zero, and then hangs or ends if another code
    /// still names it. Counts that are too high do no harm.
    fn low_use_counts(&self, tokens: &[Token]) -> Vec<(usize, u16, u16)> {
        let mut low = Vec::new();
        for (i, (p, (mut shown, hidden))) in self.packets.iter().zip(self.packet_uses(tokens)).enumerate() {
            if p.packet_type == 0 || p.data.is_empty() || (shown, hidden) == (0, 0) {
                continue;
            }
            // Styles have one more use: the list of styles.
            if matches!(p.packet_type, PACKET_STYLE_DATA | PACKET_OUTLINE_STYLE | 0x41..=0x44) {
                shown = shown.saturating_add(1);
            }
            let as_loaded =
                self.leftovers.low_counts.iter().any(|&(pid, s, h)| pid == p.id && shown <= s && hidden <= h);
            if (shown > p.use_count || hidden > p.hidden_count) && !as_loaded {
                low.push((i, shown.max(p.use_count), hidden.max(p.hidden_count)));
            }
        }
        low
    }

    fn raise_use_counts(&mut self, low: &[(usize, u16, u16)]) {
        for &(i, shown, hidden) in low {
            self.packets[i].use_count = shown;
            self.packets[i].hidden_count = hidden;
        }
    }

    /// Remember the use counts that are too low in a file. Some files of WP have a few, mostly of
    /// fonts; an edit elsewhere leaves them alone. Earlier versions of this program let two notes,
    /// boxes or comments share one text; such counts are corrected as soon as the text is edited.
    pub(crate) fn note_low_use_counts(&mut self, tokens: &[Token], doc_area: &[u8]) {
        let low = self.low_use_counts(tokens);
        if low.is_empty() {
            return;
        }
        // Separator lines of notes (`D1`) may share a packet, also in files of WP.
        let own: std::collections::BTreeSet<u16> = tokens
            .iter()
            .filter(|t| matches!(t, Token::RawVariable(v) if v.group != 0xD1))
            .flat_map(|t| token_prefix_ids(std::slice::from_ref(t)))
            .filter(|&pid| self.is_own_packet(pid))
            .collect();
        for (i, shown, hidden) in low {
            let pid = self.packets[i].id;
            if !own.contains(&pid) {
                self.leftovers.low_counts.push((pid, shown, hidden));
            }
        }
        if !self.low_use_counts(tokens).is_empty() {
            self.leftovers.low_counts_area = Some(crate::sha256_hex(doc_area));
        }
    }

    /// `true` for packets that belong to one code only: the text of notes, headers, boxes,
    /// captions and comments, and the path of a link to a subdocument. WP 8.1 gives every copy of such a code packets of its own; fonts,
    /// styles, pictures and borders are shared.
    fn is_own_packet(&self, pid: u16) -> bool {
        self.packet_by_id(pid)
            .is_some_and(|p| {
                matches!(p.packet_type, PACKET_SUBDOCUMENT | PACKET_COMMENT_REF | PACKET_SUBDOC_PATH)
                    && !p.data.is_empty()
            })
    }

    /// Give codes in `new` packets of their own (see [`Self::is_own_packet`]) when their packets
    /// belong to an earlier code in `new` or to one in `old`.
    pub(crate) fn separate_own_packets<'a>(
        &mut self,
        old: impl IntoIterator<Item = &'a Token>,
        new: &mut [Token],
    ) {
        if !token_prefix_ids(new).any(|pid| self.is_own_packet(pid)) {
            return;
        }
        let mut used = vec![false; self.packets.len() + 1];
        for t in old {
            if let Token::RawVariable(v) = t {
                for pid in v.prefix_ids() {
                    if let Some(u) = used.get_mut(usize::from(pid)) {
                        *u = true;
                    }
                }
            }
        }
        // Both codes around the text of a subdocument have the packet of its link.
        let mut open_subdocs = Vec::new();
        for t in new {
            let Token::RawVariable(v) = t else { continue };
            if (v.group, v.subgroup) == (0xD4, 0x0F) {
                if let Some(map) = open_subdocs.pop() {
                    v.remap_prefix_ids(&map);
                    continue;
                }
            }
            let mut map = BTreeMap::new();
            for pid in v.prefix_ids() {
                let taken = used.get_mut(usize::from(pid)).is_some_and(|u| std::mem::replace(u, true));
                if taken && !map.contains_key(&pid) && self.is_own_packet(pid) {
                    if let Some(copy) = self.copy_own_packet(pid, 0) {
                        map.insert(pid, copy);
                    }
                }
            }
            if !map.is_empty() {
                v.remap_prefix_ids(&map);
            }
            if (v.group, v.subgroup) == (0xD4, 0x0E) {
                open_subdocs.push(map);
            }
        }
    }

    /// Append a copy of packet `pid` and of the packets that only it uses.
    fn copy_own_packet(&mut self, pid: u16, depth: usize) -> Option<u16> {
        // Packet numbers have 16 bits, and saving adds a few more. Without room the packet stays
        // shared, which its use count allows.
        if self.packets.len() >= MAX_COPIED_PACKETS || depth > 8 {
            return None;
        }
        let mut pkt = self.packet_by_id(pid)?.clone();
        let new_pid = self.append_packet(pkt.flags, pkt.packet_type, 1, Vec::new());
        if let Some(copy) = pkt.comment_subdoc_pid().and_then(|text| self.copy_own_packet(text, depth + 1)) {
            pkt.data[2..4].copy_from_slice(&copy.to_le_bytes());
        }
        for range in pkt.stream_ranges() {
            let Ok(mut tokens) = super::stream::decode_document_area(&pkt.data[range.clone()]) else {
                continue;
            };
            let mut changed = false;
            for t in &mut tokens {
                let Token::RawVariable(v) = t else { continue };
                let mut map = BTreeMap::new();
                for child in v.prefix_ids() {
                    if child != pid && self.is_own_packet(child) {
                        map.extend(self.copy_own_packet(child, depth + 1).map(|copy| (child, copy)));
                    }
                }
                changed |= !map.is_empty();
                v.remap_prefix_ids(&map);
            }
            let bytes = super::stream::encode_document_area(&tokens);
            if changed && bytes.len() == range.len() {
                pkt.data[range].copy_from_slice(&bytes);
            }
        }
        self.packets[usize::from(new_pid) - 1].data = pkt.data;
        Some(new_pid)
    }

    fn serialize_packets(&self, doc_area: &[u8]) -> Vec<u8> {
        let index_area_ptr = WPD_HEADER_LEN
            .checked_add(self.extended_header.len())
            .expect("WPD index area offset overflow");
        let num_indices = 1usize
            .checked_add(self.packets.len())
            .expect("WPD index count overflow");
        let num_indices_u16 = u16::try_from(num_indices).expect("WPD index count exceeds u16::MAX");
        let index_table_len = num_indices
            .checked_mul(WPD_INDEX_ENTRY_LEN)
            .expect("WPD index table length overflow");
        let packets_start = index_area_ptr
            .checked_add(index_table_len)
            .expect("WPD packets start offset overflow");
        let packets_total_len: usize = self.packets.iter().fold(0usize, |acc, p| {
            acc.checked_add(p.data.len())
                .expect("WPD packets total size overflow")
        });
        let doc_area_ptr = packets_start
            .checked_add(packets_total_len)
            .expect("WPD document area offset overflow");
        let total_file_size = doc_area_ptr
            .checked_add(doc_area.len())
            .expect("WPD total file size overflow");

        let mut header = self.header;
        if header.index_area_ptr != 0 || !self.extended_header.is_empty() {
            header.index_area_ptr =
                u16::try_from(index_area_ptr).expect("WPD index_area_ptr exceeds u16::MAX");
        }
        header.doc_area_ptr =
            u32::try_from(doc_area_ptr).expect("WPD doc_area_ptr exceeds u32::MAX");
        let total_file_size_u32 =
            u32::try_from(total_file_size).expect("WPD file size exceeds u32::MAX");

        let mut ext = self.extended_header.clone();
        if ext.len() >= (WPD_FILE_SIZE_OFFSET - WPD_HEADER_LEN) + 4 {
            let off = WPD_FILE_SIZE_OFFSET - WPD_HEADER_LEN;
            ext[off..off + 4].copy_from_slice(&total_file_size_u32.to_le_bytes());
        }

        let mut out = Vec::with_capacity(total_file_size + self.leftovers.trailing.len());
        out.extend_from_slice(&write_header(&header));
        out.extend_from_slice(&ext);

        // Index header (14 bytes).
        out.push(self.index_header_flags);
        out.push(self.index_header_reserved1);
        out.extend_from_slice(&num_indices_u16.to_le_bytes());
        out.extend_from_slice(&self.index_header_reserved);

        // Index records (14 bytes per slot), keeping empty slots in place.
        let mut cursor = packets_start;
        let mut previous = 0usize;
        let mut odd_slots = self.leftovers.odd_empty_slots.iter().peekable();
        for pkt in &self.packets {
            out.push(pkt.flags);
            out.push(pkt.packet_type);
            out.extend_from_slice(&pkt.use_count.to_le_bytes());
            out.extend_from_slice(&pkt.hidden_count.to_le_bytes());
            let size = u32::try_from(pkt.data.len()).expect("WPD packet size exceeds u32::MAX");
            let odd = odd_slots.next_if(|(id, _)| *id == pkt.id).map(|(_, kind)| *kind);
            let kind = if size == 0 {
                odd.unwrap_or_else(|| EmptySlotOffset::usual(pkt.packet_type))
            } else {
                EmptySlotOffset::Next
            };
            previous = match kind {
                EmptySlotOffset::Zero => 0,
                EmptySlotOffset::Previous => previous,
                EmptySlotOffset::Next => cursor,
            };
            let offset = u32::try_from(previous).expect("WPD packet offset exceeds u32::MAX");
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            cursor = cursor
                .checked_add(pkt.data.len())
                .expect("WPD packet cursor overflow");
        }

        // Packet payloads sequentially.
        for pkt in &self.packets {
            if !pkt.data.is_empty() {
                out.extend_from_slice(&pkt.data);
            }
        }

        // Document area.
        out.extend_from_slice(doc_area);
        out.extend_from_slice(&self.leftovers.trailing);
        out
    }

    /// Build a minimal valid WP 8.1 prefix and its matching InitialStyle Global On/Off tokens.
    ///
    /// Includes the 512-byte header+extended header (`index_area_ptr = 0x0200`) and 4 core
    /// packets derived from the documented WP 6/7/8 generic file structure:
    /// - PID 1 (`0x55`): Desired Font Descriptor ("Times New Roman Regular")
    /// - PID 2 (`0x25`): Initial Font (references PID 1, 12pt = 600 WPU)
    /// - PID 3 (`0x30`): Style Data (InitialStyle)
    /// - PID 4 (`0x23`): Printer Selection
    pub fn minimal_wp81() -> (Self, Vec<Token>) {
        let mut extended_header = vec![0u8; (WPD_DEFAULT_INDEX_AREA_PTR as usize) - WPD_HEADER_LEN];
        extended_header[0] = 5; // Extended header version/tag used by WP 8.1
        extended_header[9] = 2; // Second copy of the index area offset (0x0200)

        // PID 1: Desired Font Descriptor (0x55) — 24-byte metrics header + UTF-16LE name.
        let mut desired_font = vec![
            0x28, 0x00, // avg char width (40 WPU)
            0xD6, 0x1E, // ascender height (PSU)
            0xC3, 0x0F, // x height (PSU)
            0x39, 0x08, // descender height (PSU)
            0x00, 0x00, // italic adjust
            0x11, 0x09, // primary family ID
            0x00, // scripting system
            0x00, // primary char set
            0x00, // width (aspect ratio)
            0x5A, // weight
            0x00, 0x1B, 0x01, 0x00, // attributes & flags
            0x8B, 0x14, // general characteristics
            0x36, 0x00, // name length / flags
        ];
        for unit in "Times New Roman Regular".encode_utf16() {
            desired_font.extend_from_slice(&unit.to_le_bytes());
        }
        desired_font.extend_from_slice(&[0u8; 10]); // null terminator + padding (total 80 bytes)

        // PID 2: Initial Font (0x25) — child PID 1, 12pt = 600 WPU (0x0258).
        let initial_font = vec![0x01, 0x00, 0x01, 0x00, 0x58, 0x02];

        // PID 3: Style Data (0x30) — InitialStyle skeleton (40 bytes).
        let style_data = vec![
            0x01, 0x00, 0x00, 0x00, // 1 child ID (0x0000)
            0x04, 0x00, 0x28, 0x00, // style flags/len
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x01, 0x12, 0x02, 0x00, 0x24, 0x00, 0xA1, 0x00, 0x00, 0x00,
            0xA1, 0x00, 0x00, 0x00,
        ];

        // PID 4: Printer Selection (0x23) — WP's own entry when no printer is set up.
        let mut printer = vec![0x00, 0x01];
        for unit in "WordPerfect Default Printer".encode_utf16() {
            printer.extend_from_slice(&unit.to_le_bytes());
        }
        printer.resize(76, 0);
        printer.extend_from_slice(b"default.prs");
        printer.extend_from_slice(&[
            0x00, 0x00, 0x2C, 0x01, 0x08, 0x01, 0x5C, 0x01, 0x2C, 0x01, 0x2C, 0x01, 0x5C, 0x01,
            0x2C, 0x01, 0x08, 0x01, 0xF0,
        ]);
        printer.resize(134, 0);

        let packets = vec![
            PrefixPacket {
                id: 1,
                flags: 0x00,
                packet_type: PACKET_DESIRED_FONT,
                use_count: 1,
                hidden_count: 0,
                data: desired_font,
            },
            PrefixPacket {
                id: 2,
                flags: 0x09,
                packet_type: PACKET_INITIAL_FONT,
                use_count: 1,
                hidden_count: 0,
                data: initial_font,
            },
            PrefixPacket {
                id: 3,
                flags: 0x0B,
                packet_type: PACKET_STYLE_DATA,
                use_count: 2,
                hidden_count: 0,
                data: style_data,
            },
            PrefixPacket {
                id: 4,
                flags: 0x08,
                packet_type: PACKET_PRINTER_SELECTION,
                use_count: 1,
                hidden_count: 0,
                data: printer,
            },
        ];

        let prefix = Self {
            header: WpdHeader::default(),
            extended_header,
            index_header_flags: 0x02,
            index_header_reserved1: 0x00,
            index_header_reserved: [0u8; 10],
            packets,
            leftovers: FileLeftovers::default(),
            new_document: true,
        };

        // Matching Open Style: InitialStyle pair referencing Style Data PID 3.
        // 0xDD 0x0B carries the required 1-byte deletable payload 0x04.
        let open_style_tokens = vec![
            Token::RawVariable(RawVariableFunction::new(
                0xDD,
                0x0A,
                vec![0x83, 0x01, 0x03, 0x00, 0x03, 0x00, 0x02, 0x00, 0x21],
            )),
            Token::RawVariable(RawVariableFunction::new(
                0xDD,
                0x0B,
                vec![0x03, 0x00, 0x00, 0x04],
            )),
        ];

        (prefix, open_style_tokens)
    }

    /// Append a new packet to the prefix table and return its 1-based prefix ID.
    pub fn append_packet(
        &mut self,
        flags: u8,
        packet_type: u8,
        use_count: u16,
        data: Vec<u8>,
    ) -> u16 {
        let id = (self.packets.len() + 1) as u16;
        self.packets.push(PrefixPacket {
            id,
            flags,
            packet_type,
            use_count,
            hidden_count: 0,
            data,
        });
        id
    }

    /// Take a packet away. Its place stays, because codes name packets by their place.
    pub(crate) fn clear_packet(&mut self, pid: u16) {
        if let Some(p) = self.packets.iter_mut().find(|p| p.id == pid) {
            *p = PrefixPacket { id: pid, flags: 0, packet_type: 0, use_count: 0, hidden_count: 0, data: Vec::new() };
        }
    }

    /// Whether a code, in `tokens` or in a packet, or another packet names the packet `pid`.
    pub(crate) fn is_used(&self, pid: u16, tokens: &[Token]) -> bool {
        let codes = super::stream::decode_codes(&super::stream::encode_document_area(tokens)).unwrap_or_default();
        let uses = self.packet_uses(&codes);
        usize::from(pid).checked_sub(1).and_then(|i| uses.get(i)).is_some_and(|u| *u != (0, 0))
    }

    /// Encode `tokens` as a type-`0x08` Subdocument packet and return its 1-based prefix ID.
    pub fn add_subdocument_packet(&mut self, tokens: &[Token]) -> u16 {
        let data = PrefixPacket::make_subdocument_data(&self.encode_text(tokens));
        self.append_packet(0x02, PACKET_SUBDOCUMENT, 1, data)
    }

    /// The bytes of `tokens` in this file, whose bytes may stand for other characters than usual.
    fn encode_text(&self, tokens: &[Token]) -> Vec<u8> {
        match super::ByteCharacters::of(self) {
            Some(characters) => {
                let tokens: Vec<Token> = tokens.iter().map(|t| characters.encode(t).into_owned()).collect();
                super::stream::encode_document_area(&tokens)
            }
            None => super::stream::encode_document_area(tokens),
        }
    }

    /// The text of a type-`0x08` Subdocument packet.
    pub fn subdocument_tokens(&self, pid: u16) -> Option<Vec<Token>> {
        let stream = self.packet_by_id(pid)?.subdocument_stream_bytes()?;
        let mut tokens = super::stream::decode_document_area(stream).ok()?;
        if let Some(characters) = super::ByteCharacters::of(self) {
            characters.decode(&mut tokens);
        }
        Some(tokens)
    }

    /// Replace the encoded token stream inside an existing type-`0x08` Subdocument packet.
    pub fn update_subdocument_packet(&mut self, pid: u16, tokens: &[Token]) -> bool {
        let inner = self.encode_text(tokens);
        let Some(pkt) = self
            .packets
            .iter_mut()
            .find(|p| p.id == pid && p.packet_type == PACKET_SUBDOCUMENT)
        else {
            return false;
        };
        pkt.data = PrefixPacket::make_subdocument_data(&inner);
        true
    }

    /// Store a UTF-16LE Page Number Format string in a type-`0x62` packet and return its PID.
    pub fn add_page_num_format_packet(&mut self, fmt: &str) -> u16 {
        let data = PrefixPacket::make_page_num_format_data(fmt);
        self.append_packet(0x00, PACKET_PAGE_NUM_FORMAT, 1, data)
    }

    /// Find an existing Desired Font (`0x55`) packet matching `font_name` (case-insensitive),
    /// or append one as WP 8.1 writes it for `Roman-WP`, `Helve-WP` and `Courier-WP`, and return
    /// its PID.
    pub fn add_desired_font_packet(&mut self, font_name: &str) -> u16 {
        if let Some(existing) = self.packets.iter().find(|p| {
            p.packet_type == PACKET_DESIRED_FONT
                && p.desired_font_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case(font_name))
        }) {
            return existing.id;
        }

        // Average width, ascent, height of x, descent (all of 10000), slant, family, pitch and
        // weight. WP goes by the name, and by these if it does not have the font.
        const SANS: [&str; 16] = [
            "helve", "arial", "univers", "swiss", "futura", "humanist", "humanst", "sans", "gothic",
            "verdana", "tahoma", "calibri", "geneva", "avant garde", "kabel", "segoe",
        ];
        let lower = font_name.to_ascii_lowercase();
        let header: [u8; 22] = if lower.contains("courier") || lower.contains("mono") {
            [
                0x3C, 0x00, 0xA6, 0x18, 0xF4, 0x10, 0x04, 0x06, 0x00, 0x00, 0x01, 0x39, 0x10, 0x00,
                0x70, 0x60, 0x00, 0x2B, 0x05, 0x00, 0x00, 0x14,
            ]
        } else if SANS.iter().any(|s| lower.contains(s)) {
            [
                0x2C, 0x00, 0x0C, 0x1C, 0x6E, 0x14, 0x16, 0x08, 0x00, 0x00, 0x16, 0x41, 0x10, 0x00,
                0x70, 0x60, 0x00, 0x17, 0x08, 0x00, 0x00, 0x14,
            ]
        } else {
            [
                0x29, 0x00, 0xEA, 0x1A, 0x62, 0x11, 0x34, 0x08, 0x00, 0x00, 0x11, 0x09, 0x10, 0x00,
                0x70, 0x60, 0x00, 0x1B, 0x01, 0x00, 0x00, 0x14,
            ]
        };
        self.append_packet(0x00, PACKET_DESIRED_FONT, 1, font_descriptor(&header, font_name))
    }

    /// The Desired Font packet with the first 22 bytes and the name given.
    pub(crate) fn add_font_descriptor(&mut self, start: &[u8], font_name: &str) -> u16 {
        let data = font_descriptor(start, font_name);
        let known = self.packets.iter().find(|p| p.packet_type == PACKET_DESIRED_FONT && p.data == data);
        match known {
            Some(p) => p.id,
            None => self.append_packet(0x00, PACKET_DESIRED_FONT, 1, data),
        }
    }

    /// Append a Style Data (`0x30`) packet and return `(pid, hash)`.
    pub fn add_style_data_packet(
        &mut self,
        name: &str,
        kind: StyleKind,
        on_part1: &[Token],
        on_part2: &[Token],
        off_part1: &[Token],
        off_part2: &[Token],
    ) -> (u16, u16) {
        let hash = compute_style_hash(name);
        let data =
            PrefixPacket::make_style_data(name, kind, hash, on_part1, on_part2, off_part1, off_part2);
        let pid = self.append_packet(0x0B, PACKET_STYLE_DATA, 1, data);
        (pid, hash)
    }

    /// Update an existing Style Data (`0x30`) packet's On/Off token definitions in place.
    pub fn update_style_data_packet(
        &mut self,
        pid: u16,
        on_part1: &[Token],
        on_part2: &[Token],
        off_part1: &[Token],
        off_part2: &[Token],
    ) -> bool {
        let Some(pkt) = self
            .packets
            .iter_mut()
            .find(|p| p.id == pid && p.parse_style_data().is_some())
        else {
            return false;
        };
        // Everything around the codes (name, flags, trailing bytes) belongs to the style; keep it.
        let parts = [on_part1, on_part2, off_part1, off_part2].map(super::encode_document_area);
        let field = |i: usize| {
            u32::from_le_bytes([pkt.data[i], pkt.data[i + 1], pkt.data[i + 2], pkt.data[i + 3]]) as usize
        };
        let start = field(6);
        let end = start + field(10) + field(14) + field(18) + field(22);
        pkt.data.splice(start..end, parts.concat());
        for (i, part) in parts.iter().enumerate() {
            let at = 10 + i * 4;
            pkt.data[at..at + 4].copy_from_slice(&(part.len() as u32).to_le_bytes());
        }
        true
    }

    /// Append the default WP 8.1 single-line grid border packet (`0x42`) from live T1 probe.
    pub fn add_default_table_border_packet(&mut self) -> u16 {
        self.add_line_style_packet(crate::codes::BorderEdgeStyle::default())
    }

    /// Append a Graphics Data (`0x6F`) packet (WPG/BMP/PNG/JPEG/TIFF/EPS or equation UTF-8 bytes),
    /// returning its 1-based prefix ID.
    pub fn add_graphics_data_packet(&mut self, raw_bytes: &[u8]) -> u16 {
        self.append_packet(0x00, PACKET_GRAPHICS_DATA, 1, raw_bytes.to_vec())
    }

    /// Return raw bytes of a Graphics Data (`0x6F`) packet by 1-based PID.
    pub fn graphics_data_bytes(&self, pid: u16) -> Option<&[u8]> {
        let pkt = self.packet_by_id(pid)?;
        if pkt.packet_type == PACKET_GRAPHICS_DATA && !pkt.data.is_empty() {
            Some(&pkt.data)
        } else {
            None
        }
    }

    /// Resolve a Graphics Data Reference (`0x40`) packet's child `0x6F` Graphics Data PID, if present.
    pub fn graphics_ref_data_pid(&self, ref_pid: u16) -> Option<u16> {
        let pkt = self.packet_by_id(ref_pid)?;
        if pkt.packet_type == PACKET_GRAPHICS_DATA {
            return Some(ref_pid);
        }
        if pkt.packet_type != PACKET_GRAPHICS_BOX_STYLE {
            return None;
        }
        let child_pids = pkt.child_ids()?;
        child_pids
            .into_iter()
            .find(|&cid| self.graphics_data_bytes(cid).is_some())
    }

    /// The file name of a picture that stays on disk (`Image on Disk`): the packet has only the name.
    pub fn picture_on_disk(&self, pid: u16) -> Option<String> {
        let p = self.packet_by_id(pid).filter(|p| p.packet_type == PACKET_GRAPHICS_BOX_STYLE && p.flags & 1 == 0)?;
        let units = p.data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|u| *u != 0);
        let name: String = char::decode_utf16(units).map(|c| c.unwrap_or('?')).collect();
        (!name.is_empty()).then_some(name)
    }

    /// Return the decoded Extended Document Summary (`0x12`) packet, if present.
    pub fn document_summary(&self) -> Option<DocumentSummary> {
        self.packets
            .iter()
            .find(|p| p.packet_type == PACKET_EXTENDED_DOC_SUMMARY && !p.data.is_empty())
            .and_then(PrefixPacket::parse_document_summary)
    }

    /// Update an existing Extended Document Summary (`0x12`) packet or append a new one,
    /// returning its 1-based prefix ID.
    pub fn set_document_summary(&mut self, summary: &DocumentSummary) -> u16 {
        if let Some(pkt) = self
            .packets
            .iter_mut()
            .find(|p| p.packet_type == PACKET_EXTENDED_DOC_SUMMARY)
        {
            pkt.flags = 0x08;
            pkt.use_count = pkt.use_count.max(1);
            pkt.data = pkt.updated_document_summary_data(summary);
            return pkt.id;
        }
        let data = PrefixPacket::make_document_summary_data(summary);
        self.append_packet(0x08, PACKET_EXTENDED_DOC_SUMMARY, 1, data)
    }

    /// Empty any compiled macro bytecode/metadata packets (`0x0A`, `0x13`, `0x15`) so live
    /// WordPerfect 8.1 recompiles edited `.wcm` source cleanly on play.
    pub fn strip_compiled_macro_packets(&mut self) {
        self.clear_packets(&[0x0A, 0x13, 0x15]);
    }

    /// Empty the slots of all packets of the given types.
    pub(crate) fn clear_packets(&mut self, types: &[u8]) {
        for pkt in &mut self.packets {
            if types.contains(&pkt.packet_type) {
                pkt.data.clear();
                pkt.packet_type = 0x00;
                pkt.flags = 0x00;
                pkt.use_count = 0;
                pkt.hidden_count = 0;
            }
        }
    }
}

impl PrefixPacket {
    /// Decode a WP 6/7/8 Extended Document Summary (`0x12`) packet payload.
    pub fn parse_document_summary(&self) -> Option<DocumentSummary> {
        if self.packet_type != PACKET_EXTENDED_DOC_SUMMARY || self.data.len() < 8 {
            return None;
        }
        let mut out = DocumentSummary::default();
        let mut pos = 0usize;
        let mut saw_any = false;
        while pos.checked_add(8).is_some_and(|hdr_end| hdr_end <= self.data.len()) {
            let rec_len = u16::from_le_bytes([self.data[pos], self.data[pos + 1]]) as usize;
            let tag = u16::from_le_bytes([self.data[pos + 2], self.data[pos + 3]]);
            let Some(rec_end) = pos.checked_add(rec_len) else {
                break;
            };
            if rec_len < 8 || rec_end > self.data.len() {
                break;
            }
            let payload = &self.data[pos + 8..rec_end];
            match tag {
                0x0011 => out.descriptive_name = decode_utf16le_nul_terminated(payload),
                0x0012 => out.descriptive_type = decode_utf16le_nul_terminated(payload),
                0x000E => out.creation_date = parse_summary_date_payload(payload),
                0x0027 => out.revision_date = parse_summary_date_payload(payload),
                0x0005 => out.author = decode_utf16le_nul_terminated(payload),
                0x0030 => out.typist = decode_utf16le_nul_terminated(payload),
                0x002E => out.subject = decode_utf16le_nul_terminated(payload),
                0x0002 => out.account = decode_utf16le_nul_terminated(payload),
                0x001A => out.keywords = decode_utf16le_nul_terminated(payload),
                0x0001 => out.abstract_text = decode_utf16le_nul_terminated(payload),
                _ => {}
            }
            saw_any = true;
            pos = rec_end;
        }
        saw_any.then_some(out)
    }

    /// This summary packet with only the records rewritten whose value differs from `summary`.
    fn updated_document_summary_data(&self, summary: &DocumentSummary) -> Vec<u8> {
        let fresh = Self::make_document_summary_data(summary);
        let Some(current) = self.parse_document_summary() else {
            return fresh;
        };
        let current = Self::make_document_summary_data(&current);
        let changed: Vec<_> = summary_records(&fresh)
            .filter(|(tag, record)| !summary_records(&current).any(|r| r == (*tag, *record)))
            .collect();
        let mut out = Vec::with_capacity(self.data.len());
        let mut kept = 0;
        for (tag, record) in summary_records(&self.data) {
            let new = changed.iter().find(|(t, _)| *t == tag);
            out.extend_from_slice(new.map_or(record, |(_, r)| *r));
            kept += record.len();
        }
        for (tag, record) in &changed {
            if !summary_records(&self.data).any(|(t, _)| t == *tag) {
                out.extend_from_slice(record);
            }
        }
        out.extend_from_slice(&self.data[kept..]);
        out
    }

    /// Encode a `DocumentSummary` into WP 8.1's canonical 10-record type-`0x12` payload.
    pub fn make_document_summary_data(summary: &DocumentSummary) -> Vec<u8> {
        let mut out = Vec::with_capacity(768);
        // 0x0011 Descriptive Name uses WP 8.1's fixed 520-byte slot (8B header + 512B UTF-16LE).
        push_summary_utf16_record(&mut out, 0x0011, 0x0001, &summary.descriptive_name, Some(512));
        push_summary_utf16_record(&mut out, 0x0012, 0x0001, &summary.descriptive_type, None);
        push_summary_date_record(&mut out, 0x000E, 0x0004, summary.creation_date);
        push_summary_date_record(&mut out, 0x0027, 0x000C, summary.revision_date);
        push_summary_utf16_record(&mut out, 0x0005, 0x0001, &summary.author, None);
        push_summary_utf16_record(&mut out, 0x0030, 0x0001, &summary.typist, None);
        push_summary_utf16_record(&mut out, 0x002E, 0x0001, &summary.subject, None);
        push_summary_utf16_record(&mut out, 0x0002, 0x0001, &summary.account, None);
        push_summary_utf16_record(&mut out, 0x001A, 0x0001, &summary.keywords, None);
        push_summary_utf16_record(&mut out, 0x0001, 0x0002, &summary.abstract_text, None);
        out
    }

    /// Decode a WP 6/7/8 Bookmark (`0x09`) packet. In byte 2 bit `40` is a QuickMark and bit `10` a bookmark around
    /// text (counted in 4,500 bookmarks of real files; `docs/re/42-menu-gate.md`). Byte 3 differs from file to file.
    /// Which end of the text a code stands at is said by the code: [`WpdPrefix::bookmark_of`].
    pub fn parse_bookmark_data(&self) -> Option<BookmarkPacketData> {
        if self.packet_type != PACKET_BOOKMARK_DATA || self.data.len() < 4 {
            return None;
        }
        let flag = self.data[2];
        if flag & 0x40 != 0 {
            return Some(BookmarkPacketData { is_quickmark: true, ..Default::default() });
        }
        // A generated name is a 1 and a number, and has something else than its length here.
        let generated = flag & 4 != 0;
        let name = if generated { crate::refs::bookmark_name(&self.data[4..]) } else { crate::refs::take_name(&mut &self.data[4..]) };
        if name.is_empty() && flag & 0x18 == 0 {
            return None;
        }
        Some(BookmarkPacketData { name, is_quickmark: false, is_selected: flag & 0x10 != 0, is_selected_end: false, generated })
    }

    /// Encode a Bookmark (`0x09`) packet matching live WP 8.1 `p_bmk.wpd`.
    pub fn make_bookmark_data(data: &BookmarkPacketData) -> Vec<u8> {
        if data.is_quickmark {
            return vec![0x00, 0x00, 0x48, 0x00, 0x00, 0x00];
        }
        let mut out = Vec::new();
        out.push(0x00);
        out.push(0x00);
        out.push(if data.is_selected { 0x18 } else { 0x08 });
        let mut name = crate::refs::name_bytes(&data.name);
        name.truncate(2 * (usize::from(u8::MAX) - 1));
        if !name.ends_with(&[0, 0]) || name.len() % 2 == 1 {
            name.extend_from_slice(&[0, 0]);
        }
        out.push((name.len() / 2) as u8);
        out.extend(name);
        out
    }

    /// Return the wrapped `0x08` subdocument PID inside a Comment Reference (`0x1B`) packet.
    pub fn comment_subdoc_pid(&self) -> Option<u16> {
        if self.packet_type == PACKET_COMMENT_REF && self.data.len() >= 4 {
            let count = u16::from_le_bytes([self.data[0], self.data[1]]);
            if count >= 1 {
                let pid = u16::from_le_bytes([self.data[2], self.data[3]]);
                return (pid != 0).then_some(pid);
            }
        }
        None
    }

    /// Build a Comment Reference (`0x1B`, live-verified `p_wmk2.wpd`: `01 00 <pid_le> 00`).
    pub fn make_comment_ref_data(subdoc_pid: u16) -> Vec<u8> {
        let [p0, p1] = subdoc_pid.to_le_bytes();
        vec![0x01, 0x00, p0, p1, 0x00]
    }

    /// Decode a WP 6/7/8 Counters Data (`0x11`) packet. Counters start at 1 at every level.
    pub fn parse_counter_data(&self) -> Option<CounterPacketDef> {
        if self.packet_type != PACKET_COUNTERS_DATA || self.data.len() < 38 {
            return None;
        }
        // Units 0x81..=0x85 stand for WP's own caption counters.
        let name = match self.data[..2] {
            [n @ 0x81..=0x85, 0] => format!("System Counter {}", n - 0x80),
            _ => decode_utf16le_nul_terminated(&self.data[..32]),
        };
        let mut methods = [crate::codes::PageNumberMethod::Arabic; 5];
        for (m, &code) in methods.iter_mut().zip(&self.data[33..38]) {
            *m = crate::codes::PageNumberMethod::from_wpd_code(code).unwrap_or(*m);
        }
        Some(CounterPacketDef {
            name: if name.is_empty() {
                format!("Counter{}", self.id)
            } else {
                name
            },
            levels: self.data[32].clamp(1, 5),
            methods,
            initial_values: [1; 5],
        })
    }

    /// Encode a Counters Data (`0x11`) packet payload in WP 8.1's fixed 198-byte layout.
    /// Initial values are not part of it: they are a `[Count Set]` code in the text.
    pub fn make_counter_data(def: &CounterPacketDef) -> Vec<u8> {
        fn put_name(slot: &mut [u8], name: &str) {
            for (dst, u) in slot.as_chunks_mut::<2>().0.iter_mut().zip(name.encode_utf16()) {
                *dst = u.to_le_bytes();
            }
        }
        let mut out = vec![0u8; 198];
        put_name(&mut out[..32], &crate::outline::counter_name(&def.name));
        out[32] = def.levels.clamp(1, 5);
        for (dst, m) in out[33..38].iter_mut().zip(&def.methods) {
            *dst = m.to_wpd_code();
        }
        for level in 0..5 {
            put_name(&mut out[42 + level * 32..], &format!("Level {}", level + 1));
        }
        out
    }

    /// Decode a WP 6/7/8 Outline Style (`0x31`) packet.
    pub fn parse_outline_style(&self) -> Option<OutlineStylePacket> {
        if self.packet_type != PACKET_OUTLINE_STYLE {
            return None;
        }
        let d = &self.data;
        let word = |off: usize| Some(u16::from_le_bytes([*d.get(off)?, *d.get(off + 1)?]));
        if word(0)? != 8 {
            return None;
        }
        let name_end = usize::from(word(29)?);
        let name = match d.get(47..name_end)? {
            [id @ 0xAD..=0xB3, 0, 0, 0] => WP_OUTLINES[usize::from(id - 0xAD)].to_string(),
            raw => decode_utf16le_nul_terminated(raw),
        };
        let mut templates: [String; 8] = Default::default();
        for (i, t) in templates.iter_mut().enumerate() {
            let mut off = usize::from(word(31 + i * 2)?);
            while let Some(u) = word(off).filter(|&u| u != 0) {
                let [lo, set] = u.to_le_bytes();
                t.push(if set == 0 {
                    char::from(lo)
                } else if u == 0x0403 {
                    crate::outline::SMALL_BULLET
                } else {
                    crate::wp_charsets::wp_extended_char_to_unicode(set, lo).unwrap_or('?')
                });
                off += 2;
            }
        }
        let text_end = usize::from(word(31)?);
        Some(OutlineStylePacket {
            name,
            hash: word(19)?,
            methods: d.get(21..29)?.try_into().ok()?,
            templates,
            // WP's own have their number here once more.
            description: match d.get(name_end..text_end) {
                None | Some([0xAD..=0xB3, 0, 0, 0]) => String::new(),
                Some(raw) => decode_utf16le_nul_terminated(raw),
            },
            flags: *d.get(18)?,
            styles: std::array::from_fn(|i| word(2 + 2 * i).unwrap_or(0)),
        })
    }

    /// Encode an Outline Style (`0x31`) packet payload in WP 8.1's layout.
    pub fn make_outline_style(def: &OutlineStylePacket) -> Vec<u8> {
        let mut out = vec![0x08, 0x00];
        for style in def.styles {
            out.extend_from_slice(&style.to_le_bytes());
        }
        out.push(def.flags);
        out.extend_from_slice(&def.hash.to_le_bytes());
        out.extend_from_slice(&def.methods);
        out.resize(47, 0);
        // WP writes the number of one of its own in the place of the name and of the description.
        let own = WP_OUTLINES.iter().position(|n| *n == def.name).filter(|_| def.is_wps_own());
        let number = own.map(|n| [0xAD + n as u8, 0, 0, 0]);
        let mut text = |t: &str, most: usize| match number {
            Some(number) => out.extend_from_slice(&number),
            None => out.extend(t.encode_utf16().take(most).chain([0]).flat_map(u16::to_le_bytes)),
        };
        text(&def.name, 63);
        text(&def.description, 127);
        let name_end: u16 = if own.is_some() { 51 } else { 49 + 2 * def.name.encode_utf16().take(63).count() as u16 };
        out[29..31].copy_from_slice(&name_end.to_le_bytes());
        for (i, t) in def.templates.iter().enumerate() {
            let off = (out.len() as u16).to_le_bytes();
            out[31 + i * 2..33 + i * 2].copy_from_slice(&off);
            for c in t.chars() {
                let unit = if c.is_ascii() {
                    [c as u8, 0]
                } else if c == crate::outline::SMALL_BULLET {
                    [3, 4]
                } else {
                    let (set, n) =
                        crate::wp_charsets::unicode_to_wp_extended_char(c).unwrap_or((0, b'?'));
                    [n, set]
                };
                out.extend_from_slice(&unit);
            }
            out.extend_from_slice(&[0, 0]);
        }
        out
    }
}

/// Decoded WP 6/7/8 Bookmark (`0x09`) packet payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookmarkPacketData {
    pub name: String,
    pub is_quickmark: bool,
    pub is_selected: bool,
    pub is_selected_end: bool,
    /// Made by Generate for its links: no bookmark of a person.
    #[serde(default)]
    pub generated: bool,
}

/// Decoded Counters Data (`0x11`) packet definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CounterPacketDef {
    pub name: String,
    pub levels: u8,
    pub methods: [crate::codes::PageNumberMethod; 5],
    pub initial_values: [u32; 5],
}

impl WpdPrefix {
    /// Append a Bookmark (`0x09`) packet and return its 1-based prefix ID.
    pub fn add_bookmark_packet(&mut self, data: &BookmarkPacketData) -> u16 {
        let payload = PrefixPacket::make_bookmark_data(data);
        self.append_packet(0x00, PACKET_BOOKMARK_DATA, 1, payload)
    }

    /// Take the definition in packet `pid` away. WP 8.1 turns one that the text used into a packet of type `0x2E`; an
    /// unused one leaves an empty slot, because numbers of packets must not change.
    pub(crate) fn drop_definition(&mut self, pid: u16, used: bool) {
        let Some(p) = self.packets.iter_mut().find(|p| p.id == pid) else { return };
        if used {
            p.packet_type = 0x2E;
        } else {
            (p.packet_type, p.flags) = (0, 0);
            p.data.clear();
        }
    }

    /// Look up and decode a Bookmark (`0x09`) packet by PID.
    pub fn bookmark_by_pid(&self, pid: u16) -> Option<BookmarkPacketData> {
        self.packet_by_id(pid)
            .and_then(PrefixPacket::parse_bookmark_data)
    }

    /// What a Bookmark code (`0xD4 0x25`) says: its packet, and the end of the text it stands at.
    pub fn bookmark_of(&self, code: &crate::codes::RawVariableFunction) -> Option<BookmarkPacketData> {
        let data = self.bookmark_by_pid(code.bookmark_pid()?)?;
        let end = code.bookmark_end();
        Some(BookmarkPacketData { is_selected: end.is_some(), is_selected_end: end == Some(true), ..data })
    }

    /// Append a Comment Reference (`0x1B`) packet wrapping a `0x08` subdocument PID.
    pub fn add_comment_ref_packet(&mut self, subdoc_pid: u16) -> u16 {
        let payload = PrefixPacket::make_comment_ref_data(subdoc_pid);
        self.append_packet(0x01, PACKET_COMMENT_REF, 1, payload)
    }

    /// Resolve a comment's `0x08` subdocument PID from either a `0x1B` wrapper PID or a direct `0x08` PID.
    pub fn resolve_comment_subdoc_pid(&self, pid: u16) -> Option<u16> {
        let pkt = self.packet_by_id(pid)?;
        if pkt.packet_type == PACKET_COMMENT_REF {
            pkt.comment_subdoc_pid()
        } else if pkt.packet_type == PACKET_SUBDOCUMENT {
            Some(pid)
        } else {
            None
        }
    }

    /// Append or update a Counters Data (`0x11`) packet and return its PID.
    pub fn add_counter_packet(&mut self, def: &CounterPacketDef) -> u16 {
        let payload = PrefixPacket::make_counter_data(def);
        let name = crate::outline::counter_name(&def.name);
        if let Some(pkt) = self.packets.iter_mut().find(|p| {
            p.parse_counter_data()
                .is_some_and(|c| c.name.eq_ignore_ascii_case(&name))
        }) {
            pkt.data = payload;
            return pkt.id;
        }
        self.append_packet(0x08, PACKET_COUNTERS_DATA, 1, payload)
    }

    /// Find a counter definition by name.
    pub fn counter_by_name(&self, name: &str) -> Option<(u16, CounterPacketDef)> {
        let name = crate::outline::counter_name(name);
        self.packets
            .iter()
            .filter_map(|p| Some((p.id, p.parse_counter_data()?)))
            .find(|(_, c)| c.name.eq_ignore_ascii_case(&name))
    }

    /// Look up and decode a Counters Data (`0x11`) packet by PID.
    pub fn counter_by_pid(&self, pid: u16) -> Option<CounterPacketDef> {
        self.packet_by_id(pid)
            .and_then(PrefixPacket::parse_counter_data)
    }

    /// Append an Outline Style (`0x31`) packet, or reuse an identical one, and return its PID.
    pub fn add_outline_style_packet(&mut self, def: &OutlineStylePacket) -> u16 {
        self.ensure_packet(0x09, PACKET_OUTLINE_STYLE, PrefixPacket::make_outline_style(def))
    }

    /// Return the PID of the packet holding exactly `data`, appending it if absent.
    pub(crate) fn ensure_packet(&mut self, flags: u8, packet_type: u8, data: Vec<u8>) -> u16 {
        match self
            .packets
            .iter()
            .find(|p| p.packet_type == packet_type && p.data == data)
        {
            Some(p) => p.id,
            None => self.append_packet(flags, packet_type, 1, data),
        }
    }

    /// Add the style of a bullet or number that the Return key goes on with.
    pub(crate) fn add_list_style(&mut self, name: &str, on: &[Token], off: &[Token]) -> u16 {
        let (pid, _) = self.add_style_data_packet(name, StyleKind::Paragraph, &[], on, &[], off);
        self.go_on_after_enter(pid);
        pid
    }

    pub fn set_style_description(&mut self, pid: u16, text: &str) {
        if let Some(p) = self.packets.iter_mut().find(|p| p.id == pid) {
            p.set_style_description(text);
        }
    }

    /// Whether Enter in a paragraph of the list style `pid` begins the next one with it.
    pub(crate) fn set_goes_on_after_enter(&mut self, pid: u16, on: bool) {
        if let Some(flags) = self.packets.iter_mut().find(|p| p.id == pid).and_then(|p| p.data.get_mut(27)) {
            *flags = if on { 0x1C } else { 0x14 };
        }
    }

    /// WP's choice New Bullet or Number on ENTER, which is on at first: the flags of the style `pid`.
    fn go_on_after_enter(&mut self, pid: u16) {
        if let Some(flags) = self.packets.iter_mut().find(|p| p.id == pid).and_then(|p| p.data.get_mut(27)) {
            *flags = 0x1C;
        }
    }

    /// Ensure the paragraph style used for bullets of 1-based `level` exists: the bullet
    /// character followed by a left indent, both in the style's second On part as WP 8.1 does.
    pub fn ensure_bullet_style(&mut self, level: u8) -> StyleDefinition {
        let name = bullet_style_name(level);
        if let Some(def) = self
            .packets
            .iter()
            .filter_map(PrefixPacket::parse_style_data)
            .find(|d| d.name == name && d.kind == StyleKind::Paragraph)
        {
            return def;
        }
        let on = [
            Token::Char(crate::outline::OutlinePreset::bullet_for_level(level)),
            Token::RawVariable(RawVariableFunction::hard_left_indent()),
        ];
        let (pid, hash) =
            self.add_style_data_packet(&name, StyleKind::Paragraph, &[], &on, &[], &[]);
        self.go_on_after_enter(pid);
        StyleDefinition {
            pid,
            name,
            system_id: None,
            kind: StyleKind::Paragraph,
            hash,
            on_part1: Vec::new(),
            on_part2: on.to_vec(),
            off_part1: Vec::new(),
            off_part2: Vec::new(),
        }
    }

    /// Ensure WP 8.1's system style for note reference numbers in the text exists.
    pub fn ensure_note_ref_style(&mut self, kind: NoteKind) -> u16 {
        let sys_id = 0x80 + u32::from(kind.ref_style_number());
        if let Some(p) = self
            .packets
            .iter()
            .find(|p| p.parse_style_data().is_some_and(|d| d.system_id == Some(sys_id)))
        {
            return p.id;
        }
        let on1 = super::stream::encode_document_area(&[Token::AttrOn(
            crate::codes::Attribute::Superscript,
        )]);
        let on2 = super::stream::encode_document_area(&[
            Token::RawVariable(RawVariableFunction::inline_number_on_code(kind.inline_number())),
            Token::Char('1'),
            Token::RawVariable(RawVariableFunction::inline_number_off_code(kind.inline_number())),
            Token::AttrOff(crate::codes::Attribute::Superscript),
        ]);
        let mut data = vec![0x01, 0x00, 0x00, 0x00, 0x04, 0x00];
        for v in [40, on1.len() as u32, on2.len() as u32, 0, 0] {
            data.extend_from_slice(&v.to_le_bytes());
        }
        data.extend_from_slice(&[StyleKind::Open as u8, 0x13]);
        data.extend_from_slice(&kind.ref_style_hash().to_le_bytes());
        data.extend_from_slice(&[0x24, 0x00]);
        data.extend_from_slice(&sys_id.to_le_bytes());
        data.extend_from_slice(&sys_id.to_le_bytes());
        data.extend_from_slice(&on1);
        data.extend_from_slice(&on2);
        self.append_packet(0x0B, PACKET_STYLE_DATA, 1, data)
    }

    /// Look up and decode an Outline Style (`0x31`) packet by PID.
    pub fn outline_style_by_pid(&self, pid: u16) -> Option<OutlineStylePacket> {
        self.packet_by_id(pid)
            .and_then(PrefixPacket::parse_outline_style)
    }

    /// Copy all packets referenced by `child_tokens` from `child` into `self`, with the packets
    /// those refer to, remapping every PID inside `child_tokens` and the copies, and return the
    /// `old_pid -> new_pid` map. A reference to a packet that `child` does not have becomes 0.
    pub fn clone_and_remap_from(
        &mut self,
        child: &WpdPrefix,
        child_tokens: &mut [Token],
    ) -> BTreeMap<u16, u16> {
        self.copy_packets(child, child_tokens, BTreeMap::new())
    }

    /// Like `clone_and_remap_from`, but packets that `self` holds under the same PID stay shared.
    /// This is the case when tokens return to the document they were copied from.
    pub fn adopt_packets(&mut self, source: &WpdPrefix, tokens: &mut [Token]) {
        let mut map = BTreeMap::new();
        for pid in token_prefix_ids(tokens) {
            if let Some(shared) = self.shared_closure(source, pid) {
                map.extend(shared.into_iter().map(|p| (p, p)));
            }
        }
        self.copy_packets(source, tokens, map);
    }

    /// Whether every packet `tokens` need from `source` is also in `self` under the same PID.
    pub fn holds_packets_of(&self, source: &WpdPrefix, tokens: &[Token]) -> bool {
        token_prefix_ids(tokens).all(|pid| self.shared_closure(source, pid).is_some())
    }

    /// `pid` and all PIDs reachable from it in `source`, if `self` has the same packet for each.
    fn shared_closure(&self, source: &WpdPrefix, pid: u16) -> Option<BTreeSet<u16>> {
        let mut seen = BTreeSet::new();
        let mut todo = vec![pid];
        while let Some(pid) = todo.pop() {
            if pid == 0 || !seen.insert(pid) {
                continue;
            }
            let (a, b) = (source.packet_by_id(pid)?, self.packet_by_id(pid)?);
            if (a.flags, a.packet_type, &a.data) != (b.flags, b.packet_type, &b.data) {
                return None;
            }
            todo.extend(a.referenced_ids());
        }
        Some(seen)
    }

    fn copy_packets(
        &mut self,
        source: &WpdPrefix,
        tokens: &mut [Token],
        mut map: BTreeMap<u16, u16>,
    ) -> BTreeMap<u16, u16> {
        for pid in token_prefix_ids(tokens) {
            self.copy_packet(source, pid, &mut map, 0);
        }
        self.retarget(source, tokens, &map);
        map
    }

    fn copy_packet(
        &mut self,
        source: &WpdPrefix,
        old_pid: u16,
        map: &mut BTreeMap<u16, u16>,
        depth: usize,
    ) {
        if old_pid == 0 || map.contains_key(&old_pid) {
            return;
        }
        let pkt = source
            .packet_by_id(old_pid)
            .filter(|p| p.packet_type != 0 && !p.data.is_empty() && depth <= 8);
        let Some(mut pkt) = pkt.cloned() else {
            map.insert(old_pid, 0);
            return;
        };
        if let Some(existing) = self.equivalent_packet(&pkt) {
            map.insert(old_pid, existing);
            return;
        }
        // Reserve the slot first: packets can refer to each other in a cycle.
        let new_pid = self.append_packet(pkt.flags, pkt.packet_type, pkt.use_count, Vec::new());
        map.insert(old_pid, new_pid);
        for child in pkt.referenced_ids() {
            self.copy_packet(source, child, map, depth + 1);
        }
        if let Some(children) = pkt.child_ids() {
            for (slot, child) in pkt.data[2..].chunks_exact_mut(2).zip(children) {
                slot.copy_from_slice(&map.get(&child).unwrap_or(&child).to_le_bytes());
            }
        }
        for range in pkt.stream_ranges() {
            let Ok(mut toks) = super::stream::decode_document_area(&pkt.data[range.clone()]) else {
                continue;
            };
            self.retarget(source, &mut toks, map);
            let bytes = super::stream::encode_document_area(&toks);
            if bytes.len() == range.len() {
                pkt.data[range].copy_from_slice(&bytes);
            }
        }
        self.packets[usize::from(new_pid) - 1].data = pkt.data;
    }

    /// PID of a packet that already serves the purpose of `pkt`: the same font or border, or the
    /// style or counter of the same name (WP 8.1 keeps those names unique).
    fn equivalent_packet(&mut self, pkt: &PrefixPacket) -> Option<u16> {
        let same_type = |p: &&mut PrefixPacket| p.packet_type == pkt.packet_type;
        let mut candidates = self.packets.iter_mut().filter(same_type);
        match pkt.packet_type {
            PACKET_DESIRED_FONT => {
                let name = pkt.desired_font_name()?;
                candidates.find(|p| {
                    p.desired_font_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case(&name))
                })
            }
            PACKET_BORDER_STYLE | PACKET_FILL_STYLE => candidates.find(|p| p.data == pkt.data),
            // Names of links and marks.
            0x07 | 0x0D..=0x0F | 0x17 if pkt.flags & 1 == 0 => {
                candidates.find(|p| p.flags == pkt.flags && p.data == pkt.data)
            }
            PACKET_STYLE_DATA => {
                let def = pkt.parse_style_data()?;
                candidates.find(|p| {
                    p.parse_style_data()
                        .is_some_and(|d| d.name == def.name && d.kind == def.kind)
                })
            }
            PACKET_COUNTERS_DATA => {
                let def = pkt.parse_counter_data()?;
                let found = candidates.find(|p| {
                    p.parse_counter_data()
                        .is_some_and(|c| c.name.eq_ignore_ascii_case(&def.name))
                })?;
                if found.parse_counter_data()?.levels < def.levels {
                    found.data = pkt.data.clone();
                }
                Some(found)
            }
            _ => None,
        }
        .map(|p| p.id)
    }

    /// Point `tokens` from `source` packets to those in `map`. Style codes also repeat the hash
    /// of their style packet.
    fn retarget(&self, source: &WpdPrefix, tokens: &mut [Token], map: &BTreeMap<u16, u16>) {
        let style_hash = |prefix: &WpdPrefix, pid| {
            let pkt = prefix.packet_by_id(pid)?;
            (pkt.packet_type == PACKET_STYLE_DATA)
                .then(|| pkt.data.get(28..30)?.try_into().ok())
                .flatten()
        };
        for tok in tokens {
            let Token::RawVariable(rv) = tok else {
                continue;
            };
            let old = rv.prefix_ids();
            rv.remap_prefix_ids(map);
            // `[flags, 1, pid: u16, nd length: u16, hash: u16, ..]`
            if let (0xDD, [old]) = (rv.group, &old[..]) {
                let old_hash: Option<[u8; 2]> = style_hash(source, *old);
                let new_hash = map.get(old).and_then(|&p| style_hash(self, p));
                if let (Some(old), Some(new), Some(hash)) = (old_hash, new_hash, rv.body.get_mut(6..8)) {
                    if *hash == old {
                        hash.copy_from_slice(&new);
                    }
                }
            }
        }
    }

    /// Extract a minimal standalone `(prefix, tokens)` subset containing only the prefix packets
    /// referenced by `tokens` (used when condensing a Master Document back to subdoc files).
    pub fn extract_subset_for_tokens(&self, tokens: &[Token]) -> (WpdPrefix, Vec<Token>) {
        let (mut sub_prefix, mut open_style) = WpdPrefix::minimal_wp81();
        let mut body_tokens = tokens.to_vec();
        sub_prefix.clone_and_remap_from(self, &mut body_tokens);
        open_style.extend(body_tokens);
        (sub_prefix, open_style)
    }

    /// Empty the slots of the packets that only `tokens` use: those
    /// [`Self::clone_and_remap_from`] would copy along with them, except packets that a
    /// remaining packet still names. All other packets keep their IDs.
    pub fn remove_packets_of_tokens(&mut self, tokens: &[Token]) {
        let mut scratch = self.clone();
        scratch.packets.clear();
        let used = scratch.clone_and_remap_from(self, &mut tokens.to_vec());
        // Copies of these get new child IDs; copies of all others keep the IDs they were read
        // with, so what they name has to stay where it is.
        let remapped = |p: &PrefixPacket| {
            used.contains_key(&p.id)
                && matches!(
                    p.packet_type,
                    PACKET_GRAPHICS_BOX_STYLE | PACKET_COMMENT_REF | PACKET_SUBDOCUMENT
                )
        };
        let mut keep: std::collections::BTreeSet<u16> = self
            .packets
            .iter()
            .map(|p| p.id)
            .filter(|id| !used.contains_key(id))
            .collect();
        loop {
            let before = keep.len();
            for p in &self.packets {
                if keep.contains(&p.id) || !remapped(p) {
                    keep.extend(p.referenced_ids());
                }
            }
            if keep.len() == before {
                break;
            }
        }
        for p in &mut self.packets {
            if !keep.contains(&p.id) {
                *p = PrefixPacket {
                    id: p.id,
                    flags: 0,
                    packet_type: 0,
                    use_count: 0,
                    hidden_count: 0,
                    data: Vec::new(),
                };
            }
        }
        while self
            .packets
            .last()
            .is_some_and(|p| p.packet_type == 0 && p.data.is_empty())
        {
            self.packets.pop();
        }
    }
}
