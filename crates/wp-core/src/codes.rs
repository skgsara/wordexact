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
        Self {
            group: 0xD6,
            subgroup: kind.to_wpd_subgroup(),
            body,
        }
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
        Self {
            group: 0xD1,
            subgroup: 0x1A,
            body: vec![0x00, 0x02, 0x00, lo, hi],
        }
    }

    /// Build a clean non-deletable Footer Separation Distance (`0xD1 0x1B`) function.
    pub fn footer_distance(wpu: Wpu) -> Self {
        let [lo, hi] = (wpu.0.clamp(0, u16::MAX as i32) as u16).to_le_bytes();
        Self {
            group: 0xD1,
            subgroup: 0x1B,
            body: vec![0x00, 0x02, 0x00, lo, hi],
        }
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
        Self {
            group: 0xD1,
            subgroup: 0x02,
            body: vec![0x00, 0x01, 0x00, mask, 0x00, 0x0A],
        }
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
        let raw_sz = u16::from_le_bytes([non_del[10], non_del[11]]) as u32;
        let size_50pt = (raw_sz > 0).then_some(raw_sz);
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
        Self {
            group: 0xD1,
            subgroup: 0x03,
            body,
        }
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
        Self {
            group: 0xD1,
            subgroup: 0x18,
            body: vec![0x80, 0x01, p0, p1, 0x00, 0x00, 0x00, 0x00],
        }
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
        Self {
            group: 0xD9,
            subgroup: 0x02,
            body: vec![0x00, 0x02, 0x00, 0x00, method.to_wpd_code()],
        }
    }

    /// Decode Set New Page Number Value (`0xD8 0x02`, level `0x0001`).
    pub fn new_page_number(&self) -> Option<u32> {
        if self.group != 0xD8 || self.subgroup != 0x02 {
            return None;
        }
        let (non_del, _) = self.non_deletable_and_deletable()?;
        if non_del.len() >= 4 && non_del[0] == 0x01 && non_del[1] == 0x00 {
            let val = u16::from_le_bytes([non_del[2], non_del[3]]) as u32;
            (val > 0).then_some(val)
        } else {
            None
        }
    }

    /// Build a clean non-deletable Set New Page Number Value (`0xD8 0x02`) function.
    pub fn new_page_number_code(val: u16) -> Self {
        let [lo, hi] = val.max(1).to_le_bytes();
        Self {
            group: 0xD8,
            subgroup: 0x02,
            body: vec![0x00, 0x04, 0x00, 0x01, 0x00, lo, hi],
        }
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
        Self {
            group: 0xD1,
            subgroup: 0x11,
            body,
        }
    }

    /// Decode an inline Display Number On token (`0xDA 0x04` Page Number, `0xDA 0x14` Total Pages).
    pub fn inline_number_on(&self) -> Option<InlineNumberKind> {
        if self.group != 0xDA {
            return None;
        }
        match self.subgroup {
            0x04 => Some(InlineNumberKind::PageNumber),
            0x14 => Some(InlineNumberKind::TotalPages),
            _ => None,
        }
    }

    /// Decode an inline Display Number Off token (`0xDA 0x05` Page Number, `0xDA 0x15` Total Pages).
    pub fn inline_number_off(&self) -> Option<InlineNumberKind> {
        if self.group != 0xDA {
            return None;
        }
        match self.subgroup {
            0x05 => Some(InlineNumberKind::PageNumber),
            0x15 => Some(InlineNumberKind::TotalPages),
            _ => None,
        }
    }

    /// Build an inline Display Number On (`0xDA 0x04` / `0x14`, 13 bytes matching WP 8.1) function.
    pub fn inline_number_on_code(kind: InlineNumberKind) -> Self {
        Self {
            group: 0xDA,
            subgroup: kind.on_subgroup(),
            body: vec![0x03, 0x01, 0x00, 0x00, 0x00, 0x00],
        }
    }

    /// Build an inline Display Number Off (`0xDA 0x05` / `0x15`, 10 bytes matching WP 8.1) function.
    pub fn inline_number_off_code(kind: InlineNumberKind) -> Self {
        Self {
            group: 0xDA,
            subgroup: kind.off_subgroup(),
            body: vec![0x03, 0x00, 0x00],
        }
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

    /// Build a Font Face (`0xD4 0x1A`, 31 bytes matching live WP 8.1) variable function.
    pub fn font_face(pid: u16, size_50pt: u32) -> Self {
        let [p0, p1] = pid.to_le_bytes();
        let [s0, s1] = (size_50pt.clamp(50, u16::MAX as u32) as u16).to_le_bytes();
        Self {
            group: 0xD4,
            subgroup: 0x1A,
            body: vec![
                0x80, 0x01, p0, p1, // flags=0x80, 1 child PID
                0x08, 0x00, // non_del_len = 8
                s0, s1, 0xB2, 0x3C, 0x02, 0x00, s0, s1, // non-deletable
                0x00, 0x00, s0, s1, 0x02, 0x00, s0, s1, 0x00, 0x00, // deletable
            ],
        }
    }

    /// Build a Font Size (`0xD4 0x1B`, 31 bytes matching live WP 8.1) variable function.
    pub fn font_size(size_50pt: u32) -> Self {
        let [s0, s1] = (size_50pt.clamp(50, u16::MAX as u32) as u16).to_le_bytes();
        Self {
            group: 0xD4,
            subgroup: 0x1B,
            body: vec![
                0x80, 0x01, 0x00, 0x00, // flags=0x80, 1 PID = 0 (preserve font family)
                0x08, 0x00, // non_del_len = 8
                s0, s1, 0xC6, 0x3D, 0x03, 0x00, s0, s1, // non-deletable
                0x02, 0x00, 0x58, 0x02, 0x09, 0x00, 0x58, 0x02, 0x00, 0x00, // deletable
            ],
        }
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
        Self {
            group: 0xD4,
            subgroup: 0x18,
            body: vec![0x00, 0x03, 0x00, r, g, b, 0x00, 0x00, 0x00],
        }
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
        None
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

    pub fn is_table_row(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x0B | 0x0C | 0x0D | 0x0E | 0x13)
    }

    pub fn is_table_off(&self) -> bool {
        self.group == 0xD0 && matches!(self.subgroup, 0x10 | 0x11 | 0x12)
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
        let mut meta = TableCellMeta::default();
        if !(self.is_table_cell() || self.is_table_row()) {
            return meta;
        }
        let (nd, _) = match self.non_deletable_and_deletable() {
            Some(pair) => pair,
            None => return meta,
        };
        // `nd[0..2]` is the inner block length before the subfunction tail (ending with `0x20`).
        // Prefer that exact offset; fallback to last `0x20` only when absent.
        let inner_end = if nd.len() >= 2 {
            let sub_len = u16::from_le_bytes([nd[0], nd[1]]) as usize;
            let cand = 2usize.saturating_add(sub_len);
            if cand <= nd.len() && nd.get(cand.saturating_sub(1)) == Some(&0x20) {
                Some(cand)
            } else {
                None
            }
        } else {
            None
        };
        let start = match inner_end.or_else(|| nd.iter().position(|&b| b == 0x20).map(|i| i + 1)) {
            Some(i) if i < nd.len() => i,
            _ => return meta,
        };
        // Inside the tail after `0x20`, paired gates `0x80..=0x8F` wrap subfunctions (skipping
        // non-gate bytes like cached WPU heights).
        let mut pos = start;
        while pos < nd.len() {
            let g = nd[pos];
            if (0x80..=0x8F).contains(&g) {
                if let Some(rel_end) = nd[pos + 1..].iter().position(|&b| b == g) {
                    let payload = &nd[pos + 1..pos + 1 + rel_end];
                    if g == 0x85 && payload.len() >= 2 {
                        let col_byte = payload[0];
                        let row_byte = payload[1];
                        meta.span = TableCellSpan {
                            covered_from_above: (col_byte & 0x80) != 0,
                            col_span: (col_byte & 0x7F).max(1),
                            row_span: row_byte.max(1),
                        };
                    }
                    pos += rel_end + 2;
                    continue;
                }
                break;
            }
            pos += 1;
        }
        meta
    }

    /// Build a WP 8.1-compatible Table Definition (`0xD4 0x2A`, 119 B framing) function.
    pub fn table_def_on(num_cols: u8, border_pid: u16) -> Self {
        let mut body = vec![0u8; 112];
        // Match verified live WP 8.1 `t1_basic_table.wpd` structure (flags=0x83, 4 PID slots).
        body[0] = 0x83;
        body[1] = 0x04;
        // PID slot 2 holds the border style packet (`0x42`).
        let bp = border_pid.to_le_bytes();
        body[6] = bp[0];
        body[7] = bp[1];
        // non_del / table flags
        body[10] = 0x12;
        body[13] = num_cols.max(1);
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
        Self {
            group: 0xD4,
            subgroup: 0x2A,
            body,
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
        Self {
            group: 0xD4,
            subgroup: 0x2C,
            body,
        }
    }

    /// Build a Table Definition End (`0xD4 0x2B`, 10 B framing) function.
    pub fn table_def_off() -> Self {
        Self {
            group: 0xD4,
            subgroup: 0x2B,
            body: vec![0x03, 0x00, 0x00],
        }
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
        Self {
            group: 0xD0,
            subgroup,
            body,
        }
    }

    pub fn table_row(span: Option<TableCellSpan>) -> Self {
        Self::build_table_boundary(0x0B, span)
    }

    pub fn table_cell(span: Option<TableCellSpan>) -> Self {
        Self::build_table_boundary(0x0A, span)
    }

    pub fn table_off() -> Self {
        Self {
            group: 0xD0,
            subgroup: 0x11,
            body: vec![
                0x00, 0x0F, 0x00, 0x0D, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x0D,
                0x02, 0x00, 0x0D, 0x20,
            ],
        }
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
        Self {
            group: 0xD2,
            subgroup: 0x02,
            body,
        }
    }

    /// Build a WP 8.1 Columns Off (`0xD2 0x02`, `num_cols = 1`) function.
    pub fn column_off() -> Self {
        Self {
            group: 0xD2,
            subgroup: 0x02,
            body: vec![0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01],
        }
    }

    pub fn hard_column() -> Self {
        Self {
            group: 0xD0,
            subgroup: 0x07,
            body: vec![
                0x00, 0x0B, 0x00, 0x09, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x20,
            ],
        }
    }

    pub fn terminating_hard_column() -> Self {
        Self {
            group: 0xD0,
            subgroup: 0x1A,
            body: vec![
                0x00, 0x0B, 0x00, 0x09, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x20,
            ],
        }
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

    pub fn is_center_on_margins(&self) -> bool {
        self.group == 0xE0 && matches!(self.subgroup, 0x40 | 0x42)
    }

    pub fn is_flush_right(&self) -> bool {
        self.group == 0xE0 && matches!(self.subgroup, 0x80 | 0x82)
    }

    pub fn center_on_margins() -> Self {
        Self {
            group: 0xE0,
            subgroup: 0x40,
            body: vec![0x00, 0x00, 0x00],
        }
    }

    pub fn center_on_margins_dot() -> Self {
        Self {
            group: 0xE0,
            subgroup: 0x42,
            body: vec![0x00, 0x00, 0x00],
        }
    }

    pub fn flush_right() -> Self {
        Self {
            group: 0xE0,
            subgroup: 0x80,
            body: vec![0x00, 0x00, 0x00],
        }
    }

    pub fn flush_right_dot() -> Self {
        Self {
            group: 0xE0,
            subgroup: 0x82,
            body: vec![0x00, 0x00, 0x00],
        }
    }

    // ---- Phase 9 M1: Tabs (0xD3 0x04 / 0xE0), Hyphenation, Keep Together, Center Page, Advance, Delay ----

    /// Build a live-verified Tab Set (`0xD3 0x04`) variable function.
    ///
    /// Wire format verified against WP 8.1 (`p_tabtypes.wpd`):
    /// `flags=0x00`, `nd = [rel: u8, origin_wpu: u16 LE, count: u16 LE, pos_0: u16 LE, (type: u8, pos: u16 LE) * (count - 1)]`,
    /// followed by WP 8.1's standard 10-byte deletable trailer.
    pub fn tab_set(def: &TabSetDef) -> Self {
        let mut sorted = def.stops.clone();
        sorted.sort_by_key(|s| s.pos_wpu);
        sorted.dedup_by_key(|s| s.pos_wpu);

        let mut nd = Vec::with_capacity(7 + sorted.len() * 3);
        nd.push(if def.relative { 1 } else { 0 });
        nd.extend_from_slice(&def.origin_wpu.to_le_bytes());
        // WP 8.1 writes an implicit pos_0 = 0 slot followed by explicit `(type, pos)` triples.
        let count = (sorted.len() + 1).min(u16::MAX as usize) as u16;
        nd.extend_from_slice(&count.to_le_bytes());
        nd.extend_from_slice(&0u16.to_le_bytes());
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
        Self {
            group: 0xD3,
            subgroup: 0x04,
            body,
        }
    }

    /// Decode a Tab Set (`0xD3 0x04`) variable function (including RLE `0x80 | N` repeats).
    pub fn tab_set_def(&self) -> Option<TabSetDef> {
        if self.group != 0xD3 || self.subgroup != 0x04 {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        if nd.len() < 7 {
            return None;
        }
        let relative = nd[0] != 0;
        let origin_wpu = u16::from_le_bytes([nd[1], nd[2]]);
        let count = u16::from_le_bytes([nd[3], nd[4]]) as usize;
        let first_pos = u16::from_le_bytes([nd[5], nd[6]]);
        let mut stops = Vec::new();
        let mut cur_pos = first_pos;
        let mut last_type = 0x00u8;
        let mut off = 7usize;
        // Skip implicit zero-origin stop if non-empty stops follow; otherwise record it if > 0.
        if first_pos > 0 && count == 1 {
            stops.push(TabStop::from_wpd(first_pos, 0x00));
        }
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
        Self {
            group: 0xE0,
            subgroup: action.to_subgroup(),
            body: vec![0x00, 0x00, 0x00],
        }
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
        let code = (ch as u32).min(u16::MAX as u32) as u16;
        let [c0, c1] = code.to_le_bytes();
        Self {
            group: 0xD4,
            subgroup: 0x00,
            body: vec![0x00, 0x02, 0x00, c0, c1, b'.', 0x00],
        }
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

    /// Build a Dot Leader specification (`0xD4 0x1E`) variable function.
    pub fn dot_leader_code(ch: char, spaces: u8) -> Self {
        let code = (ch as u32).min(u16::MAX as u32) as u16;
        let [c0, c1] = code.to_le_bytes();
        Self {
            group: 0xD4,
            subgroup: 0x1E,
            body: vec![0x00, 0x03, 0x00, c0, c1, spaces, b'.', 0x00, 0x01],
        }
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
        Self {
            group: 0xD3,
            subgroup: 0x06,
            body: vec![0x00, 0x01, 0x00, on, prev],
        }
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
        Self {
            group: 0xD3,
            subgroup: 0x02,
            body: vec![0x00, 0x01, 0x00, val, 0x19],
        }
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
        Self {
            group: 0xD3,
            subgroup: 0x03,
            body: vec![0x00, 0x01, 0x00, val, 0x0A],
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
        Self {
            group: 0xD1,
            subgroup: 0x06,
            body: vec![0x00, 0x01, 0x00, on, prev],
        }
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
        Self {
            group: 0xD1,
            subgroup: sg,
            body: vec![0x00, 0x01, 0x00, on, prev],
        }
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
        Self {
            group: 0xD4,
            subgroup: 0x1F,
            body: vec![0x00, 0x01, 0x00, lines.max(1)],
        }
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
            Self {
                group: 0xD4,
                subgroup: 0x26,
                body: vec![0x01, 0x02, 0x00, 0xE0, 0x00],
            }
        } else {
            Self {
                group: 0xD4,
                subgroup: 0x27,
                body: vec![
                    0x01, 0x02, 0x00, 0xE0, 0x00, 0x03, 0x90, 0x05, 0xE8, 0x00, 0x00, 0x00,
                ],
            }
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
        Self {
            group: 0xD4,
            subgroup: sg,
            body: vec![
                0x00, 0x03, 0x00, mode, a0, a1, // non-deletable
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // deletable placeholder
            ],
        }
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
        let mode = nd[0];
        match (self.subgroup, mode) {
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
        Self {
            group: 0xD1,
            subgroup: 0x15,
            body: vec![0x80, 0x01, p0, p1, 0x04, 0x00, t0, t1, d0, d1],
        }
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
        Self {
            group: 0xDD,
            subgroup,
            body,
        }
    }

    fn style_off_marker(subgroup: u8) -> Self {
        Self {
            group: 0xDD,
            subgroup,
            body: vec![0x03, 0x00, 0x00, 0x00],
        }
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
        Self {
            group: 0xDD,
            subgroup: 0x08,
            body: vec![
                0x83, 0x01, p[0], p[1], 0x02, 0x00, h[0], h[1], 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00,
            ],
        }
    }
    pub fn style_para_end_off() -> Self {
        Self::style_off_marker(0x09)
    }
    pub fn style_open_on(pid: u16, sys_num: u8) -> Self {
        let p = pid.to_le_bytes();
        Self {
            group: 0xDD,
            subgroup: 0x0A,
            body: vec![0x83, 0x01, p[0], p[1], 0x03, 0x00, 0x02, 0x00, sys_num],
        }
    }
    pub fn style_open_off() -> Self {
        Self {
            group: 0xDD,
            subgroup: 0x0B,
            body: vec![0x03, 0x00, 0x00, 0x04],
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
        let mut prop_count = 0i32;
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
                ColumnWidthSpec::Proportional(_) => prop_count += 1,
            }
        }

        let remaining = (content_w - fixed_sum).max(0);
        let mut prop_used = 0i32;
        let mut prop_idx = 0i32;
        let mut widths = Vec::with_capacity(n * 2 - 1);
        for spec in resolved_specs {
            let w = match spec {
                ColumnWidthSpec::FixedWpu(w) => w.max(0),
                ColumnWidthSpec::Proportional(_) => {
                    prop_idx += 1;
                    if prop_count <= 0 {
                        0
                    } else if prop_idx == prop_count {
                        (remaining - prop_used).max(120)
                    } else {
                        let share = (remaining / prop_count).max(120);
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
            specs.push(ColumnWidthSpec::Proportional(0x8000));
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

fn format_alpha(n: u32, upper: bool) -> String {
    if n == 0 {
        return "0".to_string();
    }
    let mut rem = n;
    let mut bytes = Vec::new();
    while rem > 0 {
        rem -= 1;
        let ch = ((rem % 26) as u8) + if upper { b'A' } else { b'a' };
        bytes.push(ch);
        rem /= 26;
    }
    bytes.reverse();
    String::from_utf8(bytes).unwrap_or_else(|_| n.to_string())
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

/// Inline display number reference pair (`0xDA 0x04/0x05` Page Number, `0xDA 0x14/0x15` Total Pages).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InlineNumberKind {
    PageNumber,
    TotalPages,
}

impl InlineNumberKind {
    pub fn on_subgroup(self) -> u8 {
        match self {
            Self::PageNumber => 0x04,
            Self::TotalPages => 0x14,
        }
    }

    pub fn off_subgroup(self) -> u8 {
        match self {
            Self::PageNumber => 0x05,
            Self::TotalPages => 0x15,
        }
    }

    pub fn reveal_name(self) -> &'static str {
        match self {
            Self::PageNumber => "Pg Num",
            Self::TotalPages => "Total Pgs",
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
            0x10 | 0x11 => Some(Self::LeftTab { dot_leader: false }),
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
            Token::RawSingleByte(HYPH_SOFT) => write!(f, "[- Soft Hyphen]"),
            Token::RawSingleByte(HYPH_HARD) => write!(f, "[- Hyphen]"),
            Token::RawSingleByte(HYPH_SOFT_RETURN) => write!(f, "[Hyph SRt]"),
            Token::RawSingleByte(HYPH_CANCEL) => write!(f, "[Cancel Hyph]"),
            Token::RawSingleByte(b) => write!(f, "[0x{b:02X}]"),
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
                    || v.is_table_col_def()
                    || v.is_table_def_off()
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
