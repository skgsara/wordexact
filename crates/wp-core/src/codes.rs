//! WordPerfect linear streaming tokens and Reveal Codes formatting.

use crate::units::Wpu;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Character formatting attributes represented as paired On/Off tokens (`0xF2` / `0xF3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Attribute {
    ExtraLarge,
    VeryLarge,
    Large,
    SmallPrint,
    FinePrint,
    Superscript,
    Subscript,
    Outline,
    Italic,
    Shadow,
    Redline,
    DoubleUnderline,
    Bold,
    Strikeout,
    Underline,
    SmallCaps,
    Blink,
    ReverseVideo,
}

impl Attribute {
    /// Decode a WP 6/7/8 attribute code (`0..=17`) from a `0xF2`/`0xF3` function byte.
    ///
    /// Masking off bit 7 (the "ignore enclosed duplicate" flag) is the caller's
    /// responsibility when preserving raw flags is desired.
    pub fn from_wpd_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Attribute::ExtraLarge),
            1 => Some(Attribute::VeryLarge),
            2 => Some(Attribute::Large),
            3 => Some(Attribute::SmallPrint),
            4 => Some(Attribute::FinePrint),
            5 => Some(Attribute::Superscript),
            6 => Some(Attribute::Subscript),
            7 => Some(Attribute::Outline),
            8 => Some(Attribute::Italic),
            9 => Some(Attribute::Shadow),
            10 => Some(Attribute::Redline),
            11 => Some(Attribute::DoubleUnderline),
            12 => Some(Attribute::Bold),
            13 => Some(Attribute::Strikeout),
            14 => Some(Attribute::Underline),
            15 => Some(Attribute::SmallCaps),
            16 => Some(Attribute::Blink),
            17 => Some(Attribute::ReverseVideo),
            _ => None,
        }
    }

    /// Encode this attribute as its WP 6/7/8 `0xF2`/`0xF3` attribute ID (`0..=17`).
    pub fn to_wpd_code(self) -> u8 {
        match self {
            Attribute::ExtraLarge => 0,
            Attribute::VeryLarge => 1,
            Attribute::Large => 2,
            Attribute::SmallPrint => 3,
            Attribute::FinePrint => 4,
            Attribute::Superscript => 5,
            Attribute::Subscript => 6,
            Attribute::Outline => 7,
            Attribute::Italic => 8,
            Attribute::Shadow => 9,
            Attribute::Redline => 10,
            Attribute::DoubleUnderline => 11,
            Attribute::Bold => 12,
            Attribute::Strikeout => 13,
            Attribute::Underline => 14,
            Attribute::SmallCaps => 15,
            Attribute::Blink => 16,
            Attribute::ReverseVideo => 17,
        }
    }

    /// Human-readable Reveal Codes label for this attribute.
    pub fn reveal_name(self) -> &'static str {
        match self {
            Attribute::ExtraLarge => "Ext Large",
            Attribute::VeryLarge => "Very Large",
            Attribute::Large => "Large",
            Attribute::SmallPrint => "Small",
            Attribute::FinePrint => "Fine",
            Attribute::Superscript => "Suprscpt",
            Attribute::Subscript => "Subscpt",
            Attribute::Outline => "Outline",
            Attribute::Italic => "Italic",
            Attribute::Shadow => "Shadw",
            Attribute::Redline => "Redln",
            Attribute::DoubleUnderline => "Dbl Und",
            Attribute::Bold => "Bold",
            Attribute::Strikeout => "Stkout",
            Attribute::Underline => "Und",
            Attribute::SmallCaps => "Sm Cap",
            Attribute::Blink => "Blink",
            Attribute::ReverseVideo => "Rev Video",
        }
    }
}

/// Unparsed variable-length multi-byte WP function (`0xD0..=0xEF`), preserved verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawVariableFunction {
    pub group: u8,
    pub subgroup: u8,
    /// Inner bytes between `[group, subgroup, size_u16]` and `[size_u16, group]`.
    pub body: Vec<u8>,
}

impl RawVariableFunction {
    /// Function flags byte (`body[0]`), if present.
    pub fn flags(&self) -> Option<u8> {
        self.body.first().copied()
    }

    /// Prefix IDs referenced by this variable-length function (when `flags & 0x80 != 0`).
    pub fn prefix_ids(&self) -> Vec<u16> {
        let Some(flags) = self.flags() else {
            return Vec::new();
        };
        if flags & 0x80 == 0 || self.body.len() < 2 {
            return Vec::new();
        }
        let count = self.body[1] as usize;
        let pid_end = 2usize.saturating_add(count.saturating_mul(2));
        if pid_end > self.body.len() {
            return Vec::new();
        }
        let mut pids = Vec::with_capacity(count);
        for i in 0..count {
            let off = 2 + i * 2;
            pids.push(u16::from_le_bytes([self.body[off], self.body[off + 1]]));
        }
        pids
    }

    /// Split the body after flags (and optional prefix IDs) into `(non_deletable, deletable)`.
    pub fn non_deletable_and_deletable(&self) -> Option<(&[u8], &[u8])> {
        let flags = self.flags()?;
        let mut off = 1usize;
        if flags & 0x80 != 0 {
            if off >= self.body.len() {
                return None;
            }
            let count = self.body[off] as usize;
            off = off.checked_add(1)?.checked_add(count.checked_mul(2)?)?;
        }
        if off + 2 > self.body.len() {
            return None;
        }
        let non_del_len = u16::from_le_bytes([self.body[off], self.body[off + 1]]) as usize;
        let non_del_start = off + 2;
        let non_del_end = non_del_start.checked_add(non_del_len)?;
        if non_del_end > self.body.len() {
            return None;
        }
        Some((&self.body[non_del_start..non_del_end], &self.body[non_del_end..]))
    }

    /// Returns `true` for a Global On (`0xDD 0x0A`) code.
    pub fn is_open_style_on(&self) -> bool {
        self.group == 0xDD && self.subgroup == 0x0A
    }

    /// Returns `true` for a Global Off (`0xDD 0x0B`) code.
    pub fn is_open_style_off(&self) -> bool {
        self.group == 0xDD && self.subgroup == 0x0B
    }

    /// Returns `true` for a variable-length hard end-of-line (`0xD0`) code (excluding Hard Page).
    pub fn is_hard_eol(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x04..=0x06 | 0x17..=0x19)
    }

    /// Returns `true` for a variable-length hard end-of-page (`0xD0 0x09` / `0x1C`) code.
    pub fn is_hard_page(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x09 | 0x1C)
    }

    /// Returns `true` for a variable-length soft end-of-line (`0xD0`) code.
    pub fn is_soft_eol(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x01..=0x03 | 0x14..=0x16)
    }

    /// Build a clean non-deletable Justification (`0xD3 0x05`) variable function (`0=Left..4=All`).
    pub fn justification(code: u8) -> Self {
        Self {
            group: 0xD3,
            subgroup: 0x05,
            body: vec![0x00, 0x01, 0x00, code],
        }
    }

    /// Returns `true` for a Hard Left Indent / QuickIndent (`0xE0 0x30`) code.
    pub fn is_hard_left_indent(&self) -> bool {
        self.group == 0xE0 && self.subgroup == 0x30
    }

    /// Build a clean non-deletable Hard Left Indent / QuickIndent (`0xE0 0x30`) function.
    pub fn hard_left_indent() -> Self {
        Self {
            group: 0xE0,
            subgroup: 0x30,
            body: vec![0x00, 0x00, 0x00],
        }
    }

    /// Build a clean non-deletable Line Spacing (`0xD3 0x01`) variable function (16.16 fixed-point).
    pub fn line_spacing(fp16: u32) -> Self {
        let [b0, b1, b2, b3] = fp16.to_le_bytes();
        Self {
            group: 0xD3,
            subgroup: 0x01,
            body: vec![0x00, 0x04, 0x00, b0, b1, b2, b3],
        }
    }

    /// Returns the system style number if this is a Global On (`0xDD 0x0A`) function.
    pub fn open_style_system_number(&self) -> Option<u8> {
        if !self.is_open_style_on() {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        if non_del.len() >= 3 {
            Some(non_del[2])
        } else {
            None
        }
    }

    /// Returns the referenced Desired Font (`0x55`) prefix ID for a Font Face change (`0xD4 0x1A`).
    pub fn font_face_pid(&self) -> Option<u16> {
        if self.group == 0xD4 && self.subgroup == 0x1A {
            self.prefix_ids().first().copied()
        } else {
            None
        }
    }

    /// Returns the font size in 1/50th points for a Font Size (`0xD4 0x1B`) or Font Face (`0xD4 0x1A`) change.
    pub fn font_size_50pt(&self) -> Option<u32> {
        if self.group != 0xD4 || !matches!(self.subgroup, 0x1A | 0x1B) {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        if non_del.len() >= 2 {
            let sz = u16::from_le_bytes([non_del[0], non_del[1]]) as u32;
            if sz > 0 {
                return Some(sz);
            }
        }
        None
    }

    /// Returns the raw WP 6/7/8 justification code from `0xD3 0x05` (`0=Left, 1=Full, 2=Center, 3=Right, 4=All`).
    pub fn justification_code(&self) -> Option<u8> {
        if self.group != 0xD3 || self.subgroup != 0x05 {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        non_del.first().copied()
    }

    /// Returns the 16.16 fixed-point line spacing multiplier from `0xD3 0x01` (`0x0001_0000` = 1.0).
    ///
    /// Verified empirically against WP 8.1 sample documents (`report`: `0x0001_4000` = 1.25x,
    /// `newsletter`: `0x0001_1999` = 1.10x).
    pub fn line_spacing_fp16(&self) -> Option<u32> {
        if self.group != 0xD3 || self.subgroup != 0x01 {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        if non_del.len() >= 4 {
            let fp = u32::from_le_bytes([non_del[0], non_del[1], non_del[2], non_del[3]]);
            if fp > 0 {
                return Some(fp);
            }
        }
        None
    }

    /// Human-readable Reveal Codes label for `0xD3 0x05` justification or `0xD3 0x01` line spacing.
    pub fn formatting_reveal_label(&self) -> Option<String> {
        if let Some(code) = self.justification_code() {
            let name = match code {
                0 => "Left",
                1 => "Full",
                2 => "Center",
                3 => "Right",
                4 => "All",
                _ => return None,
            };
            return Some(format!("Just:{name}"));
        }
        if let Some(fp16) = self.line_spacing_fp16() {
            // Pure integer hundredths rounding: (fp16 * 100 + 32768) / 65536.
            let hundredths = ((fp16 as u64) * 100 + 32_768) / 65_536;
            return Some(format!(
                "Ln Spacing:{}.{:02}",
                hundredths / 100,
                hundredths % 100
            ));
        }
        None
    }
}

/// WP 6/7/8 single-byte default extended international characters (`0x01..=0x20`).
pub const WP_INTL_SHORTHANDS: [char; 32] = [
    'å', // 0x01 (1,35)
    'Å', // 0x02 (1,34)
    'æ', // 0x03 (1,37)
    'Æ', // 0x04 (1,36)
    'ä', // 0x05 (1,31)
    'Ä', // 0x06 (1,30)
    'á', // 0x07 (1,27)
    'à', // 0x08 (1,33)
    'â', // 0x09 (1,29)
    'ã', // 0x0A (1,77)
    'Ã', // 0x0B (1,76)
    'ç', // 0x0C (1,39)
    'Ç', // 0x0D (1,38)
    'ë', // 0x0E (1,45)
    'é', // 0x0F (1,41)
    'É', // 0x10 (1,40)
    'è', // 0x11 (1,47)
    'ê', // 0x12 (1,43)
    'í', // 0x13 (1,49)
    'ñ', // 0x14 (1,57)
    'Ñ', // 0x15 (1,56)
    'ø', // 0x16 (1,81)
    'Ø', // 0x17 (1,80)
    'õ', // 0x18 (1,83)
    'Õ', // 0x19 (1,82)
    'ö', // 0x1A (1,63)
    'Ö', // 0x1B (1,62)
    'ü', // 0x1C (1,71)
    'Ü', // 0x1D (1,70)
    'ú', // 0x1E (1,67)
    'ù', // 0x1F (1,73)
    'ß', // 0x20 (1,23)
];

/// Map a common WP extended character `(set, char_num)` to Unicode when known.
pub fn wp_extended_char_to_unicode(set: u8, char_num: u8) -> Option<char> {
    match (set, char_num) {
        // Set 1: Multinational (common Latin-1 accented letters)
        (1, 23) => Some('ß'),
        (1, 27) => Some('á'),
        (1, 29) => Some('â'),
        (1, 30) => Some('Ä'),
        (1, 31) => Some('ä'),
        (1, 33) => Some('à'),
        (1, 34) => Some('Å'),
        (1, 35) => Some('å'),
        (1, 36) => Some('Æ'),
        (1, 37) => Some('æ'),
        (1, 38) => Some('Ç'),
        (1, 39) => Some('ç'),
        (1, 40) => Some('É'),
        (1, 41) => Some('é'),
        (1, 43) => Some('ê'),
        (1, 45) => Some('ë'),
        (1, 47) => Some('è'),
        (1, 49) => Some('í'),
        (1, 56) => Some('Ñ'),
        (1, 57) => Some('ñ'),
        (1, 62) => Some('Ö'),
        (1, 63) => Some('ö'),
        (1, 67) => Some('ú'),
        (1, 70) => Some('Ü'),
        (1, 71) => Some('ü'),
        (1, 73) => Some('ù'),
        (1, 76) => Some('Ã'),
        (1, 77) => Some('ã'),
        (1, 80) => Some('Ø'),
        (1, 81) => Some('ø'),
        (1, 82) => Some('Õ'),
        (1, 83) => Some('õ'),
        // Set 4: Typographic Symbols
        (4, 0) => Some('•'),
        (4, 1) => Some('◦'),
        (4, 2) => Some('▪'),
        (4, 3) => Some('·'),
        (4, 5) => Some('¶'),
        (4, 6) => Some('§'),
        (4, 7) => Some('¡'),
        (4, 8) => Some('¿'),
        (4, 9) => Some('«'),
        (4, 10) => Some('»'),
        (4, 11) => Some('£'),
        (4, 12) => Some('¥'),
        (4, 19) => Some('¢'),
        (4, 22) => Some('®'),
        (4, 23) => Some('©'),
        (4, 27) => Some('‘'),
        (4, 28) => Some('’'),
        (4, 29) => Some('“'),
        (4, 30) => Some('”'),
        (4, 31) => Some('‚'),
        (4, 32) => Some('„'),
        (4, 33) => Some('–'),
        (4, 34) => Some('—'),
        (4, 41) => Some('™'),
        (4, 56) => Some('…'),
        (4, 72) => Some('€'),
        _ => None,
    }
}

/// Map a Unicode character to a WP extended character `(set, char_num)` when supported.
pub fn unicode_to_wp_extended_char(ch: char) -> Option<(u8, u8)> {
    match ch {
        '•' => Some((4, 0)),
        '◦' => Some((4, 1)),
        '▪' => Some((4, 2)),
        '·' => Some((4, 3)),
        '¶' => Some((4, 5)),
        '§' => Some((4, 6)),
        '¡' => Some((4, 7)),
        '¿' => Some((4, 8)),
        '«' => Some((4, 9)),
        '»' => Some((4, 10)),
        '£' => Some((4, 11)),
        '¥' => Some((4, 12)),
        '¢' => Some((4, 19)),
        '®' => Some((4, 22)),
        '©' => Some((4, 23)),
        '‘' => Some((4, 27)),
        '’' => Some((4, 28)),
        '“' => Some((4, 29)),
        '”' => Some((4, 30)),
        '‚' => Some((4, 31)),
        '„' => Some((4, 32)),
        '–' => Some((4, 33)),
        '—' => Some((4, 34)),
        '™' => Some((4, 41)),
        '…' => Some((4, 56)),
        '€' => Some((4, 72)),
        _ => None,
    }
}

/// A single element in WordPerfect's linear document token stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Token {
    Char(char),
    HardReturn,
    SoftReturn,
    Tab,
    HardSpace,
    HardPage,
    AttrOn(Attribute),
    AttrOff(Attribute),
    MarginLeft(Wpu),
    MarginRight(Wpu),
    MarginTop(Wpu),
    MarginBottom(Wpu),
    ExtendedChar { set: u8, char_num: u8 },
    RawSingleByte(u8),
    RawFixed { code: u8, payload: Vec<u8> },
    RawVariable(RawVariableFunction),
}

impl Token {
    /// Returns `true` if this token terminates a line (`[HRt]`, `[SRt]`, `[HPg]`, or `0xD0` EOL/page).
    pub fn is_line_break(&self) -> bool {
        match self {
            Token::HardReturn | Token::SoftReturn | Token::HardPage => true,
            Token::RawVariable(v) => v.is_hard_eol() || v.is_hard_page() || v.is_soft_eol(),
            _ => false,
        }
    }

    /// Extract the plain-text character represented by this token, if any.
    pub fn to_plain_text(&self) -> Option<char> {
        match self {
            Token::Char(ch) => Some(*ch),
            Token::HardReturn | Token::HardPage => Some('\n'),
            Token::SoftReturn | Token::HardSpace => Some(' '),
            Token::Tab => Some('\t'),
            Token::ExtendedChar { set, char_num } => wp_extended_char_to_unicode(*set, *char_num),
            Token::RawSingleByte(0x84) => Some('-'),
            Token::RawVariable(v) if v.is_hard_eol() || v.is_hard_page() => Some('\n'),
            Token::RawVariable(v) if v.is_soft_eol() => Some(' '),
            Token::AttrOn(_)
            | Token::AttrOff(_)
            | Token::MarginLeft(_)
            | Token::MarginRight(_)
            | Token::MarginTop(_)
            | Token::MarginBottom(_)
            | Token::RawSingleByte(_)
            | Token::RawFixed { .. }
            | Token::RawVariable(_) => None,
        }
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Token::Char(ch) => write!(f, "{ch}"),
            Token::HardReturn => write!(f, "[HRt]"),
            Token::SoftReturn => write!(f, "[SRt]"),
            Token::Tab => write!(f, "[Tab]"),
            Token::HardSpace => write!(f, "[HSpc]"),
            Token::HardPage => write!(f, "[HPg]"),
            Token::AttrOn(attr) => write!(f, "[{} On]", attr.reveal_name()),
            Token::AttrOff(attr) => write!(f, "[{} Off]", attr.reveal_name()),
            Token::MarginLeft(wpu) => write!(f, "[Lft Mar:{wpu}]"),
            Token::MarginRight(wpu) => write!(f, "[Rgt Mar:{wpu}]"),
            Token::MarginTop(wpu) => write!(f, "[Top Mar:{wpu}]"),
            Token::MarginBottom(wpu) => write!(f, "[Bot Mar:{wpu}]"),
            Token::ExtendedChar { set, char_num } => {
                if let Some(ch) = wp_extended_char_to_unicode(*set, *char_num) {
                    write!(f, "{ch}")
                } else {
                    write!(f, "[WPChar:{set},{char_num}]")
                }
            }
            Token::RawSingleByte(0x84) => write!(f, "[- Hyphen]"),
            Token::RawSingleByte(b) => write!(f, "[0x{b:02X}]"),
            Token::RawFixed { code, .. } => write!(f, "[Fixed:0x{code:02X}]"),
            Token::RawVariable(v) => {
                if v.is_open_style_on() {
                    if v.open_style_system_number() == Some(0x21) {
                        write!(f, "[Open Style: InitialStyle]")
                    } else {
                        write!(f, "[Open Style]")
                    }
                } else if v.is_open_style_off() {
                    Ok(())
                } else if v.is_hard_page() {
                    write!(f, "[HPg]")
                } else if v.is_hard_eol() {
                    write!(f, "[HRt]")
                } else if v.is_soft_eol() {
                    write!(f, "[SRt]")
                } else if v.is_hard_left_indent() {
                    write!(f, "[Hd Left Ind]")
                } else if let Some(label) = v.formatting_reveal_label() {
                    write!(f, "[{label}]")
                } else {
                    write!(f, "[Var:{:02X}{:02X}]", v.group, v.subgroup)
                }
            }
        }
    }
}
