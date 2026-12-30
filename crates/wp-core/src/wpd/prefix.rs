//! WordPerfect 6/7/8 prefix area, extended header, index records, and packets.

use super::header::{
    parse_header, write_header, WpdHeader, WPD_DEFAULT_INDEX_AREA_PTR, WPD_FILE_SIZE_OFFSET,
    WPD_HEADER_LEN,
};
use super::WpdError;
use crate::codes::{RawVariableFunction, Token};
use serde::{Deserialize, Serialize};

/// OLE Compound Document magic bytes (`D0 CF 11 E0`).
pub const OLE_COMPOUND_MAGIC: [u8; 4] = [0xD0, 0xCF, 0x11, 0xE0];

/// Fixed size of both the index header and each packet index record.
pub const WPD_INDEX_ENTRY_LEN: usize = 14;

/// Common WP 6/7/8 prefix packet type identifiers.
pub const PACKET_DOCUMENT_SETTINGS: u8 = 0x02;
pub const PACKET_SUBDOCUMENT: u8 = 0x08;
pub const PACKET_PAGE_COUNT: u8 = 0x10;
pub const PACKET_EXTENDED_DOC_SUMMARY: u8 = 0x12;
pub const PACKET_PRINTER_SELECTION: u8 = 0x23;
pub const PACKET_INITIAL_FONT: u8 = 0x25;
pub const PACKET_STYLE_DATA: u8 = 0x30;
pub const PACKET_DOCUMENT_DATES: u8 = 0x34;
pub const PACKET_BORDER_STYLE: u8 = 0x42;
pub const PACKET_FILL_STYLE: u8 = 0x43;
pub const PACKET_DESIRED_FONT: u8 = 0x55;
pub const PACKET_PREFIX_TIMESTAMP: u8 = 0x5E;
pub const PACKET_PAGE_NUM_FORMAT: u8 = 0x62;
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

/// Map WP 6/7/8 built-in style system IDs (`0x30` bytes 32..36 when `name_end_off == 0x24`).
pub fn system_style_name(sys_id: u32) -> Option<&'static str> {
    match sys_id {
        0x00A1 => Some("InitialStyle"),
        0x00C4 => Some("Heading 1"),
        0x00C5 => Some("Heading 2"),
        0x00C6 => Some("Heading 3"),
        0x00C7 => Some("Heading 4"),
        0x00C8 => Some("Heading 5"),
        _ => None,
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
        _ => None,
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

    /// Human-readable name for common packet types.
    pub fn packet_type_name(&self) -> &'static str {
        match self.packet_type {
            0x00 => "Empty/Unused",
            0x01 => "Document Flags/General",
            PACKET_DOCUMENT_SETTINGS => "Document Settings",
            PACKET_SUBDOCUMENT => "Subdocument",
            0x09 => "Margin/Page Options",
            PACKET_PAGE_COUNT => "Page Count",
            0x11 => "Counters Data",
            PACKET_EXTENDED_DOC_SUMMARY => "Extended Document Summary",
            0x20 => "Matched Font Descriptor",
            0x21 => "Printer Font Table",
            0x22 => "Typeface Selection",
            PACKET_PRINTER_SELECTION => "Printer Selection",
            PACKET_INITIAL_FONT => "Initial Font",
            PACKET_STYLE_DATA => "Style Data",
            0x31 => "Outline Style",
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

    /// Decode a type-`0x30` Style Data packet. Returns `None` for empty/deleted slots (`02 00 ff ff`).
    pub fn parse_style_data(&self) -> Option<StyleDefinition> {
        if self.packet_type != PACKET_STYLE_DATA || self.data.len() < 40 {
            return None;
        }
        if self.data[0..6] != [0x01, 0x00, 0x00, 0x00, 0x04, 0x00] {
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
        let (name, system_id) = if name_end == 0x24 && self.data.len() >= 36 {
            let sys_id = u32::from_le_bytes(self.data[32..36].try_into().ok()?);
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
            (String::from_utf16(&units).ok()?, None)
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
            for u in name.encode_utf16() {
                nb.extend_from_slice(&u.to_le_bytes());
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

        let index_start = header.index_area_ptr as usize;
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

        Ok(Self {
            header,
            extended_header,
            index_header_flags,
            index_header_reserved1,
            index_header_reserved,
            packets,
        })
    }

    /// Look up a prefix packet by its 1-based prefix ID.
    pub fn packet_by_id(&self, id: u16) -> Option<&PrefixPacket> {
        if id == 0 {
            return None;
        }
        self.packets.get((id - 1) as usize)
    }

    /// Return the document's initial font `(face_name, size_50pt)` from packet `0x25`.
    ///
    /// WP 6/7/8 stores the Initial Font packet payload as `[count_u16, font_pid_u16, size_50pt_u16]`,
    /// where `size_50pt = 600` represents `12.0 pt`.
    pub fn initial_font(&self) -> Option<(String, u32)> {
        let pkt = self
            .packets
            .iter()
            .find(|p| p.packet_type == PACKET_INITIAL_FONT && p.data.len() >= 6)?;
        let font_pid = u16::from_le_bytes([pkt.data[2], pkt.data[3]]);
        let size_50pt = u16::from_le_bytes([pkt.data[4], pkt.data[5]]) as u32;
        if size_50pt == 0 {
            return None;
        }
        let font_pkt = self.packet_by_id(font_pid)?;
        let name = font_pkt.desired_font_name()?;
        Some((name, size_50pt))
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
        header.index_area_ptr =
            u16::try_from(index_area_ptr).expect("WPD index_area_ptr exceeds u16::MAX");
        header.doc_area_ptr =
            u32::try_from(doc_area_ptr).expect("WPD doc_area_ptr exceeds u32::MAX");
        let total_file_size_u32 =
            u32::try_from(total_file_size).expect("WPD file size exceeds u32::MAX");

        let mut ext = self.extended_header.clone();
        if ext.len() >= (WPD_FILE_SIZE_OFFSET - WPD_HEADER_LEN) + 4 {
            let off = WPD_FILE_SIZE_OFFSET - WPD_HEADER_LEN;
            ext[off..off + 4].copy_from_slice(&total_file_size_u32.to_le_bytes());
        }

        let mut out = Vec::with_capacity(total_file_size);
        out.extend_from_slice(&write_header(&header));
        out.extend_from_slice(&ext);

        // Index header (14 bytes).
        out.push(self.index_header_flags);
        out.push(self.index_header_reserved1);
        out.extend_from_slice(&num_indices_u16.to_le_bytes());
        out.extend_from_slice(&self.index_header_reserved);

        // Index records (14 bytes per slot), keeping empty slots in place.
        let mut cursor = packets_start;
        for pkt in &self.packets {
            out.push(pkt.flags);
            out.push(pkt.packet_type);
            out.extend_from_slice(&pkt.use_count.to_le_bytes());
            out.extend_from_slice(&pkt.hidden_count.to_le_bytes());
            let size = u32::try_from(pkt.data.len()).expect("WPD packet size exceeds u32::MAX");
            let offset = if size == 0 {
                0
            } else {
                u32::try_from(cursor).expect("WPD packet offset exceeds u32::MAX")
            };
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
        out
    }

    /// Build a minimal valid WP 8.1 prefix and its matching InitialStyle Global On/Off tokens.
    ///
    /// Includes the 512-byte header+extended header (`index_area_ptr = 0x0200`) and 4 core
    /// packets derived from the documented WP 6/7/8 generic file structure:
    /// - PID 1 (`0x55`): Desired Font Descriptor ("Times New Roman Regular")
    /// - PID 2 (`0x25`): Initial Font (references PID 1, 12pt = 600 WPU)
    /// - PID 3 (`0x30`): Style Data (InitialStyle)
    /// - PID 4 (`0x5E`): Prefix Time Stamp
    pub fn minimal_wp81() -> (Self, Vec<Token>) {
        let mut extended_header = vec![0u8; (WPD_DEFAULT_INDEX_AREA_PTR as usize) - WPD_HEADER_LEN];
        extended_header[0] = 5; // Extended header version/tag used by WP 8.1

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

        // PID 4: Prefix Time Stamp (0x5E) — 12 bytes (zeroed timestamp/build/version).
        let timestamp = vec![0u8; 12];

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
                packet_type: PACKET_PREFIX_TIMESTAMP,
                use_count: 1,
                hidden_count: 0,
                data: timestamp,
            },
        ];

        let prefix = Self {
            header: WpdHeader::default(),
            extended_header,
            index_header_flags: 0x02,
            index_header_reserved1: 0x00,
            index_header_reserved: [0u8; 10],
            packets,
        };

        // Matching Open Style: InitialStyle pair referencing Style Data PID 3.
        // 0xDD 0x0B carries the required 1-byte deletable payload 0x04.
        let open_style_tokens = vec![
            Token::RawVariable(RawVariableFunction {
                group: 0xDD,
                subgroup: 0x0A,
                body: vec![0x83, 0x01, 0x03, 0x00, 0x03, 0x00, 0x02, 0x00, 0x21],
            }),
            Token::RawVariable(RawVariableFunction {
                group: 0xDD,
                subgroup: 0x0B,
                body: vec![0x03, 0x00, 0x00, 0x04],
            }),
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

    /// Encode `tokens` as a type-`0x08` Subdocument packet and return its 1-based prefix ID.
    pub fn add_subdocument_packet(&mut self, tokens: &[Token]) -> u16 {
        let inner = super::stream::encode_document_area(tokens);
        let data = PrefixPacket::make_subdocument_data(&inner);
        self.append_packet(0x02, PACKET_SUBDOCUMENT, 1, data)
    }

    /// Store a UTF-16LE Page Number Format string in a type-`0x62` packet and return its PID.
    pub fn add_page_num_format_packet(&mut self, fmt: &str) -> u16 {
        let data = PrefixPacket::make_page_num_format_data(fmt);
        self.append_packet(0x00, PACKET_PAGE_NUM_FORMAT, 1, data)
    }

    /// Find an existing Desired Font (`0x55`) packet matching `font_name` (case-insensitive),
    /// or append a new one using verified WP 8.1 24-byte metrics headers and return its PID.
    pub fn add_desired_font_packet(&mut self, font_name: &str) -> u16 {
        if let Some(existing) = self.packets.iter().find(|p| {
            p.packet_type == PACKET_DESIRED_FONT
                && p.desired_font_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case(font_name))
        }) {
            return existing.id;
        }

        let mut tail = Vec::new();
        for unit in font_name.encode_utf16() {
            tail.extend_from_slice(&unit.to_le_bytes());
        }
        tail.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]); // null + pad
        for unit in "Type 1".encode_utf16() {
            tail.extend_from_slice(&unit.to_le_bytes());
        }
        tail.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]); // null + pad

        let lower = font_name.to_ascii_lowercase();
        let mut header: [u8; 24] = if lower.contains("helve") || lower.contains("arial") {
            [
                0x30, 0x00, 0x0C, 0x1C, 0x6E, 0x14, 0x16, 0x08, 0x00, 0x00, 0x16, 0x41, 0x01, 0x00,
                0x70, 0x60, 0x00, 0x10, 0x00, 0x00, 0x8A, 0x14, 0x24, 0x00,
            ]
        } else if lower.contains("courier") || lower.contains("mono") {
            [
                0x3C, 0x00, 0xFE, 0x15, 0x36, 0x10, 0x58, 0x07, 0x00, 0x00, 0x01, 0x39, 0x01, 0x00,
                0x00, 0x60, 0x00, 0x10, 0x00, 0x00, 0x8A, 0x14, 0x24, 0x00,
            ]
        } else {
            [
                0x2E, 0x00, 0xEA, 0x1A, 0x62, 0x11, 0x34, 0x08, 0x00, 0x00, 0x11, 0x09, 0x01, 0x00,
                0x70, 0x68, 0x00, 0x10, 0x00, 0x00, 0x8A, 0x14, 0x24, 0x00,
            ]
        };
        let tail_len = (tail.len() as u16).to_le_bytes();
        header[22] = tail_len[0];
        header[23] = tail_len[1];

        let mut data = Vec::with_capacity(24 + tail.len());
        data.extend_from_slice(&header);
        data.extend_from_slice(&tail);
        self.append_packet(0x00, PACKET_DESIRED_FONT, 1, data)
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
        let existing = match self.packets.iter().find(|p| p.id == pid) {
            Some(p) => p.parse_style_data(),
            None => None,
        };
        let def = match existing {
            Some(d) => d,
            None => return false,
        };
        let new_data = PrefixPacket::make_style_data(
            &def.name,
            def.kind,
            def.hash,
            on_part1,
            on_part2,
            off_part1,
            off_part2,
        );
        if let Some(pkt) = self.packets.iter_mut().find(|p| p.id == pid) {
            pkt.data = new_data;
            true
        } else {
            false
        }
    }

    /// Append the default WP 8.1 single-line grid border packet (`0x42`) from live T1 probe.
    pub fn add_default_table_border_packet(&mut self) -> u16 {
        if let Some(existing) = self
            .packets
            .iter()
            .find(|p| p.packet_type == PACKET_BORDER_STYLE)
        {
            return existing.id;
        }
        let border_bytes = vec![
            0x00, 0x00, 0x19, 0x00, 0x04, 0x00, 0x00, 0x01, 0x00, 0x00, 0x11, 0x00, 0x00, 0x10,
            0x00, 0x01, 0x0B, 0x00, 0x00, 0x10, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x64, 0x00,
            0x00,
        ];
        self.append_packet(0x09, PACKET_BORDER_STYLE, 2, border_bytes)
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
        let data = PrefixPacket::make_document_summary_data(summary);
        if let Some(pkt) = self
            .packets
            .iter_mut()
            .find(|p| p.packet_type == PACKET_EXTENDED_DOC_SUMMARY)
        {
            pkt.flags = 0x08;
            pkt.use_count = pkt.use_count.max(1);
            pkt.data = data;
            return pkt.id;
        }
        self.append_packet(0x08, PACKET_EXTENDED_DOC_SUMMARY, 1, data)
    }

    /// Empty any compiled macro bytecode/metadata packets (`0x0A`, `0x13`, `0x15`) so live
    /// WordPerfect 8.1 recompiles edited `.wcm` source cleanly on play.
    pub fn strip_compiled_macro_packets(&mut self) {
        for pkt in &mut self.packets {
            if matches!(pkt.packet_type, 0x0A | 0x13 | 0x15) {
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
}
