//! Minimal `.wpd` (WordPerfect 6/7/8) prefix header parser and serializer.
//!
//! Phase 1 will extend this module with full prefix index packets and the
//! document area token decoder/encoder verified against WP 8.1 and Ghidra notes.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Standard 4-byte WordPerfect prefix header signature (`0xFF "WPC"`).
pub const WPD_MAGIC: [u8; 4] = [0xFF, b'W', b'P', b'C'];

/// Fixed size of the standard WP 6/7/8 prefix header.
pub const WPD_HEADER_LEN: usize = 16;

/// Errors produced when parsing a `.wpd` binary stream.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WpdError {
    #[error("file too short for WPD prefix header: expected at least {WPD_HEADER_LEN} bytes, got {0}")]
    TruncatedHeader(usize),
    #[error("invalid WPD magic bytes: expected {WPD_MAGIC:02X?}, got {0:02X?}")]
    InvalidMagic([u8; 4]),
}

/// Decoded 16-byte WordPerfect 6/7/8 prefix header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WpdHeader {
    /// Byte offset to the start of the document area (little-endian `u32`).
    pub doc_area_ptr: u32,
    /// Product type (e.g., `1` for WordPerfect).
    pub product_type: u8,
    /// File type (e.g., `10` for WP document).
    pub file_type: u8,
    /// Major format version.
    pub major_version: u8,
    /// Minor format version.
    pub minor_version: u8,
    /// Document encryption key (`0` if unencrypted).
    pub encryption_key: u16,
}

impl Default for WpdHeader {
    fn default() -> Self {
        Self {
            doc_area_ptr: WPD_HEADER_LEN as u32,
            product_type: 1,
            file_type: 10,
            major_version: 2,
            minor_version: 1,
            encryption_key: 0,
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

    Ok(WpdHeader {
        doc_area_ptr,
        product_type,
        file_type,
        major_version,
        minor_version,
        encryption_key,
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
    buf[14] = 0;
    buf[15] = 0;
    buf
}
