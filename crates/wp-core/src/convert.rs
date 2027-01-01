//! File format converters & container/encryption codecs (pure safe Rust, zero new crates).
//!
//! Supports:
//! - Standard WordPerfect XOR encryption (`wp_password_checksum`, `decrypt_wpd_bytes`, `encrypt_wpd_bytes`)
//! - OLE2 / CFBF v3 & v4 compound documents (`PerfectOffice_MAIN` reader + deterministic v3 writer)
//! - WordPerfect 5.0 / 5.1 importer (verified against 282 real `corpus-v1` files)
//! - WordPerfect 4.2 importer (plus graceful Mac WP 1/2/3 detection)
//! - Bidirectional RTF 1.5, HTML5, and Plain Text (UTF-8 / UTF-16 / CP1252)
//!
//! Note: `WpdPrefix::parse()` intentionally continues to reject raw OLE2 and encrypted `.wpd`
//! streams so Phase 1 contract tests and `scripts/test_wpd_corpus.py` stay untouched.

use crate::codes::{
    Attribute, HeaderFooterKind, HeaderFooterOccurrence, HyperlinkDef, NoteKind,
    RawVariableFunction, TableCellSpan, Token,
};
use crate::document::Document;
use crate::layout::Justification;
use crate::units::Wpu;
use crate::wp_charsets::wp_extended_char_to_unicode;
use crate::wpd::{parse_header, DocumentSummary, WpdError, OLE_COMPOUND_MAGIC, WPD_MAGIC};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use thiserror::Error;

use crate::exchange::{self, ole::Ole};

/// Supported document interchange and WordPerfect legacy formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentFormat {
    Wpd68,
    WpdOle2,
    WpdEncrypted,
    Wp51,
    Wp50,
    Wp42,
    Rtf,
    Html,
    /// Unicode text: UTF-8 when written.
    PlainText,
    /// Microsoft Word 97-2003 and Word 6/95. Read only.
    Doc,
    /// Microsoft Word 2007 and later.
    Docx,
    /// WordStar 3 to 7. Read only.
    WordStar,
    /// Text of 7 bits, every line with its end.
    AsciiText,
    /// As `AsciiText`, a line for every paragraph.
    AsciiGeneric,
    /// Fields and records between delimiters.
    AsciiDelimited,
    /// Text of ISO 8859-1, every line with its end.
    LatinText,
    LatinGeneric,
}

impl DocumentFormat {
    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "wpd" | "wpd68" | "wp8" | "wp6" => Some(Self::Wpd68),
            "ole2" | "wpd_ole2" | "compound" => Some(Self::WpdOle2),
            "encrypted" | "wpd_encrypted" | "enc" => Some(Self::WpdEncrypted),
            "wp51" | "wp5.1" => Some(Self::Wp51),
            "wp50" | "wp5.0" | "wp5" => Some(Self::Wp50),
            "wp42" | "wp4.2" | "wp4" => Some(Self::Wp42),
            "rtf" => Some(Self::Rtf),
            "html" | "htm" => Some(Self::Html),
            "txt" | "text" | "plain" | "plaintext" | "plain_text" => Some(Self::PlainText),
            "doc" | "word97" => Some(Self::Doc),
            "docx" | "word" => Some(Self::Docx),
            "ws" | "wordstar" => Some(Self::WordStar),
            "asc" | "ascii" | "ascii_text" => Some(Self::AsciiText),
            "ascii_generic" => Some(Self::AsciiGeneric),
            "csv" | "delimited" | "ascii_delimited" => Some(Self::AsciiDelimited),
            "latin1" | "latin_text" => Some(Self::LatinText),
            "latin_generic" => Some(Self::LatinGeneric),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Wpd68 | Self::WpdOle2 | Self::WpdEncrypted => "wpd",
            Self::Wp51 | Self::Wp50 | Self::Wp42 => "wp",
            Self::Rtf => "rtf",
            Self::Html => "html",
            Self::PlainText | Self::AsciiText | Self::AsciiGeneric | Self::LatinText | Self::LatinGeneric => "txt",
            Self::AsciiDelimited => "csv",
            Self::Doc => "doc",
            Self::Docx => "docx",
            Self::WordStar => "ws",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Wpd68 => "WordPerfect 6/7/8 (.wpd)",
            Self::WpdOle2 => "WordPerfect 7/8 Compound OLE2 (.wpd)",
            Self::WpdEncrypted => "WordPerfect Encrypted (.wpd)",
            Self::Wp51 => "WordPerfect 5.1",
            Self::Wp50 => "WordPerfect 5.0",
            Self::Wp42 => "WordPerfect 4.2",
            Self::Rtf => "Rich Text Format (.rtf)",
            Self::Html => "HTML5 (.html)",
            Self::PlainText => "Plain Text (.txt)",
            Self::Doc => "Microsoft Word 97-2003 (.doc)",
            Self::Docx => "Microsoft Word (.docx)",
            Self::WordStar => "WordStar",
            Self::AsciiText => "ASCII Text",
            Self::AsciiGeneric => "ASCII Generic Word Processor",
            Self::AsciiDelimited => "ASCII Delimited Text",
            Self::LatinText => "ISO Latin Text",
            Self::LatinGeneric => "ISO Latin Generic Word Processor",
        }
    }
}

/// Errors produced by format detection, decryption, OLE2 unpacking, or import/export.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConvertError {
    #[error("WPD error: {0}")]
    Wpd(#[from] WpdError),
    #[error("password required to open encrypted WordPerfect document (checksum=0x{0:04X})")]
    PasswordRequired(u16),
    #[error("wrong password (or unsupported WP 9+ enhanced encryption): expected checksum=0x{expected:04X}, got 0x{actual:04X}")]
    WrongPasswordOrUnsupportedEncryption { expected: u16, actual: u16 },
    #[error("password cannot be empty when encrypting a document")]
    EmptyPassword,
    #[error("invalid OLE2 compound file: {0}")]
    InvalidOle2(String),
    #[error("OLE2 container does not contain a WordPerfect document stream")]
    MissingOle2Stream,
    #[error("unsupported legacy format variant: {0}")]
    UnsupportedLegacyFormat(String),
    #[error("invalid RTF document: {0}")]
    InvalidRtf(String),
    #[error("export format {0:?} is read-only (import only)")]
    ExportUnsupported(DocumentFormat),
    #[error("the Word file is protected with a password; wordexact cannot open such files")]
    WordEncrypted,
    #[error("not a file of {0}, or too damaged to read")]
    Damaged(&'static str),
    #[error("not a document: the file is {0}")]
    NotADocument(&'static str),
}

/// Magic 4-byte prefix for encrypted WordPerfect 4.2 files (`FE FF 61 61 <u16 checksum>`).
pub const WP42_ENCRYPTED_MAGIC: [u8; 4] = [0xFE, 0xFF, 0x61, 0x61];

/// Sniff file format from leading bytes, falling back to optional filename extension.
pub fn detect_format(bytes: &[u8], path: Option<&Path>) -> DocumentFormat {
    if bytes.len() >= 8 && bytes[0..4] == OLE_COMPOUND_MAGIC {
        let is_word = Ole::open(bytes).is_some_and(|o| o.has("WordDocument") && !o.has("PerfectOffice_MAIN"));
        return if is_word { DocumentFormat::Doc } else { DocumentFormat::WpdOle2 };
    }
    // Word 6 writes some files without the compound file around them.
    if matches!(bytes, [0xDC, 0xA5, ..]) && bytes.len() > 768 {
        return DocumentFormat::Doc;
    }
    if exchange::docx_in::is_docx(bytes) {
        return DocumentFormat::Docx;
    }
    if bytes.len() >= 6 && bytes[0..4] == WP42_ENCRYPTED_MAGIC {
        return DocumentFormat::Wp42;
    }
    if bytes.len() >= 16 && bytes[0..4] == WPD_MAGIC {
        if let Ok(hdr) = parse_header(bytes) {
            if hdr.product_type == 1 && hdr.file_type == 10 {
                if hdr.major_version == 2 {
                    return if hdr.encryption_key != 0 {
                        DocumentFormat::WpdEncrypted
                    } else {
                        DocumentFormat::Wpd68
                    };
                }
                if hdr.major_version == 0 {
                    return if hdr.minor_version == 0 {
                        DocumentFormat::Wp50
                    } else {
                        DocumentFormat::Wp51
                    };
                }
            }
            // Mac WP 1/2/3 or non-document WPC container.
            return DocumentFormat::Wp42;
        }
    }
    let trimmed = skip_bom_and_ws(bytes);
    if trimmed.starts_with(b"{\\rtf") {
        return DocumentFormat::Rtf;
    }
    if starts_with_html_marker(trimmed) {
        return DocumentFormat::Html;
    }
    if let Some(ext) = path.and_then(|p| p.extension()).and_then(|e| e.to_str()) {
        match ext.to_ascii_lowercase().as_str() {
            "rtf" => return DocumentFormat::Rtf,
            "html" | "htm" | "xhtml" => return DocumentFormat::Html,
            "txt" | "md" | "csv" | "tsv" | "log" => return DocumentFormat::PlainText,
            "wp4" | "wp42" => return DocumentFormat::Wp42,
            "ws" | "wsd" | "ws3" | "ws4" | "ws5" | "ws6" | "ws7" => return DocumentFormat::WordStar,
            _ => {}
        }
    }
    // Check for WP 4.2 control markers (e.g. 0xCB/0xC0/0xCE/0xD0/0x9D/0x9C) in non-UTF-8 binary blobs.
    if looks_like_wp42(bytes) {
        return DocumentFormat::Wp42;
    }
    DocumentFormat::PlainText
}

fn skip_bom_and_ws(bytes: &[u8]) -> &[u8] {
    let mut b = bytes;
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        b = &b[3..];
    }
    while let Some(&first) = b.first() {
        if matches!(first, b' ' | b'\t' | b'\r' | b'\n') {
            b = &b[1..];
        } else {
            break;
        }
    }
    b
}

fn starts_with_html_marker(b: &[u8]) -> bool {
    let prefix_len = b.len().min(64);
    let low = String::from_utf8_lossy(&b[..prefix_len]).to_ascii_lowercase();
    low.starts_with("<!doctype html")
        || low.starts_with("<html")
        || low.starts_with("<head")
        || low.starts_with("<body")
        || low.starts_with("<p>")
        || low.starts_with("<div")
        || low.starts_with("<table")
        || low.starts_with("<h1")
}

/// Counts of a walk over `bytes` as WP 4.2 text: functions, one-byte codes, bytes outside the
/// functions, and control bytes among those that WP 4.2 does not use. `None` if a function has no
/// end: each starts with a byte from `0xC0` on and ends with the same byte a few bytes later.
fn wp42_structure(bytes: &[u8]) -> Option<[usize; 4]> {
    let (mut functions, mut codes, mut outside, mut stray) = (0usize, 0usize, 0usize, 0usize);
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        i += 1;
        if b >= 0xC0 {
            // The same search as the importer makes (`wp5_import::translate_wp42`).
            let len = bytes[i..].iter().take(128).position(|&x| x == b)?;
            i += len + 1;
            functions += 1;
            continue;
        }
        outside += 1;
        match b {
            0x02 | 0x09..=0x0D | 0x20..=0x7E => {}
            0x80..=0xBF => codes += 1,
            _ => stray += 1,
        }
    }
    Some([functions, codes, outside, stray])
}

/// Whether `bytes` have the structure of a WP 4.2 text and are not UTF-8 text.
fn looks_like_wp42(bytes: &[u8]) -> bool {
    if bytes.is_empty() || std::str::from_utf8(bytes).is_ok() || binary_file_kind(bytes).is_some() {
        return false;
    }
    matches!(wp42_structure(bytes), Some([functions, codes, outside, stray])
        if functions + codes > 0 && stray * 100 <= outside)
}

/// What kind of file `bytes` are, if they are plainly not a text document: a picture, an
/// archive, a program or other binary data. Such a file must not be opened as text.
pub fn binary_file_kind(bytes: &[u8]) -> Option<&'static str> {
    const SIGNATURES: &[(&[u8], &str)] = &[
        (b"II*\0", "a TIFF picture"),
        (b"MM\0*", "a TIFF picture"),
        (b"\x89PNG\r\n\x1a\n", "a PNG picture"),
        (b"\xFF\xD8\xFF", "a JPEG picture"),
        (b"GIF87a", "a GIF picture"),
        (b"GIF89a", "a GIF picture"),
        (b"%PDF-", "a PDF file"),
        (b"PK\x03\x04", "a ZIP archive"),
        (b"PK\x05\x06", "a ZIP archive"),
        (b"PK\x07\x08", "a ZIP archive"),
        (b"\x7FELF", "a program (ELF)"),
        (b"\x1F\x8B\x08", "a gzip archive"),
        (b"BZh", "a bzip2 archive"),
        (b"7z\xBC\xAF\x27\x1C", "a 7-Zip archive"),
        (b"Rar!\x1A\x07", "a RAR archive"),
        (b"\xCA\xFE\xBA\xBE", "a program"),
        (b"\xFE\xED\xFA\xCE", "a program (Mach-O)"),
        (b"\xFE\xED\xFA\xCF", "a program (Mach-O)"),
        (b"\xCE\xFA\xED\xFE", "a program (Mach-O)"),
        (b"\xCF\xFA\xED\xFE", "a program (Mach-O)"),
    ];
    if exchange::docx_in::is_docx(bytes) || matches!(bytes, [0xDC, 0xA5, ..]) {
        return None; // a Word document
    }
    if let Some((_, kind)) = SIGNATURES.iter().find(|(magic, _)| bytes.starts_with(magic)) {
        return Some(kind);
    }
    // Two letters are a weak sign; the fields behind them must fit as well.
    if bytes.starts_with(b"BM") && bytes.len() >= 14 {
        let size = u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]) as usize;
        if size == bytes.len() || bytes[6..10] == [0, 0, 0, 0] {
            return Some("a BMP picture");
        }
    }
    if bytes.starts_with(b"MZ") && bytes.len() >= 64 && bytes[..64].contains(&0) {
        return Some("a program (MZ)");
    }
    if bytes.len() >= 16 && bytes[0..4] == WPD_MAGIC {
        // WordPerfect's own files of other kinds: graphics, dictionaries, printer files.
        return match (bytes[8], bytes[9]) {
            (1, 10 | 44) => None,
            (1, 22) => Some("a WordPerfect graphic (WPG)"),
            _ => Some("a WordPerfect file of another kind, not a document"),
        };
    }
    if bytes.starts_with(&OLE_COMPOUND_MAGIC)
        || bytes.starts_with(&WP42_ENCRYPTED_MAGIC)
        || bytes.starts_with(&[0xFF, 0xFE])
        || bytes.starts_with(&[0xFE, 0xFF])
    {
        return None;
    }
    // Text has next to no control bytes; WP 4.2 keeps them inside its functions. This holds for
    // UTF-8 too: a file of zero bytes is valid UTF-8 and is not text.
    let control = |b: &&u8| **b < 0x20 && !matches!(**b, 0x02 | 0x09..=0x0D | 0x1A | 0x1B);
    let sample = &bytes[..bytes.len().min(1 << 16)];
    if sample.iter().filter(control).count() * 50 <= sample.len() {
        return None;
    }
    if std::str::from_utf8(bytes).is_ok() {
        return Some("binary data, not text");
    }
    match wp42_structure(bytes) {
        Some([_, _, outside, stray]) if stray * 100 <= outside => None,
        _ => Some("binary data, not text"),
    }
}

// ---- Standard WordPerfect XOR Encryption (Bergen & Caelli 1990) ----

/// Compute WordPerfect's 16-bit rotate-right-1 XOR password checksum.
///
/// Verified against published vectors (Bergen & Caelli, Cryptologia 1990):
/// - `"A"` → `0x0041` (`41 00`)
/// - `"C"` → `0x0043` (`43 00`)
/// - `"BALMAINT"` → `0x506E` (`6E 50`)
pub fn wp_password_checksum(password: &str) -> u16 {
    let mut check = 0u16;
    for b in password.bytes() {
        let up = b.to_ascii_uppercase();
        check = check.rotate_right(1) ^ (up as u16);
    }
    check
}

/// Apply WordPerfect's symmetric XOR stream cipher in place starting at `start_offset`.
pub fn wp_xor_crypt(data: &mut [u8], password: &str, start_offset: usize) {
    let upper: Vec<u8> = password.bytes().map(|b| b.to_ascii_uppercase()).collect();
    if upper.is_empty() || start_offset >= data.len() {
        return;
    }
    let klen = upper.len();
    let seq_start = (klen + 1) as u8;
    for (i, byte) in data[start_offset..].iter_mut().enumerate() {
        let key_byte = upper[i % klen];
        let seq_byte = seq_start.wrapping_add(i as u8);
        *byte ^= key_byte ^ seq_byte;
    }
}

/// Decrypt a standard WP 5.0/5.1/6/7/8 `.wpd` buffer (clears header checksum word `12..14`).
pub fn decrypt_wpd_bytes(bytes: &[u8], password: Option<&str>) -> Result<Vec<u8>, ConvertError> {
    let hdr = parse_header(bytes)?;
    if hdr.encryption_key == 0 {
        return Ok(bytes.to_vec());
    }
    let Some(pw) = password else {
        return Err(ConvertError::PasswordRequired(hdr.encryption_key));
    };
    let actual = wp_password_checksum(pw);
    if actual != hdr.encryption_key {
        return Err(ConvertError::WrongPasswordOrUnsupportedEncryption {
            expected: hdr.encryption_key,
            actual,
        });
    }
    let mut out = bytes.to_vec();
    wp_xor_crypt(&mut out, pw, 16);
    out[12] = 0;
    out[13] = 0;
    Ok(out)
}

/// Encrypt an unencrypted WP 5.0/5.1/6/7/8 `.wpd` buffer with WordPerfect's standard XOR cipher.
pub fn encrypt_wpd_bytes(bytes: &[u8], password: &str) -> Result<Vec<u8>, ConvertError> {
    if password.is_empty() {
        return Err(ConvertError::EmptyPassword);
    }
    let _ = parse_header(bytes)?;
    let check = wp_password_checksum(password);
    let mut out = bytes.to_vec();
    let [lo, hi] = check.to_le_bytes();
    out[12] = lo;
    out[13] = hi;
    wp_xor_crypt(&mut out, password, 16);
    Ok(out)
}

// ---- OLE2 / CFBF Compound Document Reader & Deterministic v3 Writer ----

const CFBF_ENDOFCHAIN: u32 = 0xFFFF_FFFE;
const CFBF_FREESECT: u32 = 0xFFFF_FFFF;
const CFBF_FATSECT: u32 = 0xFFFF_FFFD;
const CFBF_DIFSECT: u32 = 0xFFFF_FFFC;
/// Streams of unknown name whose content is read in full while looking for a WordPerfect document.
const CFBF_MAX_CANDIDATES: usize = 64;

/// Extract the WordPerfect document stream (`PerfectOffice_MAIN` / `WordPerfect` / `0xFF "WPC"`)
/// from an OLE2 Compound File Binary Format (CFBF v3 512 B or v4 4096 B) container.
pub fn extract_ole2_wpd_stream(bytes: &[u8]) -> Result<Vec<u8>, ConvertError> {
    if bytes.len() < 512 || bytes[0..8] != [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1] {
        return Err(ConvertError::InvalidOle2("missing CFBF signature".to_string()));
    }
    let sector_shift = u16::from_le_bytes([bytes[30], bytes[31]]) as u32;
    let sector_size = match sector_shift {
        9 => 512usize,
        12 => 4096usize,
        other => {
            return Err(ConvertError::InvalidOle2(format!(
                "unsupported sector shift {other}"
            )));
        }
    };
    let mini_shift = u16::from_le_bytes([bytes[32], bytes[33]]) as u32;
    let mini_size = 1usize
        .checked_shl(mini_shift)
        .filter(|&s| s >= 16 && s <= sector_size)
        .ok_or_else(|| ConvertError::InvalidOle2("invalid mini-sector shift".to_string()))?;

    let num_fat_sectors = u32::from_le_bytes(bytes[44..48].try_into().unwrap()) as usize;
    let first_dir_sector = u32::from_le_bytes(bytes[48..52].try_into().unwrap());
    let mini_cutoff = u32::from_le_bytes(bytes[56..60].try_into().unwrap()) as u64;
    let first_minifat_sector = u32::from_le_bytes(bytes[60..64].try_into().unwrap());
    let num_minifat_sectors = u32::from_le_bytes(bytes[64..68].try_into().unwrap()) as usize;
    let mut first_difat_sector = u32::from_le_bytes(bytes[68..72].try_into().unwrap());
    let num_difat_sectors = u32::from_le_bytes(bytes[72..76].try_into().unwrap()) as usize;

    let sector_slice = |sid: u32| -> Result<&[u8], ConvertError> {
        let idx = usize::try_from(sid)
            .map_err(|_| ConvertError::InvalidOle2("sector index overflow".to_string()))?;
        let off = idx
            .checked_add(1)
            .and_then(|s| s.checked_mul(sector_size))
            .ok_or_else(|| ConvertError::InvalidOle2("sector offset overflow".to_string()))?;
        let end = off
            .checked_add(sector_size)
            .ok_or_else(|| ConvertError::InvalidOle2("sector end overflow".to_string()))?;
        if end > bytes.len() {
            return Err(ConvertError::InvalidOle2(format!(
                "sector {sid} out of bounds (file len {})",
                bytes.len()
            )));
        }
        Ok(&bytes[off..end])
    };

    // No chain or table can use more sectors than the file holds; this bounds every loop below.
    let file_sectors = bytes.len() / sector_size;

    // 1. Collect FAT sector IDs from inline DIFAT (109 entries) + DIFAT chain.
    let mut fat_sids: Vec<u32> = Vec::with_capacity(num_fat_sectors.min(4096));
    for i in 0..109usize {
        let off = 76 + i * 4;
        let sid = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
        if sid < CFBF_DIFSECT {
            fat_sids.push(sid);
        }
    }
    let difat_entries_per_sector = (sector_size / 4).saturating_sub(1);
    let mut difat_seen = 0usize;
    while first_difat_sector < CFBF_DIFSECT && difat_seen < num_difat_sectors.max(1) {
        difat_seen += 1;
        if difat_seen > file_sectors {
            return Err(ConvertError::InvalidOle2("DIFAT chain cycle".to_string()));
        }
        let sec = sector_slice(first_difat_sector)?;
        for i in 0..difat_entries_per_sector {
            let sid = u32::from_le_bytes(sec[i * 4..i * 4 + 4].try_into().unwrap());
            if sid < CFBF_DIFSECT {
                fat_sids.push(sid);
            }
        }
        let next_off = difat_entries_per_sector * 4;
        first_difat_sector = u32::from_le_bytes(sec[next_off..next_off + 4].try_into().unwrap());
    }
    if fat_sids.len() > num_fat_sectors && num_fat_sectors > 0 {
        fat_sids.truncate(num_fat_sectors);
    }
    if fat_sids.len() > file_sectors {
        return Err(ConvertError::InvalidOle2("more FAT sectors than file sectors".to_string()));
    }

    // 2. Build FAT table.
    let entries_per_fat = sector_size / 4;
    let mut fat: Vec<u32> = Vec::with_capacity(fat_sids.len().saturating_mul(entries_per_fat));
    for sid in fat_sids {
        let sec = sector_slice(sid)?;
        for chunk in sec.chunks_exact(4) {
            fat.push(u32::from_le_bytes(chunk.try_into().unwrap()));
        }
    }

    let read_fat_chain = |start: u32, max_bytes: Option<usize>| -> Result<Vec<u8>, ConvertError> {
        let mut out = Vec::new();
        let mut sid = start;
        let mut steps = 0usize;
        while sid != CFBF_ENDOFCHAIN && sid < CFBF_DIFSECT {
            steps += 1;
            if steps > file_sectors {
                return Err(ConvertError::InvalidOle2("FAT chain cycle".to_string()));
            }
            let sec = sector_slice(sid)?;
            out.extend_from_slice(sec);
            if let Some(lim) = max_bytes {
                if out.len() >= lim {
                    out.truncate(lim);
                    break;
                }
            }
            sid = *fat
                .get(sid as usize)
                .ok_or_else(|| ConvertError::InvalidOle2(format!("FAT index {sid} OOB")))?;
        }
        Ok(out)
    };

    // 3. Read Directory stream.
    let dir_bytes = read_fat_chain(first_dir_sector, None)?;
    if dir_bytes.len() < 128 {
        return Err(ConvertError::InvalidOle2("empty directory stream".to_string()));
    }

    struct DirEntry {
        name: String,
        obj_type: u8,
        start_sector: u32,
        size: u64,
    }
    let mut entries = Vec::new();
    for chunk in dir_bytes.chunks_exact(128) {
        let name_bytes_len = u16::from_le_bytes([chunk[64], chunk[65]]) as usize;
        let obj_type = chunk[66];
        if obj_type == 0 {
            continue;
        }
        let clamped_len = name_bytes_len.min(64) & !1;
        let mut units = Vec::with_capacity(clamped_len / 2);
        for u in chunk[..clamped_len].chunks_exact(2) {
            let v = u16::from_le_bytes([u[0], u[1]]);
            if v == 0 {
                break;
            }
            units.push(v);
        }
        let name = String::from_utf16_lossy(&units);
        let start_sector = u32::from_le_bytes(chunk[116..120].try_into().unwrap());
        let size = if sector_shift == 9 {
            u32::from_le_bytes(chunk[120..124].try_into().unwrap()) as u64
        } else {
            u64::from_le_bytes(chunk[120..128].try_into().unwrap())
        };
        entries.push(DirEntry {
            name,
            obj_type,
            start_sector,
            size,
        });
    }

    // 4. MiniFAT & Root mini-stream (for streams < mini_cutoff).
    let root_entry = entries.iter().find(|e| e.obj_type == 5);
    let mini_stream = if let Some(root) = root_entry {
        if root.start_sector < CFBF_DIFSECT && root.size > 0 {
            let lim = usize::try_from(root.size)
                .map_err(|_| ConvertError::InvalidOle2("mini-stream too large".to_string()))?;
            read_fat_chain(root.start_sector, Some(lim))?
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    let mut minifat: Vec<u32> = Vec::new();
    if first_minifat_sector < CFBF_DIFSECT && num_minifat_sectors > 0 {
        let mf_bytes = read_fat_chain(first_minifat_sector, None)?;
        for chunk in mf_bytes.chunks_exact(4) {
            minifat.push(u32::from_le_bytes(chunk.try_into().unwrap()));
        }
    }

    // Reads at most `max` leading bytes of a stream.
    let read_entry = |entry: &DirEntry, max: usize| -> Result<Vec<u8>, ConvertError> {
        let want = usize::try_from(entry.size)
            .map_err(|_| ConvertError::InvalidOle2("stream size overflow".to_string()))?
            .min(max);
        if want == 0 {
            return Ok(Vec::new());
        }
        if entry.size < mini_cutoff && !mini_stream.is_empty() && !minifat.is_empty() {
            let mut out = Vec::with_capacity(want.min(mini_stream.len()));
            let mut msid = entry.start_sector;
            let mut steps = 0usize;
            while msid != CFBF_ENDOFCHAIN && msid < CFBF_DIFSECT && out.len() < want {
                steps += 1;
                if steps > mini_stream.len().div_ceil(mini_size) {
                    return Err(ConvertError::InvalidOle2("MiniFAT cycle".to_string()));
                }
                let off = (msid as usize)
                    .checked_mul(mini_size)
                    .ok_or_else(|| ConvertError::InvalidOle2("mini-offset overflow".to_string()))?;
                let end = off
                    .checked_add(mini_size)
                    .ok_or_else(|| ConvertError::InvalidOle2("mini-end overflow".to_string()))?;
                if end > mini_stream.len() {
                    return Err(ConvertError::InvalidOle2("mini-sector OOB".to_string()));
                }
                let take = (want - out.len()).min(mini_size);
                out.extend_from_slice(&mini_stream[off..off + take]);
                msid = *minifat
                    .get(msid as usize)
                    .ok_or_else(|| ConvertError::InvalidOle2("MiniFAT index OOB".to_string()))?;
            }
            out.truncate(want);
            Ok(out)
        } else {
            read_fat_chain(entry.start_sector, Some(want))
        }
    };

    // Priority 1: PerfectOffice_MAIN (exact or case-insensitive)
    for target in ["PerfectOffice_MAIN", "WordPerfect"] {
        if let Some(entry) = entries
            .iter()
            .find(|e| e.obj_type == 2 && e.name.eq_ignore_ascii_case(target))
        {
            return read_entry(entry, usize::MAX);
        }
    }
    // Priority 2: First stream starting with 0xFF "WPC"
    let candidates = entries.iter().filter(|e| {
        e.obj_type == 2
            && read_entry(e, WPD_MAGIC.len()).is_ok_and(|head| head.starts_with(&WPD_MAGIC))
    });
    for entry in candidates.take(CFBF_MAX_CANDIDATES) {
        if let Ok(data) = read_entry(entry, usize::MAX) {
            return Ok(data);
        }
    }
    Err(ConvertError::MissingOle2Stream)
}

/// Wrap a raw `.wpd` byte stream inside a deterministic minimal OLE2 CFBF v3 container
/// (`Root Entry` + `PerfectOffice_MAIN`), always using regular 512-byte sectors for simplicity.
pub fn wrap_ole2_wpd_stream(wpd_bytes: &[u8]) -> Vec<u8> {
    const SEC: usize = 512;
    let stream_sectors = wpd_bytes.len().div_ceil(SEC).max(1);
    let stream_start = 0u32;
    let dir_sector = stream_sectors as u32;
    // Compute how many FAT sectors we need (each FAT sector holds 128 u32 entries).
    let mut num_fat = 1usize;
    loop {
        let total = stream_sectors + 1 + num_fat;
        let needed = total.div_ceil(128).max(1);
        if needed == num_fat {
            break;
        }
        num_fat = needed;
    }
    let fat_start = dir_sector + 1;
    let total_sectors = stream_sectors + 1 + num_fat;

    let mut out = vec![0u8; (1 + total_sectors) * SEC];
    // CFBF v3 Header (512 bytes)
    out[0..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    out[24..26].copy_from_slice(&0x003Eu16.to_le_bytes()); // Minor version
    out[26..28].copy_from_slice(&0x0003u16.to_le_bytes()); // Major version 3
    out[28..30].copy_from_slice(&0xFFFEu16.to_le_bytes()); // Byte order LE
    out[30..32].copy_from_slice(&9u16.to_le_bytes()); // Sector shift 512 B
    out[32..34].copy_from_slice(&6u16.to_le_bytes()); // Mini shift 64 B
    out[44..48].copy_from_slice(&(num_fat as u32).to_le_bytes());
    out[48..52].copy_from_slice(&dir_sector.to_le_bytes());
    // Set mini_stream_cutoff_size = 0 so PerfectOffice_MAIN always lives in regular FAT sectors.
    out[56..60].copy_from_slice(&0u32.to_le_bytes());
    out[60..64].copy_from_slice(&CFBF_ENDOFCHAIN.to_le_bytes());
    out[64..68].copy_from_slice(&0u32.to_le_bytes());
    out[68..72].copy_from_slice(&CFBF_ENDOFCHAIN.to_le_bytes());
    out[72..76].copy_from_slice(&0u32.to_le_bytes());
    for i in 0..109usize {
        let val = if i < num_fat {
            fat_start + i as u32
        } else {
            CFBF_FREESECT
        };
        let off = 76 + i * 4;
        out[off..off + 4].copy_from_slice(&val.to_le_bytes());
    }

    // Stream data (sectors 0..stream_sectors)
    let stream_off = SEC;
    out[stream_off..stream_off + wpd_bytes.len()].copy_from_slice(wpd_bytes);

    // Directory sector (4 × 128 B entries: Root Entry, PerfectOffice_MAIN, 2 unused)
    let dir_off = (1 + dir_sector as usize) * SEC;
    write_cfbf_dir_entry(&mut out[dir_off..dir_off + 128], "Root Entry", 5, 1, CFBF_ENDOFCHAIN, 0);
    write_cfbf_dir_entry(
        &mut out[dir_off + 128..dir_off + 256],
        "PerfectOffice_MAIN",
        2,
        0,
        stream_start,
        wpd_bytes.len() as u64,
    );

    // FAT sectors
    for s in 0..(num_fat * 128) {
        let val = if s < stream_sectors {
            if s + 1 == stream_sectors {
                CFBF_ENDOFCHAIN
            } else {
                (s + 1) as u32
            }
        } else if s == dir_sector as usize {
            CFBF_ENDOFCHAIN
        } else if s >= fat_start as usize && s < (fat_start as usize + num_fat) {
            CFBF_FATSECT
        } else {
            CFBF_FREESECT
        };
        let f_sec = s / 128;
        let f_idx = s % 128;
        let off = (1 + fat_start as usize + f_sec) * SEC + f_idx * 4;
        out[off..off + 4].copy_from_slice(&val.to_le_bytes());
    }

    out
}

fn write_cfbf_dir_entry(
    slot: &mut [u8],
    name: &str,
    obj_type: u8,
    child_id: u32,
    start_sector: u32,
    size: u64,
) {
    slot.fill(0);
    let mut name_len = 0usize;
    for unit in name.encode_utf16().chain(std::iter::once(0u16)) {
        if name_len + 2 > 64 {
            break;
        }
        slot[name_len..name_len + 2].copy_from_slice(&unit.to_le_bytes());
        name_len += 2;
    }
    slot[64..66].copy_from_slice(&(name_len as u16).to_le_bytes());
    slot[66] = obj_type;
    slot[67] = 1; // black node
    slot[68..72].copy_from_slice(&CFBF_FREESECT.to_le_bytes()); // left sibling
    slot[72..76].copy_from_slice(&CFBF_FREESECT.to_le_bytes()); // right sibling
    slot[76..80].copy_from_slice(&child_id.to_le_bytes()); // child
    slot[116..120].copy_from_slice(&start_sector.to_le_bytes());
    slot[120..124].copy_from_slice(&(size as u32).to_le_bytes());
}

// ---- WordPerfect 5.0 / 5.1 Importer ----

/// Import a WordPerfect 5.0 or 5.1 file into a clean WP 8.1 `Document` (zero panics on malformed files).
pub fn import_wp5(bytes: &[u8], password: Option<&str>) -> Result<Document, ConvertError> {
    let dec = decrypt_wpd_bytes(bytes, password)?;
    let hdr = parse_header(&dec)?;
    if hdr.product_type != 1 || hdr.file_type != 10 || hdr.major_version != 0 {
        return Err(ConvertError::UnsupportedLegacyFormat(format!(
            "expected WP 5.x (1/10/0.*), got {}/{}/{}.{}",
            hdr.product_type, hdr.file_type, hdr.major_version, hdr.minor_version
        )));
    }
    let start = usize::try_from(hdr.doc_area_ptr)
        .map_err(|_| ConvertError::UnsupportedLegacyFormat("doc_area_ptr overflow".to_string()))?;
    if start > dec.len() {
        return Err(ConvertError::UnsupportedLegacyFormat(format!(
            "doc_area_ptr {start} > file len {}",
            dec.len()
        )));
    }

    let (prefix, area) = crate::wp5_import::translate(&dec, start);
    Ok(Document::from_wpd_bytes(&prefix.serialize_with_doc_area(&area))?)
}

// ---- WordPerfect 4.2 Importer (plus graceful Mac WP 1/2/3 detection) ----

/// Import a WordPerfect 4.2 file (unencrypted or `FE FF 61 61 <u16>` encrypted).
pub fn import_wp42(bytes: &[u8], password: Option<&str>) -> Result<Document, ConvertError> {
    if bytes.len() >= 16 && bytes[0..4] == WPD_MAGIC {
        let hdr = parse_header(bytes)?;
        if hdr.product_type == 1 && hdr.file_type == 44 {
            let start = usize::try_from(hdr.doc_area_ptr).unwrap_or(usize::MAX);
            let area = bytes.get(start..).filter(|_| hdr.major_version == 2 && hdr.encryption_key == 0);
            let Some(area) = area else {
                return Err(ConvertError::UnsupportedLegacyFormat(format!(
                    "Macintosh WordPerfect v{}.{} container is recognized but not imported",
                    hdr.major_version, hdr.minor_version
                )));
            };
            let (prefix, area) = crate::wp5_import::translate_mac_wp2(area);
            return Ok(Document::from_wpd_bytes(&prefix.serialize_with_doc_area(&area))?);
        }
    }

    let (stream, _was_enc) = if bytes.len() >= 6 && bytes[0..4] == WP42_ENCRYPTED_MAGIC {
        let expected = u16::from_le_bytes([bytes[4], bytes[5]]);
        let Some(pw) = password else {
            return Err(ConvertError::PasswordRequired(expected));
        };
        let actual = wp_password_checksum(pw);
        if actual != expected {
            return Err(ConvertError::WrongPasswordOrUnsupportedEncryption { expected, actual });
        }
        let mut dec = bytes.to_vec();
        wp_xor_crypt(&mut dec, pw, 6);
        (dec[6..].to_vec(), true)
    } else {
        (bytes.to_vec(), false)
    };

    let (prefix, area) = crate::wp5_import::translate_wp42(&stream);
    Ok(Document::from_wpd_bytes(&prefix.serialize_with_doc_area(&area))?)
}

// ---- Bidirectional Plain Text ----

/// Import Plain Text (auto-detecting UTF-8 BOM, UTF-16LE/BE BOM, UTF-8, or CP1252).
pub fn import_plain_text(bytes: &[u8]) -> Document {
    let text = decode_text_bytes(bytes);
    let mut doc = Document::new();
    let tokens: Vec<Token> = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .map(|ch| match ch {
            '\n' => Token::HardReturn,
            '\t' => Token::Tab,
            '\u{000C}' => Token::HardPage,
            '\u{00A0}' => Token::HardSpace,
            other => Token::Char(other),
        })
        .collect();
    doc.insert_tokens(&tokens);
    doc.move_cursor_doc_start();
    doc
}

/// Export a `Document` as normalized `LF`-only UTF-8 Plain Text.
pub fn export_plain_text(doc: &Document) -> Vec<u8> {
    doc.plain_text().replace("\r\n", "\n").into_bytes()
}

fn decode_text_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) && bytes.len() >= 2 {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) && bytes.len() >= 2 {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    bytes.iter().map(|&b| cp1252_to_char(b)).collect()
}

pub(crate) fn cp1252_to_char(b: u8) -> char {
    match b {
        0x80 => '\u{20AC}',
        0x82 => '\u{201A}',
        0x83 => '\u{0192}',
        0x84 => '\u{201E}',
        0x85 => '\u{2026}',
        0x86 => '\u{2020}',
        0x87 => '\u{2021}',
        0x88 => '\u{02C6}',
        0x89 => '\u{2030}',
        0x8A => '\u{0160}',
        0x8B => '\u{2039}',
        0x8C => '\u{0152}',
        0x8E => '\u{017D}',
        0x91 => '\u{2018}',
        0x92 => '\u{2019}',
        0x93 => '\u{201C}',
        0x94 => '\u{201D}',
        0x95 => '\u{2022}',
        0x96 => '\u{2013}',
        0x97 => '\u{2014}',
        0x98 => '\u{02DC}',
        0x99 => '\u{2122}',
        0x9A => '\u{0161}',
        0x9B => '\u{203A}',
        0x9C => '\u{0153}',
        0x9E => '\u{017E}',
        0x9F => '\u{0178}',
        other => other as char,
    }
}

/// Whether padding a ragged table to `rows * cols` stays proportionate to the cells in the file.
///
/// One very wide row next to many short rows would otherwise multiply a small file into gigabytes.
fn table_grid_is_sane(rows: usize, cols: usize, actual_cells: usize) -> bool {
    const FREE_CELLS: usize = 1 << 18;
    rows.checked_mul(cols)
        .is_some_and(|grid| grid <= actual_cells.max(FREE_CELLS))
}

/// Keep the content of a table row that cannot be imported as a table: tab-separated on one line.
fn insert_row_as_text(doc: &mut Document, cells: &[Vec<Token>]) {
    for (i, cell) in cells.iter().enumerate() {
        if i > 0 {
            doc.insert_token(Token::Tab);
        }
        doc.insert_tokens(cell);
    }
    doc.insert_token(Token::HardReturn);
}

// ---- Bidirectional RTF 1.5 ----

#[derive(Debug, Clone, Default)]
struct RtfState {
    bold: bool,
    italic: bool,
    underline: bool,
    double_underline: bool,
    strike: bool,
    small_caps: bool,
    super_script: bool,
    sub_script: bool,
    font_size_50pt: u32,
    font_idx: usize,
    color_idx: usize,
    just: Justification,
    uc_skip: usize,
    skip_dest: bool,
    in_header: bool,
    in_footer: bool,
    in_fonttbl: bool,
    in_colortbl: bool,
    in_info: bool,
    info_field: Option<&'static str>,
}

/// Import an RTF 1.x byte buffer into a `Document`.
pub fn import_rtf(bytes: &[u8]) -> Result<Document, ConvertError> {
    let text = String::from_utf8_lossy(bytes);
    if !text.trim_start().starts_with("{\\rtf") {
        return Err(ConvertError::InvalidRtf("missing {\\rtf header".to_string()));
    }
    let src = text.as_bytes();
    let mut i = 0usize;
    let n = src.len();

    let mut stack: Vec<RtfState> = Vec::new();
    let mut st = RtfState {
        font_size_50pt: 600,
        uc_skip: 1,
        ..RtfState::default()
    };
    let mut applied = RtfState {
        font_size_50pt: 600,
        ..RtfState::default()
    };

    let mut doc = Document::new();
    let mut summary = DocumentSummary::default();
    let mut has_summary = false;
    let mut colors: Vec<[u8; 3]> = vec![[0, 0, 0]];
    let mut cur_color = [0u8; 3];
    let mut fonts: BTreeMap<usize, String> = BTreeMap::new();
    let mut cur_font_idx: Option<usize> = None;
    let mut font_buf = String::new();
    let mut header_toks: Vec<Token> = Vec::new();
    let mut footer_toks: Vec<Token> = Vec::new();
    let mut info_buf = String::new();
    let mut skip_chars = 0usize;
    let mut in_table_row = false;
    let mut table_rows: Vec<Vec<Vec<Token>>> = Vec::new();
    let mut cur_row: Vec<Vec<Token>> = Vec::new();
    let mut cur_cell: Vec<Token> = Vec::new();

    let flush_table = |doc: &mut Document, rows: &mut Vec<Vec<Vec<Token>>>| {
        if rows.is_empty() {
            return;
        }
        let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let rcnt = rows.len();
        if !table_grid_is_sane(rcnt, cols, rows.iter().map(Vec::len).sum()) {
            for row in rows.drain(..) {
                insert_row_as_text(doc, &row);
            }
            return;
        }
        let mut flat = Vec::with_capacity(cols * rcnt);
        for row in rows.drain(..) {
            for c in 0..cols {
                flat.push(row.get(c).cloned().unwrap_or_default());
            }
        }
        doc.insert_table(cols, rcnt, None, &flat, None);
    };

    let sync_attrs = |doc: &mut Document,
                      target: &RtfState,
                      cur: &mut RtfState,
                      emit_to: &mut Option<&mut Vec<Token>>| {
        let mut push_tok = |tok: Token| {
            if let Some(buf) = emit_to.as_deref_mut() {
                buf.push(tok);
            } else {
                doc.insert_token(tok);
            }
        };
        macro_rules! sync_bool {
            ($field:ident, $attr:expr) => {
                if target.$field != cur.$field {
                    push_tok(if target.$field {
                        Token::AttrOn($attr)
                    } else {
                        Token::AttrOff($attr)
                    });
                    cur.$field = target.$field;
                }
            };
        }
        sync_bool!(bold, Attribute::Bold);
        sync_bool!(italic, Attribute::Italic);
        sync_bool!(underline, Attribute::Underline);
        sync_bool!(double_underline, Attribute::DoubleUnderline);
        sync_bool!(strike, Attribute::Strikeout);
        sync_bool!(small_caps, Attribute::SmallCaps);
        sync_bool!(super_script, Attribute::Superscript);
        sync_bool!(sub_script, Attribute::Subscript);
    };

    let emit_char = |ch: char,
                     st: &RtfState,
                     applied: &mut RtfState,
                     doc: &mut Document,
                     header_toks: &mut Vec<Token>,
                     footer_toks: &mut Vec<Token>,
                     font_buf: &mut String,
                     info_buf: &mut String,
                     in_table_row: bool,
                     cur_cell: &mut Vec<Token>| {
        if st.skip_dest || st.in_colortbl {
            return;
        }
        if st.in_fonttbl {
            font_buf.push(ch);
            return;
        }
        if st.in_info {
            if st.info_field.is_some() {
                info_buf.push(ch);
            }
            return;
        }
        if st.in_header {
            let mut opt = Some(&mut *header_toks);
            sync_attrs(doc, st, applied, &mut opt);
            header_toks.push(Token::Char(ch));
            return;
        }
        if st.in_footer {
            let mut opt = Some(&mut *footer_toks);
            sync_attrs(doc, st, applied, &mut opt);
            footer_toks.push(Token::Char(ch));
            return;
        }
        if in_table_row {
            let mut opt = Some(&mut *cur_cell);
            sync_attrs(doc, st, applied, &mut opt);
            cur_cell.push(Token::Char(ch));
            return;
        }
        let mut opt = None;
        sync_attrs(doc, st, applied, &mut opt);
        if st.font_size_50pt != applied.font_size_50pt && st.font_size_50pt >= 100 {
            doc.insert_font_size(st.font_size_50pt);
            applied.font_size_50pt = st.font_size_50pt;
        }
        doc.insert_char(ch);
    };

    while i < n {
        let b = src[i];
        match b {
            b'{' => {
                if stack.len() < 128 {
                    stack.push(st.clone());
                }
                i += 1;
            }
            b'}' => {
                if st.in_fonttbl {
                    if let Some(fidx) = cur_font_idx.take() {
                        let name = font_buf.trim().trim_end_matches(';').trim().to_string();
                        if !name.is_empty() {
                            fonts.insert(fidx, name);
                        }
                    }
                    font_buf.clear();
                }
                if st.in_info {
                    if let Some(fld) = st.info_field {
                        let val = info_buf.trim().to_string();
                        if !val.is_empty() {
                            has_summary = true;
                            match fld {
                                "title" => summary.descriptive_name = val,
                                "author" => summary.author = val,
                                "subject" => summary.subject = val,
                                "keywords" => summary.keywords = val,
                                "comment" => summary.abstract_text = val,
                                _ => {}
                            }
                        }
                        info_buf.clear();
                    }
                }
                let prev = st.clone();
                if let Some(popped) = stack.pop() {
                    st = popped;
                }
                if prev.in_header && !st.in_header && !header_toks.is_empty() {
                    doc.insert_header_footer(
                        HeaderFooterKind::HeaderA,
                        HeaderFooterOccurrence::Every,
                        &std::mem::take(&mut header_toks),
                    );
                }
                if prev.in_footer && !st.in_footer && !footer_toks.is_empty() {
                    doc.insert_header_footer(
                        HeaderFooterKind::FooterA,
                        HeaderFooterOccurrence::Every,
                        &std::mem::take(&mut footer_toks),
                    );
                }
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= n {
                    break;
                }
                let ch = src[i];
                match ch {
                    b'\\' | b'{' | b'}' => {
                        if skip_chars > 0 {
                            skip_chars -= 1;
                        } else {
                            emit_char(
                                ch as char,
                                &st,
                                &mut applied,
                                &mut doc,
                                &mut header_toks,
                                &mut footer_toks,
                                &mut font_buf,
                                &mut info_buf,
                                in_table_row,
                                &mut cur_cell,
                            );
                        }
                        i += 1;
                    }
                    b'\'' if i + 2 < n => {
                        i += 1;
                        let hex = &src[i..i + 2];
                        i += 2;
                        if skip_chars > 0 {
                            skip_chars -= 1;
                        } else if let Ok(s) = std::str::from_utf8(hex) {
                            if let Ok(byte) = u8::from_str_radix(s, 16) {
                                emit_char(
                                    cp1252_to_char(byte),
                                    &st,
                                    &mut applied,
                                    &mut doc,
                                    &mut header_toks,
                                    &mut footer_toks,
                                    &mut font_buf,
                                    &mut info_buf,
                                    in_table_row,
                                    &mut cur_cell,
                                );
                            }
                        }
                    }
                    b'*' => {
                        i += 1;
                        st.skip_dest = true;
                    }
                    b'~' => {
                        i += 1;
                        if !st.skip_dest && !in_table_row {
                            doc.insert_token(Token::HardSpace);
                        }
                    }
                    b'-' => {
                        i += 1;
                        if !st.skip_dest && !in_table_row {
                            doc.insert_soft_hyphen();
                        }
                    }
                    b'_' => {
                        i += 1;
                        if !st.skip_dest && !in_table_row {
                            doc.insert_hard_hyphen();
                        }
                    }
                    b'\r' | b'\n' => {
                        i += 1;
                        if !st.skip_dest && !in_table_row {
                            doc.insert_token(Token::HardReturn);
                        }
                    }
                    _ if ch.is_ascii_alphabetic() => {
                        let wstart = i;
                        while i < n && src[i].is_ascii_alphabetic() {
                            i += 1;
                        }
                        let word = std::str::from_utf8(&src[wstart..i]).unwrap_or("");
                        let mut neg = false;
                        if i < n && src[i] == b'-' {
                            neg = true;
                            i += 1;
                        }
                        let pstart = i;
                        while i < n && src[i].is_ascii_digit() {
                            i += 1;
                        }
                        let param: Option<i64> = if i > pstart {
                            std::str::from_utf8(&src[pstart..i])
                                .ok()
                                .and_then(|s| s.parse::<i64>().ok())
                                .map(|v| if neg { -v } else { v })
                                // RTF parameters are at most 32-bit; clamping keeps later math in range.
                                .map(|v| v.clamp(i32::MIN.into(), i32::MAX.into()))
                        } else {
                            None
                        };
                        if i < n && src[i] == b' ' {
                            i += 1;
                        }
                        match word {
                            "fonttbl" => st.in_fonttbl = true,
                            "colortbl" => st.in_colortbl = true,
                            "stylesheet" | "pict" | "object" | "datastore" => st.skip_dest = true,
                            "info" => st.in_info = true,
                            "title" if st.in_info => st.info_field = Some("title"),
                            "author" if st.in_info => st.info_field = Some("author"),
                            "subject" if st.in_info => st.info_field = Some("subject"),
                            "keywords" if st.in_info => st.info_field = Some("keywords"),
                            "doccomm" if st.in_info => st.info_field = Some("comment"),
                            "header" | "headerf" | "headerr" => st.in_header = true,
                            "footer" | "footerf" | "footerr" => st.in_footer = true,
                            "red" if st.in_colortbl => {
                                cur_color[0] = param.unwrap_or(0).clamp(0, 255) as u8
                            }
                            "green" if st.in_colortbl => {
                                cur_color[1] = param.unwrap_or(0).clamp(0, 255) as u8
                            }
                            "blue" if st.in_colortbl => {
                                cur_color[2] = param.unwrap_or(0).clamp(0, 255) as u8
                            }
                            "b" => st.bold = param.unwrap_or(1) != 0,
                            "i" => st.italic = param.unwrap_or(1) != 0,
                            "ul" => {
                                st.underline = param.unwrap_or(1) != 0;
                                if !st.underline {
                                    st.double_underline = false;
                                }
                            }
                            "uldb" => st.double_underline = param.unwrap_or(1) != 0,
                            "ulnone" => {
                                st.underline = false;
                                st.double_underline = false;
                            }
                            "strike" => st.strike = param.unwrap_or(1) != 0,
                            "scaps" => st.small_caps = param.unwrap_or(1) != 0,
                            "super" => {
                                st.super_script = true;
                                st.sub_script = false;
                            }
                            "sub" => {
                                st.sub_script = true;
                                st.super_script = false;
                            }
                            "nosupersub" => {
                                st.super_script = false;
                                st.sub_script = false;
                            }
                            "plain" => {
                                st.bold = false;
                                st.italic = false;
                                st.underline = false;
                                st.double_underline = false;
                                st.strike = false;
                                st.small_caps = false;
                                st.super_script = false;
                                st.sub_script = false;
                            }
                            "fs" => {
                                if let Some(half_pt) = param {
                                    st.font_size_50pt = (half_pt.max(4) as u32).saturating_mul(25);
                                }
                            }
                            "f" => {
                                let idx = param.unwrap_or(0).max(0) as usize;
                                if st.in_fonttbl {
                                    cur_font_idx = Some(idx);
                                    font_buf.clear();
                                } else {
                                    st.font_idx = idx;
                                    if !st.skip_dest && !in_table_row {
                                        if let Some(fname) = fonts.get(&idx) {
                                            doc.insert_font_face(
                                                fname,
                                                Some(st.font_size_50pt.max(100)),
                                            );
                                            applied.font_idx = idx;
                                        }
                                    }
                                }
                            }
                            "cf" => {
                                let idx = param.unwrap_or(0).max(0) as usize;
                                st.color_idx = idx;
                                if !st.skip_dest && !in_table_row {
                                    let rgb = colors.get(idx).copied().unwrap_or([0, 0, 0]);
                                    doc.insert_text_color(rgb[0], rgb[1], rgb[2]);
                                }
                            }
                            "ql" | "qc" | "qr" | "qj" => {
                                let j = match word {
                                    "qc" => Justification::Center,
                                    "qr" => Justification::Right,
                                    "qj" => Justification::Full,
                                    _ => Justification::Left,
                                };
                                st.just = j;
                                if !st.skip_dest && !in_table_row {
                                    doc.insert_justification(j);
                                }
                            }
                            "margl" => {
                                if let Some(tw) = param {
                                    doc.insert_token(Token::MarginLeft(Wpu(
                                        ((tw * 5) / 6).clamp(120, 7200) as i32,
                                    )));
                                }
                            }
                            "margr" => {
                                if let Some(tw) = param {
                                    doc.insert_token(Token::MarginRight(Wpu(
                                        ((tw * 5) / 6).clamp(120, 7200) as i32,
                                    )));
                                }
                            }
                            "margt" => {
                                if let Some(tw) = param {
                                    doc.insert_token(Token::MarginTop(Wpu(
                                        ((tw * 5) / 6).clamp(120, 7200) as i32,
                                    )));
                                }
                            }
                            "margb" => {
                                if let Some(tw) = param {
                                    doc.insert_token(Token::MarginBottom(Wpu(
                                        ((tw * 5) / 6).clamp(120, 7200) as i32,
                                    )));
                                }
                            }
                            "paperw" => {
                                if let Some(tw) = param {
                                    let w = ((tw * 5) / 6).clamp(2400, 30_000) as i32;
                                    let h = doc.page().height.0;
                                    doc.insert_paper_size(Wpu(w), Wpu(h));
                                }
                            }
                            "paperh" => {
                                if let Some(tw) = param {
                                    let h = ((tw * 5) / 6).clamp(2400, 30_000) as i32;
                                    let w = doc.page().width.0;
                                    doc.insert_paper_size(Wpu(w), Wpu(h));
                                }
                            }
                            "sl" => {
                                if let Some(tw) = param {
                                    if tw > 0 {
                                        let fp16 = ((tw as u64) * 65536 / 240).clamp(32768, 262144) as u32;
                                        doc.insert_token(Token::RawVariable(RawVariableFunction::line_spacing(fp16)));
                                    }
                                }
                            }
                            "uc" => {
                                st.uc_skip = param.unwrap_or(1).clamp(0, 8) as usize;
                            }
                            "u" => {
                                if let Some(code) = param {
                                    let u = if code < 0 {
                                        (code + 65536) as u32
                                    } else {
                                        code as u32
                                    };
                                    if let Some(c) = char::from_u32(u) {
                                        emit_char(
                                            c,
                                            &st,
                                            &mut applied,
                                            &mut doc,
                                            &mut header_toks,
                                            &mut footer_toks,
                                            &mut font_buf,
                                            &mut info_buf,
                                            in_table_row,
                                            &mut cur_cell,
                                        );
                                    }
                                    skip_chars = st.uc_skip;
                                }
                            }
                            "tab" => {
                                if in_table_row {
                                    cur_cell.push(Token::Tab);
                                } else if !st.skip_dest {
                                    doc.insert_token(Token::Tab);
                                }
                            }
                            "par" | "line" => {
                                if st.in_header {
                                    header_toks.push(Token::HardReturn);
                                } else if st.in_footer {
                                    footer_toks.push(Token::HardReturn);
                                } else if in_table_row {
                                    cur_cell.push(Token::HardReturn);
                                } else if !st.skip_dest {
                                    if !table_rows.is_empty() {
                                        flush_table(&mut doc, &mut table_rows);
                                    }
                                    doc.insert_token(Token::HardReturn);
                                }
                            }
                            "page" => {
                                if !st.skip_dest && !in_table_row {
                                    doc.insert_token(Token::HardPage);
                                }
                            }
                            "trowd" => {
                                in_table_row = true;
                                cur_row.clear();
                                cur_cell.clear();
                            }
                            "cell" => {
                                if in_table_row {
                                    let mut closed = RtfState::default();
                                    let mut opt = Some(&mut cur_cell);
                                    sync_attrs(&mut doc, &closed, &mut applied, &mut opt);
                                    closed = st.clone();
                                    let _ = closed;
                                    cur_row.push(std::mem::take(&mut cur_cell));
                                }
                            }
                            "row" => {
                                if in_table_row {
                                    table_rows.push(std::mem::take(&mut cur_row));
                                    in_table_row = false;
                                    cur_cell.clear();
                                }
                            }
                            "pard" => {
                                if !table_rows.is_empty() && !in_table_row {
                                    flush_table(&mut doc, &mut table_rows);
                                }
                                st.just = Justification::Left;
                            }
                            _ => {}
                        }
                    }
                    _ => {
                        i += 1;
                    }
                }
            }
            b'\r' | b'\n' => {
                i += 1;
            }
            b';' if st.in_colortbl => {
                colors.push(cur_color);
                cur_color = [0, 0, 0];
                i += 1;
            }
            b';' if st.in_fonttbl => {
                if let Some(fidx) = cur_font_idx.take() {
                    let name = font_buf.trim().to_string();
                    if !name.is_empty() {
                        fonts.insert(fidx, name);
                    }
                }
                font_buf.clear();
                i += 1;
            }
            other => {
                if skip_chars > 0 {
                    skip_chars -= 1;
                } else {
                    emit_char(
                        cp1252_to_char(other),
                        &st,
                        &mut applied,
                        &mut doc,
                        &mut header_toks,
                        &mut footer_toks,
                        &mut font_buf,
                        &mut info_buf,
                        in_table_row,
                        &mut cur_cell,
                    );
                }
                i += 1;
            }
        }
    }
    if !table_rows.is_empty() {
        flush_table(&mut doc, &mut table_rows);
    }
    let off_st = RtfState::default();
    let mut opt = None;
    sync_attrs(&mut doc, &off_st, &mut applied, &mut opt);
    if has_summary {
        doc.set_document_summary(&summary);
    }
    doc.move_cursor_doc_start();
    Ok(doc)
}

/// Export a `Document` as deterministic `LF`-only RTF 1.5 bytes.
pub fn export_rtf(doc: &Document) -> Vec<u8> {
    let mut fonts: Vec<String> = vec!["Times New Roman".to_string()];
    let mut colors: Vec<[u8; 3]> = vec![[0, 0, 0]];
    let mut font_map: BTreeMap<String, usize> = BTreeMap::new();
    font_map.insert("Times New Roman".to_string(), 0);
    let mut color_map: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    color_map.insert([0, 0, 0], 0);

    let tokens: Vec<Token> = doc.tokens().iter().skip(doc.min_cursor()).cloned().collect();
    for t in &tokens {
        if let Token::RawVariable(rv) = t {
            if let Some(rgb) = rv.text_color_rgb() {
                color_map.entry(rgb).or_insert_with(|| {
                    let id = colors.len();
                    colors.push(rgb);
                    id
                });
            }
            if let Some(pid) = rv.font_face_pid() {
                if let Some(name) = doc
                    .wpd_prefix()
                    .and_then(|p| p.packet_by_id(pid))
                    .and_then(|p| p.desired_font_name())
                {
                    font_map.entry(name.clone()).or_insert_with(|| {
                        let id = fonts.len();
                        fonts.push(name);
                        id
                    });
                }
            }
        }
    }

    let p = doc.page();
    let tw = |w: i32| ((w as i64) * 6) / 5;
    let mut out = String::new();
    out.push_str("{\\rtf1\\ansi\\deff0\n");
    out.push_str("{\\fonttbl");
    for (idx, f) in fonts.iter().enumerate() {
        out.push_str(&format!("{{\\f{idx} {};}}", escape_rtf(f)));
    }
    out.push_str("}\n{\\colortbl;");
    for rgb in colors.iter().skip(1) {
        out.push_str(&format!("\\red{}\\green{}\\blue{};", rgb[0], rgb[1], rgb[2]));
    }
    out.push_str("}\n");

    if let Some(sum) = doc.document_summary() {
        out.push_str("{\\info");
        if !sum.descriptive_name.is_empty() {
            out.push_str(&format!("{{\\title {}}}", escape_rtf(&sum.descriptive_name)));
        }
        if !sum.author.is_empty() {
            out.push_str(&format!("{{\\author {}}}", escape_rtf(&sum.author)));
        }
        if !sum.subject.is_empty() {
            out.push_str(&format!("{{\\subject {}}}", escape_rtf(&sum.subject)));
        }
        if !sum.keywords.is_empty() {
            out.push_str(&format!("{{\\keywords {}}}", escape_rtf(&sum.keywords)));
        }
        out.push_str("}\n");
    }

    out.push_str(&format!(
        "\\paperw{}\\paperh{}\\margl{}\\margr{}\\margt{}\\margb{}\n",
        tw(p.width.0),
        tw(p.height.0),
        tw(p.margin_left.0),
        tw(p.margin_right.0),
        tw(p.margin_top.0),
        tw(p.margin_bottom.0),
    ));

    let mut i = 0usize;
    let mut in_table = false;
    let mut table_cols = 1usize;
    let mut cur_col = 0usize;
    let mut row_open = false;

    while i < tokens.len() {
        match &*tokens[i].typed() {
            Token::Char(ch) => out.push_str(&escape_rtf_char(*ch)),
            Token::HardReturn => out.push_str("\\par\n"),
            Token::HardPage => out.push_str("\\page\n"),
            Token::Tab => out.push_str("\\tab "),
            Token::HardSpace => out.push_str("\\~"),
            Token::SoftReturn => out.push(' '),
            Token::AttrOn(a) => out.push_str(rtf_attr_code(*a, true)),
            Token::AttrOff(a) => out.push_str(rtf_attr_code(*a, false)),
            Token::ExtendedChar { set, char_num } => {
                let ch = wp_extended_char_to_unicode(*set, *char_num).unwrap_or('□');
                out.push_str(&escape_rtf_char(ch));
            }
            Token::RawVariable(rv) => {
                if rv.is_table_def_on() {
                    in_table = true;
                    let mut cnt = 0usize;
                    let mut k = i + 1;
                    while k < tokens.len() {
                        if let Token::RawVariable(cv) = &tokens[k] {
                            if cv.is_table_col_def() {
                                cnt += 1;
                                k += 1;
                                continue;
                            }
                        }
                        break;
                    }
                    table_cols = cnt.max(1);
                    row_open = false;
                } else if rv.is_table_off() {
                    if row_open {
                        out.push_str("\\cell\\row\n");
                        row_open = false;
                    }
                    in_table = false;
                } else if in_table && rv.is_table_row() {
                    if row_open {
                        out.push_str("\\cell\\row\n");
                    }
                    out.push_str("\\trowd");
                    for c in 1..=table_cols {
                        out.push_str(&format!("\\cellx{}", c * 2880));
                    }
                    out.push_str("\\intbl ");
                    row_open = true;
                    cur_col = 0;
                } else if in_table && rv.is_table_cell() {
                    if row_open && cur_col > 0 {
                        out.push_str("\\cell ");
                    } else if row_open {
                        out.push_str("\\cell ");
                    }
                    cur_col += 1;
                } else if let Some(j) = rv.justification_code().and_then(Justification::from_wpd_code) {
                    let cmd = match j {
                        Justification::Left => "\\ql ",
                        Justification::Center => "\\qc ",
                        Justification::Right => "\\qr ",
                        Justification::Full | Justification::All => "\\qj ",
                    };
                    out.push_str(cmd);
                } else if let Some(fp16) = rv.line_spacing_fp16() {
                    let sl = ((fp16 as u64) * 240 / 65536).max(120);
                    out.push_str(&format!("\\sl{sl}\\slmult1 "));
                } else if let Some(rgb) = rv.text_color_rgb() {
                    if let Some(&cid) = color_map.get(&rgb) {
                        out.push_str(&format!("\\cf{cid} "));
                    }
                } else if let Some(pid) = rv.font_face_pid() {
                    if let Some(name) = doc
                        .wpd_prefix()
                        .and_then(|p| p.packet_by_id(pid))
                        .and_then(|p| p.desired_font_name())
                    {
                        if let Some(&fid) = font_map.get(&name) {
                            out.push_str(&format!("\\f{fid} "));
                        }
                    }
                    if let Some(sz) = rv.font_size_50pt() {
                        out.push_str(&format!("\\fs{} ", (sz / 25).max(4)));
                    }
                } else if let Some(sz) = rv.font_size_50pt() {
                    let half_pt = (sz / 25).max(4);
                    out.push_str(&format!("\\fs{half_pt} "));
                } else if let Some((kind, occ, Some(pid))) = rv.header_footer_def() {
                    if occ != HeaderFooterOccurrence::Discontinue && pid > 0 {
                        if let Some(sub_toks) = doc.subdocument_tokens(pid) {
                            let tag = match kind {
                                HeaderFooterKind::HeaderA | HeaderFooterKind::HeaderB => "\\header",
                                HeaderFooterKind::FooterA | HeaderFooterKind::FooterB => "\\footer",
                            };
                            let txt: String = sub_toks.iter().filter_map(Token::to_plain_text).collect();
                            out.push_str(&format!("{{{tag} {}}}", escape_rtf(&txt)));
                        }
                    }
                } else if let Some((kind, pid)) = rv.note_on() {
                    if pid > 0 {
                        if let Some(sub_toks) = doc.subdocument_tokens(pid) {
                            let txt: String = sub_toks.iter().filter_map(Token::to_plain_text).collect();
                            let _ = kind;
                            out.push_str(&format!("{{\\*\\footnote {}}}", escape_rtf(&txt)));
                        }
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    if row_open {
        out.push_str("\\cell\\row\n");
    }
    out.push_str("}\n");
    out.into_bytes()
}

fn rtf_attr_code(attr: Attribute, on: bool) -> &'static str {
    match (attr, on) {
        (Attribute::Bold, true) => "\\b ",
        (Attribute::Bold, false) => "\\b0 ",
        (Attribute::Italic, true) => "\\i ",
        (Attribute::Italic, false) => "\\i0 ",
        (Attribute::Underline, true) => "\\ul ",
        (Attribute::Underline, false) => "\\ulnone ",
        (Attribute::DoubleUnderline, true) => "\\uldb ",
        (Attribute::DoubleUnderline, false) => "\\ulnone ",
        (Attribute::Strikeout, true) => "\\strike ",
        (Attribute::Strikeout, false) => "\\strike0 ",
        (Attribute::SmallCaps, true) => "\\scaps ",
        (Attribute::SmallCaps, false) => "\\scaps0 ",
        (Attribute::Superscript, true) => "\\super ",
        (Attribute::Subscript, true) => "\\sub ",
        (Attribute::Superscript, false) | (Attribute::Subscript, false) => "\\nosupersub ",
        _ => "",
    }
}

fn escape_rtf(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        out.push_str(&escape_rtf_char(ch));
    }
    out
}

fn escape_rtf_char(ch: char) -> String {
    match ch {
        '\\' => "\\\\".to_string(),
        '{' => "\\{".to_string(),
        '}' => "\\}".to_string(),
        '\n' => "\\par\n".to_string(),
        '\t' => "\\tab ".to_string(),
        c if (c as u32) < 128 => c.to_string(),
        c => {
            let code = c as u32;
            if code <= 0x7FFF {
                format!("\\u{code}?")
            } else if code <= 0xFFFF {
                let signed = (code as u16) as i16;
                format!("\\u{signed}?")
            } else {
                "?".to_string()
            }
        }
    }
}

// ---- Bidirectional HTML5 ----

/// Import HTML5 into a `Document` (pure-Rust tokenizer, skips `<script>`/`<style>`).
pub fn import_html(bytes: &[u8]) -> Document {
    let src = decode_text_bytes(bytes);
    let mut doc = Document::new();
    let mut summary = DocumentSummary::default();
    let mut has_summary = false;

    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let n = chars.len();
    // A `<` after the last `>` cannot open a tag and is ordinary text.
    let last_gt = chars.iter().rposition(|&c| c == '>').unwrap_or(0);
    let mut skip_tag: Option<String> = None;
    let mut in_title = false;
    let mut title_buf = String::new();
    let mut heading_level: Option<u8> = None;
    let mut heading_start = 0usize;
    let mut list_stack: Vec<bool> = Vec::new(); // true = ordered
    let mut list_counters: Vec<usize> = Vec::new();
    let mut in_table = false;
    let mut tables: Vec<Vec<(Vec<Token>, TableCellSpan)>> = Vec::new();
    let mut cur_row: Vec<(Vec<Token>, TableCellSpan)> = Vec::new();
    let mut cur_cell: Vec<Token> = Vec::new();
    let mut cur_span = TableCellSpan::default();
    let mut in_cell = false;
    let mut active_hyperlink: Option<String> = None;
    let mut link_end: Vec<Token> = Vec::new();

    let emit_tok = |doc: &mut Document, in_cell: bool, cur_cell: &mut Vec<Token>, tok: Token| {
        if in_cell {
            cur_cell.push(tok);
        } else {
            doc.insert_token(tok);
        }
    };

    while i < n {
        if chars[i] == '<' && i < last_gt {
            if let Some(gt_rel) = chars[i..].iter().position(|&c| c == '>') {
                let raw_tag: String = chars[i + 1..i + gt_rel].iter().collect();
                i += gt_rel + 1;
                let trimmed = raw_tag.trim();
                if trimmed.starts_with('!') || trimmed.starts_with('?') {
                    continue;
                }
                let is_close = trimmed.starts_with('/');
                let body = trimmed
                    .trim_start_matches('/')
                    .trim_end_matches('/')
                    .trim();
                let mut parts = body.splitn(2, |c: char| c.is_whitespace());
                let name = parts.next().unwrap_or("").to_ascii_lowercase();
                let attrs_str = parts.next().unwrap_or("");

                if let Some(ref sk) = skip_tag {
                    if is_close && name == *sk {
                        skip_tag = None;
                    }
                    continue;
                }
                if !is_close && (name == "script" || name == "style") {
                    skip_tag = Some(name);
                    continue;
                }
                match (is_close, name.as_str()) {
                    (false, "title") => {
                        in_title = true;
                        title_buf.clear();
                    }
                    (true, "title") => {
                        in_title = false;
                        let t = title_buf.trim().to_string();
                        if !t.is_empty() {
                            summary.descriptive_name = t;
                            has_summary = true;
                        }
                    }
                    (false, "meta") => {
                        if let (Some(mn), Some(mc)) = (
                            html_attr(attrs_str, "name"),
                            html_attr(attrs_str, "content"),
                        ) {
                            if mn.eq_ignore_ascii_case("author") {
                                summary.author = mc;
                                has_summary = true;
                            } else if mn.eq_ignore_ascii_case("keywords") {
                                summary.keywords = mc;
                                has_summary = true;
                            } else if mn.eq_ignore_ascii_case("description") {
                                summary.subject = mc;
                                has_summary = true;
                            }
                        }
                    }
                    (false, "h1" | "h2" | "h3" | "h4" | "h5") => {
                        let lvl = name.as_bytes()[1] - b'0';
                        heading_level = Some(lvl);
                        heading_start = doc.cursor();
                        if let Some(style) = html_attr(attrs_str, "style") {
                            apply_inline_css(&mut doc, &style);
                        }
                    }
                    (true, "h1" | "h2" | "h3" | "h4" | "h5") => {
                        if let Some(lvl) = heading_level.take() {
                            let start = heading_start + doc.ensure_initial_codes();
                            let end = doc.cursor();
                            let pid = doc.ensure_builtin_heading_style(lvl);
                            doc.apply_style_to_range(pid, start, end);
                            doc.move_cursor_doc_end();
                        }
                        doc.insert_token(Token::HardReturn);
                    }
                    (false, "p" | "div") => {
                        if let Some(style) = html_attr(attrs_str, "style") {
                            apply_inline_css(&mut doc, &style);
                        }
                    }
                    (true, "p" | "div") => {
                        emit_tok(&mut doc, in_cell, &mut cur_cell, Token::HardReturn);
                    }
                    (false, "br") => {
                        emit_tok(&mut doc, in_cell, &mut cur_cell, Token::HardReturn);
                    }
                    (false, "hr") => {
                        doc.insert_token(Token::HardReturn);
                        doc.insert_str("--------------------------------");
                        doc.insert_token(Token::HardReturn);
                    }
                    (false, "b" | "strong") => {
                        emit_tok(&mut doc, in_cell, &mut cur_cell, Token::AttrOn(Attribute::Bold));
                    }
                    (true, "b" | "strong") => {
                        emit_tok(&mut doc, in_cell, &mut cur_cell, Token::AttrOff(Attribute::Bold));
                    }
                    (false, "i" | "em") => {
                        emit_tok(&mut doc, in_cell, &mut cur_cell, Token::AttrOn(Attribute::Italic));
                    }
                    (true, "i" | "em") => {
                        emit_tok(&mut doc, in_cell, &mut cur_cell, Token::AttrOff(Attribute::Italic));
                    }
                    (false, "u" | "ins") => {
                        emit_tok(
                            &mut doc,
                            in_cell,
                            &mut cur_cell,
                            Token::AttrOn(Attribute::Underline),
                        );
                    }
                    (true, "u" | "ins") => {
                        emit_tok(
                            &mut doc,
                            in_cell,
                            &mut cur_cell,
                            Token::AttrOff(Attribute::Underline),
                        );
                    }
                    (false, "s" | "del" | "strike") => {
                        emit_tok(
                            &mut doc,
                            in_cell,
                            &mut cur_cell,
                            Token::AttrOn(Attribute::Strikeout),
                        );
                    }
                    (true, "s" | "del" | "strike") => {
                        emit_tok(
                            &mut doc,
                            in_cell,
                            &mut cur_cell,
                            Token::AttrOff(Attribute::Strikeout),
                        );
                    }
                    (false, "sup") => {
                        emit_tok(
                            &mut doc,
                            in_cell,
                            &mut cur_cell,
                            Token::AttrOn(Attribute::Superscript),
                        );
                    }
                    (true, "sup") => {
                        emit_tok(
                            &mut doc,
                            in_cell,
                            &mut cur_cell,
                            Token::AttrOff(Attribute::Superscript),
                        );
                    }
                    (false, "sub") => {
                        emit_tok(
                            &mut doc,
                            in_cell,
                            &mut cur_cell,
                            Token::AttrOn(Attribute::Subscript),
                        );
                    }
                    (true, "sub") => {
                        emit_tok(
                            &mut doc,
                            in_cell,
                            &mut cur_cell,
                            Token::AttrOff(Attribute::Subscript),
                        );
                    }
                    (false, "span") => {
                        if let Some(style) = html_attr(attrs_str, "style") {
                            apply_inline_css(&mut doc, &style);
                        }
                    }
                    (false, "a") => {
                        if let Some(href) = html_attr(attrs_str, "href") {
                            active_hyperlink = Some(href.clone());
                            let (target, bookmark) = match href.strip_prefix('#') {
                                Some(name) => (String::new(), name.to_string()),
                                None => (href, String::new()),
                            };
                            let def = HyperlinkDef { target, bookmark };
                            let [begin, end] = doc.ensure_wpd_prefix_mut().hyperlink(&def);
                            doc.insert_tokens(&begin);
                            link_end = end;
                        }
                    }
                    (true, "a") => {
                        if active_hyperlink.take().is_some() {
                            doc.insert_tokens(&std::mem::take(&mut link_end));
                        }
                    }
                    (false, "ul") => {
                        list_stack.push(false);
                        list_counters.push(0);
                    }
                    (false, "ol") => {
                        list_stack.push(true);
                        list_counters.push(0);
                    }
                    (true, "ul" | "ol") => {
                        list_stack.pop();
                        list_counters.pop();
                    }
                    (false, "li") => {
                        let ordered = list_stack.last().copied().unwrap_or(false);
                        if ordered {
                            if let Some(c) = list_counters.last_mut() {
                                *c += 1;
                                doc.insert_str(&format!("{c}. "));
                            }
                        } else {
                            doc.insert_str("\u{2022} ");
                        }
                    }
                    (true, "li") => {
                        doc.insert_token(Token::HardReturn);
                    }
                    (false, "table") => {
                        in_table = true;
                        tables.clear();
                    }
                    (false, "tr") if in_table => {
                        cur_row.clear();
                    }
                    (false, "td" | "th") if in_table => {
                        in_cell = true;
                        cur_cell.clear();
                        let col_span = html_attr(attrs_str, "colspan")
                            .and_then(|s| s.parse::<u8>().ok())
                            .unwrap_or(1)
                            .max(1);
                        let row_span = html_attr(attrs_str, "rowspan")
                            .and_then(|s| s.parse::<u8>().ok())
                            .unwrap_or(1)
                            .max(1);
                        cur_span = TableCellSpan {
                            col_span,
                            row_span,
                            covered_from_above: false,
                        };
                    }
                    (true, "td" | "th") if in_table => {
                        in_cell = false;
                        cur_row.push((std::mem::take(&mut cur_cell), cur_span));
                        cur_span = TableCellSpan::default();
                    }
                    (true, "tr") if in_table => {
                        if !cur_row.is_empty() {
                            tables.push(std::mem::take(&mut cur_row));
                        }
                    }
                    (true, "table") if in_table => {
                        in_table = false;
                        in_cell = false;
                        if !tables.is_empty() {
                            let rows = tables.len();
                            let cols = tables
                                .iter()
                                .map(|r| r.iter().map(|(_, s)| s.col_span as usize).sum::<usize>())
                                .max()
                                .unwrap_or(1)
                                .max(1);
                            if !table_grid_is_sane(rows, cols, tables.iter().map(Vec::len).sum()) {
                                for row in tables.drain(..) {
                                    let cells: Vec<_> = row.into_iter().map(|(t, _)| t).collect();
                                    insert_row_as_text(&mut doc, &cells);
                                }
                                continue;
                            }
                            let mut flat_cells = Vec::with_capacity(rows * cols);
                            let mut flat_spans = Vec::with_capacity(rows * cols);
                            for row in tables.drain(..) {
                                let mut c_used = 0usize;
                                for (toks, sp) in row {
                                    flat_cells.push(toks);
                                    flat_spans.push(sp);
                                    c_used += 1;
                                }
                                while c_used < cols {
                                    flat_cells.push(Vec::new());
                                    flat_spans.push(TableCellSpan::default());
                                    c_used += 1;
                                }
                            }
                            doc.insert_table(cols, rows, None, &flat_cells, Some(&flat_spans));
                        }
                    }
                    _ => {}
                }
                continue;
            }
        }

        let start = i;
        i += 1;
        while i < n && (chars[i] != '<' || i >= last_gt) {
            i += 1;
        }
        let raw_txt: String = chars[start..i].iter().collect();
        if skip_tag.is_some() {
            continue;
        }
        let decoded = decode_html_entities(&raw_txt);
        if in_title {
            title_buf.push_str(&decoded);
            continue;
        }
        // Collapse consecutive HTML whitespace to single spaces.
        let mut prev_ws = false;
        for ch in decoded.chars() {
            if ch.is_whitespace() && ch != '\u{00A0}' {
                if !prev_ws {
                    prev_ws = true;
                    if in_cell {
                        if !cur_cell.is_empty() {
                            cur_cell.push(Token::Char(' '));
                        }
                    } else if doc.cursor() > doc.min_cursor()
                        && !matches!(doc.tokens().get(doc.cursor() - 1), Some(Token::HardReturn))
                    {
                        doc.insert_char(' ');
                    }
                }
            } else {
                prev_ws = false;
                if ch == '\u{00A0}' {
                    emit_tok(&mut doc, in_cell, &mut cur_cell, Token::HardSpace);
                } else {
                    emit_tok(&mut doc, in_cell, &mut cur_cell, Token::Char(ch));
                }
            }
        }
    }

    if has_summary {
        doc.set_document_summary(&summary);
    }
    doc.move_cursor_doc_start();
    doc
}

fn html_attr(attrs: &str, name: &str) -> Option<String> {
    let low = attrs.to_ascii_lowercase();
    let needle = format!("{name}=");
    let pos = low.find(&needle)?;
    let rest = attrs[pos + needle.len()..].trim_start();
    if let Some(q) = rest.chars().next().filter(|&c| c == '"' || c == '\'') {
        let inner = &rest[1..];
        let end = inner.find(q)?;
        Some(decode_html_entities(&inner[..end]))
    } else {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        Some(decode_html_entities(&rest[..end]))
    }
}

fn apply_inline_css(doc: &mut Document, style: &str) {
    for decl in style.split(';') {
        let Some((k, v)) = decl.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match key.as_str() {
            "text-align" => match val.to_ascii_lowercase().as_str() {
                "center" => doc.insert_justification(Justification::Center),
                "right" => doc.insert_justification(Justification::Right),
                "justify" => doc.insert_justification(Justification::Full),
                _ => doc.insert_justification(Justification::Left),
            },
            "font-size" => {
                let low = val.to_ascii_lowercase();
                if let Some(pt_s) = low.strip_suffix("pt") {
                    if let Some(pt) = pt_s.trim().parse::<f64>().ok().filter(|p| !p.is_nan()) {
                        doc.insert_font_size((pt * 50.0).round().clamp(100.0, 7200.0) as u32);
                    }
                }
            }
            "color" => {
                if let Some(hex) = val.strip_prefix('#') {
                    if hex.len() == 6 && hex.is_ascii() {
                        if let (Ok(r), Ok(g), Ok(b)) = (
                            u8::from_str_radix(&hex[0..2], 16),
                            u8::from_str_radix(&hex[2..4], 16),
                            u8::from_str_radix(&hex[4..6], 16),
                        ) {
                            doc.insert_text_color(r, g, b);
                        }
                    }
                }
            }
            "font-family" => {
                let fam = val.split(',').next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'');
                if !fam.is_empty() {
                    doc.insert_font_face(fam, None);
                }
            }
            _ => {}
        }
    }
}

fn decode_html_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '&' {
            if let Some(semi_rel) = chars[i..].iter().take(12).position(|&c| c == ';') {
                let ent: String = chars[i + 1..i + semi_rel].iter().collect();
                let mapped = match ent.as_str() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some('\u{00A0}'),
                    "copy" => Some('©'),
                    "reg" => Some('®'),
                    "trade" => Some('™'),
                    "mdash" => Some('—'),
                    "ndash" => Some('–'),
                    "hellip" => Some('…'),
                    "bull" => Some('•'),
                    e if e.starts_with("#x") || e.starts_with("#X") => {
                        u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32)
                    }
                    e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
                    _ => None,
                };
                if let Some(c) = mapped {
                    out.push(c);
                    i += semi_rel + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Export a `Document` as deterministic `LF`-only HTML5 bytes.
pub fn export_html(doc: &Document) -> Vec<u8> {
    let title = doc
        .document_summary()
        .map(|s| s.descriptive_name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "wordexact Document".to_string());
    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str(&format!("<title>{}</title>\n", escape_html(&title)));
    if let Some(sum) = doc.document_summary() {
        if !sum.author.is_empty() {
            out.push_str(&format!(
                "<meta name=\"author\" content=\"{}\">\n",
                escape_html(&sum.author)
            ));
        }
    }
    out.push_str("<style>body{font-family:serif;max-width:6.5in;margin:1in auto;line-height:1.35;}table{border-collapse:collapse;width:100%;}td,th{border:1px solid #333;padding:4px 6px;}</style>\n</head>\n<body>\n<p>");

    let tokens: Vec<Token> = doc.tokens().iter().skip(doc.min_cursor()).cloned().collect();
    let mut in_table = false;
    let mut row_open = false;
    let mut cell_open = false;
    let mut in_link = false;

    for tok in &tokens {
        match &*tok.typed() {
            Token::Char(ch) => out.push_str(&escape_html_char(*ch)),
            Token::HardSpace => out.push_str("&nbsp;"),
            Token::Tab => out.push_str("&#9;"),
            Token::SoftReturn => out.push(' '),
            Token::HardReturn => {
                if cell_open {
                    out.push_str("<br>");
                } else {
                    out.push_str("</p>\n<p>");
                }
            }
            Token::HardPage => out.push_str("</p>\n<hr class=\"page-break\">\n<p>"),
            Token::AttrOn(a) => out.push_str(html_attr_tag(*a, true)),
            Token::AttrOff(a) => out.push_str(html_attr_tag(*a, false)),
            Token::ExtendedChar { set, char_num } => {
                let ch = wp_extended_char_to_unicode(*set, *char_num).unwrap_or('□');
                out.push_str(&escape_html_char(ch));
            }
            Token::RawVariable(rv) => {
                if rv.is_table_def_on() {
                    out.push_str("</p>\n<table>\n");
                    in_table = true;
                } else if rv.is_table_off() {
                    if cell_open {
                        out.push_str("</td>");
                        cell_open = false;
                    }
                    if row_open {
                        out.push_str("</tr>\n");
                        row_open = false;
                    }
                    out.push_str("</table>\n<p>");
                    in_table = false;
                } else if in_table && rv.is_table_row() {
                    if cell_open {
                        out.push_str("</td>");
                    }
                    if row_open {
                        out.push_str("</tr>\n");
                    }
                    let span = rv.table_cell_meta().span;
                    out.push_str("<tr><td");
                    if span.col_span > 1 {
                        out.push_str(&format!(" colspan=\"{}\"", span.col_span));
                    }
                    if span.row_span > 1 {
                        out.push_str(&format!(" rowspan=\"{}\"", span.row_span));
                    }
                    out.push('>');
                    row_open = true;
                    cell_open = true;
                } else if in_table && rv.is_table_cell() {
                    if cell_open {
                        out.push_str("</td>");
                    }
                    let span = rv.table_cell_meta().span;
                    out.push_str("<td");
                    if span.col_span > 1 {
                        out.push_str(&format!(" colspan=\"{}\"", span.col_span));
                    }
                    if span.row_span > 1 {
                        out.push_str(&format!(" rowspan=\"{}\"", span.row_span));
                    }
                    out.push('>');
                    cell_open = true;
                } else if let Some(crate::refs::RefCode::LinkBegin(hl)) = doc.ref_code(rv) {
                    let bookmark = if hl.bookmark.is_empty() { "" } else { "#" };
                    let href = format!("{}{bookmark}{}", hl.target, hl.bookmark);
                    out.push_str(&format!("<a href=\"{}\">", escape_html(&href)));
                    in_link = true;
                } else if (rv.group, rv.subgroup) == (0xD4, 0x36) && in_link {
                    out.push_str("</a>");
                    in_link = false;
                } else if let Some((NoteKind::Footnote, pid)) = rv.note_on() {
                    if let Some(sub) = doc.subdocument_tokens(pid) {
                        let txt: String = sub.iter().filter_map(Token::to_plain_text).collect();
                        out.push_str(&format!(
                            "<sup class=\"footnote\" title=\"{}\">*</sup>",
                            escape_html(&txt)
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    if in_link {
        out.push_str("</a>");
    }
    if cell_open {
        out.push_str("</td>");
    }
    if row_open {
        out.push_str("</tr>\n");
    }
    if in_table {
        out.push_str("</table>\n");
    } else {
        out.push_str("</p>\n");
    }
    out.push_str("</body>\n</html>\n");
    out.into_bytes()
}

fn html_attr_tag(attr: Attribute, on: bool) -> &'static str {
    match (attr, on) {
        (Attribute::Bold, true) => "<b>",
        (Attribute::Bold, false) => "</b>",
        (Attribute::Italic, true) => "<i>",
        (Attribute::Italic, false) => "</i>",
        (Attribute::Underline | Attribute::DoubleUnderline, true) => "<u>",
        (Attribute::Underline | Attribute::DoubleUnderline, false) => "</u>",
        (Attribute::Strikeout, true) => "<s>",
        (Attribute::Strikeout, false) => "</s>",
        (Attribute::Superscript, true) => "<sup>",
        (Attribute::Superscript, false) => "</sup>",
        (Attribute::Subscript, true) => "<sub>",
        (Attribute::Subscript, false) => "</sub>",
        _ => "",
    }
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        out.push_str(&escape_html_char(ch));
    }
    out
}

fn escape_html_char(ch: char) -> String {
    match ch {
        '&' => "&amp;".to_string(),
        '<' => "&lt;".to_string(),
        '>' => "&gt;".to_string(),
        '"' => "&quot;".to_string(),
        other => other.to_string(),
    }
}

// ---- Unified Import / Export Dispatch ----

/// Auto-detect (or honor explicit `format`) and import bytes into a `Document`.
pub fn import_document(
    bytes: &[u8],
    format: Option<DocumentFormat>,
    path: Option<&Path>,
    password: Option<&str>,
) -> Result<(Document, DocumentFormat), ConvertError> {
    if format.is_none() {
        // A picture or a program must not come up as pages of odd letters.
        if let Some(kind) = binary_file_kind(bytes) {
            return Err(ConvertError::NotADocument(kind));
        }
    }
    let fmt = format.unwrap_or_else(|| detect_format(bytes, path));
    let doc = match fmt {
        DocumentFormat::Wpd68 => Document::from_wpd_bytes(bytes)?,
        DocumentFormat::WpdEncrypted => {
            let dec = decrypt_wpd_bytes(bytes, password)?;
            Document::from_wpd_bytes(&dec)?
        }
        DocumentFormat::WpdOle2 => {
            let inner = extract_ole2_wpd_stream(bytes)?;
            let inner_fmt = detect_format(&inner, None);
            if inner_fmt == DocumentFormat::WpdEncrypted {
                let dec = decrypt_wpd_bytes(&inner, password)?;
                Document::from_wpd_bytes(&dec)?
            } else if inner_fmt == DocumentFormat::Wp50 || inner_fmt == DocumentFormat::Wp51 {
                import_wp5(&inner, password)?
            } else {
                Document::from_wpd_bytes(&inner)?
            }
        }
        DocumentFormat::Wp51 | DocumentFormat::Wp50 => import_wp5(bytes, password)?,
        DocumentFormat::Wp42 => import_wp42(bytes, password)?,
        DocumentFormat::Rtf => import_rtf(bytes)?,
        DocumentFormat::Html => import_html(bytes),
        DocumentFormat::PlainText => import_plain_text(bytes),
        DocumentFormat::Doc => {
            use exchange::doc97::DocError;
            let flow = exchange::doc97::read(bytes).map_err(|e| match e {
                DocError::Encrypted => ConvertError::WordEncrypted,
                DocError::TooOld => ConvertError::UnsupportedLegacyFormat("Word 2 or older".into()),
                DocError::NotWord | DocError::Damaged => ConvertError::Damaged("Microsoft Word"),
            })?;
            exchange::build::document(&flow)
        }
        DocumentFormat::Docx => {
            let flow = exchange::docx_in::read(bytes).ok_or(ConvertError::Damaged("Microsoft Word"))?;
            exchange::build::document(&flow)
        }
        DocumentFormat::WordStar => exchange::build::document(&exchange::wordstar::read(bytes)),
        DocumentFormat::AsciiText | DocumentFormat::AsciiGeneric | DocumentFormat::LatinText | DocumentFormat::LatinGeneric => {
            import_plain_text(bytes)
        }
        DocumentFormat::AsciiDelimited => exchange::text::import_delimited(bytes),
    };
    Ok((doc, fmt))
}

/// Export a `Document` into bytes for any writable format.
pub fn export_document(
    doc: &Document,
    format: DocumentFormat,
    password: Option<&str>,
) -> Result<Vec<u8>, ConvertError> {
    export_document_with_layout(doc, format, password, None)
}

/// Like [`export_document`]; WP formats use `layout` as [`Document::to_wpd_bytes_with_layout`].
pub fn export_document_with_layout(
    doc: &Document,
    format: DocumentFormat,
    password: Option<&str>,
    layout: Option<&crate::wpd::SaveLayout>,
) -> Result<Vec<u8>, ConvertError> {
    let wpd_bytes = || doc.encode_wpd(layout);
    match format {
        DocumentFormat::Wpd68 => Ok(wpd_bytes()),
        DocumentFormat::WpdOle2 => Ok(wrap_ole2_wpd_stream(&wpd_bytes())),
        DocumentFormat::WpdEncrypted => {
            let pw = password.filter(|s| !s.is_empty()).ok_or(ConvertError::EmptyPassword)?;
            encrypt_wpd_bytes(&wpd_bytes(), pw)
        }
        DocumentFormat::Rtf => Ok(export_rtf(doc)),
        DocumentFormat::Html => Ok(export_html(doc)),
        DocumentFormat::PlainText => Ok(export_plain_text(doc)),
        other => Err(ConvertError::ExportUnsupported(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wp_checksum_matches_published_bergen_caelli_vectors() {
        assert_eq!(wp_password_checksum("A"), 0x0041);
        assert_eq!(wp_password_checksum("a"), 0x0041);
        assert_eq!(wp_password_checksum("C"), 0x0043);
        assert_eq!(wp_password_checksum("BALMAINT"), 0x506E);
    }

    #[test]
    fn wpd_encrypt_decrypt_and_ole2_round_trip_cleanly() {
        let mut doc = Document::new();
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str("Confidential");
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str(" memo.");
        let raw = doc.to_wpd_bytes();

        // Standard XOR encryption round-trip.
        let enc = encrypt_wpd_bytes(&raw, "secret").expect("encrypt");
        assert_eq!(detect_format(&enc, None), DocumentFormat::WpdEncrypted);
        assert!(matches!(
            decrypt_wpd_bytes(&enc, None),
            Err(ConvertError::PasswordRequired(_))
        ));
        assert!(matches!(
            decrypt_wpd_bytes(&enc, Some("wrong")),
            Err(ConvertError::WrongPasswordOrUnsupportedEncryption { .. })
        ));
        let dec = decrypt_wpd_bytes(&enc, Some("SECRET")).expect("decrypt case-insensitive");
        assert_eq!(dec, raw);

        // Deterministic OLE2 CFBF v3 wrapper round-trip.
        let ole = wrap_ole2_wpd_stream(&raw);
        assert_eq!(detect_format(&ole, None), DocumentFormat::WpdOle2);
        let ole2 = wrap_ole2_wpd_stream(&raw);
        assert_eq!(ole, ole2);
        let unpacked = extract_ole2_wpd_stream(&ole).expect("extract PerfectOffice_MAIN");
        assert_eq!(unpacked, raw);
    }

    #[test]
    fn rtf_html_and_plaintext_round_trip_rich_content() {
        let mut doc = Document::new();
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str("Title");
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str(" with ");
        doc.toggle_attribute(Attribute::Italic);
        doc.insert_str("emphasis");
        doc.toggle_attribute(Attribute::Italic);
        doc.insert_str(" — café\n");
        doc.insert_table(
            2,
            2,
            None,
            &[
                vec![Token::Char('A')],
                vec![Token::Char('B')],
                vec![Token::Char('C')],
                vec![Token::Char('D')],
            ],
            None,
        );

        let rtf = export_rtf(&doc);
        assert_eq!(detect_format(&rtf, None), DocumentFormat::Rtf);
        let rtf_doc = import_rtf(&rtf).expect("import RTF");
        assert!(rtf_doc.plain_text().contains("Title with emphasis"));
        assert!(rtf_doc.plain_text().contains("café"));
        assert!(rtf_doc.reveal_codes_string().contains("[Bold On]Title[Bold Off]"));

        let html = export_html(&doc);
        assert_eq!(detect_format(&html, None), DocumentFormat::Html);
        let html_doc = import_html(&html);
        assert!(html_doc.plain_text().contains("Title with emphasis"));
        assert!(html_doc.plain_text().contains("café"));
        assert!(html_doc.reveal_codes_string().contains("[Tbl Def"));

        let txt = export_plain_text(&doc);
        let txt_doc = import_plain_text(&txt);
        assert!(txt_doc.plain_text().contains("Title with emphasis — café"));
    }

    #[test]
    fn wp42_encrypted_and_plain_import() {
        let mut plain = vec![0x9D, b'H', b'i', 0x9C, 0x0A, b'O', b'K'];
        let doc = import_wp42(&plain, None).expect("wp42 import");
        assert_eq!(
            doc.reveal_codes_string(),
            "[Open Style: InitialStyle][Bold On]Hi[Bold Off][HRt]OK"
        );

        let chk = wp_password_checksum("KEY");
        let [lo, hi] = chk.to_le_bytes();
        let mut enc = vec![0xFE, 0xFF, 0x61, 0x61, lo, hi];
        enc.append(&mut plain);
        wp_xor_crypt(&mut enc, "KEY", 6);
        let dec_doc = import_wp42(&enc, Some("key")).expect("wp42 decrypt");
        assert_eq!(dec_doc.plain_text(), "Hi\nOK");
    }
}
