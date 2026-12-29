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
pub const PACKET_DESIRED_FONT: u8 = 0x55;
pub const PACKET_PREFIX_TIMESTAMP: u8 = 0x5E;
pub const PACKET_PAGE_NUM_FORMAT: u8 = 0x62;
pub const PACKET_FORMATTER_UNDO_STATE: u8 = 0x77;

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
        let inner_off = u32::from_le_bytes([
            self.data[2],
            self.data[3],
            self.data[4],
            self.data[5],
        ]) as usize;
        let inner_len = u32::from_le_bytes([
            self.data[6],
            self.data[7],
            self.data[8],
            self.data[9],
        ]) as usize;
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
        let mut data = Vec::with_capacity(10 + inner_stream.len());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&10u32.to_le_bytes());
        data.extend_from_slice(&(inner_stream.len() as u32).to_le_bytes());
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
        let mut data = Vec::with_capacity((fmt.len() + 1) * 2);
        for unit in fmt.encode_utf16() {
            data.extend_from_slice(&unit.to_le_bytes());
        }
        data.extend_from_slice(&0u16.to_le_bytes());
        data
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
        if index_start < WPD_HEADER_LEN || index_start + WPD_INDEX_ENTRY_LEN > bytes.len() {
            return Err(WpdError::InvalidIndexArea {
                offset: index_start,
                file_len: bytes.len(),
            });
        }

        let doc_area_ptr = header.doc_area_ptr as usize;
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
            let off = index_start + slot * WPD_INDEX_ENTRY_LEN;
            let flags = bytes[off];
            let packet_type = bytes[off + 1];
            let use_count = u16::from_le_bytes([bytes[off + 2], bytes[off + 3]]);
            let hidden_count = u16::from_le_bytes([bytes[off + 4], bytes[off + 5]]);
            let data_size = u32::from_le_bytes([
                bytes[off + 6],
                bytes[off + 7],
                bytes[off + 8],
                bytes[off + 9],
            ]) as usize;
            let data_offset = u32::from_le_bytes([
                bytes[off + 10],
                bytes[off + 11],
                bytes[off + 12],
                bytes[off + 13],
            ]) as usize;

            let data = if data_size == 0 {
                Vec::new()
            } else {
                let end = data_offset
                    .checked_add(data_size)
                    .ok_or(WpdError::InvalidPacketBounds {
                        id: slot as u16,
                        offset: data_offset,
                        size: data_size,
                        limit: bytes.len(),
                    })?;
                if end > bytes.len() {
                    return Err(WpdError::InvalidPacketBounds {
                        id: slot as u16,
                        offset: data_offset,
                        size: data_size,
                        limit: bytes.len(),
                    });
                }
                bytes[data_offset..end].to_vec()
            };

            packets.push(PrefixPacket {
                id: slot as u16,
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
        let start = self.header.doc_area_ptr as usize;
        if start > bytes.len() {
            return Err(WpdError::InvalidDocAreaOffset {
                offset: start,
                file_len: bytes.len(),
            });
        }
        let end = if self.extended_header.len() >= 8 {
            let file_size = u32::from_le_bytes([
                self.extended_header[4],
                self.extended_header[5],
                self.extended_header[6],
                self.extended_header[7],
            ]) as usize;
            if file_size >= start && file_size <= bytes.len() {
                file_size
            } else {
                bytes.len()
            }
        } else {
            bytes.len()
        };
        Ok(&bytes[start..end])
    }

    /// Serialize this prefix together with an encoded document area, recomputing
    /// `index_area_ptr`, packet offsets, `doc_area_ptr`, and the extended header `file_size`.
    pub fn serialize_with_doc_area(&self, doc_area: &[u8]) -> Vec<u8> {
        let index_area_ptr = WPD_HEADER_LEN + self.extended_header.len();
        let num_indices = 1 + self.packets.len();
        let index_table_len = num_indices * WPD_INDEX_ENTRY_LEN;
        let packets_start = index_area_ptr + index_table_len;
        let packets_total_len: usize = self.packets.iter().map(|p| p.data.len()).sum();
        let doc_area_ptr = packets_start + packets_total_len;
        let total_file_size = doc_area_ptr + doc_area.len();

        let mut header = self.header;
        header.index_area_ptr = index_area_ptr as u16;
        header.doc_area_ptr = doc_area_ptr as u32;

        let mut ext = self.extended_header.clone();
        if ext.len() >= (WPD_FILE_SIZE_OFFSET - WPD_HEADER_LEN) + 4 {
            let off = WPD_FILE_SIZE_OFFSET - WPD_HEADER_LEN;
            ext[off..off + 4].copy_from_slice(&(total_file_size as u32).to_le_bytes());
        }

        let mut out = Vec::with_capacity(total_file_size);
        out.extend_from_slice(&write_header(&header));
        out.extend_from_slice(&ext);

        // Index header (14 bytes).
        out.push(self.index_header_flags);
        out.push(self.index_header_reserved1);
        out.extend_from_slice(&(num_indices as u16).to_le_bytes());
        out.extend_from_slice(&self.index_header_reserved);

        // Index records (14 bytes per slot), keeping empty slots in place.
        let mut cursor = packets_start;
        for pkt in &self.packets {
            out.push(pkt.flags);
            out.push(pkt.packet_type);
            out.extend_from_slice(&pkt.use_count.to_le_bytes());
            out.extend_from_slice(&pkt.hidden_count.to_le_bytes());
            let size = pkt.data.len() as u32;
            let offset = if size == 0 { 0 } else { cursor as u32 };
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            cursor += pkt.data.len();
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
}
