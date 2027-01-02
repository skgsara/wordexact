//! WordPerfect linear streaming tokens and Reveal Codes formatting.

use crate::note_options::FootnoteOption;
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
pub struct RawVariableData {
    pub group: u8,
    pub subgroup: u8,
    /// Inner bytes between `[group, subgroup, size_u16]` and `[size_u16, group]`.
    pub body: Vec<u8>,
}

/// Page on which the text after a Force Page code goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForcedPage {
    Even,
    Odd,
    /// The next page, unless this one is still empty.
    New,
}

/// Boxed so that a [`Token`] takes 16 bytes; most tokens are characters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RawVariableFunction(Box<RawVariableData>);

impl std::ops::Deref for RawVariableFunction {
    type Target = RawVariableData;
    fn deref(&self) -> &RawVariableData {
        &self.0
    }
}
impl std::ops::DerefMut for RawVariableFunction {
    fn deref_mut(&mut self) -> &mut RawVariableData {
        &mut self.0
    }
}

impl RawVariableFunction {
    pub fn new(group: u8, subgroup: u8, body: Vec<u8>) -> Self {
        Self(Box::new(RawVariableData {
            group,
            subgroup,
            body,
        }))
    }

    /// Function flags byte (`body[0]`), if present.
    pub fn flags(&self) -> Option<u8> {
        self.body.first().copied()
    }

    /// Where a list mark (`0xD4 0x0C`/`0x0D`) names its definition: behind the list's name.
    fn list_definition_offset(&self) -> Option<usize> {
        if !matches!((self.group, self.subgroup, self.flags()), (0xD4, 0x0C | 0x0D, Some(0..0x80))) {
            return None;
        }
        let name = u16::from_le_bytes([*self.body.get(1)?, *self.body.get(2)?]);
        let at = 3 + usize::from(name);
        (at + 2 <= self.body.len()).then_some(at)
    }

    /// Prefix IDs referenced by this variable-length function (when `flags & 0x80 != 0`).
    pub fn prefix_ids(&self) -> Vec<u16> {
        if let Some(at) = self.list_definition_offset() {
            return vec![u16::from_le_bytes([self.body[at], self.body[at + 1]])];
        }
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

    /// Rewrite any non-zero prefix IDs referenced by this function using `map`.
    pub fn remap_prefix_ids(&mut self, map: &std::collections::BTreeMap<u16, u16>) {
        if let Some(at) = self.list_definition_offset() {
            let old = u16::from_le_bytes([self.body[at], self.body[at + 1]]);
            if let Some(new) = map.get(&old) {
                self.body[at..at + 2].copy_from_slice(&new.to_le_bytes());
            }
            return;
        }
        let Some(flags) = self.flags() else {
            return;
        };
        if flags & 0x80 == 0 || self.body.len() < 2 {
            return;
        }
        let count = self.body[1] as usize;
        let pid_end = 2usize.saturating_add(count.saturating_mul(2));
        if pid_end > self.body.len() {
            return;
        }
        for i in 0..count {
            let off = 2 + i * 2;
            let old = u16::from_le_bytes([self.body[off], self.body[off + 1]]);
            if old != 0 {
                if let Some(&new_pid) = map.get(&old) {
                    let [lo, hi] = new_pid.to_le_bytes();
                    self.body[off] = lo;
                    self.body[off + 1] = hi;
                }
            }
        }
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

    /// The typed token with the same meaning as this function, for functions WP writes with more
    /// bytes than wordexact needs: left tabs (`0xE0 0x10/0x11`, which store their position) and
    /// margins (`0xD1`/`0xD2 0x00/0x01`, which store the previous value). See [`Token::typed`].
    pub fn typed_equivalent(&self) -> Option<Token> {
        if self.is_hard_page() {
            return Some(Token::HardPage);
        }
        // The low bits of a margin code's flags vary in WP's own files and change nothing.
        let ignored_flags = match self.group {
            0xD1 | 0xD2 => 0x3F,
            0xE0 => 0,
            _ => return None,
        };
        if self.flags()? & !ignored_flags != 0 {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        if self.group == 0xE0 {
            return (matches!(self.subgroup, 0x10 | 0x11) && non_del.is_empty()).then_some(Token::Tab);
        }
        // A margin that starts inside a paragraph can hold four more bytes, WP's own note of where
        // the one before it stands.
        if !matches!(non_del.len(), 2 | 6) {
            return None;
        }
        let wpu = Wpu(i32::from(u16::from_le_bytes(non_del.first_chunk().copied()?)));
        match (self.group, self.subgroup) {
            (0xD2, 0x00) => Some(Token::MarginLeft(wpu)),
            (0xD2, 0x01) => Some(Token::MarginRight(wpu)),
            (0xD1, 0x00) => Some(Token::MarginTop(wpu)),
            (0xD1, 0x01) => Some(Token::MarginBottom(wpu)),
            _ => None,
        }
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

    /// Returns `true` for a variable-length hard end-of-line that also forces a soft page break (`0xD0 0x06` / `0x19`).
    pub fn is_hard_eol_soft_page(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x06 | 0x19)
    }

    /// Returns `true` for a variable-length hard end-of-page (`0xD0 0x09` / `0x1C`) code.
    pub fn is_hard_page(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x09 | 0x1C)
    }

    /// Returns `true` for a variable-length soft end-of-line (`0xD0`) code.
    pub fn is_soft_eol(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x01..=0x03 | 0x14..=0x16)
    }

    /// Returns `true` for a soft end-of-line (`0xD0 0x14..=0x16`) that does not stand for a space:
    /// WP 8.1 writes it where a line ends after a hyphen, a tab or the edge of a box.
    pub fn is_soft_eol_without_space(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x14..=0x16)
    }

    /// Returns `true` for a variable-length soft end-of-line that also triggers a soft page break (`0xD0 0x03` / `0x16`).
    pub fn is_soft_eol_soft_page(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x03 | 0x16)
    }

    /// Decode a Header/Footer definition or discontinuation (`0xD6 0x00..=0x03`).
    ///
    /// Verified against live WP 8.1 and 57 corpus/sample files:
    /// `flags = 0x80`, 1 PID referencing a type-`0x08` Subdocument packet (or `0` when discontinued),
    /// `non_del = [occurrence]` (`0=Discontinue, 1=Odd, 2=Even, 3=Every`).
    pub fn header_footer_def(&self) -> Option<(HeaderFooterKind, HeaderFooterOccurrence, Option<u16>)> {
        if self.group != 0xD6 {
            return None;
        }
        let kind = HeaderFooterKind::from_wpd_subgroup(self.subgroup)?;
        let (non_del, _) = self.non_deletable_and_deletable()?;
        let occ = HeaderFooterOccurrence::from_wpd_code(*non_del.first()?)?;
        let pid = self.prefix_ids().first().copied().filter(|&p| p != 0);
        Some((kind, occ, pid))
    }

    /// Build a Header/Footer definition or discontinue variable function (`0xD6 0x00..=0x03`, 21 bytes).
    pub fn header_footer(
        kind: HeaderFooterKind,
        occurrence: HeaderFooterOccurrence,
        subdoc_pid: Option<u16>,
    ) -> Self {
        let pid = if occurrence == HeaderFooterOccurrence::Discontinue {
            0u16
        } else {
            subdoc_pid.unwrap_or(0)
        };
        let [p0, p1] = pid.to_le_bytes();
        let occ = occurrence.to_wpd_code();
        let tail = if occurrence == HeaderFooterOccurrence::Discontinue {
            [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]
        } else {
            [0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF]
        };
        let mut body = Vec::with_capacity(14);
        body.extend_from_slice(&[0x80, 0x01, p0, p1, 0x01, 0x00, occ]);
        body.extend_from_slice(&tail);
        RawVariableFunction::new(0xD6, kind.to_wpd_subgroup(), body)
    }

    /// Decode Header Separation Distance (`0xD1 0x1A`) in WPU.
    pub fn header_distance_wpu(&self) -> Option<i32> {
        if self.group != 0xD1 || self.subgroup != 0x1A {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        if non_del.len() >= 2 {
            Some(u16::from_le_bytes([non_del[0], non_del[1]]) as i32)
        } else {
            None
        }
    }

    /// Decode Footer Separation Distance (`0xD1 0x1B`) in WPU.
    pub fn footer_distance_wpu(&self) -> Option<i32> {
        if self.group != 0xD1 || self.subgroup != 0x1B {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        if non_del.len() >= 2 {
            Some(u16::from_le_bytes([non_del[0], non_del[1]]) as i32)
        } else {
            None
        }
    }

    /// Build a clean non-deletable Header Separation Distance (`0xD1 0x1A`) function.
    pub fn header_distance(wpu: Wpu) -> Self {
        let [lo, hi] = (wpu.0.clamp(0, u16::MAX as i32) as u16).to_le_bytes();
        RawVariableFunction::new(0xD1, 0x1A, vec![0x00, 0x02, 0x00, lo, hi])
    }

    /// Build a clean non-deletable Footer Separation Distance (`0xD1 0x1B`) function.
    pub fn footer_distance(wpu: Wpu) -> Self {
        let [lo, hi] = (wpu.0.clamp(0, u16::MAX as i32) as u16).to_le_bytes();
        RawVariableFunction::new(0xD1, 0x1B, vec![0x00, 0x02, 0x00, lo, hi])
    }

    /// Decode Suppress Page Characteristics bitmask (`0xD1 0x02`).
    pub fn suppress_mask(&self) -> Option<u8> {
        if self.group != 0xD1 || self.subgroup != 0x02 {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        non_del.first().copied()
    }

    /// Build a Suppress Page Characteristics (`0xD1 0x02`, 13 bytes matching WP 8.1) function.
    pub fn suppress(mask: u8) -> Self {
        RawVariableFunction::new(0xD1, 0x02, vec![0x00, 0x01, 0x00, mask, 0x00, 0x0A])
    }

    /// Decode Page Number Position (`0xD1 0x03`): `(position, font_pid, size_50pt)`.
    pub fn page_number_position(&self) -> Option<(PageNumberPosition, Option<u16>, Option<u32>)> {
        if self.group != 0xD1 || self.subgroup != 0x03 {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        if non_del.len() < 12 {
            return None;
        }
        let pos = PageNumberPosition::from_wpd_code(non_del[7])?;
        let font_pid = self.prefix_ids().first().copied().filter(|&p| p != 0);
        // The size stands twice. WP 8.1 prints with the first one, and with the document's font and size if
        // the code names no font (docs/re/27-line-breaking.md).
        let size = u32::from(u16::from_le_bytes([non_del[5], non_del[6]]));
        let size_50pt = (size > 0 && font_pid.is_some()).then_some(size);
        Some((pos, font_pid, size_50pt))
    }

    /// Build a Page Number Position (`0xD1 0x03`, 56 bytes matching live WP 8.1) function.
    pub fn page_number_pos(pos: PageNumberPosition, size_50pt: u32) -> Self {
        let [s_lo, s_hi] = (size_50pt.clamp(50, u16::MAX as u32) as u16).to_le_bytes();
        let mut body = vec![
            0x80, 0x01, 0x00, 0x00, // flags=0x80, 1 PID = 0
            0x16, 0x00, // non_del_len = 22
            0x84, 0x3A, 0x01, 0x00, 0x00, 0x00, 0x00, pos.to_wpd_code(), 0x00, 0x00, s_lo, s_hi,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x64, 0xE0, 0x00,
        ];
        let mut del = [0u8; 21];
        del[17] = 0x64;
        del[18] = 0xC8;
        del[20] = 0x03;
        body.extend_from_slice(&del);
        RawVariableFunction::new(0xD1, 0x03, body)
    }

    /// [`Self::page_number_pos`] in the font of a Desired Font packet, as WP writes it.
    pub fn page_number_pos_in(pos: PageNumberPosition, font_pid: u16, size_50pt: u32) -> Self {
        let mut code = Self::page_number_pos(pos, size_50pt);
        let [lo, hi] = font_pid.to_le_bytes();
        // Prefix number, then in the data: number again at 3, and 1 behind the position.
        code.body[2..4].copy_from_slice(&[lo, hi]);
        code.body[6 + 3..6 + 5].copy_from_slice(&[lo, hi]);
        code.body[6 + 8] = 1;
        code
    }

    /// Decode Page Number Format packet PID (`0xD1 0x18`, referencing packet type `0x62`).
    pub fn page_number_format_pid(&self) -> Option<u16> {
        if self.group != 0xD1 || self.subgroup != 0x18 {
            return None;
        }
        self.prefix_ids().first().copied().filter(|&p| p != 0)
    }

    /// Build a Page Number Format (`0xD1 0x18`) function referencing a type-`0x62` packet PID.
    pub fn page_number_format(pid: u16) -> Self {
        let [p0, p1] = pid.to_le_bytes();
        RawVariableFunction::new(0xD1, 0x18, vec![0x80, 0x01, p0, p1, 0x00, 0x00, 0x00, 0x00])
    }

    /// Decode Page Numbering Method (`0xD9 0x02`, level `0x00`).
    pub fn page_number_method(&self) -> Option<PageNumberMethod> {
        if self.group != 0xD9 || self.subgroup != 0x02 {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        if non_del.len() >= 2 && non_del[0] == 0x00 {
            PageNumberMethod::from_wpd_code(non_del[1])
        } else {
            None
        }
    }

    /// Build a clean non-deletable Page Numbering Method (`0xD9 0x02`) function.
    pub fn page_number_method_code(method: PageNumberMethod) -> Self {
        RawVariableFunction::new(
            0xD9,
            0x02,
            vec![0x00, 0x02, 0x00, 0x00, method.to_wpd_code()],
        )
    }

    /// Decode Set New Page Number Value (`0xD8 0x02`, level `0x0001`).
    pub fn new_page_number(&self) -> Option<u32> {
        if self.group != 0xD8 || self.subgroup != 0x02 {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        if non_del.len() >= 4 && non_del[0] == 0x01 && non_del[1] == 0x00 {
            let val = u16::from_le_bytes([non_del[2], non_del[3]]) as u32;
            Some(val)
        } else {
            None
        }
    }

    /// Build a clean non-deletable Set New Page Number Value (`0xD8 0x02`) function.
    pub fn new_page_number_code(val: u16) -> Self {
        let [lo, hi] = val.max(1).to_le_bytes();
        RawVariableFunction::new(0xD8, 0x02, vec![0x00, 0x04, 0x00, 0x01, 0x00, lo, hi])
    }

    /// Decode a code that sets or changes the page, secondary page, chapter or volume number, or
    /// sets how the last three are written. `None` as the part stands for the page number.
    pub fn part_number_op(&self) -> Option<(Option<PartNumber>, PartNumberOp)> {
        let part = match self.subgroup {
            0x02 => None,
            0x03 => Some(PartNumber::SecondaryPage),
            0x04 => Some(PartNumber::Chapter),
            0x05 => Some(PartNumber::Volume),
            _ => return None,
        };
        if !matches!(self.group, 0xD8 | 0xD9 | 0xDB | 0xDC) {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        let op = match (self.group, nd) {
            (0xD8, [0x01, 0x00, lo, hi, ..]) => match u16::from_le_bytes([*lo, *hi]) {
                0 if part.is_none() => return None,
                n => PartNumberOp::Set(n),
            },
            (0xD9, [0x00, method, ..]) if part.is_some() => {
                PartNumberOp::Method(PageNumberMethod::from_wpd_code(*method)?)
            }
            (0xDB, [0x00, ..]) => PartNumberOp::Increase,
            (0xDC, [0x00, ..]) => PartNumberOp::Decrease,
            _ => return None,
        };
        Some((part, op))
    }

    /// How the number of pages is written (`0xD9 0x0A`).
    pub fn total_pages_method(&self) -> Option<PageNumberMethod> {
        if (self.group, self.subgroup) != (0xD9, 0x0A) {
            return None;
        }
        match self.non_deletable_and_deletable()?.0 {
            [0x00, method, ..] => PageNumberMethod::from_wpd_code(*method),
            _ => None,
        }
    }

    pub fn total_pages_method_code(method: PageNumberMethod) -> Self {
        Self::new(0xD9, 0x0A, vec![0x00, 0x02, 0x00, 0x00, method.to_wpd_code()])
    }

    /// Build the code for `op`; see [`Self::part_number_op`].
    pub fn part_number_code(part: Option<PartNumber>, op: PartNumberOp) -> Self {
        let (group, nd) = match op {
            PartNumberOp::Set(n) => {
                let [lo, hi] = n.to_le_bytes();
                (0xD8, vec![0x01, 0x00, lo, hi])
            }
            PartNumberOp::Method(method) => (0xD9, vec![0x00, method.to_wpd_code()]),
            PartNumberOp::Increase => (0xDB, vec![0x00]),
            PartNumberOp::Decrease => (0xDC, vec![0x00]),
        };
        let mut body = vec![0x00, nd.len() as u8, 0x00];
        body.extend(nd);
        Self::new(group, part.map_or(0x02, PartNumber::level), body)
    }

    /// Decode Paper Size/Orientation (`0xD1 0x11`) returning `(width_wpu, height_wpu)`.
    ///
    /// Empirically verified on WP 6.0–8.1 corpus files: `non_del[3..5]` is page height
    /// and `non_del[5..7]` is page width (`A4`: `9921 x 14031`; `A4 Landscape`: `14032 x 9922`;
    /// `US Letter`: `10200 x 13200`).
    pub fn paper_size_wpu(&self) -> Option<(i32, i32)> {
        if self.group != 0xD1 || self.subgroup != 0x11 {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        if non_del.len() < 7 {
            return None;
        }
        let height = u16::from_le_bytes([non_del[3], non_del[4]]) as i32;
        let width = u16::from_le_bytes([non_del[5], non_del[6]]) as i32;
        if width >= 1200 && height >= 1200 {
            Some((width, height))
        } else {
            None
        }
    }

    /// Build a Paper Size/Orientation (`0xD1 0x11`, 340 bytes matching WP 6/7/8) function.
    ///
    /// Automatically sets the landscape flag and signature bytes when `width_wpu > height_wpu`.
    pub fn paper_size(width_wpu: i32, height_wpu: i32) -> Self {
        let w = width_wpu.clamp(1200, u16::MAX as i32) as u16;
        let h = height_wpu.clamp(1200, u16::MAX as i32) as u16;
        let is_landscape = w > h;
        let [h_lo, h_hi] = h.to_le_bytes();
        let [w_lo, w_hi] = w.to_le_bytes();
        let mut nd = vec![0u8; 82];
        nd[0] = if is_landscape { 0x01 } else { 0x00 };
        if is_landscape {
            nd[1] = 0x4F;
            nd[2] = 0xE4;
            nd[7] = 0x01;
            nd[8] = 0x01;
        } else {
            nd[1] = 0x58;
            nd[2] = 0xE0;
        }
        nd[3] = h_lo;
        nd[4] = h_hi;
        nd[5] = w_lo;
        nd[6] = w_hi;

        let name = match (w.min(h), w.max(h)) {
            (10200, 13200) => "Letter",
            (10200, 16800) => "Legal",
            (9910..=9935, 14020..=14045) => "A4",
            _ => "Custom",
        };
        let mut del = vec![0u8; 248];
        del[1] = nd[1];
        del[2] = nd[2];
        del[3] = h_lo;
        del[4] = h_hi;
        del[5] = w_lo;
        del[6] = w_hi;
        del[7] = 0x01;
        let name_u16: Vec<u16> = name.encode_utf16().collect();
        del[9] = (name_u16.len() * 2) as u8;
        for (i, u) in name_u16.iter().enumerate() {
            let [lo, hi] = u.to_le_bytes();
            del[10 + i * 2] = lo;
            del[10 + i * 2 + 1] = hi;
        }
        del[84] = h_lo;
        del[85] = h_hi;
        del[86] = w_lo;
        del[87] = w_hi;
        del[88] = 0x01;
        del[90] = (name_u16.len() * 2) as u8;
        for (i, u) in name_u16.iter().enumerate() {
            let [lo, hi] = u.to_le_bytes();
            del[91 + i * 2] = lo;
            del[91 + i * 2 + 1] = hi;
        }
        del[163] = 0xFF;
        del[165] = h_lo;
        del[166] = h_hi;
        del[167] = w_lo;
        del[168] = w_hi;
        del[169] = 0x01;

        let mut body = Vec::with_capacity(3 + nd.len() + del.len());
        body.push(0x00);
        body.extend_from_slice(&(nd.len() as u16).to_le_bytes());
        body.extend_from_slice(&nd);
        body.extend_from_slice(&del);
        RawVariableFunction::new(0xD1, 0x11, body)
    }

    /// Decode an inline Display Number On token (`0xDA 0x04` Page Number, `0xDA 0x14` Total Pages).
    pub fn inline_number_on(&self) -> Option<InlineNumberKind> {
        if (self.group, self.subgroup) == (0xD4, 0x40) {
            return Some(InlineNumberKind::FormattedPage);
        }
        if self.group != 0xDA {
            return None;
        }
        match self.subgroup {
            0x04 => Some(InlineNumberKind::PageNumber),
            0x06 => Some(InlineNumberKind::Part(PartNumber::SecondaryPage)),
            0x08 => Some(InlineNumberKind::Part(PartNumber::Chapter)),
            0x0A => Some(InlineNumberKind::Part(PartNumber::Volume)),
            0x0E => Some(InlineNumberKind::FootnoteNumber),
            0x10 => Some(InlineNumberKind::EndnoteNumber),
            0x14 => Some(InlineNumberKind::TotalPages),
            _ => None,
        }
    }

    /// Decode an inline Display Number Off token (`0xDA 0x05/0x0F/0x11/0x15`).
    pub fn inline_number_off(&self) -> Option<InlineNumberKind> {
        if (self.group, self.subgroup) == (0xD4, 0x41) {
            return Some(InlineNumberKind::FormattedPage);
        }
        if self.group != 0xDA {
            return None;
        }
        match self.subgroup {
            0x05 => Some(InlineNumberKind::PageNumber),
            0x07 => Some(InlineNumberKind::Part(PartNumber::SecondaryPage)),
            0x09 => Some(InlineNumberKind::Part(PartNumber::Chapter)),
            0x0B => Some(InlineNumberKind::Part(PartNumber::Volume)),
            0x0F => Some(InlineNumberKind::FootnoteNumber),
            0x11 => Some(InlineNumberKind::EndnoteNumber),
            0x15 => Some(InlineNumberKind::TotalPages),
            _ => None,
        }
    }

    /// Build an inline Display Number On (`0xDA 0x04` / `0x14`, 13 bytes matching WP 8.1) function.
    pub fn inline_number_on_code(kind: InlineNumberKind) -> Self {
        // WP 8.1 writes 13 bytes for a page number and 11 for the number of a note (620 note
        // references of the corpus, and its own save of a wordexact file).
        let body = match kind {
            InlineNumberKind::FormattedPage => return RawVariableFunction::new(0xD4, 0x40, vec![0x03, 0x00, 0x00]),
            InlineNumberKind::FootnoteNumber | InlineNumberKind::EndnoteNumber => vec![0x03, 0x01, 0x00, 0x00],
            _ => vec![0x03, 0x01, 0x00, 0x00, 0x00, 0x00],
        };
        RawVariableFunction::new(0xDA, kind.on_subgroup(), body)
    }

    /// Build an inline Display Number Off (`0xDA 0x05` / `0x15`, 10 bytes matching WP 8.1) function.
    pub fn inline_number_off_code(kind: InlineNumberKind) -> Self {
        let group = if kind == InlineNumberKind::FormattedPage { 0xD4 } else { 0xDA };
        RawVariableFunction::new(group, kind.off_subgroup(), vec![0x03, 0x00, 0x00])
    }

    /// Build a clean non-deletable Justification (`0xD3 0x05`) variable function (`0=Left..4=All`).
    pub fn justification(code: u8) -> Self {
        RawVariableFunction::new(0xD3, 0x05, vec![0x00, 0x01, 0x00, code])
    }

    /// Returns `true` for a Hard Left Indent / QuickIndent (`0xE0 0x30`) code.
    pub fn is_hard_left_indent(&self) -> bool {
        self.group == 0xE0 && self.subgroup == 0x30
    }

    /// Build a clean non-deletable Hard Left Indent / QuickIndent (`0xE0 0x30`) function.
    pub fn hard_left_indent() -> Self {
        RawVariableFunction::new(0xE0, 0x30, vec![0x00, 0x00, 0x00])
    }

    /// Build a clean non-deletable Line Spacing (`0xD3 0x01`) variable function (16.16 fixed-point).
    pub fn line_spacing(fp16: u32) -> Self {
        let [b0, b1, b2, b3] = fp16.to_le_bytes();
        RawVariableFunction::new(0xD3, 0x01, vec![0x00, 0x04, 0x00, b0, b1, b2, b3])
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

    /// Build a Font Face (`0xD4 0x1A`, 31 bytes matching live WP 8.1) variable function.
    pub fn font_face(pid: u16, size_50pt: u32) -> Self {
        let [p0, p1] = pid.to_le_bytes();
        let [s0, s1] = (size_50pt.clamp(50, u16::MAX as u32) as u16).to_le_bytes();
        RawVariableFunction::new(
            0xD4,
            0x1A,
            vec![
                0x80, 0x01, p0, p1, // flags=0x80, 1 child PID
                0x08, 0x00, // non_del_len = 8
                s0, s1, 0xB2, 0x3C, 0x02, 0x00, s0, s1, // non-deletable
                0x00, 0x00, s0, s1, 0x02, 0x00, s0, s1, 0x00, 0x00, // deletable
            ],
        )
    }

    /// Overstrike (`0xD4 0x29`) as WP 8.1 writes it: the characters that are printed over each
    /// other, two bytes each (character, character set), ended by two zero bytes. The data that
    /// follows holds what WP measured (the width twice, 1, the height above and below the
    /// baseline); WP fills it in again when it lays the text out.
    pub fn overstrike(parts: &[crate::overstrike::OverstrikePart]) -> Self {
        let mut body = vec![0x00];
        let mut nd = Vec::with_capacity(parts.len() * 2 + 2);
        parts.iter().for_each(|&p| nd.extend(crate::overstrike::stored(p)));
        nd.extend([0, 0]);
        body.extend((nd.len() as u16).to_le_bytes());
        body.extend(nd);
        body.extend([0u8; 10]);
        RawVariableFunction::new(0xD4, 0x29, body)
    }

    /// Build a Font Size (`0xD4 0x1B`, 31 bytes matching live WP 8.1) variable function.
    pub fn font_size(size_50pt: u32) -> Self {
        let [s0, s1] = (size_50pt.clamp(50, u16::MAX as u32) as u16).to_le_bytes();
        RawVariableFunction::new(
            0xD4,
            0x1B,
            vec![
                0x80, 0x01, 0x00, 0x00, // flags=0x80, 1 PID = 0 (preserve font family)
                0x08, 0x00, // non_del_len = 8
                s0, s1, 0xC6, 0x3D, 0x03, 0x00, s0, s1, // non-deletable
                0x02, 0x00, 0x58, 0x02, 0x09, 0x00, 0x58, 0x02, 0x00, 0x00, // deletable
            ],
        )
    }

    /// Decode Text Color (`0xD4 0x18`) returning `[R, G, B]`.
    pub fn text_color_rgb(&self) -> Option<[u8; 3]> {
        if self.group != 0xD4 || self.subgroup != 0x18 {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        if non_del.len() >= 3 {
            Some([non_del[0], non_del[1], non_del[2]])
        } else {
            None
        }
    }

    /// Build a non-deletable Text Color (`0xD4 0x18`, 16 bytes matching live WP 8.1) function.
    pub fn text_color(r: u8, g: u8, b: u8) -> Self {
        RawVariableFunction::new(
            0xD4,
            0x18,
            vec![0x00, 0x03, 0x00, r, g, b, 0x00, 0x00, 0x00],
        )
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

    /// Human-readable Reveal Codes label for formatting and pagination variable functions.
    pub fn formatting_reveal_label(&self) -> Option<String> {
        if (self.group, self.subgroup) == (0xD4, 0x46) {
            return Some("Hidden Txt".into());
        }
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
        if let Some((kind, occ, _pid)) = self.header_footer_def() {
            return if occ == HeaderFooterOccurrence::Discontinue {
                Some(format!("{}:Off", kind.reveal_name()))
            } else {
                Some(kind.reveal_name().to_string())
            };
        }
        if let Some(wpu) = self.header_distance_wpu() {
            return Some(format!("Hdr Dist:{}", Wpu(wpu)));
        }
        if let Some(wpu) = self.footer_distance_wpu() {
            return Some(format!("Ftr Dist:{}", Wpu(wpu)));
        }
        if self.suppress_mask().is_some() {
            return Some("Suppress".to_string());
        }
        if let Some((pos, _, _)) = self.page_number_position() {
            return Some(format!("Pg Num Pos:{}", pos.reveal_name()));
        }
        if self.page_number_format_pid().is_some() {
            return Some("Pg Num Fmt".to_string());
        }
        if let Some(val) = self.new_page_number() {
            return Some(format!("Pg Num Set:{val}"));
        }
        if let Some(method) = self.page_number_method() {
            return Some(format!("Pg Num Meth:{}", method.reveal_name()));
        }
        if let Some(kind) = self.inline_number_on() {
            return Some(kind.reveal_name().to_string());
        }
        if self.is_table_def_on() {
            return Some("Tbl Def".to_string());
        }
        if self.is_table_row() {
            return Some("Row".to_string());
        }
        if self.is_table_cell() {
            return Some("Cell".to_string());
        }
        if self.is_table_off() {
            return Some("Tbl Off".to_string());
        }
        // WP 8.1 names the kind of box only while the cursor is at the code.
        if self.group == 0xDF && self.subgroup <= 3 {
            return Some(if self.subgroup == 3 { "Graph Line" } else { "Box" }.to_string());
        }
        if self.graphics_box_def().is_some() {
            return Some("Box".to_string());
        }
        if self.group == 0xD4 && matches!(self.subgroup, 0x44 | 0x45) {
            return Some("Flt Cell".to_string());
        }
        if let Some(label) = self.merge_reveal_label() {
            return Some(label);
        }
        if self.column_def_info().is_some() {
            return Some("Col Def".to_string());
        }
        if self.is_hard_column() {
            return Some("HCol".to_string());
        }
        if self.is_soft_column() {
            return Some("SCol".to_string());
        }
        if let Some(ts) = self.tab_set_def() {
            return Some(format!(
                "Tab Set:{} ({})",
                if ts.relative { "Rel" } else { "Abs" },
                ts.stops.len()
            ));
        }
        if self.group == 0xE0 && self.subgroup == 0x18 {
            return self.wp_code_name().map(str::to_string);
        }
        if let Some(ta) = self.tab_action() {
            return Some(ta.reveal_label().to_string());
        }
        if let Some(ch) = self.decimal_align_char() {
            return Some(format!("Dec/Align Char:{ch}"));
        }
        if let Some((ch, spaces)) = self.dot_leader_spec() {
            return Some(format!("Dot Lead:{ch},{spaces}"));
        }
        if let Some(on) = self.hyphenation_enabled() {
            return Some(if on { "Hyph:On" } else { "Hyph:Off" }.to_string());
        }
        if let Some(pct) = self.hzone_left_pct() {
            return Some(format!("Hyph Zone L:{pct}%"));
        }
        if let Some(pct) = self.hzone_right_pct() {
            return Some(format!("Hyph Zone R:{pct}%"));
        }
        if let Some(on) = self.widow_orphan() {
            return Some(if on { "Wid/Orph:On" } else { "Wid/Orph:Off" }.to_string());
        }
        if let Some(lines) = self.cond_eop_lines() {
            return Some(format!("Condl EOP:{lines}"));
        }
        if let Some(on) = self.block_protect() {
            return Some(if on { "Block Prot" } else { "Block Prot" }.to_string());
        }
        if let Some(mode) = self.center_page_mode() {
            return Some(mode.reveal_label().to_string());
        }
        if let Some((kind, amt)) = self.advance_spec() {
            return Some(format!("Adv {}:{amt}", kind.reveal_short()));
        }
        if let Some(dc) = self.delay_codes_spec() {
            return Some(format!("Delay:{}", dc.pages_to_delay));
        }
        if self.is_center_on_margins() {
            return Some("Hd Center on Marg".to_string());
        }
        if self.is_flush_right() {
            return Some("Hd Flush Right".to_string());
        }
        if let Some((kind, _pid)) = self.style_marker() {
            return match kind {
                StyleMarkerKind::CharBeginOn | StyleMarkerKind::CharEndOn => {
                    Some("Char Style".to_string())
                }
                StyleMarkerKind::ParaBeginOn1 | StyleMarkerKind::ParaEndOn => {
                    Some("Para Style".to_string())
                }
                StyleMarkerKind::OpenOn => Some("Open Style".to_string()),
                _ => None,
            };
        }
        if let Some([r, g, b]) = self.text_color_rgb() {
            return Some(format!("Color:#{r:02X}{g:02X}{b:02X}"));
        }
        if let Some((w, h)) = self.paper_size_wpu() {
            let wh = ((w as u64) * 100 + 600) / 1200;
            let hh = ((h as u64) * 100 + 600) / 1200;
            return Some(format!(
                "Paper:{}.{:02}\"x{}.{:02}\"",
                wh / 100,
                wh % 100,
                hh / 100,
                hh % 100
            ));
        }
        if self.font_face_pid().is_some() {
            return Some("Font".to_string());
        }
        if let Some(sz) = self.font_size_50pt() {
            let pt_h = ((sz as u64) * 2).min(99_999);
            return if pt_h % 100 == 0 {
                Some(format!("Font Size:{}pt", pt_h / 100))
            } else {
                Some(format!("Font Size:{}.{:02}pt", pt_h / 100, pt_h % 100))
            };
        }
        if let Some((kind, occ, _pid)) = self.watermark_def() {
            return if occ == HeaderFooterOccurrence::Discontinue {
                Some(format!("{}:Off", kind.reveal_name()))
            } else {
                Some(kind.reveal_name().to_string())
            };
        }
        if let Some(pct) = self.text_shading_pct() {
            return Some(format!("Shading:{pct}%"));
        }
        if self.comment_pid().is_some() {
            return Some("Comment".to_string());
        }
        if let Some((kind, _pid)) = self.note_on() {
            return Some(kind.reveal_name().to_string());
        }
        if self.is_endnote_placement() {
            return Some("Endnote Place".to_string());
        }
        if let Some((kind, val)) = self.note_set_number() {
            return Some(format!("{} Num Set:{val}", kind.short_name()));
        }
        if let Some((kind, numbering)) = self.note_numbering() {
            let method = match numbering {
                NoteNumbering::Method(method) => method.reveal_name(),
                NoteNumbering::Characters(_) => "Characters",
            };
            return Some(format!("{} Num Meth:{method}", kind.short_name()));
        }
        if let Some(opt) = self.footnote_option() {
            return Some(match opt {
                FootnoteOption::Separator { .. } => "Footnote Sep Ln",
                FootnoteOption::SpaceBetween(NoteKind::Footnote, _) => "Footnote Space",
                FootnoteOption::SpaceBetween(NoteKind::Endnote, _) => "Endnote Space",
                FootnoteOption::KeepTogether(NoteKind::Footnote, _) => "Footnote Min",
                FootnoteOption::KeepTogether(NoteKind::Endnote, _) => "Endnote Min",
                FootnoteOption::RestartEachPage(_) => "Footnote Num Each Pg",
                FootnoteOption::ContinuedMessage(_) => "Footnote Cont Msg",
                FootnoteOption::BelowText(_) => "Footnote Pos",
            }
            .to_string());
        }
        if self.bookmark_pid().is_some() {
            return Some("Bookmark".to_string());
        }
        // WP shows both ends of a spreadsheet link as `Link`, as a pair.
        if self.sheet_link_begin().is_some() || self.is_sheet_link_end() {
            return Some("Link".to_string());
        }
        if self.outline_define().is_some() {
            return Some("Outline".to_string());
        }
        if self.para_number_set().is_some() {
            return Some("Para Num Set".to_string());
        }
        if let Some(lvl) = self.outline_item_on() {
            return Some(format!("Para Num:Lvl {lvl}"));
        }
        if self.para_number_display_on().is_some() {
            return Some("Para Num Disp".to_string());
        }
        if let Some((_pid, op)) = self.counter_op() {
            return Some(op.label());
        }
        if let Some((name, ..)) = self.ref_reveal_name() {
            return Some(name.to_string());
        }
        if let Some(on) = self.hidden_text() {
            return Some(if on { "Hidden On" } else { "Hidden Off" }.to_string());
        }
        if let Some(numbering) = self.line_numbering() {
            return Some(if numbering.on { "Ln Num: On" } else { "Ln Num: Off" }.to_string());
        }
        self.wp_code_name().map(str::to_string)
    }

    /// Names WP 8.1's Reveal Codes gives to codes wordexact keeps but does not act on. Seen live,
    /// see `docs/re/22-real-file-comparison.md`; codes WP itself does not show are listed there.
    fn wp_code_name(&self) -> Option<&'static str> {
        Some(match (self.group, self.subgroup) {
            (0xD1, 0x0F) => "Binding Width",
            (0xD1, 0x10) => "Pg Border",
            (0xD1, 0x18) => "Pg Num Fmt",
            // These raise and lower the numbers that WP counts by itself.
            (0xDB | 0xDC, sub @ 0x01..=0x09) => {
                const NAMES: [[&str; 2]; 9] = [
                    ["Box Num Inc", "Box Num Dec"],
                    ["Pg Num Inc", "Pg Num Dec"],
                    ["Sec Pg Num Inc", "Sec Pg Num Dec"],
                    ["Chap Num Inc", "Chap Num Dec"],
                    ["Vol Num Inc", "Vol Num Dec"],
                    ["Para Num Inc", "Para Num Dec"],
                    ["Footnote Num Inc", "Footnote Num Dec"],
                    ["Endnote Num Inc", "Endnote Num Dec"],
                    ["Ln Num Inc", "Ln Num Dec"],
                ];
                NAMES[usize::from(sub) - 1][usize::from(self.group == 0xDC)]
            }
            (0xD0, 0x1C) => "THPg",
            (0xD1, 0x08) => "Endnote Space",
            (0xD1, 0x0C) => "Footnote Cont Msg",
            (0xD1, 0x13) => "Dbl-Sided Print",
            // The codes of a Delay code that have come due; WP shows the whole run as one code.
            (0xD1, 0x16) => "Delay Codes",
            (0xD3, 0x07) => "Leading Adj",
            (0xD4, 0x01) => "Thousands Sep",
            (0xD4, 0x02) => "Undrln Space",
            (0xD4, 0x03) => "Undrln Tab",
            (0xD4, 0x15) => "Ptr Cmnd",
            (0xD4, 0x16) => "Kern",
            (0xD4, 0x24) => "Just Lim",
            (0xD4, 0x28) => "Pause Ptr",
            (0xD4, 0x29) => "Ovrstk",
            (0xE0, 0x18) => "Hd Tbl Tab",
            (0xE0, 0x48) => "Hd Center on Pos",
            (0xE0, 0xC0) => "Hd Tab",
            (0xD1, 0x12) => "Labels Form",
            (0xD1, 0x14) => "Subdivided Pg",
            (0xD2, 0x03) => "Col Border",
            (0xD3, 0x00) => "Ln Height",
            (0xD3, 0x0A) => "Para Spacing",
            (0xD3, 0x0B) => "First Ln Ind",
            (0xD3, 0x0C) => "Lft Mar Adj",
            (0xD3, 0x0D) => "Rgt Mar Adj",
            (0xD3, 0x0E) => "Outline",
            (0xD3, 0x0F) => "Para Border",
            (0xD3, 0x13) => "Force",
            (0xD3, 0x17) => "Dropcap Definition",
            (0xD4, 0x1C) => "Lang",
            (0xD4, 0x2D) => "Writing Tools",
            (0xD4, 0x20) => "Date",
            (0xD4, 0x22) => "Date Fmt",
            (0xD4, 0x23) => "Wrd/Ltr Spacing",
            (0xD4, 0x2E) => "Filename",
            (0xD4, 0x30) => "Bar Code",
            (0xD9, 0x03) => "Sec Pg Num Meth",
            (0xD9, 0x04) => "Chap Num Meth",
            (0xD8, 0x03) => "Sec Pg Num Set",
            (0xD8, 0x04) => "Chap Num Set",
            (0xD8, 0x09) => "Ln Num Set",
            (0xD9, 0x09) => "Ln Num Meth",
            _ => return None,
        })
    }

    // ---- Tables (0xD4 0x2A/2C/2B, 0xD0 0x0A/0B..13/10..12) ----

    pub fn is_table_def_on(&self) -> bool {
        self.group == 0xD4 && self.subgroup == 0x2A
    }

    pub fn is_table_col_def(&self) -> bool {
        self.group == 0xD4 && self.subgroup == 0x2C
    }

    pub fn is_table_def_off(&self) -> bool {
        self.group == 0xD4 && self.subgroup == 0x2B
    }

    pub fn is_table_cell(&self) -> bool {
        self.group == 0xD0 && self.subgroup == 0x0A
    }

    /// Returns `true` for every Table Row code.
    ///
    /// WP rewrites the subgroup with the break that precedes the row: `0x0B` plain, `0x0C` at a
    /// soft end of column, `0x0D` at a soft end of page, `0x0E`/`0x0F` at a hard end of column
    /// (`0x0F` also at end of page) and `0x10` at a hard end of page (`docs/re/19-table-pagination.md`).
    pub fn is_table_row(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x0B..=0x10)
    }

    /// Returns `true` for a Table Row that starts after a hard page break (`0xD0 0x10`).
    pub fn is_table_row_hard_page(&self) -> bool {
        self.group == 0xD0 && self.subgroup == 0x10
    }

    /// Returns `true` for a Table Row whose "divide row across pages" flag (`0x08` in the `0x80`
    /// row-information block after the `0x20` marker) is set.
    ///
    /// Verified on live WP 8.1: WP only splits a row taller than a page when this flag is set.
    pub fn table_row_divides_across_pages(&self) -> bool {
        self.is_table_row()
            && crate::native_table::row_format(self).divide_across_pages
    }

    /// Returns `true` for every Table Off code: `0x11` plain, `0x12` at a soft end of column and
    /// `0x13` at a soft end of page.
    pub fn is_table_off(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x11..=0x13)
    }

    /// Parse column width and horizontal cell padding from a `0xD4 0x2C` token.
    pub fn table_col_def(&self) -> Option<TableColDef> {
        if !self.is_table_col_def() {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        if nd.len() < 3 {
            return None;
        }
        let width_wpu = u16::from_le_bytes([nd[1], nd[2]]) as i32;
        let margin_left_wpu = if nd.len() >= 5 {
            u16::from_le_bytes([nd[3], nd[4]]) as i32
        } else {
            100
        };
        let margin_right_wpu = if nd.len() >= 7 {
            u16::from_le_bytes([nd[5], nd[6]]) as i32
        } else {
            100
        };
        Some(TableColDef {
            width_wpu: width_wpu.max(120),
            margin_left_wpu,
            margin_right_wpu,
        })
    }

    /// Return default `(left, right, top, bottom)` cell padding in WPU from `0xD4 0x2A`.
    ///
    /// Verified empirically on live WP 8.1 `t1_basic_table.wpd`:
    /// `(100, 100, 100, 48)` WPU -> 1-line row = `372 WPU` (`31 px`), 3-line row = `820 WPU` (`68 px`).
    pub fn table_def_cell_margins(&self) -> (i32, i32, i32, i32) {
        if self.is_table_def_on() && self.body.len() >= 50 {
            let l = u16::from_le_bytes([self.body[46], self.body[47]]) as i32;
            let r = u16::from_le_bytes([self.body[48], self.body[49]]) as i32;
            if l > 0 && r > 0 && l < 1200 && r < 1200 {
                return (l, r, 100, 48);
            }
        }
        (100, 100, 100, 48)
    }

    /// Extract cell span metadata from the embedded subfunction tail after `0x20` inside `non_del`.
    pub fn table_cell_meta(&self) -> TableCellMeta {
        TableCellMeta { span: crate::native_table::cell_span(self), ..TableCellMeta::default() }
    }

    /// Build a WP 8.1-compatible Table Definition (`0xD4 0x2A`, 119 B framing) function.
    pub fn table_def_on(num_cols: u8, pids: [u16; 4]) -> Self {
        let mut body = vec![0u8; 112];
        // Match verified live WP 8.1 `t1_basic_table.wpd` structure (flags=0x83, 4 PID slots).
        body[0] = 0x83;
        body[1] = 0x04;
        // Table number, border, default line and name packets.
        for (at, pid) in body[2..10].as_chunks_mut::<2>().0.iter_mut().zip(pids) {
            *at = pid.to_le_bytes();
        }
        // non_del / table flags
        body[10] = 0x12;
        body[19] = 0x64;
        body[20] = 0x02;
        body[30] = num_cols.max(1);
        body[32] = 0x01;
        // Left/right cell padding = 100 WPU (0x0064).
        body[46..50].copy_from_slice(&[0x64, 0x00, 0x64, 0x00]);
        body[54..57].copy_from_slice(&[0x20, 0x58, 0x02]);
        body[63..67].copy_from_slice(&[0x64, 0x00, 0x64, 0x00]);
        body[71..74].copy_from_slice(&[0x20, 0x58, 0x02]);
        body[80..84].copy_from_slice(&[0x64, 0x00, 0x64, 0x00]);
        body[88..91].copy_from_slice(&[0x20, 0x58, 0x02]);
        // Default margins (1200, 9000) in WP 8.1 table def trailer.
        body[104..108].copy_from_slice(&[0xB0, 0x04, 0x28, 0x23]);
        body[108..112].copy_from_slice(&[0xB0, 0x04, 0x28, 0x23]);
        RawVariableFunction::new(0xD4, 0x2A, body)
    }

    /// Column count of a Table Define; WP keeps it at the start of the deletable data.
    pub fn table_column_count(&self) -> Option<u8> {
        self.non_deletable_and_deletable().filter(|_| self.is_table_def_on())?.1.first().copied()
    }

    pub(crate) fn set_table_column_count(&mut self, columns: u8) {
        let Some((_, deletable)) = self.non_deletable_and_deletable() else { return };
        let at = self.body.len() - deletable.len();
        if let Some(b) = self.body.get_mut(at) {
            *b = columns;
        }
    }

    /// Build a Table Column Definition (`0xD4 0x2C`, 27 B framing) function.
    pub fn table_col_def_fn(width_wpu: i32, left_pad: i32, right_pad: i32) -> Self {
        let w = (width_wpu.clamp(120, u16::MAX as i32) as u16).to_le_bytes();
        let l = (left_pad.clamp(0, u16::MAX as i32) as u16).to_le_bytes();
        let r = (right_pad.clamp(0, u16::MAX as i32) as u16).to_le_bytes();
        let mut body = vec![0u8; 20];
        body[0] = 0x00;
        body[1] = 0x11;
        body[2] = 0x00;
        body[3] = 0x00;
        body[4..6].copy_from_slice(&w);
        body[6..8].copy_from_slice(&l);
        body[8..10].copy_from_slice(&r);
        body[14] = 0x20;
        RawVariableFunction::new(0xD4, 0x2C, body)
    }

    /// Build a Table Definition End (`0xD4 0x2B`, 10 B framing) function.
    pub fn table_def_off() -> Self {
        RawVariableFunction::new(0xD4, 0x2B, vec![0x03, 0x00, 0x00])
    }

    fn build_table_boundary(subgroup: u8, span: Option<TableCellSpan>) -> Self {
        // Inner block before subfunction tail: `09 00 01 00 00 00 00 00 00 01 20` (11 B).
        let mut nd = vec![
            0x09, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x20,
        ];
        if let Some(sp) = span {
            if sp.col_span > 1 || sp.row_span > 1 || sp.covered_from_above {
                let col_b = (sp.col_span.clamp(1, 0x7F))
                    | if sp.covered_from_above { 0x80 } else { 0x00 };
                nd.extend_from_slice(&[0x85, col_b, sp.row_span.max(1), 0x85]);
            }
        }
        let mut body = Vec::with_capacity(3 + nd.len());
        body.push(0x00);
        body.extend_from_slice(&(nd.len() as u16).to_le_bytes());
        body.extend_from_slice(&nd);
        RawVariableFunction::new(0xD0, subgroup, body)
    }

    /// This Table Row/Cell code as a row or cell start with `span`, keeping all other attributes.
    pub fn table_boundary_with(&self, starts_row: bool, span: Option<TableCellSpan>) -> Self {
        let was_row = self.is_table_row();
        let mut out = self.clone();
        if was_row != starts_row {
            out.subgroup = if starts_row { 0x0B } else { 0x0A };
        }
        let wanted = span.unwrap_or_default();
        if self.table_cell_meta().span == wanted && (was_row == starts_row || !was_row) {
            return out;
        }
        match crate::native_table::CellCode::parse(self) {
            Some(mut cell) => {
                cell.set_span(wanted);
                if was_row && !starts_row {
                    cell.drop_row_info();
                }
                cell.to_code(&out)
            }
            None => Self::build_table_boundary(out.subgroup, span),
        }
    }

    /// Overwrite non-deletable bytes in place; ignored if they do not exist.
    pub(crate) fn patch_non_deletable(&mut self, at: usize, bytes: &[u8]) {
        let start = match self.non_deletable_and_deletable() {
            Some((nd, del)) if at + bytes.len() <= nd.len() => {
                self.body.len() - del.len() - nd.len() + at
            }
            _ => return,
        };
        self.body[start..start + bytes.len()].copy_from_slice(bytes);
    }

    pub fn table_row(span: Option<TableCellSpan>) -> Self {
        Self::build_table_boundary(0x0B, span)
    }

    pub fn table_cell(span: Option<TableCellSpan>) -> Self {
        Self::build_table_boundary(0x0A, span)
    }

    pub fn table_off() -> Self {
        RawVariableFunction::new(
            0xD0,
            0x11,
            vec![
                0x00, 0x0F, 0x00, 0x0D, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x0D,
                0x02, 0x00, 0x0D, 0x20,
            ],
        )
    }

    // ---- Columns (0xD2 0x02, 0xD0 0x02/03/07/08/1A) ----

    /// Parse a Column Define (`0xD2 0x02`) token.
    ///
    /// Returns:
    /// - `None` if this is not a `0xD2 0x02` token.
    /// - `Some(None)` if it turns Columns Off (`num_cols <= 1`).
    /// - `Some(Some(def))` if it defines 2+ active columns.
    pub fn column_def_info(&self) -> Option<Option<ColumnDef>> {
        if self.group != 0xD2 || self.subgroup != 0x02 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        if nd.len() < 6 {
            return Some(None);
        }
        let col_type = ColumnType::from_u8(nd[0]).unwrap_or(ColumnType::Newspaper);
        let row_spacing_fp16 = u32::from_le_bytes([nd[1], nd[2], nd[3], nd[4]]);
        let num_cols = nd[5];
        if num_cols <= 1 {
            return Some(None);
        }
        let expected_specs = (num_cols as usize) * 2 - 1;
        let mut specs = Vec::with_capacity(expected_specs);
        let mut off = 6usize;
        for _ in 0..expected_specs {
            if off + 3 > nd.len() {
                break;
            }
            let kind = nd[off];
            let val = u16::from_le_bytes([nd[off + 1], nd[off + 2]]);
            if kind == 0x01 {
                specs.push(ColumnWidthSpec::FixedWpu(val as i32));
            } else {
                specs.push(ColumnWidthSpec::Proportional(val));
            }
            off += 3;
        }
        Some(Some(ColumnDef {
            col_type,
            row_spacing_fp16,
            num_cols,
            specs,
        }))
    }

    pub fn is_hard_column(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x07 | 0x08 | 0x1A)
    }

    /// Returns `true` for the hard column code that WP writes for each column it leaves at the end
    /// of columns.
    pub fn is_terminating_hard_column(&self) -> bool {
        self.group == 0xD0 && self.subgroup == 0x1A
    }

    pub fn is_soft_column(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x02 | 0x03)
    }

    /// Build a WP 8.1 Column Define (`0xD2 0x02`) function.
    pub fn column_define(def: &ColumnDef) -> Self {
        let mut nd = Vec::with_capacity(6 + def.specs.len() * 3);
        nd.push(def.col_type as u8);
        nd.extend_from_slice(&def.row_spacing_fp16.to_le_bytes());
        nd.push(def.num_cols);
        for spec in &def.specs {
            match *spec {
                ColumnWidthSpec::FixedWpu(wpu) => {
                    nd.push(0x01);
                    nd.extend_from_slice(&(wpu.clamp(0, u16::MAX as i32) as u16).to_le_bytes());
                }
                ColumnWidthSpec::Proportional(val) => {
                    nd.push(0x00);
                    nd.extend_from_slice(&val.to_le_bytes());
                }
            }
        }
        let mut body = Vec::with_capacity(3 + nd.len());
        body.push(0x00);
        body.extend_from_slice(&(nd.len() as u16).to_le_bytes());
        body.extend_from_slice(&nd);
        RawVariableFunction::new(0xD2, 0x02, body)
    }

    /// Build a WP 8.1 Columns Off (`0xD2 0x02`, `num_cols = 1`) function.
    pub fn column_off() -> Self {
        RawVariableFunction::new(
            0xD2,
            0x02,
            vec![0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01],
        )
    }

    pub fn hard_column() -> Self {
        RawVariableFunction::new(
            0xD0,
            0x07,
            vec![
                0x00, 0x0B, 0x00, 0x09, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x20,
            ],
        )
    }

    pub fn terminating_hard_column() -> Self {
        RawVariableFunction::new(
            0xD0,
            0x1A,
            vec![
                0x00, 0x0B, 0x00, 0x09, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x20,
            ],
        )
    }

    // ---- Styles (0xDD 0x00..=0x0B) & Line Alignment (0xE0 0x40 / 0x50) ----

    pub fn style_marker(&self) -> Option<(StyleMarkerKind, Option<u16>)> {
        if self.group != 0xDD {
            return None;
        }
        let kind = StyleMarkerKind::from_subgroup(self.subgroup)?;
        let pid = self.prefix_ids().first().copied();
        Some((kind, pid))
    }

    /// `(group, on subgroup, is_on)` of a code that is one half of an On/Off pair which WP 8.1
    /// needs complete: display numbers, paragraph numbers, notes, cross-references, both ends of
    /// a hypertext link and style expansions.
    pub fn expansion_pair(&self) -> Option<(u8, u8, bool)> {
        match (self.group, self.subgroup) {
            (0xDA, 0x00..=0x15)
            | (0xD7, 0x00..=0x03)
            | (0xDD, 0x00..=0x0B)
            | (0xD4, 0x32..=0x37)
            | (0xD5, 0x00..=0x11) => {
                Some((self.group, self.subgroup & !1, self.subgroup & 1 == 0))
            }
            _ => None,
        }
    }

    pub fn is_center_on_margins(&self) -> bool {
        self.group == 0xE0 && matches!(self.subgroup, 0x40 | 0x42)
    }

    pub fn is_flush_right(&self) -> bool {
        self.group == 0xE0 && matches!(self.subgroup, 0x80 | 0x82)
    }

    pub fn center_on_margins() -> Self {
        RawVariableFunction::new(0xE0, 0x40, vec![0x00, 0x00, 0x00])
    }

    pub fn center_on_margins_dot() -> Self {
        RawVariableFunction::new(0xE0, 0x42, vec![0x00, 0x00, 0x00])
    }

    pub fn flush_right() -> Self {
        RawVariableFunction::new(0xE0, 0x80, vec![0x00, 0x00, 0x00])
    }

    pub fn flush_right_dot() -> Self {
        RawVariableFunction::new(0xE0, 0x82, vec![0x00, 0x00, 0x00])
    }

    // ---- Phase 9 M1: Tabs (0xD3 0x04 / 0xE0), Hyphenation, Keep Together, Center Page, Advance, Delay ----

    /// Build a live-verified Tab Set (`0xD3 0x04`) variable function.
    ///
    /// Wire format verified against WP 8.1 (`p_tabtypes.wpd`):
    /// `flags=0x00`, `nd = [rel: u8, origin_wpu: u16 LE, count: u8, (type: u8, pos: u16 LE) * count]`,
    /// followed by WP 8.1's standard 10-byte deletable trailer.
    pub fn tab_set(def: &TabSetDef) -> Self {
        let mut sorted = def.stops.clone();
        sorted.sort_by_key(|s| s.pos_wpu);
        sorted.dedup_by_key(|s| s.pos_wpu);

        let mut nd = Vec::with_capacity(7 + sorted.len() * 3);
        nd.push(if def.relative { 1 } else { 0 });
        nd.extend_from_slice(&def.origin_wpu.to_le_bytes());
        // WP 8.1 starts the list with a stop at position 0.
        sorted.truncate(254);
        nd.push(sorted.len() as u8 + 1);
        nd.extend_from_slice(&[0, 0, 0]);
        for stop in &sorted {
            nd.push(stop.to_wpd_type_byte());
            nd.extend_from_slice(&stop.pos_wpu.to_le_bytes());
        }
        let nd_len = nd.len() as u16;
        let mut body = Vec::with_capacity(3 + nd.len() + 10);
        body.push(0x00);
        body.extend_from_slice(&nd_len.to_le_bytes());
        body.extend_from_slice(&nd);
        // Verified 10-byte WP 8.1 deletable trailer.
        body.extend_from_slice(&[0x01, 0xB0, 0x04, 0x02, 0x00, 0x00, 0x00, 0x9C, 0x58, 0x02]);
        RawVariableFunction::new(0xD3, 0x04, body)
    }

    /// Decode a Tab Set (`0xD3 0x04`) variable function (including RLE `0x80 | N` repeats).
    pub fn tab_set_def(&self) -> Option<TabSetDef> {
        if self.group != 0xD3 || self.subgroup != 0x04 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        // Flag, origin (u16), number of entries (u8), then type (u8) and position (u16) of each.
        if nd.len() < 4 {
            return None;
        }
        let relative = nd[0] != 0;
        let origin_wpu = u16::from_le_bytes([nd[1], nd[2]]);
        let mut stops = Vec::new();
        let mut cur_pos = 0u16;
        let mut last_type = 0x00u8;
        let mut off = 4usize;
        while off + 3 <= nd.len() {
            let ty = nd[off];
            let val = u16::from_le_bytes([nd[off + 1], nd[off + 2]]);
            off += 3;
            if ty & 0x80 != 0 {
                let repeat = (ty & 0x7F) as usize;
                let step = val;
                if step == 0 {
                    continue;
                }
                for _ in 0..repeat {
                    if let Some(next) = cur_pos.checked_add(step) {
                        cur_pos = next;
                        if cur_pos > 0 {
                            stops.push(TabStop::from_wpd(cur_pos, last_type));
                        }
                    } else {
                        break;
                    }
                }
            } else {
                last_type = ty;
                cur_pos = val;
                if val > 0 {
                    stops.push(TabStop::from_wpd(val, ty));
                }
            }
        }
        stops.sort_by_key(|s| s.pos_wpu);
        // Keep last-written alignment when WP 8.1 duplicates an exact position (e.g. TabAdd).
        let mut deduped: Vec<TabStop> = Vec::with_capacity(stops.len());
        for s in stops {
            if let Some(prev) = deduped.last_mut() {
                if prev.pos_wpu == s.pos_wpu {
                    // Prefer non-default alignment/leader over plain Left.
                    if (s.align != TabAlign::Left || s.dot_leader)
                        && (prev.align == TabAlign::Left && !prev.dot_leader)
                    {
                        *prev = s;
                    }
                    continue;
                }
            }
            deduped.push(s);
        }
        Some(TabSetDef {
            relative,
            origin_wpu,
            stops: deduped,
        })
    }

    /// Build a `0xE0` Tab / Indent / Alignment action code.
    pub fn tab_action_code(action: TabAction) -> Self {
        RawVariableFunction::new(0xE0, action.to_subgroup(), vec![0x00, 0x00, 0x00])
    }

    /// Decode a `0xE0` Tab / Indent / Alignment action code (live-verified subgroups).
    pub fn tab_action(&self) -> Option<TabAction> {
        if self.group != 0xE0 {
            return None;
        }
        TabAction::from_subgroup(self.subgroup)
    }

    /// Build a Decimal/Align Character (`0xD4 0x00`) variable function.
    pub fn decimal_align_char_code(ch: char) -> Self {
        Self::decimal_align_char_code_after(ch, '.')
    }

    /// The same with the character in force before.
    pub fn decimal_align_char_code_after(ch: char, before: char) -> Self {
        let code = |c: char| u16::try_from(u32::from(c)).unwrap_or(u16::MAX).to_le_bytes();
        let ([a, b], [c, d]) = (code(ch), code(before));
        RawVariableFunction::new(0xD4, 0x00, vec![0x00, 0x02, 0x00, a, b, c, d])
    }

    /// Decode Decimal/Align Character (`0xD4 0x00`).
    pub fn decimal_align_char(&self) -> Option<char> {
        if self.group != 0xD4 || self.subgroup != 0x00 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        if nd.len() >= 2 {
            let code = u16::from_le_bytes([nd[0], nd[1]]) as u32;
            char::from_u32(code)
        } else {
            None
        }
    }

    /// `[Undrln Space]` (`0xD4 0x02`) and `[Undrln Tab]` (`0xD4 0x03`): whether it is the one for
    /// tabs, and whether they are underlined from here on.
    pub fn underlines_gaps(&self) -> Option<(bool, bool)> {
        if self.group != 0xD4 || !matches!(self.subgroup, 0x02 | 0x03) {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        nd.first().map(|&on| (self.subgroup == 0x03, on != 0))
    }

    /// Build the code that says whether spaces, or with `tabs` tabs, are underlined, with the
    /// value in force before.
    pub fn underline_gaps_code(tabs: bool, on: bool, before: bool) -> Self {
        let body = vec![0x00, 0x01, 0x00, u8::from(on), u8::from(before)];
        RawVariableFunction::new(0xD4, if tabs { 0x03 } else { 0x02 }, body)
    }

    /// `[Thousands Sep]` (`0xD4 0x01`): the character between groups of three digits in numbers
    /// that tables calculate.
    pub fn thousands_separator(&self) -> Option<char> {
        if (self.group, self.subgroup) != (0xD4, 0x01) {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        let code = u16::from_le_bytes(nd.get(..2)?.try_into().ok()?);
        char::from_u32(code.into()).filter(|c| *c != '\0')
    }

    /// Build a Thousands Separator code, with the character in force before.
    pub fn thousands_separator_code(ch: char, before: char) -> Self {
        let code = |c: char| u16::try_from(u32::from(c)).unwrap_or(0x2C).to_le_bytes();
        let ([a, b], [c, d]) = (code(ch), code(before));
        RawVariableFunction::new(0xD4, 0x01, vec![0x00, 0x02, 0x00, a, b, c, d])
    }

    /// Build a Dot Leader specification (`0xD4 0x1E`) variable function.
    pub fn dot_leader_code(ch: char, spaces: u8) -> Self {
        let code = (ch as u32).min(u16::MAX as u32) as u16;
        let [c0, c1] = code.to_le_bytes();
        RawVariableFunction::new(
            0xD4,
            0x1E,
            vec![0x00, 0x03, 0x00, c0, c1, spaces, b'.', 0x00, 0x01],
        )
    }

    /// Decode Dot Leader specification (`0xD4 0x1E`) returning `(char, spaces)`.
    pub fn dot_leader_spec(&self) -> Option<(char, u8)> {
        if self.group != 0xD4 || self.subgroup != 0x1E {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        if nd.len() >= 3 {
            let ch = char::from_u32(u16::from_le_bytes([nd[0], nd[1]]) as u32)?;
            Some((ch, nd[2]))
        } else {
            None
        }
    }

    /// Build a Hyphenation On/Off (`0xD3 0x06`) variable function.
    pub fn hyphenation_code(enabled: bool) -> Self {
        let on = u8::from(enabled);
        let prev = u8::from(!enabled);
        RawVariableFunction::new(0xD3, 0x06, vec![0x00, 0x01, 0x00, on, prev])
    }

    /// Decode Hyphenation On/Off (`0xD3 0x06`).
    pub fn hyphenation_enabled(&self) -> Option<bool> {
        if self.group != 0xD3 || self.subgroup != 0x06 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        nd.first().map(|&v| v != 0)
    }

    /// Build Left H-Zone (`0xD3 0x02`) stored in 1/256ths of page width (verified `12% -> 0x1F`).
    pub fn hzone_left_code(pct: u8) -> Self {
        let val = (((pct.min(100) as u32) * 256 + 50) / 100).min(255) as u8;
        RawVariableFunction::new(0xD3, 0x02, vec![0x00, 0x01, 0x00, val, 0x19])
    }

    /// Decode Left H-Zone (`0xD3 0x02`) as an integer percentage (`0..=100`).
    pub fn hzone_left_pct(&self) -> Option<u8> {
        if self.group != 0xD3 || self.subgroup != 0x02 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        nd.first()
            .map(|&v| (((v as u32) * 100 + 128) / 256).min(100) as u8)
    }

    /// Build Right H-Zone (`0xD3 0x03`) stored in 1/256ths of page width (verified `5% -> 0x0D`).
    pub fn hzone_right_code(pct: u8) -> Self {
        let val = (((pct.min(100) as u32) * 256 + 50) / 100).min(255) as u8;
        RawVariableFunction::new(0xD3, 0x03, vec![0x00, 0x01, 0x00, val, 0x0A])
    }

    /// Right H-Zone (`0xD3 0x03`) as stored, in 1/256 of the line width.
    pub fn hzone_right_256(&self) -> Option<u8> {
        if (self.group, self.subgroup) != (0xD3, 0x03) {
            return None;
        }
        self.non_deletable_and_deletable()?.0.first().copied()
    }

    /// Two-letter code of the language from here on (`0xD4 0x1C`).
    pub fn language(&self) -> Option<[u8; 2]> {
        if (self.group, self.subgroup) != (0xD4, 0x1C) {
            return None;
        }
        match *self.non_deletable_and_deletable()?.0 {
            [a, b, ..] => Some([a, b]),
            _ => None,
        }
    }

    /// Whether the writing tools are off from here on (`0xD4 0x2D`).
    pub fn writing_tools_off(&self) -> Option<bool> {
        if (self.group, self.subgroup) != (0xD4, 0x2D) {
            return None;
        }
        self.non_deletable_and_deletable()?.0.first().map(|b| *b != 0)
    }

    /// Decode Letter and Word Spacing (`0xD4 0x23`): widths in percent of the normal ones.
    pub fn letter_word_spacing(&self) -> Option<(u16, u16)> {
        if (self.group, self.subgroup) != (0xD4, 0x23) {
            return None;
        }
        match *self.non_deletable_and_deletable()?.0 {
            [a, b, c, d, ..] => Some((u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]))),
            _ => None,
        }
    }

    /// Decode Force Page (`0xD3 0x13`).
    pub fn force_page(&self) -> Option<ForcedPage> {
        if (self.group, self.subgroup) != (0xD3, 0x13) {
            return None;
        }
        Some(match self.non_deletable_and_deletable()?.0.first()? {
            0 => ForcedPage::Even,
            1 => ForcedPage::Odd,
            _ => ForcedPage::New,
        })
    }

    /// Decode Line Height (`0xD3 0x00`) in WPU; 0 = automatic.
    pub fn fixed_line_height(&self) -> Option<i32> {
        if (self.group, self.subgroup) != (0xD3, 0x00) {
            return None;
        }
        match *self.non_deletable_and_deletable()?.0 {
            [a, b, ..] => Some(i32::from(u16::from_le_bytes([a, b]))),
            _ => None,
        }
    }

    /// Decode a Binding Offset (`0xD1 0x0F`): the edge (0 left, 1 right, 2 top, 3 bottom) and its width.
    pub fn binding_offset(&self) -> Option<(u8, i32)> {
        if (self.group, self.subgroup) != (0xD1, 0x0F) {
            return None;
        }
        match *self.non_deletable_and_deletable()?.0 {
            [edge, lo, hi, ..] => Some((edge, i32::from(u16::from_le_bytes([lo, hi])))),
            _ => None,
        }
    }

    /// Decode Right H-Zone (`0xD3 0x03`) as an integer percentage (`0..=100`).
    pub fn hzone_right_pct(&self) -> Option<u8> {
        if self.group != 0xD3 || self.subgroup != 0x03 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        nd.first()
            .map(|&v| (((v as u32) * 100 + 128) / 256).min(100) as u8)
    }

    /// Build Widow/Orphan On/Off (`0xD1 0x06`, verified live in `p_tags3.wpd`).
    pub fn widow_orphan_code(enabled: bool) -> Self {
        let on = u8::from(enabled);
        let prev = u8::from(!enabled);
        RawVariableFunction::new(0xD1, 0x06, vec![0x00, 0x01, 0x00, on, prev])
    }

    /// Decode Widow/Orphan On/Off (`0xD1 0x06`).
    pub fn widow_orphan(&self) -> Option<bool> {
        if self.group != 0xD1 || self.subgroup != 0x06 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        nd.first().map(|&v| v != 0)
    }

    /// Build Center Current Page (`0xD1 0x04`) or Center Pages (`0xD1 0x05`) variable function.
    pub fn center_page_code(mode: CenterPageMode) -> Self {
        let (sg, on) = match mode {
            CenterPageMode::CurrentOn => (0x04, 1u8),
            CenterPageMode::CurrentOff => (0x04, 0u8),
            CenterPageMode::PagesOn => (0x05, 1u8),
            CenterPageMode::PagesOff => (0x05, 0u8),
        };
        let prev = u8::from(on == 0);
        RawVariableFunction::new(0xD1, sg, vec![0x00, 0x01, 0x00, on, prev])
    }

    /// Decode Center Current Page (`0xD1 0x04`) / Center Pages (`0xD1 0x05`).
    pub fn center_page_mode(&self) -> Option<CenterPageMode> {
        if self.group != 0xD1 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        let on = nd.first().copied()? != 0;
        match (self.subgroup, on) {
            (0x04, true) => Some(CenterPageMode::CurrentOn),
            (0x04, false) => Some(CenterPageMode::CurrentOff),
            (0x05, true) => Some(CenterPageMode::PagesOn),
            (0x05, false) => Some(CenterPageMode::PagesOff),
            _ => None,
        }
    }

    /// Build Conditional End of Page (`0xD4 0x1F`, verified live in `p_hyph3.wpd`).
    pub fn cond_eop_code(lines: u8) -> Self {
        RawVariableFunction::new(0xD4, 0x1F, vec![0x00, 0x01, 0x00, lines.max(1)])
    }

    /// Decode Conditional End of Page (`0xD4 0x1F`).
    pub fn cond_eop_lines(&self) -> Option<u8> {
        if self.group != 0xD4 || self.subgroup != 0x1F {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        nd.first().copied().filter(|&n| n > 0)
    }

    /// Build Block Protect On (`0xD4 0x26`) or Off (`0xD4 0x27`) (verified live in `p_tags3.wpd`).
    pub fn block_protect_code(on: bool) -> Self {
        if on {
            RawVariableFunction::new(0xD4, 0x26, vec![0x01, 0x02, 0x00, 0xE0, 0x00])
        } else {
            RawVariableFunction::new(
                0xD4,
                0x27,
                vec![
                    0x01, 0x02, 0x00, 0xE0, 0x00, 0x03, 0x90, 0x05, 0xE8, 0x00, 0x00, 0x00,
                ],
            )
        }
    }

    /// Decode Block Protect On (`Some(true)`) / Off (`Some(false)`) (`0xD4 0x26`/`0x27`).
    pub fn block_protect(&self) -> Option<bool> {
        if self.group != 0xD4 {
            return None;
        }
        match self.subgroup {
            0x26 => Some(true),
            0x27 => Some(false),
            _ => None,
        }
    }

    /// Build Horizontal (`0xD4 0x04`) or Vertical (`0xD4 0x05`) Advance (all 6 modes live-verified).
    pub fn advance_code(kind: AdvanceKind, amount_wpu: i32) -> Self {
        let (sg, mode, raw_amt) = match kind {
            AdvanceKind::Left => (0x04, 0x00u8, -(amount_wpu.abs().min(i16::MAX as i32) as i16)),
            AdvanceKind::Right => (0x04, 0x00u8, amount_wpu.abs().min(i16::MAX as i32) as i16),
            AdvanceKind::FromLeftEdge => {
                (0x04, 0x01u8, amount_wpu.clamp(0, u16::MAX as i32) as i16)
            }
            AdvanceKind::Up => (0x05, 0x00u8, -(amount_wpu.abs().min(i16::MAX as i32) as i16)),
            AdvanceKind::Down => (0x05, 0x00u8, amount_wpu.abs().min(i16::MAX as i32) as i16),
            AdvanceKind::FromTopEdge => {
                (0x05, 0x01u8, amount_wpu.clamp(0, u16::MAX as i32) as i16)
            }
        };
        let [a0, a1] = raw_amt.to_le_bytes();
        RawVariableFunction::new(
            0xD4,
            sg,
            vec![
                0x00, 0x03, 0x00, mode, a0, a1, // non-deletable
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // deletable placeholder
            ],
        )
    }

    /// Decode Horizontal (`0xD4 0x04`) / Vertical (`0xD4 0x05`) Advance returning `(kind, magnitude_wpu)`.
    pub fn advance_spec(&self) -> Option<(AdvanceKind, i32)> {
        if self.group != 0xD4 || !matches!(self.subgroup, 0x04 | 0x05) {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        if nd.len() < 3 {
            return None;
        }
        // Bit 0: from the edge of the paper, or from where the text is. With 2, 3, 80, 82 and 83
        // WP 8.1 moved the text as with 0 and 1.
        match (self.subgroup, nd[0] & 1) {
            (0x04, 0x00) => {
                let s = i16::from_le_bytes([nd[1], nd[2]]) as i32;
                if s < 0 {
                    Some((AdvanceKind::Left, -s))
                } else {
                    Some((AdvanceKind::Right, s))
                }
            }
            (0x04, 0x01) => {
                let u = u16::from_le_bytes([nd[1], nd[2]]) as i32;
                Some((AdvanceKind::FromLeftEdge, u))
            }
            (0x05, 0x00) => {
                let s = i16::from_le_bytes([nd[1], nd[2]]) as i32;
                if s < 0 {
                    Some((AdvanceKind::Up, -s))
                } else {
                    Some((AdvanceKind::Down, s))
                }
            }
            (0x05, 0x01) => {
                let u = u16::from_le_bytes([nd[1], nd[2]]) as i32;
                Some((AdvanceKind::FromTopEdge, u))
            }
            _ => None,
        }
    }

    /// Build a Delay Codes (`0xD1 0x15`, `sz=17`) variable function referencing a `0x08` subdoc PID.
    pub fn delay_codes_code(pid: u16, pages_to_delay: u16) -> Self {
        let [p0, p1] = pid.to_le_bytes();
        // Deterministic instance tag (WP 8.1 stores an opaque 16-bit ID in bytes 0..2).
        let tag = pid.wrapping_mul(0x9E37) ^ pages_to_delay;
        let [t0, t1] = tag.to_le_bytes();
        let [d0, d1] = pages_to_delay.max(1).to_le_bytes();
        RawVariableFunction::new(
            0xD1,
            0x15,
            vec![0x80, 0x01, p0, p1, 0x04, 0x00, t0, t1, d0, d1],
        )
    }

    /// Decode a Delay Codes (`0xD1 0x15`) variable function.
    pub fn delay_codes_spec(&self) -> Option<DelayCodesSpec> {
        if self.group != 0xD1 || self.subgroup != 0x15 {
            return None;
        }
        let pid = self.prefix_ids().first().copied()?;
        let (nd, _) = self.non_deletable_and_deletable()?;
        if nd.len() < 4 {
            return None;
        }
        let pages_to_delay = u16::from_le_bytes([nd[2], nd[3]]).max(1);
        Some(DelayCodesSpec {
            subdoc_pid: pid,
            pages_to_delay,
        })
    }

    fn style_on_marker(subgroup: u8, flags: u8, pid: u16, hash: u16, tail: &[u8]) -> Self {
        let p = pid.to_le_bytes();
        let h = hash.to_le_bytes();
        // Match verified live WP 8.1 `s1`/`s2` framing:
        // `dd 04 10 00 82 01 0c 00 03 00 0c 7c ff 10 00 dd` (`non_del = [hash_lo, hash_hi, ...tail]`).
        let inner_len = (2 + tail.len()) as u16;
        let mut body = Vec::with_capacity(6 + 2 + tail.len());
        body.push(flags);
        body.push(0x01);
        body.extend_from_slice(&p);
        body.extend_from_slice(&inner_len.to_le_bytes());
        body.extend_from_slice(&h);
        body.extend_from_slice(tail);
        RawVariableFunction::new(0xDD, subgroup, body)
    }

    fn style_off_marker(subgroup: u8) -> Self {
        RawVariableFunction::new(0xDD, subgroup, vec![0x03, 0x00, 0x00, 0x00])
    }

    pub fn style_char_begin_on(pid: u16, hash: u16) -> Self {
        Self::style_on_marker(0x00, 0x82, pid, hash, &[0xFF])
    }
    pub fn style_char_begin_off() -> Self {
        Self::style_off_marker(0x01)
    }
    pub fn style_char_end_on(pid: u16, hash: u16) -> Self {
        // Live WP 8.1 (`xwp`) and corpus `2ad3c2e1ba7c_784533.wp` require 0xFF as the third
        // non-deletable byte in 0xDD 0x02 (`CharEndOn`); 0x00 causes WP 8.1 to ignore the closing
        // marker and leak character attributes onto subsequent text.
        Self::style_on_marker(0x02, 0x82, pid, hash, &[0xFF])
    }
    pub fn style_char_end_off() -> Self {
        Self::style_off_marker(0x03)
    }
    pub fn style_para_begin_on1(pid: u16, hash: u16) -> Self {
        Self::style_on_marker(0x04, 0x82, pid, hash, &[0xFF])
    }
    pub fn style_para_begin_off1() -> Self {
        Self::style_off_marker(0x05)
    }
    pub fn style_para_end_on(pid: u16, hash: u16) -> Self {
        let p = pid.to_le_bytes();
        let h = hash.to_le_bytes();
        RawVariableFunction::new(
            0xDD,
            0x08,
            vec![
                0x83, 0x01, p[0], p[1], 0x02, 0x00, h[0], h[1], 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00,
            ],
        )
    }
    pub fn style_para_end_off() -> Self {
        Self::style_off_marker(0x09)
    }
    /// Build Global On (`0xDD 0x0A`). `hash` is the one in the style packet: WP 8.1 finds the
    /// style by it and takes a wrong one for some other style. `sys_num` is `0xFF` for a style
    /// that the user made.
    pub fn style_open_on(pid: u16, hash: u16, sys_num: u8) -> Self {
        Self::style_on_marker(0x0A, 0x83, pid, hash, &[sys_num])
    }
    pub fn style_open_off() -> Self {
        Self::new(
            0xDD,
            0x0B, // WP 8.1 ends only its InitialStyle with 0x04.
            vec![0x03, 0x00, 0x00, 0x00],
        )
    }

    // ---- Phase 9 M2: Watermarks, Text Shading, Comments, Notes, Bookmarks, Hyperlinks, Outlines, Counters, Lists, Subdocs ----

    /// Decode a Watermark definition or discontinuation (`0xD6 0x04` A / `0xD6 0x05` B, live-verified `p_wmk2.wpd`).
    pub fn watermark_def(&self) -> Option<(WatermarkKind, HeaderFooterOccurrence, Option<u16>)> {
        if self.group != 0xD6 {
            return None;
        }
        let kind = WatermarkKind::from_wpd_subgroup(self.subgroup)?;
        let (nd, _) = self.non_deletable_and_deletable()?;
        let occ = HeaderFooterOccurrence::from_wpd_code(*nd.first()?)?;
        let pid = self.prefix_ids().first().copied().filter(|&p| p != 0);
        Some((kind, occ, pid))
    }

    /// Build a Watermark A/B definition or discontinuation (`0xD6 0x04/0x05`, 21 B matching live WP 8.1).
    pub fn watermark(
        kind: WatermarkKind,
        occurrence: HeaderFooterOccurrence,
        subdoc_pid: Option<u16>,
    ) -> Self {
        let pid = if occurrence == HeaderFooterOccurrence::Discontinue {
            0u16
        } else {
            subdoc_pid.unwrap_or(0)
        };
        let [p0, p1] = pid.to_le_bytes();
        let occ = occurrence.to_wpd_code();
        let tail = if occurrence == HeaderFooterOccurrence::Discontinue {
            [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]
        } else {
            [0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF]
        };
        let mut body = Vec::with_capacity(14);
        body.extend_from_slice(&[0x80, 0x01, p0, p1, 0x01, 0x00, occ]);
        body.extend_from_slice(&tail);
        RawVariableFunction::new(0xD6, kind.to_wpd_subgroup(), body)
    }

    /// Decode Text Shading percent (`0xD4 0x19`, live-verified `p_wmk2.wpd`: `0x19` = 25%).
    pub fn text_shading_pct(&self) -> Option<u8> {
        if self.group != 0xD4 || self.subgroup != 0x19 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        nd.first().copied().map(|v| v.min(100))
    }

    /// Build Text Shading percent (`0xD4 0x19`, 12 B matching live WP 8.1).
    pub fn text_shading(pct: u8) -> Self {
        RawVariableFunction::new(0xD4, 0x19, vec![0x00, 0x01, 0x00, pct.min(100), 0x64])
    }

    /// Decode Comment reference PID (`0xD4 0x1D`, live-verified `p_wmk2.wpd` referencing `0x1B` -> `0x08`).
    pub fn comment_pid(&self) -> Option<u16> {
        if self.group != 0xD4 || self.subgroup != 0x1D {
            return None;
        }
        self.prefix_ids().first().copied().filter(|&p| p != 0)
    }

    /// Build Comment marker (`0xD4 0x1D`, 27 B matching live WP 8.1 `p_wmk2.wpd`).
    pub fn comment_ref(pid: u16) -> Self {
        let [p0, p1] = pid.to_le_bytes();
        RawVariableFunction::new(
            0xD4,
            0x1D,
            vec![
                0x80, 0x01, p0, p1, 0x04, 0x00, 0x80, 0x00, 0x00, 0x00, 0x02, 0x00, 0xE0, 0x00,
                0xB0, 0x04, 0x78, 0x1E, 0xC0, 0x01,
            ],
        )
    }

    /// Decode Footnote On (`0xD7 0x00`) or Endnote On (`0xD7 0x02`) returning `(kind, subdoc_pid)`.
    pub fn note_on(&self) -> Option<(NoteKind, u16)> {
        if self.group != 0xD7 {
            return None;
        }
        let kind = match self.subgroup {
            0x00 => NoteKind::Footnote,
            0x02 => NoteKind::Endnote,
            _ => return None,
        };
        let pid = self.prefix_ids().first().copied().filter(|&p| p != 0)?;
        Some((kind, pid))
    }

    /// Decode Footnote Off (`0xD7 0x01`) or Endnote Off (`0xD7 0x03`).
    pub fn note_off(&self) -> Option<NoteKind> {
        if self.group != 0xD7 {
            return None;
        }
        match self.subgroup {
            0x01 => Some(NoteKind::Footnote),
            0x03 => Some(NoteKind::Endnote),
            _ => None,
        }
    }

    /// Build Footnote On (`0xD7 0x00`, 18 B) or Endnote On (`0xD7 0x02`, 13 B) matching live `p_ftn2.wpd`.
    pub fn note_on_code(kind: NoteKind, subdoc_pid: u16) -> Self {
        let [p0, p1] = subdoc_pid.to_le_bytes();
        match kind {
            NoteKind::Footnote => RawVariableFunction::new(
                0xD7,
                0x00,
                vec![0x83, 0x01, p0, p1, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
            ),
            NoteKind::Endnote => {
                RawVariableFunction::new(0xD7, 0x02, vec![0x83, 0x01, p0, p1, 0x00, 0x00])
            }
        }
    }

    /// Build Footnote Off (`0xD7 0x01`) or Endnote Off (`0xD7 0x03`) matching live `p_ftn2.wpd`.
    pub fn note_off_code(kind: NoteKind) -> Self {
        RawVariableFunction::new(
            0xD7,
            match kind {
                NoteKind::Footnote => 0x01,
                NoteKind::Endnote => 0x03,
            },
            vec![0x03, 0x00, 0x00],
        )
    }

    /// Build the Open Style On that WP 8.1 places inside a note reference
    /// (`0xDD 0x0A`, system style `0x10` Footnote / `0x11` Endnote Number in Document).
    ///
    /// Without it WP 8.1 inserts its own styled number next to ours and the reference reads "11".
    pub fn note_ref_style_on(kind: NoteKind, style_pid: u16) -> Self {
        let [p0, p1] = style_pid.to_le_bytes();
        let [h0, h1] = kind.ref_style_hash().to_le_bytes();
        RawVariableFunction::new(
            0xDD,
            0x0A,
            vec![
                0x83,
                0x01,
                p0,
                p1,
                0x03,
                0x00,
                h0,
                h1,
                kind.ref_style_number(),
            ],
        )
    }

    /// Build the Open Style Off closing [`Self::note_ref_style_on`].
    pub fn note_ref_style_off() -> Self {
        Self::style_off_marker(0x0B)
    }

    /// Returns `true` for Endnote Placement On (`0xD3 0x14`).
    pub fn is_endnote_placement(&self) -> bool {
        self.group == 0xD3 && self.subgroup == 0x14
    }

    /// Returns `true` for Endnote Placement Off (`0xD3 0x15`).
    pub fn is_endnote_placement_off(&self) -> bool {
        self.group == 0xD3 && self.subgroup == 0x15
    }

    /// Build Endnote Placement On (`0xD3 0x14`, 22 B matching live `p_ftn2.wpd`). Whether the numbers restart is not
    /// in it: WP writes a code that sets the number behind it.
    pub fn endnote_placement_on() -> Self {
        RawVariableFunction::new(
            0xD3,
            0x14,
            vec![
                0x03, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xE0, 0x00, 0x00, 0x00, 0xC0, 0x01, 0xE0,
                0x00,
            ],
        )
    }

    /// Build Endnote Placement Off (`0xD3 0x15`, 14 B matching live `p_ftn2.wpd`).
    pub fn endnote_placement_off() -> Self {
        RawVariableFunction::new(0xD3, 0x15, vec![0x03, 0x00, 0x00, 0x20, 0x06, 0x00, 0x07])
    }

    /// Decode Footnote (`0xD8 0x07`) or Endnote (`0xD8 0x08`) Set Number. `0xD8 0x03` and `0x04`
    /// set secondary page and chapter numbers.
    pub fn note_set_number(&self) -> Option<(NoteKind, u32)> {
        if self.group != 0xD8 {
            return None;
        }
        let kind = match self.subgroup {
            0x07 => NoteKind::Footnote,
            0x08 => NoteKind::Endnote,
            _ => return None,
        };
        let (nd, _) = self.non_deletable_and_deletable()?;
        if nd.len() >= 4 && nd[0] == 0x01 && nd[1] == 0x00 {
            let val = u16::from_le_bytes([nd[2], nd[3]]) as u32;
            (val > 0).then_some((kind, val))
        } else {
            None
        }
    }

    /// Build Footnote (`0xD8 0x07`) or Endnote (`0xD8 0x08`) Set Number.
    pub fn note_set_number_code(kind: NoteKind, val: u16) -> Self {
        let [lo, hi] = val.max(1).to_le_bytes();
        Self::new(
            0xD8,
            match kind {
                NoteKind::Footnote => 0x07,
                NoteKind::Endnote => 0x08,
            },
            vec![0x00, 0x04, 0x00, 0x01, 0x00, lo, hi],
        )
    }

    /// Decode Footnote (`0xD9 0x07`) or Endnote (`0xD9 0x08`) Numbering Method.
    pub fn note_method(&self) -> Option<(NoteKind, PageNumberMethod)> {
        if self.group != 0xD9 {
            return None;
        }
        let kind = match self.subgroup {
            0x07 => NoteKind::Footnote,
            0x08 => NoteKind::Endnote,
            _ => return None,
        };
        let (nd, _) = self.non_deletable_and_deletable()?;
        if nd.len() >= 2 && nd[0] == 0x00 {
            Some((kind, PageNumberMethod::from_wpd_code(nd[1])?))
        } else {
            None
        }
    }

    /// Like `note_method`, also with the method `0x05`: characters of the user's choice, stored as
    /// a list of WP characters that ends with 0.
    pub fn note_numbering(&self) -> Option<(NoteKind, NoteNumbering)> {
        if let Some((kind, method)) = self.note_method() {
            return Some((kind, method.into()));
        }
        let kind = match (self.group, self.subgroup) {
            (0xD9, 0x07) => NoteKind::Footnote,
            (0xD9, 0x08) => NoteKind::Endnote,
            _ => return None,
        };
        let (nd, _) = self.non_deletable_and_deletable()?;
        let [0x00, 0x05, list @ ..] = nd else { return None };
        let chars = list
            .chunks_exact(2)
            .take_while(|c| c != &[0, 0])
            .filter_map(|c| match c {
                [ascii, 0] => Some(char::from(*ascii)),
                [number, set] => crate::wp_charsets::wp_extended_char_to_unicode(*set, *number),
                _ => None,
            });
        NoteNumbering::characters(chars).map(|n| (kind, n))
    }

    /// Build a Footnote or Endnote Numbering Method for [`NoteNumbering`].
    pub fn note_numbering_code(kind: NoteKind, numbering: NoteNumbering) -> Self {
        let mut code = match numbering {
            NoteNumbering::Method(method) => return Self::note_method_code(kind, method),
            NoteNumbering::Characters(_) => Self::note_method_code(kind, PageNumberMethod::Arabic),
        };
        let mut list = vec![0x00, 0x05];
        for c in numbering.chars() {
            list.extend(match c {
                ' '..='~' => [c as u8, 0],
                _ => match crate::wp_charsets::unicode_to_wp_extended_char(c) {
                    Some((set, number)) => [number, set],
                    None => continue,
                },
            });
        }
        list.extend([0, 0]);
        code.body = vec![0x00];
        code.body.extend((list.len() as u16).to_le_bytes());
        code.body.extend(list);
        code
    }

    /// Build Footnote (`0xD9 0x07`) or Endnote (`0xD9 0x08`) Numbering Method.
    pub fn note_method_code(kind: NoteKind, method: PageNumberMethod) -> Self {
        Self::new(
            0xD9,
            match kind {
                NoteKind::Footnote => 0x07,
                NoteKind::Endnote => 0x08,
            },
            vec![0x00, 0x02, 0x00, 0x00, method.to_wpd_code()],
        )
    }

    /// Build the native codes for `opts`; `line_pid` is the separator's `0x42` line style packet.
    pub fn footnote_options_codes(opts: FootnoteOptions, line_pid: u16) -> [Self; 3] {
        let word = |v: i32| (v.clamp(0, i32::from(u16::MAX)) as u16).to_le_bytes();
        let [w0, w1] = word(opts.separator_width_wpu);
        let [p0, p1] = line_pid.to_le_bytes();
        let [a0, a1] = word(opts.space_above_separator_wpu);
        let [b0, b1] = word(opts.space_below_separator_wpu);
        [
            RawVariableFunction::new(
                0xD1,
                0x0E,
                // Space above and below, line at the left margin.
                vec![
                    0x80, 0x01, p0, p1, 0x09, 0x00, a0, a1, b0, b1, 0x00, w0, w1, 0x00, 0x00,
                ],
            ),
            Self::from_nd(0xD1, 0x07, &word(opts.space_between_notes_wpu)),
            Self::from_nd(0xD1, 0x0B, &[u8::from(opts.restart_each_page)]),
        ]
    }

    /// Decode Bookmark / QuickMark packet PID (`0xD4 0x25`, live-verified `p_bmk.wpd`).
    pub fn bookmark_pid(&self) -> Option<u16> {
        if self.group != 0xD4 || self.subgroup != 0x25 {
            return None;
        }
        self.prefix_ids().first().copied().filter(|&p| p != 0)
    }

    /// Build Bookmark / QuickMark marker (`0xD4 0x25`, 13 B matching live `p_bmk.wpd`).
    pub fn bookmark_ref(pid: u16) -> Self {
        let [p0, p1] = pid.to_le_bytes();
        RawVariableFunction::new(0xD4, 0x25, vec![0x80, 0x01, p0, p1, 0x00, 0x00])
    }

    /// The code at the start or the end of a bookmark around text. Both name the same packet. Live WP 8.1 writes
    /// four more bytes at the end, which differ from document to document; it takes zeros.
    pub fn bookmark_around(pid: u16, end: bool) -> Self {
        let [p0, p1] = pid.to_le_bytes();
        let mut body = vec![if end { 0x86 } else { 0x87 }, 0x01, p0, p1, 0x00, 0x00];
        if end {
            body.extend([0; 4]);
        }
        RawVariableFunction::new(0xD4, 0x25, body)
    }

    /// For a bookmark around text, whether this is the code at its end.
    pub fn bookmark_end(&self) -> Option<bool> {
        self.bookmark_pid()?;
        match self.body.first()? & 7 {
            7 => Some(false),
            6 => Some(true),
            _ => None,
        }
    }

    /// Build Outline Define (`0xD3 0x0E`), referencing a `0x31` Outline Style packet.
    ///
    /// WP repeats the flag byte of the packet; its paragraph styles too.
    pub fn outline_define_code(pid: u16, style: &crate::outline::OutlineStylePacket) -> Self {
        let mut body = vec![0x80, 0x09];
        body.extend_from_slice(&pid.to_le_bytes());
        for style in style.styles {
            body.extend_from_slice(&style.to_le_bytes());
        }
        body.extend_from_slice(&[0x0B, 0x00]);
        body.extend_from_slice(&style.hash.to_le_bytes());
        body.extend_from_slice(&style.methods);
        body.push(style.flags);
        RawVariableFunction::new(0xD3, 0x0E, body)
    }

    /// Decode Outline Define (`0xD3 0x0E`) as `(packet PID, per-level numbering-method bytes)`.
    pub fn outline_define(&self) -> Option<(Option<u16>, [u8; 8])> {
        if self.group != 0xD3 || self.subgroup != 0x0E {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        let methods = nd.get(2..10)?.try_into().ok()?;
        Some((self.prefix_ids().first().copied().filter(|&p| p != 0), methods))
    }

    /// Codes that start a new outline: its definition, then a reset of the running numbers
    /// (WP 8.1 keeps counting across definitions unless told otherwise).
    pub fn outline_start_codes(pid: u16, style: &crate::outline::OutlineStylePacket) -> [Self; 2] {
        [
            Self::outline_define_code(pid, style),
            Self::para_number_set_code(&[0; 8]),
        ]
    }

    /// The codes that start a paragraph in `style`: `DD 04`, first part, `DD 05`, `DD 06`, second
    /// part, `DD 07`. Both pairs are written even when a part is empty, as WP 8.1 does: without
    /// `DD 06`/`DD 07` it hangs when a table with a single-line row that cuts text off follows.
    pub fn para_style_on_tokens(style: &crate::wpd::StyleDefinition) -> Vec<Token> {
        let mut out = vec![Token::RawVariable(Self::style_para_begin_on1(style.pid, style.hash))];
        out.extend_from_slice(&style.on_part1);
        out.push(Token::RawVariable(Self::style_para_begin_off1()));
        out.extend(Self::para_style_second_codes(style.pid, style.hash, &style.on_part2));
        out
    }

    /// The codes that end a paragraph in `style`: `DD 08`, both end parts, `DD 09`.
    pub(crate) fn para_style_off_tokens(style: &crate::wpd::StyleDefinition) -> Vec<Token> {
        let mut out = vec![Token::RawVariable(Self::style_para_end_on(style.pid, style.hash))];
        out.extend(style.off_part1.iter().chain(&style.off_part2).cloned());
        out.push(Token::RawVariable(Self::style_para_end_off()));
        out
    }

    /// The second pair of the start codes of a paragraph style (`0xDD 0x06`, `0x07`) around `codes`.
    pub(crate) fn para_style_second_codes(pid: u16, hash: u16, codes: &[Token]) -> Vec<Token> {
        let mut out = vec![Token::RawVariable(Self::style_on_marker(0x06, 0x82, pid, hash, &[]))];
        out.extend_from_slice(codes);
        out.push(Token::RawVariable(Self::style_off_marker(0x07)));
        out
    }

    /// Style packet and hash in a start code of a style.
    pub(crate) fn style_pid_and_hash(&self) -> Option<(u16, u16)> {
        let pid = *self.prefix_ids().first()?;
        let (non_del, _) = self.non_deletable_and_deletable()?;
        Some((pid, u16::from_le_bytes(non_del.get(..2)?.try_into().ok()?)))
    }

    /// Build Counter Display (`0xDA 0x00` .. cached number .. `0xDA 0x01`).
    pub fn counter_display_tokens(pid: u16, level: u8, cached: &str) -> Vec<Token> {
        let mut out = vec![Token::RawVariable(Self::counter_code(
            pid,
            &CounterCode::Display(level),
        ))];
        out.extend(cached.chars().map(Token::Char));
        out.push(Token::RawVariable(Self::counter_display_off_code()));
        out
    }

    /// Build Paragraph Number Set (`0xD8 0x06`) with the last number already used at each level.
    pub fn para_number_set_code(values: &[u16; 8]) -> Self {
        let mut nd = vec![8, 0];
        nd.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        Self::from_nd(0xD8, 0x06, &nd)
    }

    /// Decode Paragraph Number Set (`0xD8 0x06`) as `(0-based first level, values)`.
    pub fn para_number_set(&self) -> Option<(usize, Vec<u16>)> {
        if self.group != 0xD8 || self.subgroup != 0x06 {
            return None;
        }
        self.level_values()
    }

    /// `[count: u8, first level: u8, value: u16 * count]` payload of multi-level Set codes.
    fn level_values(&self) -> Option<(usize, Vec<u16>)> {
        let (nd, _) = self.non_deletable_and_deletable()?;
        let count = usize::from(*nd.first()?);
        let vals = nd.get(2..2 + count * 2)?;
        let vals = vals.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
        Some((usize::from(nd[1]), vals.collect()))
    }

    /// Build Paragraph Number On (`0xD4 0x32`) for 1-based `level` of the outline `hash`.
    pub fn outline_item_on_code(level: u8, hash: u16) -> Self {
        let [h0, h1] = hash.to_le_bytes();
        RawVariableFunction::new(
            0xD4,
            0x32,
            vec![0x03, 0x04, 0x00, h0, h1, level.clamp(1, 8) - 1, 0x01],
        )
    }

    /// Decode Paragraph Number On (`0xD4 0x32`), returning its 1-based level.
    pub fn outline_item_on(&self) -> Option<u8> {
        if self.group != 0xD4 || self.subgroup != 0x32 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        Some(nd.get(2)?.min(&7) + 1)
    }

    /// The number of the outline definition that an item (`0xD4 0x32`) was made with.
    pub(crate) fn outline_item_hash(&self) -> Option<u16> {
        self.outline_item_on()?;
        let (nd, _) = self.non_deletable_and_deletable()?;
        Some(u16::from_le_bytes([*nd.first()?, *nd.get(1)?]))
    }

    /// Build Paragraph Number Off (`0xD4 0x33`).
    pub fn outline_item_off_code() -> Self {
        RawVariableFunction::new(0xD4, 0x33, vec![0x03, 0x00, 0x00])
    }

    pub fn is_outline_item_off(&self) -> bool {
        self.group == 0xD4 && self.subgroup == 0x33
    }

    /// Build Paragraph Number Display On (`0xDA 0x0C`) for 1-based `level`.
    pub fn para_number_display_on_code(level: u8) -> Self {
        RawVariableFunction::new(0xDA, 0x0C, vec![0x03, 0x01, 0x00, level.clamp(1, 8) - 1])
    }

    /// Decode Paragraph Number Display On (`0xDA 0x0C`), returning its 1-based level.
    pub fn para_number_display_on(&self) -> Option<u8> {
        if self.group != 0xDA || self.subgroup != 0x0C {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        Some(nd.first()?.min(&7) + 1)
    }

    /// Build Paragraph Number Display Off (`0xDA 0x0D`).
    pub fn para_number_display_off_code() -> Self {
        RawVariableFunction::new(0xDA, 0x0D, vec![0x03, 0x00, 0x00])
    }

    pub fn is_para_number_display_off(&self) -> bool {
        self.group == 0xDA && self.subgroup == 0x0D
    }

    /// Build a Counter code (`0xD8`/`0xDB`/`0xDC`/`0xDA` subgroup `0x00`) for the counter
    /// defined by the `0x11` packet `pid`.
    pub fn counter_code(pid: u16, op: &CounterCode) -> Self {
        let level_nd = |level: u8| vec![level.clamp(1, 5) - 1];
        let (group, flags, nd) = match op {
            CounterCode::Set(first, values) => {
                let mut nd = vec![values.len().min(5) as u8, *first as u8];
                nd.extend(values.iter().take(5).flat_map(|v| v.to_le_bytes()));
                (0xD8, 0x80, nd)
            }
            CounterCode::Methods(first, methods) => {
                let mut nd = vec![*first as u8];
                nd.extend(methods.iter().take(5).map(|m| m.to_wpd_code()));
                (0xD9, 0x80, nd)
            }
            CounterCode::Increase(level) => (0xDB, 0x80, level_nd(*level)),
            CounterCode::Decrease(level) => (0xDC, 0x80, level_nd(*level)),
            CounterCode::Display(level) => (0xDA, 0x83, level_nd(*level)),
        };
        let [p0, p1] = pid.to_le_bytes();
        let mut body = vec![flags, 0x01, p0, p1, nd.len() as u8, 0x00];
        body.extend_from_slice(&nd);
        if group == 0xD9 {
            body.extend_from_slice(&[5, 0, 0, 0, 0, 0]); // the methods before, which WP fills in
        }
        RawVariableFunction::new(group, 0x00, body)
    }

    /// Decode a Counter code, returning the `0x11` packet PID and the operation.
    pub fn counter_op(&self) -> Option<(u16, CounterCode)> {
        if self.subgroup != 0x00 || !matches!(self.group, 0xD8..=0xDC) {
            return None;
        }
        let pid = self.prefix_ids().first().copied().filter(|&p| p != 0)?;
        let op = if self.group == 0xD8 {
            let (first, values) = self.level_values()?;
            CounterCode::Set(first, values)
        } else if self.group == 0xD9 {
            let nd = self.non_deletable_and_deletable()?.0;
            let (first, methods) = nd.split_first()?;
            CounterCode::Methods(usize::from(*first), methods.iter().map(|m| PageNumberMethod::from_wpd_code(*m).unwrap_or_default()).collect())
        } else {
            let level = self.non_deletable_and_deletable()?.0.first()?.min(&4) + 1;
            match self.group {
                0xDA => CounterCode::Display(level),
                0xDB => CounterCode::Increase(level),
                _ => CounterCode::Decrease(level),
            }
        };
        Some((pid, op))
    }

    /// Build Counter Display End (`0xDA 0x01`).
    pub fn counter_display_off_code() -> Self {
        RawVariableFunction::new(0xDA, 0x01, vec![0x03, 0x00, 0x00])
    }

    pub fn is_counter_display_off(&self) -> bool {
        self.group == 0xDA && self.subgroup == 0x01
    }

    // ---- Graphics Boxes, Table Pro & Floating Cells (Phase 9 M3, collision-free 0xDB 0x80..=0x86) ----

    /// Build a Graphics Box (`0xDB 0x80`, `flags = 0x80`, PIDs `[content_pid, caption_pid]`).
    pub fn graphics_box_code(def: &GraphicsBoxDef, content_pid: u16, caption_pid: u16) -> Self {
        let json = serde_json::to_vec(def).unwrap_or_default();
        let len = json.len().min(u16::MAX as usize);
        let [nl0, nl1] = (len as u16).to_le_bytes();
        let [p0, p1] = content_pid.to_le_bytes();
        let [c0, c1] = caption_pid.to_le_bytes();
        let mut body = Vec::with_capacity(8 + len);
        body.extend_from_slice(&[0x80, 0x02, p0, p1, c0, c1, nl0, nl1]);
        body.extend_from_slice(&json[..len]);
        RawVariableFunction::new(0xDB, 0x80, body)
    }

    /// Decode a Graphics Box (`0xDB 0x80`) returning `(def, content_pid, caption_pid)`.
    pub fn graphics_box_full(&self) -> Option<(GraphicsBoxDef, u16, u16)> {
        if self.group != 0xDB || self.subgroup != 0x80 {
            return None;
        }
        let pids = self.prefix_ids();
        let content_pid = pids.first().copied().unwrap_or(0);
        let caption_pid = pids.get(1).copied().unwrap_or(0);
        let (nd, _) = self.non_deletable_and_deletable()?;
        let def: GraphicsBoxDef = serde_json::from_slice(nd).ok()?;
        Some((def.clamp_geometry(), content_pid, caption_pid))
    }

    pub fn graphics_box_def(&self) -> Option<GraphicsBoxDef> {
        self.graphics_box_full().map(|(d, _, _)| d)
    }

    /// Build Table Pro metadata (`0xDB 0x82`) placed immediately before `0xD4 0x2A`.
    pub fn table_pro_meta_code(meta: &TableProMeta) -> Self {
        let json = serde_json::to_vec(meta).unwrap_or_default();
        Self::from_nd(0xDB, 0x82, &json)
    }

    pub fn table_pro_meta(&self) -> Option<TableProMeta> {
        if self.group != 0xDB || self.subgroup != 0x82 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        serde_json::from_slice(nd).ok()
    }

    /// Build Table Row metadata (`0xDB 0x83`) placed inside the row's first cell right after `0xD0 0x0B`.
    pub fn table_row_meta_code(meta: &TableRowMeta) -> Self {
        let json = serde_json::to_vec(meta).unwrap_or_default();
        Self::from_nd(0xDB, 0x83, &json)
    }

    pub fn table_row_meta(&self) -> Option<TableRowMeta> {
        if self.group != 0xDB || self.subgroup != 0x83 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        serde_json::from_slice(nd).ok()
    }

    /// Build Table Cell Style / Formula metadata (`0xDB 0x84`) placed inside a cell right after `0xD0 0x0A/0B`.
    pub fn table_cell_style_code(style: &TableCellStyle) -> Self {
        let json = serde_json::to_vec(style).unwrap_or_default();
        Self::from_nd(0xDB, 0x84, &json)
    }

    pub fn table_cell_style(&self) -> Option<TableCellStyle> {
        if self.group != 0xDB || self.subgroup != 0x84 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        serde_json::from_slice(nd).ok()
    }

    /// Build Floating Cell Begin (`0xDB 0x85`).
    pub fn floating_cell_begin_code(def: &FloatingCellDef) -> Self {
        let json = serde_json::to_vec(def).unwrap_or_default();
        Self::from_nd(0xDB, 0x85, &json)
    }

    pub fn floating_cell_begin(&self) -> Option<FloatingCellDef> {
        if self.group != 0xDB || self.subgroup != 0x85 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        serde_json::from_slice(nd).ok()
    }

    /// Build Floating Cell End (`0xDB 0x86`).
    pub fn floating_cell_end_code() -> Self {
        Self::from_nd(0xDB, 0x86, &[])
    }

    pub fn is_floating_cell_end(&self) -> bool {
        self.group == 0xDB && self.subgroup == 0x86
    }

    pub(crate) fn from_nd(group: u8, subgroup: u8, nd: &[u8]) -> Self {
        let len = (nd.len().min(u16::MAX as usize)) as u16;
        let [l0, l1] = len.to_le_bytes();
        let mut body = Vec::with_capacity(3 + nd.len());
        body.push(0x00);
        body.push(l0);
        body.push(l1);
        body.extend_from_slice(&nd[..len as usize]);
        RawVariableFunction::new(group, subgroup, body)
    }
}

/// WordPerfect Watermark slot (`0xD6 0x04` A / `0xD6 0x05` B, live-verified `p_wmk2.wpd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatermarkKind {
    WatermarkA,
    WatermarkB,
}

impl WatermarkKind {
    pub fn from_wpd_subgroup(sub: u8) -> Option<Self> {
        match sub {
            0x04 => Some(Self::WatermarkA),
            0x05 => Some(Self::WatermarkB),
            _ => None,
        }
    }

    pub fn to_wpd_subgroup(self) -> u8 {
        match self {
            Self::WatermarkA => 0x04,
            Self::WatermarkB => 0x05,
        }
    }

    pub fn reveal_name(self) -> &'static str {
        match self {
            Self::WatermarkA => "Watermark A",
            Self::WatermarkB => "Watermark B",
        }
    }

    pub fn suppress_bit(self) -> u8 {
        match self {
            Self::WatermarkA => SUPPRESS_WATERMARK_A,
            Self::WatermarkB => SUPPRESS_WATERMARK_B,
        }
    }
}

/// WordPerfect Note kind (`0xD7 0x00/0x01` Footnote, `0xD7 0x02/0x03` Endnote).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    Footnote,
    Endnote,
}

impl NoteKind {
    pub fn reveal_name(self) -> &'static str {
        match self {
            Self::Footnote => "Footnote",
            Self::Endnote => "Endnote",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Footnote => "Ftn",
            Self::Endnote => "End",
        }
    }

    /// WP 8.1 system style number of the reference number in the text.
    pub fn ref_style_number(self) -> u8 {
        match self {
            Self::Footnote => 0x10,
            Self::Endnote => 0x11,
        }
    }

    /// WP 8.1 hash of that system style.
    pub fn ref_style_hash(self) -> u16 {
        match self {
            Self::Footnote => 0xC325,
            Self::Endnote => 0xD326,
        }
    }

    pub fn inline_number(self) -> InlineNumberKind {
        match self {
            Self::Footnote => InlineNumberKind::FootnoteNumber,
            Self::Endnote => InlineNumberKind::EndnoteNumber,
        }
    }
}

/// `0xD3 0x0E` / `0x31` flag byte of an outline whose items are plain paragraph numbers.
pub const OUTLINE_FLAGS_PLAIN_NUMBERS: u8 = 0x27;

/// Operation carried by a native Counter code. Levels are 1-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CounterCode {
    /// 0-based first level and new values for it and the following levels.
    Set(usize, Vec<u16>),
    Increase(u8),
    Decrease(u8),
    Display(u8),
    /// 0-based first level and new numbering methods for it and the following levels (`0xD9 0x00`).
    Methods(usize, Vec<PageNumberMethod>),
}

impl CounterCode {
    /// Set the first `levels` levels, clamped to WP's 16-bit counter range.
    pub fn set(levels: u8, values: &[u32; 5]) -> Self {
        let n = usize::from(levels.clamp(1, 5));
        Self::Set(0, values[..n].iter().map(|&v| v.min(u32::from(u16::MAX)) as u16).collect())
    }

    pub fn label(&self) -> String {
        match self {
            Self::Set(..) => "Count Set".to_string(),
            Self::Increase(l) => format!("Count Inc:L{l}"),
            Self::Decrease(l) => format!("Count Dec:L{l}"),
            Self::Display(l) => format!("Count Disp:L{l}"),
            Self::Methods(..) => "Count Meth".to_string(),
        }
    }
}

/// Footnote formatting & numbering options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FootnoteOptions {
    pub restart_each_page: bool,
    pub separator_width_wpu: i32,
    pub space_between_notes_wpu: i32,
    pub space_above_separator_wpu: i32,
    pub space_below_separator_wpu: i32,
    /// Line style packet of the separator: `None` is WP's single line, `Some(0)` no line.
    #[serde(default)]
    pub separator_style: Option<u16>,
    #[serde(default)]
    pub separator_place: crate::note_options::SeparatorPlace,
    /// Notes stand right below the text and not at the foot of the page.
    #[serde(default)]
    pub below_text: bool,
    #[serde(default)]
    pub continued_message: bool,
    /// At least this much of a note that goes on to the next page stays on the first.
    #[serde(default = "crate::note_options::default_keep_together")]
    pub keep_together_wpu: i32,
    /// Space between endnotes, and how much of one to keep together.
    #[serde(default = "crate::note_options::default_endnote_space")]
    pub endnote_space_wpu: i32,
    #[serde(default = "crate::note_options::default_keep_together")]
    pub endnote_keep_wpu: i32,
}

impl Default for FootnoteOptions {
    fn default() -> Self {
        Self {
            restart_each_page: false,
            separator_width_wpu: 2400, // 2.0" WP 8.1 default footnote separator line
            space_between_notes_wpu: 200,
            space_above_separator_wpu: 192,
            space_below_separator_wpu: 192,
            separator_style: None,
            separator_place: crate::note_options::SeparatorPlace::Left,
            below_text: false,
            continued_message: false,
            keep_together_wpu: crate::note_options::default_keep_together(),
            endnote_space_wpu: crate::note_options::default_endnote_space(),
            endnote_keep_wpu: crate::note_options::default_keep_together(),
        }
    }
}

/// Target of a hypertext link (`0xD4 0x34`): a document or URL, a bookmark in it or in this
/// document, or both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HyperlinkDef {
    pub target: String,
    pub bookmark: String,
}

/// Page-number placement format for generated TOC, Index, and TOA entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TocPageFormat {
    None,
    FollowsEntry,
    FollowsEntryParens,
    FlushRight,
    #[default]
    FlushRightDotLeader,
}

impl TocPageFormat {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::None),
            1 => Some(Self::FollowsEntry),
            2 => Some(Self::FollowsEntryParens),
            3 => Some(Self::FlushRight),
            4 => Some(Self::FlushRightDotLeader),
            _ => None,
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::FollowsEntry => 1,
            Self::FollowsEntryParens => 2,
            Self::FlushRight => 3,
            Self::FlushRightDotLeader => 4,
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "follows" | "follows_entry" => Some(Self::FollowsEntry),
            "follows_parens" | "follows_entry_parens" => Some(Self::FollowsEntryParens),
            "flush_right" | "right" => Some(Self::FlushRight),
            "flush_right_dot_leader" | "dot_leader" | "dots" => Some(Self::FlushRightDotLeader),
            _ => None,
        }
    }
}

/// What a cross-reference (`0xD5`) shows of its target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossRefKind {
    Page,
    SecondaryPage,
    Chapter,
    Volume,
    ParagraphNumber,
    FootnoteNumber,
    EndnoteNumber,
    Counter(String),
    /// Number of a graphics box, from the counter of this name.
    Box(String),
}

impl CrossRefKind {
    pub fn from_name(name: &str, counter_name: Option<String>) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "page" | "pg" => Some(Self::Page),
            "secondary_page" | "secpg" => Some(Self::SecondaryPage),
            "chapter" | "ch" => Some(Self::Chapter),
            "volume" | "vol" => Some(Self::Volume),
            "paragraph" | "paragraph_number" | "para" => Some(Self::ParagraphNumber),
            "footnote" | "footnote_number" | "ftn" => Some(Self::FootnoteNumber),
            "endnote" | "endnote_number" | "end" => Some(Self::EndnoteNumber),
            "counter" | "cnt" => Some(Self::Counter(counter_name.unwrap_or_default())),
            "box" => Some(Self::Box(counter_name.unwrap_or_default())),
            _ => None,
        }
    }
}

/// Table of Contents definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefToc {
    pub num_levels: u8,
    pub formats: [TocPageFormat; 5],
    pub wrap_last_level: bool,
}

impl Default for DefToc {
    fn default() -> Self {
        Self {
            num_levels: 3,
            formats: [TocPageFormat::FlushRightDotLeader; 5],
            wrap_last_level: false,
        }
    }
}

/// Definition of a named list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DefList {
    pub name: String,
    pub format: TocPageFormat,
}

/// Definition of one section of a Table of Authorities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefToa {
    pub section: String,
    pub format: TocPageFormat,
    pub underlining_allowed: bool,
    /// Write three or more pages in a row as a range.
    pub combine: bool,
}

impl DefToa {
    /// Name for the sections that callers and old files only number.
    pub fn section_name(number: u8) -> String {
        format!("Section {}", number.clamp(1, 16))
    }
}

impl Default for DefToa {
    fn default() -> Self {
        Self {
            section: Self::section_name(1),
            format: TocPageFormat::FlushRightDotLeader,
            underlining_allowed: true,
            combine: true,
        }
    }
}

/// Table cell merge span parsed from `0x85 <col_byte> <row_byte> 0x85` inside `0xD0 0x0A/0B`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableCellSpan {
    pub col_span: u8,
    pub row_span: u8,
    pub covered_from_above: bool,
}

impl Default for TableCellSpan {
    fn default() -> Self {
        Self {
            col_span: 1,
            row_span: 1,
            covered_from_above: false,
        }
    }
}

/// Table cell layout metadata decoded from `0xD0 0x0A/0B`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TableCellMeta {
    pub span: TableCellSpan,
    pub shading_pct: u8,
}

// ---- Graphics Boxes & Table Pro Types (Phase 9 M3) ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphicsBoxKind {
    #[default]
    Image,
    TextBox,
    Equation,
    UserBox,
    ButtonBox,
    InlineEquation,
    VectorDrawing,
    Chart,
}

impl GraphicsBoxKind {
    pub fn reveal_name(self) -> &'static str {
        match self {
            Self::Image => "Image",
            Self::TextBox => "Text",
            Self::Equation => "Equation",
            Self::UserBox => "User",
            Self::ButtonBox => "Button",
            Self::InlineEquation => "Inline Eq",
            Self::VectorDrawing => "Drawing",
            Self::Chart => "Chart",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxAnchor {
    #[default]
    Paragraph,
    Page,
    Character,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxHorizAlign {
    #[default]
    Left,
    Center,
    Right,
    Full,
    OffsetFromLeft,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxVertAlign {
    #[default]
    Top,
    Center,
    Bottom,
    Baseline,
    OffsetFromTop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxWrapType {
    #[default]
    SquareBoth,
    SquareLeft,
    SquareRight,
    SquareLargest,
    NeitherSide,
    NoWrapBehind,
    NoWrapInFront,
    ContourBoth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptionPosition {
    #[default]
    None,
    BottomOutside,
    TopOutside,
    BottomInside,
    TopInside,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BorderLineStyle {
    None,
    #[default]
    Single,
    Double,
    Thick,
    Dashed,
    Dotted,
    ThinThick,
    ThickThin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BorderEdgeStyle {
    #[serde(default)]
    pub style: BorderLineStyle,
    #[serde(default = "default_border_thickness_wpu")]
    pub thickness_wpu: u16,
    #[serde(default)]
    pub rgb: [u8; 3],
}

fn default_border_thickness_wpu() -> u16 {
    12
}

impl Default for BorderEdgeStyle {
    fn default() -> Self {
        Self {
            style: BorderLineStyle::Single,
            thickness_wpu: 12,
            rgb: [0, 0, 0],
        }
    }
}

impl BorderEdgeStyle {
    pub fn none() -> Self {
        Self {
            style: BorderLineStyle::None,
            thickness_wpu: 0,
            rgb: [0, 0, 0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TableVertAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

/// Complete specification of a Graphics Box (`0xDB 0x80`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphicsBoxDef {
    #[serde(default)]
    pub kind: GraphicsBoxKind,
    #[serde(default)]
    pub anchor: BoxAnchor,
    #[serde(default)]
    pub horiz_align: BoxHorizAlign,
    #[serde(default)]
    pub vert_align: BoxVertAlign,
    #[serde(default)]
    pub wrap: BoxWrapType,
    #[serde(default)]
    pub x_offset_wpu: i32,
    #[serde(default)]
    pub y_offset_wpu: i32,
    pub width_wpu: i32,
    pub height_wpu: i32,
    #[serde(default = "default_box_pad")]
    pub outside_space_wpu: i32,
    #[serde(default = "default_box_pad")]
    pub inside_pad_wpu: i32,
    #[serde(default)]
    pub border: BorderEdgeStyle,
    #[serde(default)]
    pub fill_rgb: Option<[u8; 3]>,
    #[serde(default)]
    pub fill_shading_pct: u8,
    #[serde(default)]
    pub caption_pos: CaptionPosition,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption_label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub inline_source: String,
}

impl GraphicsBoxDef {
    /// Bound file-supplied sizes and offsets (about three maximum-size pages) so layout arithmetic
    /// on them cannot overflow `i32`.
    fn clamp_geometry(mut self) -> Self {
        const LIMIT: i32 = 200_000;
        for v in [
            &mut self.x_offset_wpu,
            &mut self.y_offset_wpu,
            &mut self.width_wpu,
            &mut self.height_wpu,
            &mut self.outside_space_wpu,
            &mut self.inside_pad_wpu,
        ] {
            *v = (*v).clamp(-LIMIT, LIMIT);
        }
        self
    }
}

fn default_box_pad() -> i32 {
    120
}

impl Default for GraphicsBoxDef {
    fn default() -> Self {
        Self {
            kind: GraphicsBoxKind::Image,
            anchor: BoxAnchor::Paragraph,
            horiz_align: BoxHorizAlign::Left,
            vert_align: BoxVertAlign::Top,
            wrap: BoxWrapType::SquareBoth,
            x_offset_wpu: 0,
            y_offset_wpu: 0,
            width_wpu: 2400,
            height_wpu: 1800,
            outside_space_wpu: 120,
            inside_pad_wpu: 60,
            border: BorderEdgeStyle::default(),
            fill_rgb: None,
            fill_shading_pct: 0,
            caption_pos: CaptionPosition::None,
            caption_label: String::new(),
            inline_source: String::new(),
        }
    }
}

/// Table-wide borders and shading of an editing dialog. Old wordexact files hold it as `0xDB 0x82`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableProMeta {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub header_rows: u8,
    #[serde(default)]
    pub default_border: BorderEdgeStyle,
    #[serde(default)]
    pub header_fill_rgb: Option<[u8; 3]>,
    #[serde(default)]
    pub header_shading_pct: u8,
    #[serde(default)]
    pub alt_row_fill_rgb: Option<[u8; 3]>,
    #[serde(default)]
    pub alt_row_shading_pct: u8,
}

impl Default for TableProMeta {
    fn default() -> Self {
        Self {
            name: "Table1".into(),
            header_rows: 0,
            default_border: BorderEdgeStyle::default(),
            header_fill_rgb: None,
            header_shading_pct: 0,
            alt_row_fill_rgb: None,
            alt_row_shading_pct: 0,
        }
    }
}

/// Row attributes in old wordexact files (`0xDB 0x83`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TableRowMeta {
    #[serde(default)]
    pub is_header: bool,
    #[serde(default)]
    pub min_height_wpu: i32,
}

/// Cell lines, fill, alignment, formula and number type. Old wordexact files hold it as `0xDB 0x84`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TableCellStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_top: Option<BorderEdgeStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_bottom: Option<BorderEdgeStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_left: Option<BorderEdgeStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_right: Option<BorderEdgeStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_rgb: Option<[u8; 3]>,
    #[serde(default)]
    pub shading_pct: u8,
    #[serde(default)]
    pub vert_align: TableVertAlign,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    #[serde(default)]
    pub num_format: crate::table_formula::CellNumberFormat,
    #[serde(default)]
    pub locked: bool,
    /// Formulas do not see the value of this cell.
    #[serde(default)]
    pub ignore_calc: bool,
    /// `None` = the alignment of the column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub justify: Option<crate::native_table::CellJustify>,
    /// Text attributes of the whole cell; empty = those of the column.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributes: Vec<Attribute>,
}

/// Floating Cell in body text.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FloatingCellDef {
    pub name: String,
    pub formula: String,
    #[serde(default)]
    pub num_format: crate::table_formula::CellNumberFormat,
}

/// Table column descriptor decoded from `0xD4 0x2C`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableColDef {
    pub width_wpu: i32,
    pub margin_left_wpu: i32,
    pub margin_right_wpu: i32,
}

/// WordPerfect 6/7/8 column layout mode (`0xD2 0x02` `non_del[0]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum ColumnType {
    #[default]
    Newspaper = 0,
    BalancedNewspaper = 1,
    Parallel = 2,
    ParallelBlockProtect = 3,
}

impl ColumnType {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Newspaper),
            1 => Some(Self::BalancedNewspaper),
            2 => Some(Self::Parallel),
            3 => Some(Self::ParallelBlockProtect),
            _ => None,
        }
    }
}

/// Column width or gutter width specification in `0xD2 0x02`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColumnWidthSpec {
    FixedWpu(i32),
    Proportional(u16),
}

/// Decoded Column Definition (`0xD2 0x02`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnDef {
    pub col_type: ColumnType,
    pub row_spacing_fp16: u32,
    pub num_cols: u8,
    /// Alternating `(col_0, gutter_0, col_1, gutter_1, ..., col_{n-1})`.
    pub specs: Vec<ColumnWidthSpec>,
}

impl ColumnDef {
    /// Resolve `(col_x_wpu, col_width_wpu)` for every column using exact integer WPU math.
    pub fn resolve_columns(
        &self,
        margin_left_wpu: i32,
        margin_right_wpu: i32,
        page_width_wpu: i32,
    ) -> Vec<(i32, i32)> {
        let n = (self.num_cols as usize).max(1);
        let content_w = (page_width_wpu - margin_left_wpu - margin_right_wpu).max(n as i32 * 120);
        let mut fixed_sum = 0i32;
        // Weights of the columns that share what the fixed widths leave.
        let mut weights = Vec::new();
        let mut resolved_specs = Vec::with_capacity(n * 2 - 1);

        for i in 0..(n * 2 - 1) {
            let spec = self.specs.get(i).copied().unwrap_or(if i % 2 == 1 {
                ColumnWidthSpec::FixedWpu(600) // default 0.50" gutter
            } else {
                ColumnWidthSpec::Proportional(0x8000)
            });
            resolved_specs.push(spec);
            match spec {
                ColumnWidthSpec::FixedWpu(w) => fixed_sum += w,
                ColumnWidthSpec::Proportional(part) => weights.push(i64::from(part)),
            }
        }

        let remaining = (content_w - fixed_sum).max(0);
        if weights.iter().all(|&part| part == 0) {
            weights.fill(1);
        }
        let total: i64 = weights.iter().sum();
        let mut prop_used = 0i32;
        let mut prop_idx = 0usize;
        let mut widths = Vec::with_capacity(n * 2 - 1);
        for spec in resolved_specs {
            let w = match spec {
                ColumnWidthSpec::FixedWpu(w) => w.max(0),
                ColumnWidthSpec::Proportional(_) => {
                    prop_idx += 1;
                    if prop_idx == weights.len() {
                        (remaining - prop_used).max(120)
                    } else {
                        let share = i64::from(remaining) * weights[prop_idx - 1] / total;
                        let share = i32::try_from(share).unwrap_or(remaining).max(120);
                        prop_used += share;
                        share
                    }
                }
            };
            widths.push(w);
        }

        let mut out = Vec::with_capacity(n);
        let mut x = margin_left_wpu;
        for c in 0..n {
            let cw = widths[c * 2].max(120);
            out.push((x, cw));
            x += cw;
            if c + 1 < n {
                x += widths[c * 2 + 1].max(0);
            }
        }
        out
    }

    /// Build a standard equal-width column definition with fixed gutter (default `600 WPU` = 0.5").
    pub fn equal(
        col_type: ColumnType,
        num_cols: u8,
        gutter_wpu: i32,
        row_spacing_fp16: u32,
    ) -> Self {
        let n = num_cols.max(2);
        let mut specs = Vec::with_capacity(n as usize * 2 - 1);
        for i in 0..n {
            // The part of the whole width in 1/65536, `0x5555` for each of three columns.
            specs.push(ColumnWidthSpec::Proportional((0x1_0000 / u32::from(n)) as u16));
            if i + 1 < n {
                specs.push(ColumnWidthSpec::FixedWpu(gutter_wpu.max(0)));
            }
        }
        Self {
            col_type,
            row_spacing_fp16,
            num_cols: n,
            specs,
        }
    }
}

/// WP 6/7/8 style marker token kinds (`0xDD 0x00..=0x0B`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StyleMarkerKind {
    CharBeginOn,
    CharBeginOff,
    CharEndOn,
    CharEndOff,
    ParaBeginOn1,
    ParaBeginOff1,
    ParaBeginOn2,
    ParaBeginOff2,
    ParaEndOn,
    ParaEndOff,
    OpenOn,
    OpenOff,
}

impl StyleMarkerKind {
    pub fn from_subgroup(sub: u8) -> Option<Self> {
        match sub {
            0x00 => Some(Self::CharBeginOn),
            0x01 => Some(Self::CharBeginOff),
            0x02 => Some(Self::CharEndOn),
            0x03 => Some(Self::CharEndOff),
            0x04 => Some(Self::ParaBeginOn1),
            0x05 => Some(Self::ParaBeginOff1),
            0x06 => Some(Self::ParaBeginOn2),
            0x07 => Some(Self::ParaBeginOff2),
            0x08 => Some(Self::ParaEndOn),
            0x09 => Some(Self::ParaEndOff),
            0x0A => Some(Self::OpenOn),
            0x0B => Some(Self::OpenOff),
            _ => None,
        }
    }
}

/// Suppress Page Characteristics bitmask constants (`0xD1 0x02`), verified empirically against WP 8.1.
pub const SUPPRESS_PAGE_NUMBER: u8 = 0x01;
pub const SUPPRESS_PRINT_BOTTOM_CENTER: u8 = 0x02;
pub const SUPPRESS_HEADER_A: u8 = 0x04;
pub const SUPPRESS_HEADER_B: u8 = 0x08;
pub const SUPPRESS_FOOTER_A: u8 = 0x10;
pub const SUPPRESS_FOOTER_B: u8 = 0x20;
pub const SUPPRESS_WATERMARK_A: u8 = 0x40;
pub const SUPPRESS_WATERMARK_B: u8 = 0x80;

/// WordPerfect Header/Footer slot (`0xD6 0x00..=0x03`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum HeaderFooterKind {
    HeaderA,
    HeaderB,
    FooterA,
    FooterB,
}

impl HeaderFooterKind {
    pub fn from_wpd_subgroup(sub: u8) -> Option<Self> {
        match sub {
            0x00 => Some(Self::HeaderA),
            0x01 => Some(Self::HeaderB),
            0x02 => Some(Self::FooterA),
            0x03 => Some(Self::FooterB),
            _ => None,
        }
    }

    pub fn to_wpd_subgroup(self) -> u8 {
        match self {
            Self::HeaderA => 0x00,
            Self::HeaderB => 0x01,
            Self::FooterA => 0x02,
            Self::FooterB => 0x03,
        }
    }

    pub fn is_header(self) -> bool {
        matches!(self, Self::HeaderA | Self::HeaderB)
    }

    pub fn reveal_name(self) -> &'static str {
        match self {
            Self::HeaderA => "Header A",
            Self::HeaderB => "Header B",
            Self::FooterA => "Footer A",
            Self::FooterB => "Footer B",
        }
    }

    pub fn suppress_bit(self) -> u8 {
        match self {
            Self::HeaderA => SUPPRESS_HEADER_A,
            Self::HeaderB => SUPPRESS_HEADER_B,
            Self::FooterA => SUPPRESS_FOOTER_A,
            Self::FooterB => SUPPRESS_FOOTER_B,
        }
    }
}

/// Page occurrence mode for Header/Footer (`0xD6` `non_del[0]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HeaderFooterOccurrence {
    Discontinue,
    Odd,
    Even,
    Every,
}

impl HeaderFooterOccurrence {
    pub fn from_wpd_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Discontinue),
            1 => Some(Self::Odd),
            2 => Some(Self::Even),
            3 => Some(Self::Every),
            _ => None,
        }
    }

    pub fn to_wpd_code(self) -> u8 {
        match self {
            Self::Discontinue => 0,
            Self::Odd => 1,
            Self::Even => 2,
            Self::Every => 3,
        }
    }

    pub fn matches_page(self, displayed_page_num: u32) -> bool {
        match self {
            Self::Discontinue => false,
            Self::Odd => displayed_page_num % 2 == 1,
            Self::Even => displayed_page_num % 2 == 0,
            Self::Every => true,
        }
    }
}

/// Page number placement (`0xD1 0x03` `non_del[7]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PageNumberPosition {
    #[default]
    None,
    TopLeft,
    TopCenter,
    TopRight,
    AlternatingTop,
    BottomLeft,
    BottomCenter,
    BottomRight,
    AlternatingBottom,
}

impl PageNumberPosition {
    pub fn from_wpd_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::None),
            1 => Some(Self::TopLeft),
            2 => Some(Self::TopCenter),
            3 => Some(Self::TopRight),
            4 => Some(Self::AlternatingTop),
            5 => Some(Self::BottomLeft),
            6 => Some(Self::BottomCenter),
            7 => Some(Self::BottomRight),
            8 => Some(Self::AlternatingBottom),
            _ => None,
        }
    }

    pub fn to_wpd_code(self) -> u8 {
        match self {
            Self::None => 0,
            Self::TopLeft => 1,
            Self::TopCenter => 2,
            Self::TopRight => 3,
            Self::AlternatingTop => 4,
            Self::BottomLeft => 5,
            Self::BottomCenter => 6,
            Self::BottomRight => 7,
            Self::AlternatingBottom => 8,
        }
    }

    pub fn is_top(self) -> bool {
        matches!(
            self,
            Self::TopLeft | Self::TopCenter | Self::TopRight | Self::AlternatingTop
        )
    }

    pub fn is_bottom(self) -> bool {
        matches!(
            self,
            Self::BottomLeft | Self::BottomCenter | Self::BottomRight | Self::AlternatingBottom
        )
    }

    pub fn reveal_name(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::TopLeft => "Top Left",
            Self::TopCenter => "Top Center",
            Self::TopRight => "Top Right",
            Self::AlternatingTop => "Alt Top",
            Self::BottomLeft => "Bottom Left",
            Self::BottomCenter => "Bottom Center",
            Self::BottomRight => "Bottom Right",
            Self::AlternatingBottom => "Alt Bottom",
        }
    }
}

/// Page numbering display style (`0xD9 0x02` `non_del[1]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PageNumberMethod {
    #[default]
    Arabic,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
}

impl PageNumberMethod {
    pub fn from_wpd_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Arabic),
            1 => Some(Self::LowerAlpha),
            2 => Some(Self::UpperAlpha),
            3 => Some(Self::LowerRoman),
            4 => Some(Self::UpperRoman),
            _ => None,
        }
    }

    pub fn to_wpd_code(self) -> u8 {
        match self {
            Self::Arabic => 0,
            Self::LowerAlpha => 1,
            Self::UpperAlpha => 2,
            Self::LowerRoman => 3,
            Self::UpperRoman => 4,
        }
    }

    pub fn reveal_name(self) -> &'static str {
        match self {
            Self::Arabic => "1,2,3",
            Self::LowerAlpha => "a,b,c",
            Self::UpperAlpha => "A,B,C",
            Self::LowerRoman => "i,ii,iii",
            Self::UpperRoman => "I,II,III",
        }
    }

    /// Format a 1-based page number using pure integer math (no floats).
    pub fn format_number(self, n: u32) -> String {
        match self {
            Self::Arabic => n.to_string(),
            Self::LowerAlpha => format_alpha(n, false),
            Self::UpperAlpha => format_alpha(n, true),
            Self::LowerRoman => format_roman(n, false),
            Self::UpperRoman => format_roman(n, true),
        }
    }
}

/// How footnotes or endnotes are numbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteNumbering {
    Method(PageNumberMethod),
    /// These characters (up to the first `'\0'`) in turn, then each twice, and so on.
    Characters([char; NOTE_CHARACTERS]),
}

const NOTE_CHARACTERS: usize = 10;

impl Default for NoteNumbering {
    fn default() -> Self {
        Self::Method(PageNumberMethod::Arabic)
    }
}

impl From<PageNumberMethod> for NoteNumbering {
    fn from(method: PageNumberMethod) -> Self {
        Self::Method(method)
    }
}

impl NoteNumbering {
    /// `None` when there is no character.
    pub fn characters(chars: impl IntoIterator<Item = char>) -> Option<Self> {
        let mut list = ['\0'; NOTE_CHARACTERS];
        for (slot, c) in list.iter_mut().zip(chars.into_iter().filter(|c| *c != '\0')) {
            *slot = c;
        }
        (list[0] != '\0').then_some(Self::Characters(list))
    }

    pub fn chars(&self) -> impl Iterator<Item = char> + '_ {
        let list: &[char] = match self {
            Self::Characters(list) => list,
            Self::Method(_) => &[],
        };
        list.iter().copied().take_while(|c| *c != '\0')
    }

    /// Label of the `n`th note, counted from 1.
    pub fn format_number(&self, n: u32) -> String {
        match self {
            Self::Method(method) => method.format_number(n),
            Self::Characters(_) => {
                let index = n.saturating_sub(1) as usize;
                let count = self.chars().count().max(1);
                let label = self.chars().nth(index % count).unwrap_or('*');
                // A file can ask for a very high number.
                std::iter::repeat_n(label, (index / count + 1).min(100)).collect()
            }
        }
    }
}

/// A to Z, then AA, BB to ZZ, AAA and so on, as WP 8.1 writes page and line numbers.
fn format_alpha(n: u32, upper: bool) -> String {
    let Some(n) = n.checked_sub(1).filter(|n| *n < 26 * 64) else {
        return n.to_string();
    };
    let letter = char::from(if upper { b'A' } else { b'a' } + (n % 26) as u8);
    letter.to_string().repeat((n / 26 + 1) as usize)
}

fn format_roman(n: u32, upper: bool) -> String {
    if n == 0 || n >= 4000 {
        return n.to_string();
    }
    const TABLE: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut rem = n;
    let mut out = String::new();
    for (val, sym) in TABLE {
        while rem >= val {
            if upper {
                out.push_str(&sym.to_ascii_uppercase());
            } else {
                out.push_str(sym);
            }
            rem -= val;
        }
    }
    out
}

/// The codes for `text`, with [`NUMBER_NAMES`] turned into the numbers they name.
pub fn text_with_numbers(text: &str) -> Vec<Token> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = Vec::new();
    let mut rest = normalized.as_str();
    'text: while let Some(ch) = rest.chars().next() {
        for (name, kind) in NUMBER_NAMES {
            if let Some(after) = rest.strip_prefix(name) {
                out.extend(kind.tokens());
                rest = after;
                continue 'text;
            }
        }
        out.push(match ch {
            '\n' => Token::HardReturn,
            '\t' => Token::Tab,
            other => Token::Char(other),
        });
        rest = &rest[ch.len_utf8()..];
    }
    out
}

/// Names that stand for numbers in dialogs and commands. All but `[Total Pgs]` are WP 8.1's own.
pub const NUMBER_NAMES: [(&str, InlineNumberKind); 6] = [
    ("[Pg #]", InlineNumberKind::PageNumber),
    ("[SPg #]", InlineNumberKind::Part(PartNumber::SecondaryPage)),
    ("[Chp #]", InlineNumberKind::Part(PartNumber::Chapter)),
    ("[Vol #]", InlineNumberKind::Part(PartNumber::Volume)),
    ("[Tot Pages #]", InlineNumberKind::TotalPages),
    ("[Total Pgs]", InlineNumberKind::TotalPages),
];

/// A number besides the page number that WP 8.1 keeps for the parts of a long document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartNumber {
    /// Starts at 1 and grows with every page, like the page number.
    SecondaryPage,
    Chapter,
    Volume,
}

impl PartNumber {
    pub const ALL: [Self; 3] = [Self::SecondaryPage, Self::Chapter, Self::Volume];

    /// Subgroup of the codes that set the number and its method.
    fn level(self) -> u8 {
        3 + self as u8
    }
}

/// What a code does to a page, secondary page, chapter or volume number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartNumberOp {
    Set(u16),
    Increase,
    Decrease,
    Method(PageNumberMethod),
}

/// The secondary page, chapter and volume number at some place, and how they are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartNumbers {
    values: [u32; 3],
    methods: [PageNumberMethod; 3],
    total_pages_method: PageNumberMethod,
}

impl Default for PartNumbers {
    fn default() -> Self {
        Self { values: [1; 3], methods: [PageNumberMethod::Arabic; 3], total_pages_method: PageNumberMethod::Arabic }
    }
}

impl PartNumbers {
    /// Apply a code that changes one of the three numbers.
    pub fn apply(&mut self, code: &RawVariableFunction) -> bool {
        if let Some(method) = code.total_pages_method() {
            self.total_pages_method = method;
            return true;
        }
        let Some((Some(part), op)) = code.part_number_op() else { return false };
        let value = &mut self.values[part as usize];
        match op {
            PartNumberOp::Set(n) => *value = u32::from(n),
            PartNumberOp::Increase => *value = value.saturating_add(1),
            PartNumberOp::Decrease => *value = value.saturating_sub(1),
            PartNumberOp::Method(method) => self.methods[part as usize] = method,
        }
        true
    }

    /// Secondary page, chapter and volume.
    pub fn values(&self) -> [u32; 3] {
        self.values
    }

    /// Go on to the next pages.
    pub fn add_pages(&mut self, pages: u32) {
        let page = &mut self.values[PartNumber::SecondaryPage as usize];
        *page = page.saturating_add(pages);
    }

    /// The number of pages, as it is written.
    pub fn total_pages_text(&self, pages: usize) -> String {
        self.total_pages_method.format_number(pages as u32)
    }

    pub fn text(&self, part: PartNumber) -> String {
        self.methods[part as usize].format_number(self.values[part as usize])
    }
}

/// Inline display number reference pair (`0xDA 0x04/0x05` Page Number, `0xDA 0x0E/0x0F` Footnote,
/// `0xDA 0x10/0x11` Endnote, `0xDA 0x14/0x15` Total Pages).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InlineNumberKind {
    PageNumber,
    FootnoteNumber,
    EndnoteNumber,
    TotalPages,
    /// `0xDA 0x06`..`0x0B`
    Part(PartNumber),
    /// The page number with the text of its format around it: `0xD4 0x40` and `0x41`.
    FormattedPage,
}

impl InlineNumberKind {
    /// The codes that show this number.
    pub fn tokens(self) -> [Token; 3] {
        [
            Token::RawVariable(RawVariableFunction::inline_number_on_code(self)),
            Token::Char('1'),
            Token::RawVariable(RawVariableFunction::inline_number_off_code(self)),
        ]
    }

    pub fn on_subgroup(self) -> u8 {
        match self {
            Self::PageNumber => 0x04,
            Self::FootnoteNumber => 0x0E,
            Self::EndnoteNumber => 0x10,
            Self::TotalPages => 0x14,
            Self::FormattedPage => 0x40,
            Self::Part(part) => 2 * part.level(),
        }
    }

    pub fn off_subgroup(self) -> u8 {
        match self {
            Self::PageNumber => 0x05,
            Self::FootnoteNumber => 0x0F,
            Self::EndnoteNumber => 0x11,
            Self::TotalPages => 0x15,
            Self::FormattedPage => 0x41,
            Self::Part(part) => 2 * part.level() + 1,
        }
    }

    pub fn reveal_name(self) -> &'static str {
        match self {
            Self::PageNumber => "Pg Num",
            Self::FormattedPage => "Formatted Pg Num",
            Self::FootnoteNumber => "Ftn Num",
            Self::EndnoteNumber => "End Num",
            Self::TotalPages => "Total Pgs",
            Self::Part(PartNumber::SecondaryPage) => "Sec Pg Num",
            Self::Part(PartNumber::Chapter) => "Chap Num",
            Self::Part(PartNumber::Volume) => "Vol Num",
        }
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

/// Live-verified single-byte hyphenation control codes (`p_hyph3.wpd` & `wpmcce.hlp`).
pub const HYPH_SOFT: u8 = 0x82;
pub const HYPH_HARD: u8 = 0x84;
pub const HYPH_SOFT_RETURN: u8 = 0x86;
pub const HYPH_CANCEL: u8 = 0x90;
/// What `LineCenterEnd ()` writes in WP 8.1: the text behind it is no longer centred or flush
/// right. Reveal Codes shows `[End Cntr/Align]`.
pub const END_CENTER_ALIGN: u8 = 0x89;
/// A soft hyphen that stood at the end of a line; WP 8.1 writes it again as `0x82`.
pub const HYPH_SOFT_AT_END: u8 = 0x83;
/// A hard page as WP's converter writes it for WP 5.x files; WP 8.1 shows `[HPg]`.
pub const HARD_PAGE_OF_WP5: u8 = 0xB4;
/// A Hard Return that fell to the top of a page; WP shows `[Dorm HRt]` and gives it no line.
pub const DORMANT_HARD_RETURN: u8 = 0x87;

/// Tab stop alignment type (`0xD3 0x04`, live-verified in `p_tabtypes.wpd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabAlign {
    #[default]
    Left,
    Center,
    Right,
    Decimal,
}

/// A single tab stop inside a `TabSetDef`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabStop {
    pub pos_wpu: u16,
    pub align: TabAlign,
    pub dot_leader: bool,
}

impl TabStop {
    pub fn from_wpd(pos_wpu: u16, type_byte: u8) -> Self {
        let dot_leader = (type_byte & 0x10) != 0;
        let align = match type_byte & 0x03 {
            1 => TabAlign::Center,
            2 => TabAlign::Right,
            3 => TabAlign::Decimal,
            _ => TabAlign::Left,
        };
        Self {
            pos_wpu,
            align,
            dot_leader,
        }
    }

    pub fn to_wpd_type_byte(self) -> u8 {
        let base = match self.align {
            TabAlign::Left => 0x00,
            TabAlign::Center => 0x01,
            TabAlign::Right => 0x02,
            TabAlign::Decimal => 0x03,
        };
        if self.dot_leader {
            base | 0x10
        } else {
            base
        }
    }
}

/// Complete tab stop ruler definition (`0xD3 0x04`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabSetDef {
    pub relative: bool,
    pub origin_wpu: u16,
    pub stops: Vec<TabStop>,
}

impl Default for TabSetDef {
    fn default() -> Self {
        // Default WP 8.1 tab stops every 0.5" (600 WPU) up to 10.0".
        let mut stops = Vec::with_capacity(20);
        for i in 1u16..=20 {
            stops.push(TabStop {
                pos_wpu: i * 600,
                align: TabAlign::Left,
                dot_leader: false,
            });
        }
        Self {
            relative: true,
            origin_wpu: 0,
            stops,
        }
    }
}

/// Live-verified `0xE0` Tab / Indent / Alignment action codes (`p_tabs6.wpd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabAction {
    BackTab,
    LeftTab { dot_leader: bool },
    CenterTab { dot_leader: bool },
    RightTab { dot_leader: bool },
    DecimalTab { dot_leader: bool },
    LeftIndent,
    DoubleIndent,
    CenterOnMargins { dot_leader: bool },
    FlushRight { dot_leader: bool },
}

impl TabAction {
    pub fn from_subgroup(sg: u8) -> Option<Self> {
        match sg {
            0x00 => Some(Self::BackTab),
            // 0x18 is the tab inside a table cell (`[Hd Tbl Tab]`); it goes to the next stop.
            0x10 | 0x11 | 0x18 => Some(Self::LeftTab { dot_leader: false }),
            0x12 | 0x13 => Some(Self::LeftTab { dot_leader: true }),
            0x30 => Some(Self::LeftIndent),
            0x38 => Some(Self::DoubleIndent),
            0x40 => Some(Self::CenterOnMargins { dot_leader: false }),
            0x42 => Some(Self::CenterOnMargins { dot_leader: true }),
            0x50 | 0x51 => Some(Self::CenterTab { dot_leader: false }),
            0x52 | 0x53 => Some(Self::CenterTab { dot_leader: true }),
            0x80 => Some(Self::FlushRight { dot_leader: false }),
            0x82 => Some(Self::FlushRight { dot_leader: true }),
            0x90 | 0x91 => Some(Self::RightTab { dot_leader: false }),
            0x92 | 0x93 => Some(Self::RightTab { dot_leader: true }),
            0xD0 | 0xD1 => Some(Self::DecimalTab { dot_leader: false }),
            0xD2 | 0xD3 => Some(Self::DecimalTab { dot_leader: true }),
            _ => None,
        }
    }

    pub fn to_subgroup(self) -> u8 {
        match self {
            Self::BackTab => 0x00,
            Self::LeftTab { dot_leader: false } => 0x11,
            Self::LeftTab { dot_leader: true } => 0x12,
            Self::LeftIndent => 0x30,
            Self::DoubleIndent => 0x38,
            Self::CenterOnMargins { dot_leader: false } => 0x40,
            Self::CenterOnMargins { dot_leader: true } => 0x42,
            Self::CenterTab { dot_leader: false } => 0x50,
            Self::CenterTab { dot_leader: true } => 0x52,
            Self::FlushRight { dot_leader: false } => 0x80,
            Self::FlushRight { dot_leader: true } => 0x82,
            Self::RightTab { dot_leader: false } => 0x90,
            Self::RightTab { dot_leader: true } => 0x92,
            Self::DecimalTab { dot_leader: false } => 0xD0,
            Self::DecimalTab { dot_leader: true } => 0xD2,
        }
    }

    pub fn reveal_label(self) -> &'static str {
        match self {
            Self::BackTab => "Hd Back Tab",
            Self::LeftTab { dot_leader: false } => "LTab",
            Self::LeftTab { dot_leader: true } => "...LTab",
            Self::CenterTab { dot_leader: false } => "CTab",
            Self::CenterTab { dot_leader: true } => "...CTab",
            Self::RightTab { dot_leader: false } => "RTab",
            Self::RightTab { dot_leader: true } => "...RTab",
            Self::DecimalTab { dot_leader: false } => "DTab",
            Self::DecimalTab { dot_leader: true } => "...DTab",
            Self::LeftIndent => "Hd Left Ind",
            Self::DoubleIndent => "Hd Left/Right Ind",
            Self::CenterOnMargins { dot_leader: false } => "Hd Center on Marg",
            Self::CenterOnMargins { dot_leader: true } => "...Center",
            Self::FlushRight { dot_leader: false } => "Hd Flush Right",
            Self::FlushRight { dot_leader: true } => "...Flush Right",
        }
    }
}

/// All 6 live-verified Advance modes (`0xD4 0x04` / `0xD4 0x05`, `p_adv3.wpd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvanceKind {
    Left,
    Right,
    FromLeftEdge,
    Up,
    Down,
    FromTopEdge,
}

impl AdvanceKind {
    pub fn reveal_short(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
            Self::FromLeftEdge => "HPos",
            Self::Up => "Up",
            Self::Down => "Down",
            Self::FromTopEdge => "VPos",
        }
    }
}

/// Center Page vertical alignment codes (`0xD1 0x04` / `0xD1 0x05`, `p_tags3.wpd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CenterPageMode {
    CurrentOn,
    CurrentOff,
    PagesOn,
    PagesOff,
}

impl CenterPageMode {
    pub fn reveal_label(self) -> &'static str {
        match self {
            Self::CurrentOn => "Cntr Cur Pg:On",
            Self::CurrentOff => "Cntr Cur Pg:Off",
            Self::PagesOn => "Cntr Pgs:On",
            Self::PagesOff => "Cntr Pgs:Off",
        }
    }
}

/// Keep Text Together directive categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepTogetherKind {
    WidowOrphan(bool),
    ConditionalEop(u8),
    BlockProtect(bool),
}

/// Decoded Delay Codes directive (`0xD1 0x15` referencing a `0x08` subdocument packet).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelayCodesSpec {
    pub subdoc_pid: u16,
    pub pages_to_delay: u16,
}

pub use crate::wp_charsets::{
    unicode_to_wp_extended_char, wp_charset_entries, wp_charset_info, wp_extended_char_to_unicode,
    WpCharsetInfo, WP_CHARSET_COUNT,
};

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
    RawFixed { code: u8, payload: Box<Vec<u8>> },
    RawVariable(RawVariableFunction),
}

impl Default for Token {
    fn default() -> Self {
        Token::Char('\0')
    }
}

impl Token {
    /// This token for reading its meaning. Files from WP keep tabs and margins as
    /// [`Token::RawVariable`] so that no byte is lost; here they appear as [`Token::Tab`],
    /// [`Token::MarginLeft`] and so on. Match on this wherever those variants matter, and never
    /// store the result back into a document.
    pub fn typed(&self) -> std::borrow::Cow<'_, Token> {
        use std::borrow::Cow;
        match self {
            Token::RawVariable(v) => v.typed_equivalent().map_or(Cow::Borrowed(self), Cow::Owned),
            Token::RawSingleByte(HARD_PAGE_OF_WP5) => Cow::Owned(Token::HardPage),
            _ => Cow::Borrowed(self),
        }
    }

    /// Returns `true` for the marks WP 8.1 keeps in the text for itself: it shows nothing for
    /// them in Reveal Codes, the cursor has no place at them, and Delete and Backspace act on
    /// what stands beside them (docs/re/22, section 4; all seen in the live program).
    pub fn is_unseen_mark(&self) -> bool {
        match self {
            // 85 and BC: a hyphen and a line end that WP's own hyphenation made. 88: end of
            // centred text. 8C: beside the Hard Return in the end codes of a paragraph style.
            // 8D, 8E: around text WP does not show. 9B, 9C: a word its checks while typing
            // have seen. A2, A3: around a word they skip. B0, B3: line ends of lines left empty.
            // 00: zeros in merge parameters and note numbers. BA: behind a hyphen that ended a line
            // of a WP 5.x file.
            Token::RawSingleByte(b) => {
                matches!(b, 0x00 | 0xBA | 0x85 | 0x88 | 0x8C | 0x8D | 0x8E | 0x9B | 0x9C | 0xA2 | 0xA3 | 0xB0 | 0xB3 | 0xBC)
            }
            Token::RawVariable(v) => match (v.group, v.subgroup) {
                // What the formatter notes beside line and page ends.
                (0xE2, _) => true,
                // Around a long stretch of text in a cell.
                (0xE1, 0x00 | 0x01) => true,
                // A binding offset of nothing; the ends of a table row's visible part; the mark of a
                // style WP changed by itself; the state of its checks while typing.
                (0xD1, 0x0F) => v.binding_offset().is_none_or(|(_, width)| width == 0),
                (0xD4, 0x10 | 0x11 | 0x54 | 0x5F) => true,
                // An index mark that a concordance made.
                (0xD4, 0x14) => true,
                _ => false,
            },
            _ => false,
        }
    }

    /// `true` for the code that begins (`false`: ends) a run of delayed codes that have come
    /// due (`D1 16` .. `D1 17`). WP shows the run as one `[Delay Codes]` code, steps over it
    /// as one and deletes it as one.
    pub fn due_delay_codes(&self) -> Option<bool> {
        match self {
            Token::RawVariable(v) if v.group == 0xD1 && matches!(v.subgroup, 0x16 | 0x17) => Some(v.subgroup == 0x16),
            _ => None,
        }
    }

    /// Returns `true` for a left tab, with or without a stored position.
    pub fn is_tab(&self) -> bool {
        matches!(*self.typed(), Token::Tab)
    }

    /// Returns `true` if this token terminates a line (`[HRt]`, `[SRt]`, `[HPg]`, or `0xD0` EOL/page).
    pub fn is_line_break(&self) -> bool {
        match self {
            Token::HardReturn | Token::SoftReturn | Token::HardPage => true,
            Token::RawSingleByte(HARD_PAGE_OF_WP5) => true,
            Token::RawVariable(v) => v.is_hard_eol() || v.is_hard_page() || v.is_soft_eol(),
            _ => false,
        }
    }

    /// Returns `true` if a paragraph (or the text of a table cell) ends here. Unlike
    /// `is_line_break`, soft returns do not count.
    pub fn is_paragraph_end(&self) -> bool {
        match self {
            Token::HardReturn | Token::HardPage => true,
            // Single-byte table row/cell ends, hard column and hard end-of-line codes.
            Token::RawSingleByte(b) => matches!(*b, 0xBD..=0xCC | HARD_PAGE_OF_WP5),
            Token::RawVariable(v) => v.group == 0xD0 && !v.is_soft_eol(),
            _ => false,
        }
    }

    /// Extract the plain-text character represented by this token, if any.
    pub fn to_plain_text(&self) -> Option<char> {
        match &*self.typed() {
            Token::Char(ch) => Some(*ch),
            Token::HardReturn | Token::HardPage => Some('\n'),
            Token::SoftReturn | Token::HardSpace => Some(' '),
            Token::Tab => Some('\t'),
            // A WP character without a known Unicode value shows as a box instead of vanishing.
            Token::ExtendedChar { set, char_num } => {
                Some(wp_extended_char_to_unicode(*set, *char_num).unwrap_or('□'))
            }
            Token::RawSingleByte(0x84) => Some('-'),
            Token::RawVariable(v) if v.is_hard_eol() || v.is_hard_page() => Some('\n'),
            Token::RawVariable(v) if v.is_soft_eol() && !v.is_soft_eol_without_space() => Some(' '),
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
        match &*self.typed() {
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
            Token::RawSingleByte(HYPH_SOFT | HYPH_SOFT_AT_END) => write!(f, "[- Soft Hyphen]"),
            Token::RawSingleByte(0xB9) => write!(f, "[THRt]"),
            Token::RawSingleByte(HYPH_HARD) => write!(f, "[- Hyphen]"),
            Token::RawSingleByte(HYPH_SOFT_RETURN) => write!(f, "[Hyph SRt]"),
            Token::RawSingleByte(HYPH_CANCEL) => write!(f, "[Cancel Hyph]"),
            Token::RawSingleByte(DORMANT_HARD_RETURN) => write!(f, "[Dorm HRt]"),
            Token::RawSingleByte(END_CENTER_ALIGN) => write!(f, "[End Cntr/Align]"),
            Token::RawSingleByte(b) => write!(f, "[0x{b:02X}]"),
            Token::RawFixed { code: 0xFB, .. } => write!(f, "[Highlight On]"),
            Token::RawFixed { code: 0xFC, .. } => write!(f, "[Highlight Off]"),
            // An attribute switched on again inside itself: WP sets bit 7 and shows `Ignore:`.
            Token::RawFixed { code: code @ (0xF2 | 0xF3), payload }
                if payload.first().is_some_and(|a| a & 0x80 != 0 && Attribute::from_wpd_code(a & 0x7F).is_some()) =>
            {
                let name = Attribute::from_wpd_code(payload[0] & 0x7F).map_or("", Attribute::reveal_name);
                write!(f, "[Ignore: {name} {}]", if *code == 0xF2 { "On" } else { "Off" })
            }
            Token::RawFixed { code, .. } => write!(f, "[Fixed:0x{code:02X}]"),
            Token::RawVariable(v) => {
                if v.is_open_style_on() {
                    if v.open_style_system_number() == Some(0x21) {
                        write!(f, "[Open Style: InitialStyle]")
                    } else {
                        write!(f, "[Open Style]")
                    }
                } else if v.is_open_style_off()
                    || v.inline_number_off().is_some()
                    || v.note_off().is_some()
                    || v.is_endnote_placement_off()
                    || v.is_outline_item_off()
                    || v.is_counter_display_off()
                    || v.is_para_number_display_off()
                    || v.is_table_col_def()
                    || v.is_table_def_off()
                    // Ends of a date, a file name, the ends of a link and a cross-reference.
                    || matches!((v.group, v.subgroup), (0xD4, 0x21 | 0x2F | 0x35 | 0x37))
                    || v.group == 0xD5 && v.subgroup & 1 == 1
                    || matches!(
                        v.style_marker(),
                        Some((
                            StyleMarkerKind::CharBeginOff
                                | StyleMarkerKind::CharEndOff
                                | StyleMarkerKind::ParaBeginOff1
                                | StyleMarkerKind::ParaBeginOn2
                                | StyleMarkerKind::ParaBeginOff2
                                | StyleMarkerKind::ParaEndOff
                                | StyleMarkerKind::OpenOff,
                            _
                        ))
                    )
                {
                    Ok(())
                } else if v.is_hard_page() {
                    write!(f, "[HPg]")
                } else if v.is_hard_eol_soft_page() {
                    write!(f, "[HRt-SPg]")
                } else if v.is_hard_eol() {
                    write!(f, "[HRt]")
                } else if v.is_soft_eol_soft_page() {
                    write!(f, "[SRt-SPg]")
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
