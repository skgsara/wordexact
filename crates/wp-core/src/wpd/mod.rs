//! WordPerfect 6/7/8 (`.wpd`) binary parser and serializer.
//!
//! Handles the 16-byte prefix header, extended header (`file_size`), index table
//! and prefix packets, and the linear document-area token stream.

pub mod byte_characters;
pub mod header;
pub(crate) mod complete;
mod first_open;
pub(crate) mod legacy;
mod legacy_refs;
mod legacy_tables;
pub mod prefix;
pub mod stream;

pub use complete::SaveLayout;
pub use header::{
    parse_header, write_header, WpdHeader, WPD_DEFAULT_INDEX_AREA_PTR, WPD_FILE_SIZE_OFFSET,
    WPD_HEADER_LEN, WPD_MAGIC,
};
pub(crate) use first_open::complete_system_styles;
pub(crate) use legacy::{has_legacy_tables, upgrade_legacy_codes};
pub use prefix::{
    bullet_style_name, compute_style_hash, FORMAT_PARTS, FORMAT_TOTAL_PAGES, system_style_id_for_name, system_style_name, BookmarkPacketData,
    CounterPacketDef, DocumentSummary, OutlineStylePacket, PrefixPacket, StyleDefinition, EmptySlotOffset, FileLeftovers,
    StyleKind, SummaryDate, WpdPrefix, OLE_COMPOUND_MAGIC, PACKET_BOOKMARK_DATA,
    PACKET_BORDER_STYLE, PACKET_COMMENT_REF, PACKET_COUNTERS_DATA, PACKET_DESIRED_FONT,
    PACKET_DOCUMENT_DATES, PACKET_DOCUMENT_SETTINGS, PACKET_EXTENDED_DOC_SUMMARY,
    PACKET_FILL_STYLE, PACKET_FORMATTER_UNDO_STATE, PACKET_GRAPHICS_BOX_POS,
    PACKET_GRAPHICS_BOX_STYLE, PACKET_GRAPHICS_DATA, PACKET_INITIAL_FONT, PACKET_OUTLINE_STYLE,
    PACKET_MERGE_ASSOCIATED_FILE, PACKET_MERGE_FILE_KIND, PACKET_PAGE_COUNT, PACKET_PAGE_NUM_FORMAT, PACKET_PREFIX_TIMESTAMP, PACKET_PRINTER_SELECTION,
    PACKET_STYLE_DATA, PACKET_SUBDOCUMENT, WPD_INDEX_ENTRY_LEN,
};
pub use stream::{has_a_place, 
    decode_document_area, encode_document_area, encode_document_area_iter, fixed_function_len,
    encode_paired_document_area, unpaired_expansion_codes,
};

use crate::codes::Token;
pub use byte_characters::ByteCharacters;
use thiserror::Error;

/// Errors produced when parsing a `.wpd` binary stream.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum WpdError {
    #[error("file too short for WPD prefix header: expected at least {WPD_HEADER_LEN} bytes, got {0}")]
    TruncatedHeader(usize),
    #[error("invalid WPD magic bytes: expected {WPD_MAGIC:02X?}, got {0:02X?}")]
    InvalidMagic([u8; 4]),
    #[error("unsupported container format: {0}")]
    UnsupportedContainer(String),
    #[error("encrypted WPD document is not supported (key=0x{0:04X})")]
    EncryptedDocument(u16),
    #[error("unsupported WPD product/file/version: product={product_type} file_type={file_type} version={major_version}.{minor_version}")]
    UnsupportedVersion {
        product_type: u8,
        file_type: u8,
        major_version: u8,
        minor_version: u8,
    },
    #[error("invalid prefix index area offset {offset} for file length {file_len}")]
    InvalidIndexArea { offset: usize, file_len: usize },
    #[error("invalid document area offset {offset} for file length {file_len}")]
    InvalidDocAreaOffset { offset: usize, file_len: usize },
    #[error("packet PID {id} out of bounds: offset={offset} size={size} limit={limit}")]
    InvalidPacketBounds {
        id: u16,
        offset: usize,
        size: usize,
        limit: usize,
    },
    #[error("truncated function 0x{code:02X} at document-area offset {offset}")]
    TruncatedFunction { offset: usize, code: u8 },
    #[error("invalid variable function 0x{code:02X} size {size} at offset {offset} (remaining {remaining})")]
    InvalidFunctionSize {
        offset: usize,
        code: u8,
        size: usize,
        remaining: usize,
    },
    #[error("mismatched function gate at offset {offset}: open=0x{open_code:02X}({open_size}) close=0x{close_code:02X}({close_size})")]
    MismatchedGate {
        offset: usize,
        open_code: u8,
        close_code: u8,
        open_size: usize,
        close_size: usize,
    },
    #[error("invalid document-area code 0x{code:02X} at offset {offset}")]
    InvalidDocumentCode { offset: usize, code: u8 },
}

/// Complete decoded WordPerfect 6/7/8 `.wpd` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WpdFile {
    pub prefix: WpdPrefix,
    pub tokens: Vec<Token>,
}

/// Parse a complete WP 6/7/8 `.wpd` document from raw bytes.
pub fn parse_wpd(bytes: &[u8]) -> Result<WpdFile, WpdError> {
    let mut prefix = WpdPrefix::parse(bytes)?;
    let doc_area = prefix.doc_area_slice(bytes)?;
    let mut tokens = decode_document_area(doc_area)?;
    prefix.note_low_use_counts(&tokens, doc_area);
    if let Some(characters) = ByteCharacters::of(&prefix) {
        characters.decode(&mut tokens);
    }
    Ok(WpdFile { prefix, tokens })
}

/// Serialize a complete WP 6/7/8 `.wpd` document into raw bytes.
pub fn write_wpd(file: &WpdFile) -> Vec<u8> {
    let doc_area = match ByteCharacters::of(&file.prefix) {
        Some(characters) => {
            let tokens: Vec<Token> = file.tokens.iter().map(|t| characters.encode(t).into_owned()).collect();
            encode_document_area(&tokens)
        }
        None => encode_document_area(&file.tokens),
    };
    file.prefix.serialize_with_doc_area(&doc_area)
}
