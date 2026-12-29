//! 16-byte WordPerfect 6/7/8 prefix header parsing and serialization.

use super::WpdError;
use serde::{Deserialize, Serialize};

/// Standard 4-byte WordPerfect prefix header signature (`0xFF "WPC"`).
pub const WPD_MAGIC: [u8; 4] = [0xFF, b'W', b'P', b'C'];

/// Fixed size of the standard WP 6/7/8 prefix header.
pub const WPD_HEADER_LEN: usize = 16;

/// Default byte offset of the index header immediately after the 512-byte header block.
pub const WPD_DEFAULT_INDEX_AREA_PTR: u16 = 0x0200;

/// File offset of the 32-bit little-endian total file size field in the extended header.
pub const WPD_FILE_SIZE_OFFSET: usize = 20;

/// Decoded 16-byte WordPerfect 6/7/8 prefix header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WpdHeader {
    /// Byte offset to the start of the document area (little-endian `u32`).
    pub doc_area_ptr: u32,
    /// Product type (e.g., `1` for WordPerfect).
    pub product_type: u8,
    /// File type (e.g., `10` for WP document).
    pub file_type: u8,
    /// Major format version (`2` for WP 6/7/8+).
    pub major_version: u8,
    /// Minor format version (`0` for WP 6.0, `1` for WP 6.1–8.x non-compound).
    pub minor_version: u8,
    /// Document encryption key (`0` if unencrypted).
    pub encryption_key: u16,
    /// Byte offset to the start of the prefix index area (`0x0200` on WP 6/7/8 documents).
    pub index_area_ptr: u16,
}

impl Default for WpdHeader {
    fn default() -> Self {
        Self {
            doc_area_ptr: WPD_DEFAULT_INDEX_AREA_PTR as u32,
            product_type: 1,
            file_type: 10,
            major_version: 2,
            minor_version: 1,
            encryption_key: 0,
            index_area_ptr: WPD_DEFAULT_INDEX_AREA_PTR,
        }
    }
}

/// Parse the 16-byte little-endian WordPerfect prefix header.
pub fn parse_header(bytes: &[u8]) -> Result<WpdHeader, WpdError> {
    if bytes.len() < WPD_HEADER_LEN {
        return Err(WpdError::TruncatedHeader(bytes.len()));
    }
    let magic = [bytes[0], bytes[1], bytes[2], bytes[3]];
    if magic != WPD_MAGIC {
        return Err(WpdError::InvalidMagic(magic));
    }

    let doc_area_ptr = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let product_type = bytes[8];
    let file_type = bytes[9];
    let major_version = bytes[10];
    let minor_version = bytes[11];
    let encryption_key = u16::from_le_bytes([bytes[12], bytes[13]]);
    let index_area_ptr = u16::from_le_bytes([bytes[14], bytes[15]]);

    Ok(WpdHeader {
        doc_area_ptr,
        product_type,
        file_type,
        major_version,
        minor_version,
        encryption_key,
        index_area_ptr,
    })
}

/// Serialize a WordPerfect prefix header into 16 little-endian bytes.
pub fn write_header(header: &WpdHeader) -> [u8; WPD_HEADER_LEN] {
    let mut buf = [0u8; WPD_HEADER_LEN];
    buf[0..4].copy_from_slice(&WPD_MAGIC);
    buf[4..8].copy_from_slice(&header.doc_area_ptr.to_le_bytes());
    buf[8] = header.product_type;
    buf[9] = header.file_type;
    buf[10] = header.major_version;
    buf[11] = header.minor_version;
    buf[12..14].copy_from_slice(&header.encryption_key.to_le_bytes());
    buf[14..16].copy_from_slice(&header.index_area_ptr.to_le_bytes());
    buf
}
