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

use crate::codes::Token;
use crate::document::Document;
use crate::wpd::{parse_header, WpdError, OLE_COMPOUND_MAGIC, WPD_MAGIC};
use serde::{Deserialize, Serialize};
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
    /// Text whose line ends are not ends of paragraphs: "Line Feed -> SRt". Read only.
    JoinedText,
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
            "ascii_srt" | "joined_text" => Some(Self::JoinedText),
            _ => None,
        }
    }

    /// The format behind a name of WP's macro language (`WordPerfect_51!`), if we have it.
    pub fn from_macro_name(s: &str) -> Option<Self> {
        let name = s.trim_end_matches('!').to_ascii_lowercase();
        Some(match name.as_str() {
            "wordperfect_60" => Self::Wpd68,
            "wordperfect_51" => Self::Wp51,
            "wordperfect_50" => Self::Wp50,
            "wordperfect_42" => Self::Wp42,
            "rtf" => Self::Rtf,
            "asciistandard" => Self::AsciiText,
            "asciigeneratedwordprocessor" => Self::AsciiGeneric,
            "ansitext_windows" => Self::LatinText,
            "ansigeneratedwordprocessor" => Self::LatinGeneric,
            "asciistripped" => Self::JoinedText,
            "delimitedtext" | "ansidelimitedtextwindows" => Self::AsciiDelimited,
            n if n.starts_with("wordstar_") => Self::WordStar,
            _ => return None,
        })
    }

    /// The format a new name asks for. WP 8.1 writes its own format whatever the name is; so do we
    /// under a name whose format is only read, such as `letter.doc`.
    pub fn to_write_as(path: &std::path::Path) -> Option<Self> {
        path.extension().and_then(|e| e.to_str()).and_then(Self::from_name).filter(|f| f.is_written())
    }

    /// Whether [`export_document`] makes files of this format.
    pub fn is_written(self) -> bool {
        !matches!(self, Self::Doc | Self::WordStar | Self::JoinedText)
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Wpd68 | Self::WpdOle2 | Self::WpdEncrypted => "wpd",
            Self::Wp51 | Self::Wp50 | Self::Wp42 => "wp",
            Self::Rtf => "rtf",
            Self::Html => "html",
            Self::PlainText | Self::AsciiText | Self::AsciiGeneric | Self::LatinText | Self::LatinGeneric | Self::JoinedText => "txt",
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
            Self::JoinedText => "ASCII Text (Line Feed -> SRt)",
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
    if exchange::wordstar::is_wordstar(bytes) {
        return DocumentFormat::WordStar;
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

pub(crate) fn decode_text_bytes(bytes: &[u8]) -> String {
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

// ---- RTF ----

/// Import RTF.
pub fn import_rtf(bytes: &[u8]) -> Result<Document, ConvertError> {
    let flow = exchange::rtf_in::read(bytes).ok_or_else(|| ConvertError::InvalidRtf("missing {\\rtf header".to_string()))?;
    Ok(exchange::build::document(&flow))
}

/// Export as RTF.
pub fn export_rtf(doc: &Document) -> Vec<u8> {
    exchange::rtf_out::write(doc)
}

// ---- HTML ----

/// Import HTML. Pictures in files of their own are left out; see [`import_html_from`].
pub fn import_html(bytes: &[u8]) -> Document {
    import_html_from(bytes, None)
}

/// Import HTML from `path`, with the pictures beside it.
pub fn import_html_from(bytes: &[u8], path: Option<&Path>) -> Document {
    exchange::build::document(&exchange::html_in::read(bytes, path))
}

/// Export as one HTML file.
pub fn export_html(doc: &Document) -> Vec<u8> {
    exchange::html_out::write(doc)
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
        DocumentFormat::Html => import_html_from(bytes, path),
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
        DocumentFormat::JoinedText => {
            import_plain_text(exchange::text::joined_lines(&decode_text_bytes(bytes)).as_bytes())
        }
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
        DocumentFormat::Docx => Ok(exchange::docx_out::write(doc)),
        DocumentFormat::Wp51 => Ok(exchange::wp5_out::write(doc, exchange::wp5_out::Version::Wp51)),
        DocumentFormat::Wp50 => Ok(exchange::wp5_out::write(doc, exchange::wp5_out::Version::Wp50)),
        DocumentFormat::Wp42 => Ok(exchange::wp5_out::write(doc, exchange::wp5_out::Version::Wp42)),
        DocumentFormat::AsciiText => Ok(exchange::text::write(doc, exchange::text::Set::Ascii, true)),
        DocumentFormat::AsciiGeneric => Ok(exchange::text::write(doc, exchange::text::Set::Ascii, false)),
        DocumentFormat::LatinText => Ok(exchange::text::write(doc, exchange::text::Set::Latin, true)),
        DocumentFormat::LatinGeneric => Ok(exchange::text::write(doc, exchange::text::Set::Latin, false)),
        DocumentFormat::AsciiDelimited => Ok(exchange::text::write_delimited(doc)),
        other => Err(ConvertError::ExportUnsupported(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::Attribute;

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
