//! Pure-Rust WordPerfect 8.1 WPU (1200 units/inch) line-breaking and page layout engine.
//!
//! Strictly deterministic integer math (`sub_wpu = 1/3000 WPU`) with zero GUI, FreeType,
//! or OS-specific rendering dependencies.

use crate::afm::{AfmMetrics, WP81_AUTO_LEADING_WPU};
use crate::codes::{Attribute, Token};
use crate::document::Document;
use crate::units::Wpu;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Sub-unit divisor for exact integer width accumulation (`3000 sub_wpu == 1 WPU`).
const SUB_WPU_PER_WPU: i64 = 3000;

/// Default WP 8.1 font size in 1/50th points (`600` == `12.0 pt`).
pub const DEFAULT_FONT_SIZE_50PT: u32 = 600;

/// Default WP 8.1 font face name when no Initial Font (`0x25`) packet is present.
pub const DEFAULT_FONT_FAMILY: &str = "Roman-WP";

/// Default tab interval in WPU (`600 WPU` == `0.50"`), relative to the active left margin.
pub const DEFAULT_TAB_INTERVAL_WPU: i32 = 600;

/// WP 8.1 paragraph justification mode (`0xD3 0x05`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Justification {
    #[default]
    Left,
    Full,
    Center,
    Right,
    All,
}

impl Justification {
    pub fn from_wpd_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Justification::Left),
            1 => Some(Justification::Full),
            2 => Some(Justification::Center),
            3 => Some(Justification::Right),
            4 => Some(Justification::All),
            _ => None,
        }
    }

    pub fn to_wpd_code(self) -> u8 {
        match self {
            Justification::Left => 0,
            Justification::Full => 1,
            Justification::Center => 2,
            Justification::Right => 3,
            Justification::All => 4,
        }
    }
}

/// Resolved style key passed to `FontMetricsProvider` and `wp-render`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FontStyle {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    /// Font size in 1/50th points (`600` = `12.0 pt`).
    pub size_50pt: u32,
}

impl Default for FontStyle {
    fn default() -> Self {
        Self {
            family: DEFAULT_FONT_FAMILY.to_string(),
            bold: false,
            italic: false,
            size_50pt: DEFAULT_FONT_SIZE_50PT,
        }
    }
}

/// Vertical font metrics in WPU for a given `FontStyle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontLineMetrics {
    pub ascender_wpu: i32,
    pub descender_wpu: i32,
    pub line_height_wpu: i32,
    pub underline_offset_wpu: i32,
    pub underline_thickness_wpu: i32,
    pub strikeout_offset_wpu: i32,
}

/// Font metric source decoupled from FreeType/OS libraries.
pub trait FontMetricsProvider {
    /// Character advance width in 1000-units-per-em (used for exact `sub_wpu` accumulation).
    fn char_width_em(&self, style: &FontStyle, ch: char) -> i32 {
        let _ = (style, ch);
        500
    }

    /// Kerning adjustment in 1000-units-per-em.
    fn kern_em(&self, style: &FontStyle, left: char, right: char) -> i32 {
        let _ = (style, left, right);
        0
    }

    /// Character advance width in rounded integer WPU.
    fn char_advance_wpu(&self, style: &FontStyle, ch: char) -> i32;

    /// Kerning adjustment between adjacent glyphs in rounded integer WPU.
    fn kern_wpu(&self, style: &FontStyle, left: char, right: char) -> i32;

    /// Vertical line metrics in WPU.
    fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics;
}

/// Pure-Rust fallback metrics approximating standard serif/sans/mono Type 1 faces
/// when no external `.afm` files are loaded.
#[derive(Debug, Default, Clone, Copy)]
pub struct FallbackMetrics;

impl FallbackMetrics {
    fn approx_width_em(style: &FontStyle, ch: char) -> i32 {
        let fam = style.family.to_ascii_lowercase();
        if fam.contains("courier") {
            return 600;
        }
        let base = match ch {
            ' ' => 250,
            'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '!' | '|' | '\'' | '`' => 278,
            'f' | 'r' | 't' | '-' | '(' | ')' | '[' | ']' | '{' | '}' => 333,
            'm' | 'w' => 722,
            'M' | 'W' => 889,
            'A' | 'B' | 'C' | 'D' | 'E' | 'G' | 'H' | 'K' | 'N' | 'O' | 'Q' | 'R' | 'T' | 'U'
            | 'V' | 'X' | 'Y' => 700,
            '0'..='9' => 500,
            'a'..='z' => 475,
            'A'..='Z' => 650,
            '—' => 1000,
            '–' => 500,
            _ => 500,
        };
        if style.bold && ch != ' ' {
            base + 25
        } else {
            base
        }
    }
}

impl FontMetricsProvider for FallbackMetrics {
    fn char_width_em(&self, style: &FontStyle, ch: char) -> i32 {
        Self::approx_width_em(style, ch)
    }

    fn char_advance_wpu(&self, style: &FontStyle, ch: char) -> i32 {
        let em = Self::approx_width_em(style, ch) as i64;
        div_round_i64(em * style.size_50pt as i64, SUB_WPU_PER_WPU) as i32
    }

    fn kern_wpu(&self, _style: &FontStyle, _left: char, _right: char) -> i32 {
        0
    }

    fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics {
        line_metrics_from_em(style.size_50pt, 689, -210, 445, -133, 50)
    }
}

/// Metrics provider backed by one or more parsed `AfmMetrics` faces.
#[derive(Debug, Default, Clone)]
pub struct AfmMetricsProvider {
    faces: BTreeMap<(String, bool, bool), AfmMetrics>,
    default_key: Option<(String, bool, bool)>,
}

impl AfmMetricsProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, family_key: impl Into<String>, bold: bool, italic: bool, afm: AfmMetrics) {
        let key = (family_key.into().to_ascii_lowercase(), bold, italic);
        if self.default_key.is_none() || (!bold && !italic) {
            self.default_key = Some(key.clone());
        }
        self.faces.insert(key, afm);
    }

    fn resolve(&self, style: &FontStyle) -> Option<&AfmMetrics> {
        let fam = style.family.to_ascii_lowercase();
        self.faces
            .get(&(fam.clone(), style.bold, style.italic))
            .or_else(|| self.faces.get(&(fam.clone(), style.bold, false)))
            .or_else(|| self.faces.get(&(fam.clone(), false, style.italic)))
            .or_else(|| self.faces.get(&(fam, false, false)))
            .or_else(|| self.default_key.as_ref().and_then(|k| self.faces.get(k)))
    }
}

impl FontMetricsProvider for AfmMetricsProvider {
    fn char_width_em(&self, style: &FontStyle, ch: char) -> i32 {
        match self.resolve(style) {
            Some(afm) => afm.char_width_em(ch),
            None => FallbackMetrics.char_width_em(style, ch),
        }
    }

    fn kern_em(&self, style: &FontStyle, left: char, right: char) -> i32 {
        match self.resolve(style) {
            Some(afm) => afm.kern_em(left, right),
            None => 0,
        }
    }

    fn char_advance_wpu(&self, style: &FontStyle, ch: char) -> i32 {
        match self.resolve(style) {
            Some(afm) => afm.char_advance_wpu(ch, style.size_50pt),
            None => FallbackMetrics.char_advance_wpu(style, ch),
        }
    }

    fn kern_wpu(&self, style: &FontStyle, left: char, right: char) -> i32 {
        match self.resolve(style) {
            Some(afm) => afm.kern_wpu(left, right, style.size_50pt),
            None => 0,
        }
    }

    fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics {
        match self.resolve(style) {
            Some(afm) => line_metrics_from_afm(afm, style.size_50pt),
            None => FallbackMetrics.line_metrics_wpu(style),
        }
    }
}

/// Compute WP 8.1 line metrics in WPU directly from an `AfmMetrics` face.
pub fn line_metrics_from_afm(afm: &AfmMetrics, size_50pt: u32) -> FontLineMetrics {
    line_metrics_from_em(
        size_50pt,
        afm.ascender,
        afm.descender,
        afm.x_height,
        afm.underline_position,
        afm.underline_thickness.max(40),
    )
}

fn line_metrics_from_em(
    size_50pt: u32,
    ascender_em: i32,
    descender_em: i32,
    x_height_em: i32,
    underline_pos_em: i32,
    underline_thick_em: i32,
) -> FontLineMetrics {
    let s = size_50pt as i64;
    let ascender_wpu = div_round_i64(ascender_em as i64 * s, SUB_WPU_PER_WPU) as i32;
    let descender_wpu = div_round_i64(descender_em as i64 * s, SUB_WPU_PER_WPU) as i32;
    let font_size_wpu = div_round_i64(s, 3) as i32;
    let line_height_wpu = (font_size_wpu + WP81_AUTO_LEADING_WPU).max(1);
    let underline_offset_wpu =
        div_round_i64((-underline_pos_em.min(-60)) as i64 * s, SUB_WPU_PER_WPU) as i32;
    let underline_thickness_wpu =
        (div_round_i64(underline_thick_em.max(40) as i64 * s, SUB_WPU_PER_WPU) as i32).max(10);
    let strikeout_offset_wpu =
        div_round_i64(((x_height_em.max(300) * 55) / 100) as i64 * s, SUB_WPU_PER_WPU) as i32;

    FontLineMetrics {
        ascender_wpu,
        descender_wpu,
        line_height_wpu,
        underline_offset_wpu,
        underline_thickness_wpu,
        strikeout_offset_wpu,
    }
}

/// Options controlling headless document layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutOptions {
    /// Override default font family when document prefix has none.
    pub default_font_family: String,
    /// Override default font size in 1/50th points (`600` = `12.0 pt`).
    pub default_size_50pt: u32,
    /// Default tab stop spacing relative to left margin (in WPU).
    pub tab_interval_wpu: i32,
    /// Apply AFM kerning pairs when present (`false` matches Corel `Roman-WP` default).
    pub enable_kerning: bool,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            default_font_family: DEFAULT_FONT_FAMILY.to_string(),
            default_size_50pt: DEFAULT_FONT_SIZE_50PT,
            tab_interval_wpu: DEFAULT_TAB_INTERVAL_WPU,
            enable_kerning: true,
        }
    }
}

/// Reason a visual line terminated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineBreakKind {
    EndOfDocument,
    HardReturn,
    SoftReturn,
    HardPage,
}

/// A single positioned glyph ready for pixel rasterization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionedGlyph {
    /// Index of the originating token in `Document::tokens()`.
    pub token_index: usize,
    pub ch: char,
    pub style: FontStyle,
    pub x_wpu: i32,
    pub baseline_y_wpu: i32,
    pub advance_wpu: i32,
    pub is_space: bool,
    pub underline: bool,
    pub double_underline: bool,
    pub strikeout: bool,
    pub redline: bool,
    pub reverse_video: bool,
    pub outline: bool,
    pub shadow: bool,
    pub underline_offset_wpu: i32,
    pub underline_thickness_wpu: i32,
    pub strikeout_offset_wpu: i32,
}

/// A single laid-out visual line in WPU coordinates (relative to page top-left `(0, 0)`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutLine {
    pub line_index: usize,
    pub start_token: usize,
    pub end_token: usize,
    pub x_start_wpu: i32,
    pub y_top_wpu: i32,
    pub baseline_y_wpu: i32,
    pub line_height_wpu: i32,
    pub width_wpu: i32,
    pub margin_left_wpu: i32,
    pub margin_right_wpu: i32,
    pub justification: Justification,
    pub ended_by: LineBreakKind,
    pub glyphs: Vec<PositionedGlyph>,
}

impl LayoutLine {
    /// Plain visible text of this line (with suppressed trailing soft wrap spaces omitted).
    pub fn text(&self) -> String {
        self.glyphs.iter().map(|g| g.ch).collect()
    }
}

/// Screen cursor geometry computed during layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutCursor {
    pub token_index: usize,
    pub line_index: usize,
    pub x_wpu: i32,
    pub y_top_wpu: i32,
    pub baseline_y_wpu: i32,
    pub line_height_wpu: i32,
}

/// Screen-space selection rectangle for a single visual line, in WPU coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionRectWpu {
    pub line_index: usize,
    pub x_start_wpu: i32,
    pub x_end_wpu: i32,
    pub y_top_wpu: i32,
    pub line_height_wpu: i32,
}

/// Complete layout for a single page (Phase 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageLayout {
    pub page_index: usize,
    pub page_width_wpu: i32,
    pub page_height_wpu: i32,
    pub margin_left_wpu: i32,
    pub margin_right_wpu: i32,
    pub margin_top_wpu: i32,
    pub margin_bottom_wpu: i32,
    pub initial_font_family: String,
    pub initial_size_50pt: u32,
    pub lines: Vec<LayoutLine>,
    pub cursor: Option<LayoutCursor>,
}

impl PageLayout {
    /// Map a page-relative WPU coordinate to the nearest legal token cursor index.
    pub fn hit_test_wpu(&self, x_wpu: i32, y_wpu: i32, min_cursor: usize) -> usize {
        if self.lines.is_empty() {
            return min_cursor;
        }
        let line = self.line_at_y_wpu(y_wpu);
        if line.glyphs.is_empty() {
            return line.start_token.max(min_cursor);
        }
        let first = &line.glyphs[0];
        if x_wpu <= first.x_wpu {
            if line.start_token < first.token_index && x_wpu < (line.x_start_wpu + first.x_wpu) / 2
            {
                return line.start_token.max(min_cursor);
            }
            return first.token_index.max(min_cursor);
        }
        for g in &line.glyphs {
            if x_wpu < g.x_wpu + g.advance_wpu / 2 {
                return g.token_index.max(min_cursor);
            }
        }
        let last = line.glyphs.last().unwrap();
        (last.token_index + 1).min(line.end_token).max(min_cursor)
    }

    fn line_at_y_wpu(&self, y_wpu: i32) -> &LayoutLine {
        let first = &self.lines[0];
        if y_wpu < first.y_top_wpu {
            return first;
        }
        for (i, line) in self.lines.iter().enumerate() {
            let bot = line.y_top_wpu + line.line_height_wpu;
            if y_wpu < bot {
                return line;
            }
            if let Some(next) = self.lines.get(i + 1) {
                if y_wpu < next.y_top_wpu {
                    let dist_cur = y_wpu - bot;
                    let dist_next = next.y_top_wpu - y_wpu;
                    return if dist_next < dist_cur { next } else { line };
                }
            }
        }
        self.lines.last().unwrap()
    }

    /// Return the horizontal WPU coordinate for `token_index` on visual line `line_idx`.
    pub fn token_x_wpu_on_line(&self, line_idx: usize, token_index: usize) -> i32 {
        let Some(line) = self.lines.get(line_idx) else {
            return self.margin_left_wpu;
        };
        if token_index <= line.start_token {
            return line.x_start_wpu;
        }
        for g in &line.glyphs {
            if g.token_index >= token_index {
                return g.x_wpu;
            }
        }
        line.x_start_wpu + line.width_wpu
    }

    /// Compute one WPU selection highlight rectangle per visual line intersecting `[start, end)`.
    pub fn selection_rects_wpu(
        &self,
        start_token: usize,
        end_token: usize,
    ) -> Vec<SelectionRectWpu> {
        let lo = start_token.min(end_token);
        let hi = start_token.max(end_token);
        if lo == hi {
            return Vec::new();
        }
        let mut rects = Vec::new();
        for (i, line) in self.lines.iter().enumerate() {
            let is_hard_break =
                matches!(line.ended_by, LineBreakKind::HardReturn | LineBreakKind::HardPage);
            let line_inclusive_end = if is_hard_break {
                line.end_token.saturating_add(1)
            } else {
                line.end_token
            };
            if lo < line_inclusive_end && hi > line.start_token {
                let x0 = self.token_x_wpu_on_line(i, lo.max(line.start_token));
                let mut x1 = if hi >= line.end_token {
                    line.x_start_wpu + line.width_wpu
                } else {
                    self.token_x_wpu_on_line(i, hi)
                };
                if is_hard_break && hi > line.end_token {
                    x1 = x1.max(x0) + 120;
                } else if x1 <= x0 {
                    x1 = x0 + 40;
                }
                rects.push(SelectionRectWpu {
                    line_index: i,
                    x_start_wpu: x0,
                    x_end_wpu: x1,
                    y_top_wpu: line.y_top_wpu,
                    line_height_wpu: line.line_height_wpu,
                });
            }
        }
        rects
    }

    /// Return the index of the visual line owning `cursor_token`.
    pub fn line_index_for_cursor(&self, cursor_token: usize) -> usize {
        if self.lines.is_empty() {
            return 0;
        }
        for (i, line) in self.lines.iter().enumerate() {
            let owns = if line.ended_by == LineBreakKind::SoftReturn {
                cursor_token >= line.start_token && cursor_token < line.end_token
            } else {
                cursor_token >= line.start_token && cursor_token <= line.end_token
            };
            if owns {
                return i;
            }
        }
        if cursor_token < self.lines[0].start_token {
            0
        } else {
            self.lines.len() - 1
        }
    }

    /// Return `(start, end)` token bounds for the visual line owning `cursor_token`.
    pub fn visual_line_bounds(&self, cursor_token: usize, min_cursor: usize) -> (usize, usize) {
        if self.lines.is_empty() {
            return (min_cursor, min_cursor);
        }
        let line = &self.lines[self.line_index_for_cursor(cursor_token)];
        let start = line.start_token.max(min_cursor);
        let end = if line.ended_by == LineBreakKind::SoftReturn {
            line.glyphs
                .last()
                .map(|g| (g.token_index + 1).min(line.end_token))
                .unwrap_or(line.end_token)
                .max(start)
        } else {
            line.end_token.max(start)
        };
        (start, end)
    }

    /// Move `cursor_token` vertically by `delta_lines`, preserving `preferred_x_wpu` when set.
    ///
    /// Returns `Some((new_cursor_token, target_x_wpu))`, or `None` if already at the boundary line.
    pub fn move_cursor_vertical(
        &self,
        cursor_token: usize,
        delta_lines: isize,
        preferred_x_wpu: Option<i32>,
        min_cursor: usize,
    ) -> Option<(usize, i32)> {
        if self.lines.is_empty() {
            return None;
        }
        let cur_idx = self.line_index_for_cursor(cursor_token);
        let max_idx = (self.lines.len() - 1) as isize;
        let target_idx = (cur_idx as isize + delta_lines).clamp(0, max_idx) as usize;
        if target_idx == cur_idx {
            return None;
        }
        let target_x = preferred_x_wpu
            .unwrap_or_else(|| self.token_x_wpu_on_line(cur_idx, cursor_token));
        let target_line = &self.lines[target_idx];
        let mid_y = target_line.y_top_wpu + target_line.line_height_wpu / 2;
        let new_tok = self.hit_test_wpu(target_x, mid_y, min_cursor);
        Some((new_tok, target_x))
    }
}

#[derive(Debug, Clone)]
struct LayoutState {
    margin_left_wpu: i32,
    margin_right_wpu: i32,
    margin_top_wpu: i32,
    margin_bottom_wpu: i32,
    base_family: String,
    base_size_50pt: u32,
    justification: Justification,
    line_spacing_fp16: u32,
    attr_counts: [u16; 18],
}

impl LayoutState {
    fn from_document(doc: &Document, options: &LayoutOptions) -> Self {
        let (init_family, init_size) = doc
            .wpd_prefix()
            .and_then(|p| p.initial_font())
            .unwrap_or_else(|| {
                (
                    options.default_font_family.clone(),
                    options.default_size_50pt,
                )
            });
        let page = doc.page();
        Self {
            margin_left_wpu: page.margin_left.0,
            margin_right_wpu: page.margin_right.0,
            margin_top_wpu: page.margin_top.0,
            margin_bottom_wpu: page.margin_bottom.0,
            base_family: init_family,
            base_size_50pt: init_size.max(50),
            justification: Justification::Left,
            line_spacing_fp16: 65_536, // 1.0x
            attr_counts: [0u16; 18],
        }
    }

    fn has(&self, attr: Attribute) -> bool {
        self.attr_counts[attr.to_wpd_code() as usize] > 0
    }

    fn effective_style_and_offset(&self, ch: char) -> (char, FontStyle, i32) {
        let mut draw_ch = ch;
        let mut pct = 100u32;
        let mut y_shift_wpu = 0i32;

        // WP 8.1 empirical size ratios (verified against live xwp Probe B):
        // ExtraLarge=200%, VeryLarge=150%, Large=120%, Small=80%, Fine=60%, Super/Sub=60%.
        if self.has(Attribute::ExtraLarge) {
            pct = 200;
        } else if self.has(Attribute::VeryLarge) {
            pct = 150;
        } else if self.has(Attribute::Large) {
            pct = 120;
        } else if self.has(Attribute::SmallPrint) {
            pct = 80;
        } else if self.has(Attribute::FinePrint) {
            pct = 60;
        }

        if self.has(Attribute::SmallCaps) && ch.is_lowercase() {
            let upper = ch.to_uppercase().next().unwrap_or(ch);
            draw_ch = upper;
            pct = (pct * 80) / 100;
        }

        let base_wpu = div_round_i64(self.base_size_50pt as i64, 3) as i32;
        if self.has(Attribute::Superscript) {
            pct = (pct * 60) / 100;
            y_shift_wpu = -div_round_i64(base_wpu as i64 * 30, 100) as i32;
        } else if self.has(Attribute::Subscript) {
            pct = (pct * 60) / 100;
            y_shift_wpu = div_round_i64(base_wpu as i64 * 12, 100) as i32;
        }

        let size_50pt = ((self.base_size_50pt as u64 * pct as u64 + 50) / 100).max(50) as u32;
        let style = FontStyle {
            family: self.base_family.clone(),
            bold: self.has(Attribute::Bold),
            italic: self.has(Attribute::Italic),
            size_50pt,
        };
        (draw_ch, style, y_shift_wpu)
    }

    fn apply_formatting_token(&mut self, token: &Token, doc: &Document) -> bool {
        match token {
            Token::MarginLeft(w) => {
                self.margin_left_wpu = w.0;
                true
            }
            Token::MarginRight(w) => {
                self.margin_right_wpu = w.0;
                true
            }
            Token::MarginTop(w) => {
                self.margin_top_wpu = w.0;
                true
            }
            Token::MarginBottom(w) => {
                self.margin_bottom_wpu = w.0;
                true
            }
            Token::AttrOn(attr) => {
                let slot = &mut self.attr_counts[attr.to_wpd_code() as usize];
                *slot = slot.saturating_add(1);
                true
            }
            Token::AttrOff(attr) => {
                let slot = &mut self.attr_counts[attr.to_wpd_code() as usize];
                *slot = slot.saturating_sub(1);
                true
            }
            Token::RawVariable(raw) => {
                let mut handled = false;
                if let Some(pid) = raw.font_face_pid() {
                    if let Some(name) = doc
                        .wpd_prefix()
                        .and_then(|p| p.packet_by_id(pid))
                        .and_then(|pkt| pkt.desired_font_name())
                    {
                        self.base_family = name;
                        handled = true;
                    }
                }
                if let Some(sz) = raw.font_size_50pt() {
                    self.base_size_50pt = sz.max(50);
                    handled = true;
                }
                if let Some(jcode) = raw.justification_code() {
                    if let Some(j) = Justification::from_wpd_code(jcode) {
                        self.justification = j;
                        handled = true;
                    }
                }
                if let Some(fp16) = raw.line_spacing_fp16() {
                    self.line_spacing_fp16 = fp16;
                    handled = true;
                }
                handled
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
struct PendingItem {
    token_index: usize,
    kind: PendingKind,
    sub_wpu_width: i64,
    advance_wpu: i32,
    y_shift_wpu: i32,
    line_metrics: FontLineMetrics,
    can_break_after: bool,
    suppress_at_wrap: bool,
    /// When `kind == Glyph`, holds styled glyph info.
    glyph: Option<(char, FontStyle, Decorations)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingKind {
    Glyph,
    Space,
    HardSpace,
    Tab,
}

#[derive(Debug, Clone, Copy, Default)]
struct Decorations {
    underline: bool,
    double_underline: bool,
    strikeout: bool,
    redline: bool,
    reverse_video: bool,
    outline: bool,
    shadow: bool,
}

impl Decorations {
    fn from_state(state: &LayoutState) -> Self {
        Self {
            underline: state.has(Attribute::Underline),
            double_underline: state.has(Attribute::DoubleUnderline),
            strikeout: state.has(Attribute::Strikeout),
            redline: state.has(Attribute::Redline),
            reverse_video: state.has(Attribute::ReverseVideo),
            outline: state.has(Attribute::Outline),
            shadow: state.has(Attribute::Shadow),
        }
    }
}

/// Lay out the document's first page in WPU coordinates (1200 units/inch).
pub fn layout_document(
    doc: &Document,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> PageLayout {
    let page = doc.page();
    let page_width_wpu = page.width.0;
    let page_height_wpu = page.height.0;

    let mut state = LayoutState::from_document(doc, options);
    let initial_font_family = state.base_family.clone();
    let initial_size_50pt = state.base_size_50pt;

    // Scan leading margin tokens before the first visible token or line break so
    // in-memory Documents constructed with insert_token(Token::Margin*) behave identically
    // to Documents loaded via from_wpd_bytes().
    for tok in doc.tokens() {
        if tok.to_plain_text().is_some() || tok.is_line_break() {
            break;
        }
        match tok {
            Token::MarginLeft(w) => state.margin_left_wpu = w.0,
            Token::MarginRight(w) => state.margin_right_wpu = w.0,
            Token::MarginTop(w) => state.margin_top_wpu = w.0,
            Token::MarginBottom(w) => state.margin_bottom_wpu = w.0,
            _ => {}
        }
    }

    let initial_margin_left = state.margin_left_wpu;
    let initial_margin_right = state.margin_right_wpu;
    let initial_margin_top = state.margin_top_wpu;
    let initial_margin_bottom = state.margin_bottom_wpu;

    let mut y_top_wpu = state.margin_top_wpu;
    let mut lines: Vec<LayoutLine> = Vec::new();
    let mut current: Vec<PendingItem> = Vec::new();
    let mut line_start_tok = 0usize;
    let mut line_margin_left = state.margin_left_wpu;
    let mut line_margin_right = state.margin_right_wpu;
    let mut line_just = state.justification;
    let mut line_spacing_fp16 = state.line_spacing_fp16;
    let mut cur_sub_wpu = 0i64;
    let mut last_char: Option<(char, FontStyle)> = None;
    let mut last_break_after: Option<usize> = None; // index into `current` (break right after this item)
    let mut cursor_pos: Option<LayoutCursor> = None;
    let cursor_tok = doc.cursor();
    let mut pending_cursor_before_next_emit = false;

    let tokens = doc.tokens();

    let default_metrics_for = |st: &LayoutState| -> FontLineMetrics {
        let (_, style, _) = st.effective_style_and_offset('M');
        metrics.line_metrics_wpu(&style)
    };

    let avail_sub_wpu = |ml: i32, mr: i32| -> i64 {
        (page_width_wpu - ml - mr).max(600) as i64 * SUB_WPU_PER_WPU
    };

    let finalize_line = |lines: &mut Vec<LayoutLine>,
                         y_top_wpu: &mut i32,
                         items: Vec<PendingItem>,
                         start_tok: usize,
                         end_tok: usize,
                         ml: i32,
                         mr: i32,
                         just: Justification,
                         spacing_fp16: u32,
                         ended_by: LineBreakKind,
                         fallback_metrics: FontLineMetrics,
                         cursor_tok: usize,
                         cursor_pos: &mut Option<LayoutCursor>| {
        // Compute max ascender, max descender magnitude, and max line height across the line.
        let mut max_asc = 0i32;
        let mut max_desc_abs = 0i32;
        let mut max_lh = 0i32;
        for it in &items {
            if it.line_metrics.ascender_wpu > max_asc {
                max_asc = it.line_metrics.ascender_wpu;
            }
            let d_abs = it.line_metrics.descender_wpu.abs();
            if d_abs > max_desc_abs {
                max_desc_abs = d_abs;
            }
            if it.line_metrics.line_height_wpu > max_lh {
                max_lh = it.line_metrics.line_height_wpu;
            }
        }
        if max_lh == 0 {
            max_asc = fallback_metrics.ascender_wpu;
            max_desc_abs = fallback_metrics.descender_wpu.abs();
            max_lh = fallback_metrics.line_height_wpu;
        }
        let line_height_wpu =
            div_round_i64(max_lh as i64 * spacing_fp16 as i64, 65_536).max(1) as i32;
        // WP 8.1 places the line's leading above the baseline (baseline sits descender height
        // above the bottom of the line box), verified within < 0.7 px across all 3 gate fixtures.
        let baseline_y_wpu = *y_top_wpu + (line_height_wpu - max_desc_abs).max(max_asc);

        // Visible items for justification/width (suppress trailing spaces on soft wraps).
        let mut vis_end = items.len();
        if ended_by == LineBreakKind::SoftReturn {
            while vis_end > 0 && items[vis_end - 1].suppress_at_wrap {
                vis_end -= 1;
            }
        }

        let vis_sub_w: i64 = items[..vis_end].iter().map(|it| it.sub_wpu_width).sum();
        let vis_w_wpu = div_round_i64(vis_sub_w, SUB_WPU_PER_WPU) as i32;
        let avail_w_wpu = (page_width_wpu - ml - mr).max(0);
        let slack_wpu = (avail_w_wpu - vis_w_wpu).max(0);

        let mut x_offset_wpu = 0i32;
        let mut extra_per_space_sub = 0i64;
        let mut extra_space_rem = 0i64;
        let space_count = items[..vis_end]
            .iter()
            .filter(|it| it.kind == PendingKind::Space)
            .count() as i64;

        match just {
            Justification::Left => {}
            Justification::Center => x_offset_wpu = slack_wpu / 2,
            Justification::Right => x_offset_wpu = slack_wpu,
            Justification::Full if ended_by == LineBreakKind::SoftReturn && space_count > 0 => {
                let slack_sub = slack_wpu as i64 * SUB_WPU_PER_WPU;
                extra_per_space_sub = slack_sub / space_count;
                extra_space_rem = slack_sub % space_count;
            }
            Justification::All if space_count > 0 => {
                let slack_sub = slack_wpu as i64 * SUB_WPU_PER_WPU;
                extra_per_space_sub = slack_sub / space_count;
                extra_space_rem = slack_sub % space_count;
            }
            _ => {}
        }

        let mut glyphs = Vec::with_capacity(items.len());
        let mut run_sub = x_offset_wpu as i64 * SUB_WPU_PER_WPU;
        let mut seen_spaces = 0i64;
        let line_idx = lines.len();

        for (i, it) in items.iter().enumerate() {
            let gx = ml + div_round_i64(run_sub, SUB_WPU_PER_WPU) as i32;
            if cursor_pos.is_none() && it.token_index >= cursor_tok && it.token_index >= start_tok {
                *cursor_pos = Some(LayoutCursor {
                    token_index: cursor_tok,
                    line_index: line_idx,
                    x_wpu: gx,
                    y_top_wpu: *y_top_wpu,
                    baseline_y_wpu,
                    line_height_wpu,
                });
            }

            let mut step = it.sub_wpu_width;
            if i < vis_end && it.kind == PendingKind::Space && extra_per_space_sub > 0 {
                step += extra_per_space_sub;
                if seen_spaces < extra_space_rem {
                    step += 1;
                }
                seen_spaces += 1;
            }

            if i < vis_end {
                if let Some((ch, ref style, dec)) = it.glyph {
                    glyphs.push(PositionedGlyph {
                        token_index: it.token_index,
                        ch,
                        style: style.clone(),
                        x_wpu: gx,
                        baseline_y_wpu: baseline_y_wpu + it.y_shift_wpu,
                        advance_wpu: it.advance_wpu,
                        is_space: matches!(it.kind, PendingKind::Space | PendingKind::HardSpace),
                        underline: dec.underline,
                        double_underline: dec.double_underline,
                        strikeout: dec.strikeout,
                        redline: dec.redline,
                        reverse_video: dec.reverse_video,
                        outline: dec.outline,
                        shadow: dec.shadow,
                        underline_offset_wpu: it.line_metrics.underline_offset_wpu,
                        underline_thickness_wpu: it.line_metrics.underline_thickness_wpu,
                        strikeout_offset_wpu: it.line_metrics.strikeout_offset_wpu,
                    });
                }
            }
            if i < vis_end {
                run_sub += step;
            }
        }

        let owns_end = if ended_by == LineBreakKind::SoftReturn {
            cursor_tok >= start_tok && cursor_tok < end_tok
        } else {
            cursor_tok >= start_tok && cursor_tok <= end_tok
        };
        if cursor_pos.is_none() && owns_end {
            let end_x = ml + div_round_i64(run_sub, SUB_WPU_PER_WPU) as i32;
            *cursor_pos = Some(LayoutCursor {
                token_index: cursor_tok,
                line_index: line_idx,
                x_wpu: end_x,
                y_top_wpu: *y_top_wpu,
                baseline_y_wpu,
                line_height_wpu,
            });
        }

        lines.push(LayoutLine {
            line_index: line_idx,
            start_token: start_tok,
            end_token: end_tok,
            x_start_wpu: ml + x_offset_wpu,
            y_top_wpu: *y_top_wpu,
            baseline_y_wpu,
            line_height_wpu,
            width_wpu: vis_w_wpu,
            margin_left_wpu: ml,
            margin_right_wpu: mr,
            justification: just,
            ended_by,
            glyphs,
        });

        *y_top_wpu += line_height_wpu;
    };

    let mut idx = 0usize;
    while idx < tokens.len() {
        let tok = &tokens[idx];

        if idx == cursor_tok && current.is_empty() {
            pending_cursor_before_next_emit = true;
        }

        if state.apply_formatting_token(tok, doc) {
            if current.is_empty() {
                line_margin_left = state.margin_left_wpu;
                line_margin_right = state.margin_right_wpu;
                line_just = state.justification;
                line_spacing_fp16 = state.line_spacing_fp16;
            }
            idx += 1;
            continue;
        }

        match tok {
            Token::HardReturn => {
                let fb = default_metrics_for(&state);
                finalize_line(
                    &mut lines,
                    &mut y_top_wpu,
                    std::mem::take(&mut current),
                    line_start_tok,
                    idx,
                    line_margin_left,
                    line_margin_right,
                    line_just,
                    line_spacing_fp16,
                    LineBreakKind::HardReturn,
                    fb,
                    cursor_tok,
                    &mut cursor_pos,
                );
                cur_sub_wpu = 0;
                last_char = None;
                last_break_after = None;
                line_start_tok = idx + 1;
                line_margin_left = state.margin_left_wpu;
                line_margin_right = state.margin_right_wpu;
                line_just = state.justification;
                line_spacing_fp16 = state.line_spacing_fp16;
                pending_cursor_before_next_emit = false;
                idx += 1;
                continue;
            }
            Token::HardPage => {
                let fb = default_metrics_for(&state);
                finalize_line(
                    &mut lines,
                    &mut y_top_wpu,
                    std::mem::take(&mut current),
                    line_start_tok,
                    idx,
                    line_margin_left,
                    line_margin_right,
                    line_just,
                    line_spacing_fp16,
                    LineBreakKind::HardPage,
                    fb,
                    cursor_tok,
                    &mut cursor_pos,
                );
                break;
            }
            Token::RawVariable(raw) if raw.is_hard_page() => {
                let fb = default_metrics_for(&state);
                finalize_line(
                    &mut lines,
                    &mut y_top_wpu,
                    std::mem::take(&mut current),
                    line_start_tok,
                    idx,
                    line_margin_left,
                    line_margin_right,
                    line_just,
                    line_spacing_fp16,
                    LineBreakKind::HardPage,
                    fb,
                    cursor_tok,
                    &mut cursor_pos,
                );
                break;
            }
            Token::RawVariable(raw) if raw.is_hard_eol() => {
                let fb = default_metrics_for(&state);
                finalize_line(
                    &mut lines,
                    &mut y_top_wpu,
                    std::mem::take(&mut current),
                    line_start_tok,
                    idx,
                    line_margin_left,
                    line_margin_right,
                    line_just,
                    line_spacing_fp16,
                    LineBreakKind::HardReturn,
                    fb,
                    cursor_tok,
                    &mut cursor_pos,
                );
                cur_sub_wpu = 0;
                last_char = None;
                last_break_after = None;
                line_start_tok = idx + 1;
                line_margin_left = state.margin_left_wpu;
                line_margin_right = state.margin_right_wpu;
                line_just = state.justification;
                line_spacing_fp16 = state.line_spacing_fp16;
                pending_cursor_before_next_emit = false;
                idx += 1;
                continue;
            }
            Token::RawSingleByte(0xBC) => {
                // WP 8.1 invisible/auto soft break inside an overlong word (`ISRt`).
                // Reflow dynamically using exact width math.
                idx += 1;
                continue;
            }
            _ => {}
        }

        // Convert visible token to PendingItem.
        let maybe_item = match tok {
            Token::Tab => {
                let (_, sp_style, _) = state.effective_style_and_offset(' ');
                let sp_metric_style = FontStyle {
                    bold: false,
                    ..sp_style
                };
                let sp_em = metrics.char_width_em(&sp_metric_style, ' ') as i64;
                let sp_wpu = div_round_i64(sp_em * sp_metric_style.size_50pt as i64, SUB_WPU_PER_WPU);
                let interval_wpu = options.tab_interval_wpu.max(120) as i64;
                let cur_wpu = div_round_i64(cur_sub_wpu, SUB_WPU_PER_WPU);
                // Live WP 8.1 requires at least ~1 space of clearance before a tab stop
                // (verified: "aaaaar" @511 WPU -> 2.00", "aaaaac" / "Item 1" @533 WPU -> 2.50").
                let next_stop_wpu = ((cur_wpu + sp_wpu) / interval_wpu + 1) * interval_wpu;
                let tab_sub = (next_stop_wpu * SUB_WPU_PER_WPU - cur_sub_wpu).max(0);
                let lm = default_metrics_for(&state);
                Some(PendingItem {
                    token_index: idx,
                    kind: PendingKind::Tab,
                    sub_wpu_width: tab_sub,
                    advance_wpu: div_round_i64(tab_sub, SUB_WPU_PER_WPU) as i32,
                    y_shift_wpu: 0,
                    line_metrics: lm,
                    can_break_after: true,
                    suppress_at_wrap: false,
                    glyph: None,
                })
            }
            Token::RawVariable(raw) if raw.is_hard_left_indent() => {
                let (_, sp_style, _) = state.effective_style_and_offset(' ');
                let sp_metric_style = FontStyle {
                    bold: false,
                    ..sp_style
                };
                let sp_em = metrics.char_width_em(&sp_metric_style, ' ') as i64;
                let sp_wpu = div_round_i64(sp_em * sp_metric_style.size_50pt as i64, SUB_WPU_PER_WPU);
                let interval_wpu = options.tab_interval_wpu.max(120) as i64;
                let cur_wpu = div_round_i64(cur_sub_wpu, SUB_WPU_PER_WPU);
                let next_stop_wpu = ((cur_wpu + sp_wpu) / interval_wpu + 1) * interval_wpu;
                let tab_sub = (next_stop_wpu * SUB_WPU_PER_WPU - cur_sub_wpu).max(0);
                let lm = default_metrics_for(&state);
                Some(PendingItem {
                    token_index: idx,
                    kind: PendingKind::Tab,
                    sub_wpu_width: tab_sub,
                    advance_wpu: div_round_i64(tab_sub, SUB_WPU_PER_WPU) as i32,
                    y_shift_wpu: 0,
                    line_metrics: lm,
                    can_break_after: true,
                    suppress_at_wrap: false,
                    glyph: None,
                })
            }
            Token::HardSpace => {
                let (draw_ch, style, y_shift_wpu) = state.effective_style_and_offset(' ');
                let metric_style = FontStyle {
                    bold: false,
                    ..style.clone()
                };
                let em = metrics.char_width_em(&metric_style, draw_ch) as i64;
                let sub_w = em * style.size_50pt as i64;
                let lm = metrics.line_metrics_wpu(&style);
                let dec = Decorations::from_state(&state);
                Some(PendingItem {
                    token_index: idx,
                    kind: PendingKind::HardSpace,
                    sub_wpu_width: sub_w,
                    advance_wpu: div_round_i64(sub_w, SUB_WPU_PER_WPU) as i32,
                    y_shift_wpu,
                    line_metrics: lm,
                    can_break_after: false,
                    suppress_at_wrap: false,
                    glyph: Some((draw_ch, style, dec)),
                })
            }
            Token::SoftReturn => {
                let (draw_ch, style, y_shift_wpu) = state.effective_style_and_offset(' ');
                let metric_style = FontStyle {
                    bold: false,
                    ..style.clone()
                };
                let em = metrics.char_width_em(&metric_style, draw_ch) as i64;
                let sub_w = em * style.size_50pt as i64;
                let lm = metrics.line_metrics_wpu(&style);
                let dec = Decorations::from_state(&state);
                Some(PendingItem {
                    token_index: idx,
                    kind: PendingKind::Space,
                    sub_wpu_width: sub_w,
                    advance_wpu: div_round_i64(sub_w, SUB_WPU_PER_WPU) as i32,
                    y_shift_wpu,
                    line_metrics: lm,
                    can_break_after: true,
                    suppress_at_wrap: true,
                    glyph: Some((draw_ch, style, dec)),
                })
            }
            Token::RawVariable(raw) if raw.is_soft_eol() => {
                let (draw_ch, style, y_shift_wpu) = state.effective_style_and_offset(' ');
                let metric_style = FontStyle {
                    bold: false,
                    ..style.clone()
                };
                let em = metrics.char_width_em(&metric_style, draw_ch) as i64;
                let sub_w = em * style.size_50pt as i64;
                let lm = metrics.line_metrics_wpu(&style);
                let dec = Decorations::from_state(&state);
                Some(PendingItem {
                    token_index: idx,
                    kind: PendingKind::Space,
                    sub_wpu_width: sub_w,
                    advance_wpu: div_round_i64(sub_w, SUB_WPU_PER_WPU) as i32,
                    y_shift_wpu,
                    line_metrics: lm,
                    can_break_after: true,
                    suppress_at_wrap: true,
                    glyph: Some((draw_ch, style, dec)),
                })
            }
            Token::RawSingleByte(0x84) => {
                // WP 6/7/8 breakable hyphen (`- Hyphen`); ASCII 0x2D is non-breaking (`[-]`).
                let (draw_ch, style, y_shift_wpu) = state.effective_style_and_offset('-');
                let mut em = metrics.char_width_em(&style, draw_ch) as i64;
                if options.enable_kerning {
                    if let Some((prev_ch, ref prev_style)) = last_char {
                        if prev_style == &style {
                            em += metrics.kern_em(&style, prev_ch, draw_ch) as i64;
                        }
                    }
                }
                let sub_w = (em * style.size_50pt as i64).max(0);
                let lm = metrics.line_metrics_wpu(&style);
                let dec = Decorations::from_state(&state);
                Some(PendingItem {
                    token_index: idx,
                    kind: PendingKind::Glyph,
                    sub_wpu_width: sub_w,
                    advance_wpu: div_round_i64(sub_w, SUB_WPU_PER_WPU) as i32,
                    y_shift_wpu,
                    line_metrics: lm,
                    can_break_after: true,
                    suppress_at_wrap: false,
                    glyph: Some((draw_ch, style, dec)),
                })
            }
            _ => {
                if let Some(ch) = tok.to_plain_text() {
                    let (draw_ch, style, y_shift_wpu) = state.effective_style_and_offset(ch);
                    // Live WP 8.1 measures bold spaces using the regular face width.
                    let is_space = draw_ch == ' ';
                    let metric_style = if is_space && style.bold {
                        FontStyle {
                            bold: false,
                            ..style.clone()
                        }
                    } else {
                        style.clone()
                    };
                    let mut em = metrics.char_width_em(&metric_style, draw_ch) as i64;
                    if options.enable_kerning && !is_space {
                        if let Some((prev_ch, ref prev_style)) = last_char {
                            if prev_style == &style {
                                em += metrics.kern_em(&style, prev_ch, draw_ch) as i64;
                            }
                        }
                    }
                    let sub_w = (em * style.size_50pt as i64).max(0);
                    let lm = metrics.line_metrics_wpu(&style);
                    let dec = Decorations::from_state(&state);
                    Some(PendingItem {
                        token_index: idx,
                        kind: if is_space {
                            PendingKind::Space
                        } else {
                            PendingKind::Glyph
                        },
                        sub_wpu_width: sub_w,
                        advance_wpu: div_round_i64(sub_w, SUB_WPU_PER_WPU) as i32,
                        y_shift_wpu,
                        line_metrics: lm,
                        // Live WP 8.1 does NOT break on ASCII 0x2D '-'; only 0x84 breaks.
                        can_break_after: is_space,
                        suppress_at_wrap: is_space,
                        glyph: Some((draw_ch, style, dec)),
                    })
                } else {
                    None
                }
            }
        };

        let Some(item) = maybe_item else {
            idx += 1;
            continue;
        };

        if item.kind == PendingKind::Tab {
            last_char = None;
        } else if let Some((ch, ref st, _)) = item.glyph {
            last_char = Some((ch, st.clone()));
        }

        let max_sub = avail_sub_wpu(line_margin_left, line_margin_right);
        let would_overflow = cur_sub_wpu + item.sub_wpu_width > max_sub;

        // Soft spaces at the right margin stay on the current line (they are suppressed at wrap).
        if would_overflow && !item.suppress_at_wrap && !current.is_empty() {
            let fb = default_metrics_for(&state);
            if let Some(break_after) = last_break_after {
                let emit_end = break_after + 1;
                let tail: Vec<PendingItem> = current.drain(emit_end..).collect();
                let end_tok = current.last().map(|it| it.token_index + 1).unwrap_or(idx);
                finalize_line(
                    &mut lines,
                    &mut y_top_wpu,
                    std::mem::take(&mut current),
                    line_start_tok,
                    end_tok,
                    line_margin_left,
                    line_margin_right,
                    line_just,
                    line_spacing_fp16,
                    LineBreakKind::SoftReturn,
                    fb,
                    cursor_tok,
                    &mut cursor_pos,
                );
                line_start_tok = tail.first().map(|it| it.token_index).unwrap_or(idx);
                line_margin_left = state.margin_left_wpu;
                line_margin_right = state.margin_right_wpu;
                line_just = state.justification;
                line_spacing_fp16 = state.line_spacing_fp16;
                current = tail;
                cur_sub_wpu = current.iter().map(|it| it.sub_wpu_width).sum();
                last_break_after = current.iter().rposition(|it| it.can_break_after);
            } else {
                // Overlong unbreakable token: force character break at current position.
                let end_tok = current.last().map(|it| it.token_index + 1).unwrap_or(idx);
                finalize_line(
                    &mut lines,
                    &mut y_top_wpu,
                    std::mem::take(&mut current),
                    line_start_tok,
                    end_tok,
                    line_margin_left,
                    line_margin_right,
                    line_just,
                    line_spacing_fp16,
                    LineBreakKind::SoftReturn,
                    fb,
                    cursor_tok,
                    &mut cursor_pos,
                );
                cur_sub_wpu = 0;
                last_break_after = None;
                line_start_tok = item.token_index;
                line_margin_left = state.margin_left_wpu;
                line_margin_right = state.margin_right_wpu;
                line_just = state.justification;
                line_spacing_fp16 = state.line_spacing_fp16;
            }
        }

        if pending_cursor_before_next_emit {
            pending_cursor_before_next_emit = false;
        }
        cur_sub_wpu += item.sub_wpu_width;
        if item.can_break_after {
            last_break_after = Some(current.len());
        }
        current.push(item);
        idx += 1;
    }

    // Flush final line (even if empty, so an empty document or trailing [HRt] has a line and cursor).
    let fb = default_metrics_for(&state);
    if !current.is_empty() || lines.is_empty() || lines.last().is_some_and(|l| l.ended_by == LineBreakKind::HardReturn) {
        let ended_by = LineBreakKind::EndOfDocument;
        finalize_line(
            &mut lines,
            &mut y_top_wpu,
            current,
            line_start_tok,
            tokens.len(),
            line_margin_left,
            line_margin_right,
            line_just,
            line_spacing_fp16,
            ended_by,
            fb,
            cursor_tok,
            &mut cursor_pos,
        );
    }

    if cursor_pos.is_none() {
        if let Some(last) = lines.last() {
            cursor_pos = Some(LayoutCursor {
                token_index: cursor_tok,
                line_index: last.line_index,
                x_wpu: last.x_start_wpu + last.width_wpu,
                y_top_wpu: last.y_top_wpu,
                baseline_y_wpu: last.baseline_y_wpu,
                line_height_wpu: last.line_height_wpu,
            });
        }
    }

    PageLayout {
        page_index: 0,
        page_width_wpu,
        page_height_wpu,
        margin_left_wpu: initial_margin_left,
        margin_right_wpu: initial_margin_right,
        margin_top_wpu: initial_margin_top,
        margin_bottom_wpu: initial_margin_bottom,
        initial_font_family,
        initial_size_50pt,
        lines,
        cursor: cursor_pos,
    }
}

/// Helper converting WPU value to pixels at `dpi`.
pub fn wpu_to_px(wpu: i32, dpi: u32) -> i32 {
    Wpu(wpu).to_pixels(dpi)
}

fn div_round_i64(num: i64, den: i64) -> i64 {
    if den <= 0 {
        return 0;
    }
    if num >= 0 {
        (num + den / 2) / den
    } else {
        (num - den / 2) / den
    }
}
