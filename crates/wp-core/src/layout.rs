//! Pure-Rust WordPerfect 8.1 WPU (1200 units/inch) line-breaking and page layout engine.
//!
//! Strictly deterministic integer math (`sub_wpu = 1/3000 WPU`) with zero GUI, FreeType,
//! or OS-specific rendering dependencies.

use crate::afm::{AfmMetrics, WP81_AUTO_LEADING_WPU};
use crate::overstrike::OverstrikePart;
use crate::native_graphics::LineStyle;
use crate::codes::{
    Attribute, ColumnDef, ColumnType, ForcedPage, HeaderFooterKind, HeaderFooterOccurrence, InlineNumberKind,
    NoteNumbering, PageNumberMethod, PageNumberPosition, PartNumber, PartNumberOp, PartNumbers, Token,
    SUPPRESS_PAGE_NUMBER,
    SUPPRESS_PRINT_BOTTOM_CENTER,
};
use crate::document::Document;
use crate::token_buffer::TokenBuffer;
use crate::native_table::{
    CellCode, CellFrame, CellJustify, CellLook, CellText, ColumnFormat, RowFormat, Side, TableLook,
    TablePosition, UndoText, BOTTOM, DEFAULT_ROW_MARGIN_BOTTOM, DEFAULT_ROW_MARGIN_TOP, LEFT,
    MIN_COLUMN_WPU, MIN_ROW_WPU, RIGHT, TOP,
};
use crate::sheet::{grid_after, SheetCode, SheetGrid, SheetSlot};
use crate::merge_codes::{MergeShown, MergeView, HIDDEN_TEXT_OFF, HIDDEN_TEXT_ON, MERGE_CODE_RGB};
use crate::units::Wpu;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

mod center_tab;
mod reuse;
use reuse::{LayoutScratch, LineTops, PendingLine, WatermarkText};

mod advance;
mod boxes;
mod column_notes;
mod drawn;
mod drop_cap;
mod indent;
mod kept_lines;
mod line_numbers;
mod measure;
mod note_area;
mod on_page;
pub use on_page::{PartLine, PartOnPage};
mod page_border;
mod page_end;
mod paged;
mod para_border;
mod printed;
mod redline;
mod rule;
pub use rule::{dashes, RulePart};
mod style_end;
use column_notes::ColumnNotes;
use indent::{Indents, ParagraphFormat};
use note_area::{
    fit_footnotes, footnote_block_add, footnote_block_height_wpu, footnotes_allow_line, least_lines, note_height_wpu,
    separator_rules, split_note, Messages, NoteSpace,
};
use page_end::LineStart;
pub use paged::{CaretFormat, PagedLayout};
pub(crate) use paged::caret_from_lines;
pub use printed::OutputDevice;
use style_end::OpenStyle;
use measure::{
    advance_sub, letter_sub, overflows, space_sub, spacing_extra, spaced, spaces_end_line, tab_starts_line, DEFAULT_HZONE_RIGHT_256,
};

/// Sub-unit divisor for exact integer width accumulation (`3000 sub_wpu == 1 WPU`).
const SUB_WPU_PER_WPU: i64 = 3000;

/// Default WP 8.1 font size in 1/50th points (`600` == `12.0 pt`).
pub const DEFAULT_FONT_SIZE_50PT: u32 = 600;

/// Default WP 8.1 font face name when no Initial Font (`0x25`) packet is present.
pub const DEFAULT_FONT_FAMILY: &str = "Roman-WP";

/// Default tab interval in WPU (`600 WPU` == `0.50"`), relative to the active left margin.
pub const DEFAULT_TAB_INTERVAL_WPU: i32 = 600;

/// Default separation distance between header/footer/page-number text and body text (`0.167"`).
/// Verified empirically in live WP 8.1 Distance dialog and `p2a`/`p2b`/`p3a`.
pub const DEFAULT_HEADER_FOOTER_DISTANCE_WPU: i32 = 200;

/// Maximum per-page mid-page formatting hoist retries to prevent oscillation.
const MAX_HOIST_RETRIES_PER_PAGE: usize = 4;
/// Maximum number of times a page is laid out again to fit text beside boxes.
const MAX_BOX_RETRIES: usize = 8;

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

/// A font family name. Interned, so a glyph or a layout state copies a pointer, not the text.
#[derive(Clone, Copy)]
pub struct FontName(&'static FontEntry);

#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
struct FontEntry {
    name: &'static str,
    /// Face in which WP's window draws it, if that is another one (`font_choice::screen_face`).
    screen: Option<&'static str>,
}

/// Every font name there has been, and the one asked for last.
static FONTS: std::sync::Mutex<BTreeMap<&'static str, Vec<&'static FontEntry>>> = std::sync::Mutex::new(BTreeMap::new());
thread_local!(static LAST_FONT: std::cell::Cell<Option<FontName>> = const { std::cell::Cell::new(None) });

impl FontName {
    /// The font `name`. The text of another `FontName` gives that very font back, with its face for the window.
    pub fn new(name: &str) -> Self {
        let is_it = |e: &FontEntry| std::ptr::eq(e.name, name);
        if let Some(last) = LAST_FONT.get().filter(|l| is_it(l.0)) {
            return last;
        }
        let all = FONTS.lock().unwrap_or_else(|e| e.into_inner());
        let same = all.get(name).and_then(|entries| entries.iter().find(|e| is_it(e)).copied());
        drop(all);
        same.map_or_else(|| Self::drawn_in(name, None), Self)
    }

    /// The face `name` for the layout, drawn in the window with the letters of `screen`.
    pub fn drawn_in(name: &str, screen: Option<&'static str>) -> Self {
        let screen = screen.filter(|s| *s != name);
        if let Some(last) = LAST_FONT.get().filter(|l| l.0.name == name && l.0.screen == screen) {
            return last;
        }
        let mut all = FONTS.lock().unwrap_or_else(|e| e.into_inner());
        let known = all.get(name).and_then(|entries| entries.iter().find(|e| e.screen == screen).copied());
        let found = Self(known.unwrap_or_else(|| {
            let entry: &'static FontEntry = Box::leak(Box::new(FontEntry { name: Box::leak(name.into()), screen }));
            all.entry(entry.name).or_default().push(entry);
            entry
        }));
        LAST_FONT.set(Some(found));
        found
    }

    pub fn as_str(&self) -> &'static str {
        self.0.name
    }

    /// Face in which WP's window draws the letters, if that is not this one.
    pub fn screen(&self) -> Option<&'static str> {
        self.0.screen
    }
}
impl std::ops::Deref for FontName {
    type Target = str;
    fn deref(&self) -> &str {
        self.0.name
    }
}
impl PartialEq for FontName {
    fn eq(&self, o: &Self) -> bool {
        // Interned: the same text is the same address.
        std::ptr::eq(self.0, o.0) || self.0 == o.0
    }
}
impl Eq for FontName {}
impl PartialOrd for FontName {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for FontName {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.cmp(o.0)
    }
}
impl std::hash::Hash for FontName {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.0.hash(h)
    }
}
impl std::fmt::Debug for FontName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.name.fmt(f)
    }
}
impl std::fmt::Display for FontName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.name)
    }
}
impl From<&str> for FontName {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}
impl From<String> for FontName {
    fn from(s: String) -> Self {
        Self::new(&s)
    }
}
impl From<FontName> for String {
    fn from(n: FontName) -> Self {
        n.0.name.to_string()
    }
}
impl Serialize for FontName {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.0.name)
    }
}
impl<'de> Deserialize<'de> for FontName {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::new(&String::deserialize(d)?))
    }
}

/// Resolved style key passed to `FontMetricsProvider` and `wp-render`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FontStyle {
    pub family: FontName,
    pub bold: bool,
    pub italic: bool,
    /// Font size in 1/50th points (`600` = `12.0 pt`).
    pub size_50pt: u32,
}

/// Width in WPU of the average letter and of the space of a font, which WP's Letterspacing and Word Spacing count
/// from: their Set Pitch is 1200 divided by the width.
pub fn optimal_widths(metrics: &dyn FontMetricsProvider, style: &FontStyle) -> (i32, i32) {
    (measure::average_advance_wpu(metrics, style), (measure::space_sub(metrics, style) / SUB_WPU_PER_WPU) as i32)
}

impl Default for FontStyle {
    fn default() -> Self {
        Self {
            family: DEFAULT_FONT_FAMILY.into(),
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

/// What WP does with a face besides its widths and its baseline, in 1/1000 em. Measured in WP's print
/// (`scripts/measure_print_faces.py --only marks`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceMarks {
    /// How far superscript is raised.
    pub raise_em: i32,
    /// Left and right edge of the em dash as it is printed.
    pub dash_em: (i32, i32),
}

impl Default for FaceMarks {
    /// Roman-WP, and the dash of WP's symbol font, which most faces have.
    fn default() -> Self {
        Self { raise_em: 389, dash_em: (-2, 990) }
    }
}

/// Font metric source decoupled from FreeType/OS libraries.
pub trait FontMetricsProvider {
    fn face_marks(&self, style: &FontStyle) -> FaceMarks {
        let _ = style;
        FaceMarks::default()
    }

    /// Width of a character in the face in which WP's window draws it, in 1/1000 em, if that is not the
    /// face whose widths the layout uses. So it is with the fonts of a printer.
    fn drawn_width_em(&self, style: &FontStyle, ch: char) -> Option<i32> {
        let _ = (style, ch);
        None
    }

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

    /// Height of the capital letters in 1000-units-per-em.
    fn cap_height_em(&self, style: &FontStyle) -> i32 {
        let _ = style;
        662
    }

    /// Vertical line metrics in WPU.
    fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics;

    /// Whether all characters of the face are equally wide.
    fn is_fixed_pitch(&self, style: &FontStyle) -> bool {
        let fam = style.family.to_ascii_lowercase();
        fam.contains("courier") || fam.contains("mono")
    }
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
            '\u{2500}'..='\u{259F}' => 600,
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
        line_metrics_from_em(style.size_50pt, 662, -210, 445, -133, 50, self.is_fixed_pitch(style))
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

    fn cap_height_em(&self, style: &FontStyle) -> i32 {
        self.resolve(style).map_or(662, |afm| afm.cap_height)
    }

    fn is_fixed_pitch(&self, style: &FontStyle) -> bool {
        match self.resolve(style) {
            Some(afm) => afm.is_fixed_pitch,
            None => FallbackMetrics.is_fixed_pitch(style),
        }
    }
}

/// Compute WP 8.1 line metrics in WPU directly from an `AfmMetrics` face.
pub fn line_metrics_from_afm(afm: &AfmMetrics, size_50pt: u32) -> FontLineMetrics {
    line_metrics_from_em(
        size_50pt,
        afm.cap_height,
        afm.descender,
        afm.x_height,
        afm.underline_position,
        afm.underline_thickness.max(40),
        afm.is_fixed_pitch,
    )
}

/// Line metrics from the measures of a face in 1/1000 em. The ascent and descent are those of
/// WP's line, with its leading, not of the letters.
pub fn line_metrics_from_em(
    size_50pt: u32,
    cap_height_em: i32,
    descender_em: i32,
    x_height_em: i32,
    underline_pos_em: i32,
    underline_thick_em: i32,
    is_fixed_pitch: bool,
) -> FontLineMetrics {
    let s = size_50pt as i64;
    let (above, below) =
        measure::line_split(size_50pt, cap_height_em, descender_em.abs(), is_fixed_pitch);
    let (ascender_wpu, descender_wpu) = (above, -below);
    let line_height_wpu = (above + below).max(1);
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
    /// Apply AFM kerning pairs when present (WP 8.1 does not, unless told to).
    pub enable_kerning: bool,
    /// Relative size attribute ratios (`Preferences -> Font`, defaults match live WP 8.1).
    #[serde(default)]
    pub size_ratios: crate::prefs::SizeAttributeRatios,
    /// Window or print: the letters of a line stand at slightly different places.
    #[serde(default)]
    pub device: OutputDevice,
    /// Leave out the color behind highlighted text (Tools > Highlight > Print/Show).
    #[serde(default)]
    pub hide_highlight: bool,
    /// View > Web Page: the width of the window, else 0. Margins, paper and headers do not count then.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub web_width_wpu: i32,
}

fn is_zero(n: &i32) -> bool {
    *n == 0
}

impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            default_font_family: DEFAULT_FONT_FAMILY.into(),
            default_size_50pt: DEFAULT_FONT_SIZE_50PT,
            tab_interval_wpu: DEFAULT_TAB_INTERVAL_WPU,
            enable_kerning: false,
            size_ratios: crate::prefs::SizeAttributeRatios::default(),
            device: OutputDevice::default(),
            hide_highlight: false,
            web_width_wpu: 0,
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
    SoftPage,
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
    #[serde(default, skip_serializing_if = "is_black_rgb")]
    pub color_rgb: [u8; 3],
    /// Color behind highlighted text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_rgb: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "RunStart::goes_on")]
    pub run: RunStart,
}

/// Whether the window counts the pixel columns of a line anew at a letter, apart from a change of its looks
/// (`docs/re/29-glyph-rasterizer.md`, section 9.15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RunStart {
    #[default]
    GoesOn,
    /// Behind a font code, also one that changes nothing: from the end of the letters before it.
    Font,
    /// At the point of a decimal tab: from the edge of the page.
    Point,
}

impl RunStart {
    fn goes_on(&self) -> bool {
        *self == Self::GoesOn
    }
}

/// See [`PageLayout::margin_steps`].
fn margin_steps(tokens: &TokenBuffer, range: std::ops::Range<usize>, lines: &[LayoutLine], page: (i32, i32), bound: [i32; 4]) -> Vec<(i32, i32, i32)> {
    let (mut now, mut steps) = (page, Vec::<(i32, i32, i32)>::new());
    for t in range {
        match &*tokens[t].typed() {
            Token::MarginLeft(w) => now.0 = w.0 + bound[0],
            Token::MarginRight(w) => now.1 = w.0 + bound[1],
            _ => continue,
        }
        // A code in a line with text before it counts from the next one.
        let goes = |l: &&LayoutLine| l.glyphs.first().map_or(l.end_token, |g| g.token_index) > t;
        let Some(line) = lines.iter().find(goes) else { break };
        if steps.last().is_some_and(|s| s.0 == line.y_top_wpu) {
            steps.pop();
        }
        if steps.last().map_or(page, |s| (s.1, s.2)) != now {
            steps.push((line.y_top_wpu, now.0, now.1));
        }
    }
    steps
}

fn is_zero_sides(sides: &[i32; 4]) -> bool {
    *sides == [0; 4]
}

fn is_black_rgb(rgb: &[u8; 3]) -> bool {
    *rgb == [0, 0, 0]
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
    /// Token index and end position of each plain left tab, for saving (`wpd::complete`).
    #[serde(skip)]
    pub tab_ends: Vec<(usize, i32)>,
    /// Graphics boxes that stand at this line until the page is complete.
    #[serde(skip)]
    pub(crate) boxes: Vec<LayoutGraphicsBox>,
    /// Where the caret stands behind everything the line shows (`paged::caret_from_lines`).
    #[serde(skip)]
    pub(crate) end_x_wpu: i32,
    /// Height added after the line was made, to reach the foot of a box beside it
    /// (`boxes::Boxes::finish`). A caret on the line keeps the height without it.
    #[serde(skip)]
    pub(crate) grown_wpu: i32,
    /// Places by the widths of the layout where the window draws with others (`drawn.rs`).
    #[serde(skip)]
    pub(crate) measured: Vec<i32>,
    /// The table cell whose first line on the page this is.
    #[serde(skip)]
    pub cell: Option<Box<CellPlace>>,
    /// For a justified line: how its spaces were widened.
    #[serde(skip)]
    pub spread: Option<Spread>,
    /// For a line of a header, footer, note, text box or caption (`on_page.rs`).
    #[serde(skip)]
    pub(crate) part: Option<Box<on_page::PartLine>>,
}

/// Where a table cell stands, from the left margin and the top of its first line on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellPlace {
    left_wpu: i32,
    top_wpu: i32,
    width_wpu: i32,
    height_wpu: i32,
}

/// How the spaces of a justified line were widened. The window does it anew for its zoom ([`Spread::before`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spread {
    /// Room for the text behind the last tab, its own width, and its spaces.
    room_wpu: i32,
    text_wpu: i32,
    spaces: i32,
}

impl Spread {
    /// How far the letters behind each number of spaces are moved in a window with `wpu_per_px` WPU to a pixel.
    pub fn before(&self, wpu_per_px: i32) -> impl Fn(usize) -> i32 {
        let extra = measure::SpaceExtra::in_window(self.room_wpu, self.text_wpu, i64::from(self.spaces), i64::from(wpu_per_px));
        move |spaces| extra.before(spaces as i64) as i32
    }

    pub fn spaces(&self) -> usize {
        self.spaces as usize
    }
}

impl CellPlace {
    /// Left, top, right and bottom of the cell on the page, given its first line.
    pub fn rect(&self, line: &LayoutLine) -> [i32; 4] {
        let (x, y) = (line.margin_left_wpu + self.left_wpu, line.y_top_wpu + self.top_wpu);
        [x, y, x + self.width_wpu, y + self.height_wpu]
    }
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

/// Axis-aligned filled rectangle in WPU coordinates (relative to page top-left `(0, 0)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutRect {
    pub x_wpu: i32,
    pub y_wpu: i32,
    pub width_wpu: i32,
    pub height_wpu: i32,
    pub rgb: [u8; 3],
}

/// Axis-aligned rule/border segment in WPU coordinates (relative to page top-left `(0, 0)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LayoutRule {
    pub x0_wpu: i32,
    pub y0_wpu: i32,
    pub x1_wpu: i32,
    pub y1_wpu: i32,
    pub thickness_wpu: i32,
    pub rgb: [u8; 3],
    /// WP's dash style, 1 to 14; 0 is a whole line.
    #[serde(default, skip_serializing_if = "rule::is_zero")]
    pub dash: u8,
    /// Set if the line is one of several that belong together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<RulePart>,
}

/// Non-printing Comment marker positioned in the page's left margin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutComment {
    pub token_index: usize,
    pub comment_pid: u16,
    pub y_top_wpu: i32,
    pub preview: String,
}

/// Hyperlink hit-box and PDF annotation rectangle in WPU coordinates (top-left origin).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutHyperlink {
    pub x0_wpu: i32,
    pub y0_wpu: i32,
    pub x1_wpu: i32,
    pub y1_wpu: i32,
    pub target: String,
    pub bookmark: String,
}

/// The page of a mark, with all that a generated list can write about it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkPlace {
    pub page: u32,
    pub method: PageNumberMethod,
    /// The secondary page, chapter and volume number, as written.
    pub parts: [String; 3],
    pub total: String,
    /// The page number format of the document at this place (`U+F920` stands for the number).
    pub format: Option<String>,
    /// The token of the mark.
    pub at: usize,
    /// Number of the link that Generate makes of the page number.
    pub link: Option<u32>,
}

/// Collected TOC mark emitted during `collect_layout_index()`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TocIndexEntry {
    pub level: u8,
    /// The marked text with all codes in it.
    pub text: Vec<Token>,
    pub page_number: u32,
    pub page_method: PageNumberMethod,
    #[serde(skip)]
    pub place: MarkPlace,
}

/// Collected mark for a named list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListIndexEntry {
    pub list: String,
    pub text: Vec<Token>,
    pub page_number: u32,
    pub page_method: PageNumberMethod,
    #[serde(skip)]
    pub place: MarkPlace,
}

/// Collected Index mark emitted during `collect_layout_index()`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexMarkEntry {
    pub heading: String,
    pub subheading: String,
    pub page_number: u32,
    pub page_method: PageNumberMethod,
    /// A word that the concordance found.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automatic: bool,
    #[serde(skip)]
    pub place: MarkPlace,
}

/// Collected Table of Authorities mark emitted during `collect_layout_index()`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToaMarkEntry {
    /// Section of a full form; `None` for a short form.
    pub section: Option<String>,
    pub short_form: String,
    pub full_text: Vec<Token>,
    pub page_number: u32,
    pub page_method: PageNumberMethod,
    #[serde(skip)]
    pub place: MarkPlace,
}

/// The caption of a graphics box, for a list that takes its entries from captions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptionEntry {
    /// `0x81` figure, `0x82` table, `0x83` text, `0x84` user, `0x85` equation box.
    pub counter: u8,
    pub text: Vec<Token>,
    pub page_number: u32,
    pub page_method: PageNumberMethod,
    #[serde(skip)]
    pub place: MarkPlace,
}

/// Resolved snapshot captured at a `[Target: name]` (`0xD4 0x08`) token.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossRefTargetValue {
    pub page: u32,
    pub page_method: PageNumberMethod,
    /// The secondary page, chapter and volume number, as written.
    #[serde(default)]
    pub part_numbers: [String; 3],
    pub footnote_number: u32,
    pub endnote_number: u32,
    pub paragraph_number: String,
    pub counter_values: BTreeMap<String, String>,
    /// The number of the last box before the target as its caption writes it ("Figure 2").
    #[serde(skip)]
    pub box_number: Vec<Token>,
    /// The token of the target.
    #[serde(skip)]
    pub at: usize,
    #[serde(skip)]
    pub link: Option<u32>,
}

/// Aggregate index data collected during `collect_layout_index()`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutIndexData {
    pub toc_entries: Vec<TocIndexEntry>,
    pub list_entries: Vec<ListIndexEntry>,
    pub index_entries: Vec<IndexMarkEntry>,
    pub toa_entries: Vec<ToaMarkEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captions: Vec<CaptionEntry>,
    pub targets: BTreeMap<String, CrossRefTargetValue>,
}

/// Complete layout for a single page (Phase 2 / Phase 5 multi-page).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageLayout {
    pub page_index: usize,
    #[serde(default = "default_displayed_page_number")]
    pub displayed_page_number: u32,
    #[serde(default)]
    pub page_number_method: PageNumberMethod,
    pub page_width_wpu: i32,
    pub page_height_wpu: i32,
    pub margin_left_wpu: i32,
    pub margin_right_wpu: i32,
    pub margin_top_wpu: i32,
    pub margin_bottom_wpu: i32,
    #[serde(default)]
    pub body_top_wpu: i32,
    #[serde(default)]
    pub body_bottom_wpu: i32,
    #[serde(default)]
    pub header_separator_y_wpu: Option<i32>,
    #[serde(default)]
    pub footer_separator_y_wpu: Option<i32>,
    pub initial_font_family: String,
    pub initial_size_50pt: u32,
    #[serde(default)]
    pub header_lines: Vec<LayoutLine>,
    #[serde(default)]
    pub footer_lines: Vec<LayoutLine>,
    #[serde(default)]
    pub page_number_line: Option<LayoutLine>,
    /// Text for a PostScript printer, each to be sent before the letter of a token.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub printer_commands: Vec<(usize, crate::typesetting::PrinterCommand)>,
    /// The binding offset, which is part of the margins: left, right, top, bottom.
    #[serde(default, skip_serializing_if = "is_zero_sides")]
    pub binding_wpu: [i32; 4],
    /// Redlined text is marked in the margin; on paper it has no color then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub redline_in_margin: bool,
    /// Numbers of Line Numbering, each at the height of its line, and marks beside redlined text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub line_numbers: Vec<LayoutLine>,
    pub lines: Vec<LayoutLine>,
    /// The text of the page while a header, a note or a box on it is edited; `lines` holds that then.
    #[serde(skip)]
    pub other_lines: Vec<LayoutLine>,
    /// Left, top, right and bottom of each column of text, for the guidelines of the window.
    #[serde(skip)]
    pub column_frames: Vec<[i32; 4]>,
    /// Where the left or right margin changes on the page: top of the line, and the margins from there on.
    #[serde(skip)]
    pub margin_steps: Vec<(i32, i32, i32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watermark_lines: Arc<Vec<LayoutLine>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footnote_lines: Vec<LayoutLine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footnote_rules: Vec<LayoutRule>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub endnote_lines: Vec<LayoutLine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<LayoutComment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hyperlinks: Vec<LayoutHyperlink>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bookmark_targets: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub table_fills: Vec<LayoutRect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub table_rules: Vec<LayoutRule>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graphics_boxes: Vec<LayoutGraphicsBox>,
    #[serde(default)]
    pub ended_by_hard_page: bool,
    /// Place on the sheet of a label or of a cell of a subdivided page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<SheetSlot>,
    pub cursor: Option<LayoutCursor>,
    /// [`Self::draft_bounds_wpu`] of a page that was left without its contents to save memory.
    pub(crate) outline_draft_bounds: Option<(i32, i32)>,
}

/// Content rendered inside a laid-out graphics box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayoutBoxContent {
    TextBox { lines: Vec<LayoutLine> },
    Equation(crate::equation::LaidOutEquation),
    /// A picture, serialized as `{"Raster": ..}` or `{"Vector": ..}`.
    #[serde(untagged)]
    Graphic(crate::graphics::SharedGraphic),
}

impl LayoutBoxContent {
    /// The decoded picture, if this is one. Drop it after use: the pixels can be large.
    pub fn graphic(&self) -> Option<std::sync::Arc<crate::graphics::DecodedGraphic>> {
        match self {
            Self::Graphic(g) => Some(g.decoded()),
            _ => None,
        }
    }
}

/// Positioned Graphics Box ready for `wp-render` and `wp-core::export`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayoutGraphicsBox {
    pub token_index: usize,
    pub kind: crate::codes::GraphicsBoxKind,
    pub wrap: crate::codes::BoxWrapType,
    pub anchor: crate::codes::BoxAnchor,
    pub x_wpu: i32,
    pub y_wpu: i32,
    pub width_wpu: i32,
    pub height_wpu: i32,
    pub content_x_wpu: i32,
    pub content_y_wpu: i32,
    pub content_w_wpu: i32,
    pub content_h_wpu: i32,
    pub fill_rect: Option<LayoutRect>,
    /// Gradient or pattern in `fill_rect`, whose color is then the average.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_pattern: Option<crate::fill::FillPattern>,
    pub border_rules: Vec<LayoutRule>,
    pub caption_lines: Vec<LayoutLine>,
    pub content: LayoutBoxContent,
    /// Quarter turns of the text around the content rectangle, counterclockwise.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub text_turns: u8,
    /// Number of the layer WP stores. The boxes of a page are in the order of their layers.
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub layer: u16,
    /// What is drawn before the box: its shadow, and the frame of a box with round corners.
    #[serde(skip)]
    frame: Option<Box<LayoutGraphicsBox>>,
    /// A caption whose lines are not level, until it is put among the boxes of the page.
    #[serde(skip)]
    turned_caption: Option<Box<LayoutGraphicsBox>>,
    /// Where the text line has the start and baseline of a character box, for `boxes`.
    #[serde(skip)]
    inline_origin: (i32, i32),
}

fn is_zero_u16(v: &u16) -> bool {
    *v == 0
}

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

impl LayoutGraphicsBox {
    /// Whether this is no box of the document but a border or fill behind a page or paragraph.
    /// Draft view does not show the one of a page.
    pub fn is_page_frame(&self) -> bool {
        self.anchor == crate::codes::BoxAnchor::Page && self.is_frame()
    }

    /// [`Self::is_page_frame`], also for a border or fill of paragraphs or a drop cap.
    pub fn is_frame(&self) -> bool {
        self.token_index == 0
            && self.wrap == crate::codes::BoxWrapType::NoWrapBehind
            && matches!(&self.content, LayoutBoxContent::TextBox { lines } if lines.is_empty())
    }

    /// The gradient or pattern behind the box as a picture.
    pub(crate) fn fill_graphic(&self) -> Option<crate::graphics::SharedGraphic> {
        let area = self.fill_rect.as_ref()?;
        let size = (area.width_wpu, area.height_wpu);
        Some(crate::graphics::SharedGraphic::from_fill(self.fill_pattern?, size))
    }

    /// Whether text runs through the box.
    fn is_through(&self) -> bool {
        use crate::codes::BoxWrapType;
        matches!(self.wrap, BoxWrapType::NoWrapBehind | BoxWrapType::NoWrapInFront)
    }

    /// Move the box and all that is in it.
    pub(crate) fn shift(&mut self, dx: i32, dy: i32) {
        self.x_wpu += dx;
        self.y_wpu += dy;
        self.content_x_wpu += dx;
        self.content_y_wpu += dy;
        for other in [&mut self.frame, &mut self.turned_caption].into_iter().flatten() {
            other.shift(dx, dy);
        }
        shift_rects_rules(self.fill_rect.as_mut_slice(), &mut self.border_rules, dx, dy);
        let text = match &mut self.content {
            LayoutBoxContent::TextBox { lines } => lines.as_mut_slice(),
            _ => &mut [],
        };
        for lines in [&mut self.caption_lines[..], text] {
            for (k, line) in lines.iter_mut().enumerate() {
                shift_line_xy(line, dx, dy, k);
            }
        }
    }
}

fn default_displayed_page_number() -> u32 {
    1
}

/// Active cursor location across a multi-page `DocumentLayout`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentCursor {
    pub page_index: usize,
    pub displayed_page_number: u32,
    pub cursor: LayoutCursor,
}

/// Complete multi-page layout for a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentLayout {
    pub pages: Vec<Arc<PageLayout>>,
    pub cursor: Option<DocumentCursor>,
    pub total_pages: usize,
}

impl DocumentLayout {
    /// Total number of laid-out pages (always at least 1).
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Total number of body visual lines across all pages.
    pub fn total_body_lines(&self) -> usize {
        self.pages.iter().map(|p| p.lines.len()).sum()
    }

    /// Count visible glyphs placed outside the paper: they reach the canvas and PS/PDF output but
    /// can never be seen. Returns `(glyph_count, page_indices)`.
    pub fn off_page_glyphs(&self) -> (usize, Vec<usize>) {
        let mut count = 0usize;
        let mut pages = Vec::new();
        for page in &self.pages {
            let off = page
                .all_drawable_lines()
                .iter()
                .flat_map(|l| l.glyphs.iter())
                .filter(|g| !g.is_space && !g.ch.is_whitespace())
                .filter(|g| {
                    !(0..=page.page_height_wpu).contains(&g.baseline_y_wpu)
                        || !(0..=page.page_width_wpu).contains(&g.x_wpu)
                })
                .count();
            if off > 0 {
                count += off;
                pages.push(page.page_index);
            }
        }
        (count, pages)
    }

    /// Human-readable warning when any text lies outside the page, for export and print reports.
    pub fn off_page_warning(&self) -> Option<String> {
        let (count, pages) = self.off_page_glyphs();
        let first = pages.first()?;
        Some(format!(
            "{count} character(s) on {} page(s) lie outside the paper and will not be visible \
             (first on page {})",
            pages.len(),
            first + 1
        ))
    }

    /// Return the first page layout.
    pub fn first_page(&self) -> &Arc<PageLayout> {
        &self.pages[0]
    }

    /// Map a page-relative WPU coordinate on `page_index` to the nearest legal token cursor index.
    pub fn hit_test_page_wpu(
        &self,
        page_index: usize,
        x_wpu: i32,
        y_wpu: i32,
        min_cursor: usize,
    ) -> usize {
        self.pages
            .get(page_index)
            .unwrap_or_else(|| self.first_page())
            .hit_test_wpu(x_wpu, y_wpu, min_cursor)
    }

    /// Return `(page_index, line_index)` for the visual line owning `cursor_token`.
    pub fn page_and_line_for_cursor(&self, cursor_token: usize) -> (usize, usize) {
        if self.pages.is_empty() {
            return (0, 0);
        }
        // The caret itself is on the line where it is drawn.
        if let Some(c) = self.cursor.filter(|c| c.cursor.token_index == cursor_token) {
            if let Some(page) = self.pages.get(c.page_index).filter(|p| !p.lines.is_empty()) {
                return (c.page_index, page.line_index_for_cursor(cursor_token));
            }
        }
        for (pi, page) in self.pages.iter().enumerate() {
            for (li, line) in page.lines.iter().enumerate() {
                let owns = if matches!(
                    line.ended_by,
                    LineBreakKind::SoftReturn | LineBreakKind::SoftPage
                ) {
                    cursor_token >= line.start_token && cursor_token < line.end_token
                } else {
                    cursor_token >= line.start_token && cursor_token <= line.end_token
                };
                if owns {
                    return (pi, li);
                }
            }
            // If cursor lies in a gap between lines on this page, clamp to this page.
            if let Some(last) = page.lines.last() {
                if cursor_token < last.end_token {
                    return (pi, page.line_index_for_cursor(cursor_token));
                }
            }
        }
        let last_pi = self.pages.len() - 1;
        let last_li = self.pages[last_pi].lines.len().saturating_sub(1);
        (last_pi, last_li)
    }

    /// Return `(start, end)` token bounds for the visual line owning `cursor_token`.
    pub fn visual_line_bounds(&self, cursor_token: usize, min_cursor: usize) -> (usize, usize) {
        if self.pages.is_empty() {
            return (min_cursor, min_cursor);
        }
        let (pi, li) = self.page_and_line_for_cursor(cursor_token);
        let page = &self.pages[pi];
        let Some(line) = page.lines.get(li) else {
            return (min_cursor, min_cursor);
        };
        let start = line.start_token.max(min_cursor);
        let end = if matches!(
            line.ended_by,
            LineBreakKind::SoftReturn | LineBreakKind::SoftPage
        ) {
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

    /// Move `cursor_token` vertically across pages by `delta_lines`, preserving `preferred_x_wpu`.
    pub fn move_cursor_vertical(
        &self,
        cursor_token: usize,
        delta_lines: isize,
        preferred_x_wpu: Option<i32>,
        min_cursor: usize,
    ) -> Option<(usize, i32)> {
        let mut flat: Vec<(usize, usize)> = Vec::new();
        for (pi, page) in self.pages.iter().enumerate() {
            for li in 0..page.lines.len() {
                flat.push((pi, li));
            }
        }
        if flat.is_empty() {
            return None;
        }
        let (cur_pi, cur_li) = self.page_and_line_for_cursor(cursor_token);
        let cur_flat = flat
            .iter()
            .position(|&(p, l)| p == cur_pi && l == cur_li)
            .unwrap_or(0);
        let max_flat = (flat.len() - 1) as isize;
        let mut target_flat = (cur_flat as isize + delta_lines).clamp(0, max_flat) as usize;
        // The lines of one row beside a box are left together.
        while target_flat != cur_flat && flat[target_flat].0 == cur_pi && self.pages[cur_pi].same_row(cur_li, flat[target_flat].1) {
            let next = (target_flat as isize + delta_lines.signum()).clamp(0, max_flat) as usize;
            if next == target_flat {
                return None;
            }
            target_flat = next;
        }
        if target_flat == cur_flat {
            return None;
        }
        let target_x = preferred_x_wpu
            .unwrap_or_else(|| self.pages[cur_pi].token_x_wpu_on_line(cur_li, cursor_token));
        let (tgt_pi, tgt_li) = flat[target_flat];
        let target_line = &self.pages[tgt_pi].lines[tgt_li];
        let mid_y = target_line.y_top_wpu + target_line.line_height_wpu / 2;
        let new_tok = self.pages[tgt_pi].hit_test_wpu(target_x, mid_y, min_cursor);
        Some((new_tok, target_x))
    }
}

impl PageLayout {
    /// Top and bottom of the part of the page that Draft view shows. A page without its contents
    /// keeps the values it had with them.
    pub fn draft_bounds_wpu(&self) -> (i32, i32) {
        if let Some(bounds) = self.outline_draft_bounds {
            return bounds;
        }
        let p = self;
        let mut y_start = p.body_top_wpu.max(0);
        let mut y_end = y_start;
        let mut saw_content = false;
        for line in p
            .lines
            .iter()
            .chain(p.footnote_lines.iter())
            .chain(p.endnote_lines.iter())
        {
            if !saw_content {
                y_start = y_start.min(line.y_top_wpu.max(0));
                saw_content = true;
            }
            y_end = y_end.max(line.y_top_wpu + line.line_height_wpu.max(0));
        }
        for fill in &p.table_fills {
            if !saw_content {
                y_start = y_start.min(fill.y_wpu.max(0));
                saw_content = true;
            }
            y_end = y_end.max(fill.y_wpu + fill.height_wpu.max(0));
        }
        for rule in &p.table_rules {
            let ry0 = rule.y0_wpu.min(rule.y1_wpu).max(0);
            let ry1 = rule.y0_wpu.max(rule.y1_wpu) + rule.thickness_wpu.max(12);
            if !saw_content {
                y_start = y_start.min(ry0);
                saw_content = true;
            }
            y_end = y_end.max(ry1);
        }
        // Boxes can reach below the last line, or stand above the first.
        for b in p.graphics_boxes.iter().filter(|b| !b.is_page_frame()) {
            let lines = b.caption_lines.iter().map(|l| (l.y_top_wpu, l.line_height_wpu));
            for (y, height) in std::iter::once((b.y_wpu, b.height_wpu)).chain(lines) {
                y_start = y_start.min(y.max(0));
                y_end = y_end.max(y + height.max(0));
            }
            saw_content = true;
        }
        if !saw_content {
            y_end = y_start + 400;
        } else {
            y_end = y_end.max(y_start + 400) + 120;
        }
        y_end = y_end.min(p.page_height_wpu.max(y_start + 200));
        (y_start, y_end)
    }

    pub(crate) fn document_cursor(&self, cursor: LayoutCursor) -> DocumentCursor {
        DocumentCursor {
            page_index: self.page_index,
            displayed_page_number: self.displayed_page_number,
            cursor,
        }
    }

    /// Return all drawable foreground lines on this page (headers, body, footnotes, endnotes, footers, page number).
    /// Note: `watermark_lines` are intentionally excluded so callers render them underneath rules/fills/text.
    pub fn all_drawable_lines(&self) -> Vec<&LayoutLine> {
        let mut out = Vec::with_capacity(
            self.header_lines.len()
                + self.lines.len()
                + self.footnote_lines.len()
                + self.endnote_lines.len()
                + self.footer_lines.len()
                + usize::from(self.page_number_line.is_some()),
        );
        out.extend(self.header_lines.iter());
        out.extend(self.lines.iter());
        out.extend(self.footnote_lines.iter());
        out.extend(self.endnote_lines.iter());
        out.extend(self.line_numbers.iter());
        out.extend(self.footer_lines.iter());
        if let Some(ref pn) = self.page_number_line {
            out.push(pn);
        }
        out
    }

    /// Map a page-relative WPU coordinate to the nearest legal token cursor index.
    pub fn hit_test_wpu(&self, x_wpu: i32, y_wpu: i32, min_cursor: usize) -> usize {
        if self.lines.is_empty() {
            return min_cursor;
        }
        let line = self.line_at_pos_wpu(x_wpu, y_wpu);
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

    /// The line at a place of the page, or the nearest one. The page must have lines.
    pub fn line_at_pos_wpu(&self, x_wpu: i32, y_wpu: i32) -> &LayoutLine {
        // When multiple lines overlap vertically (table cells or multi-column lines), prefer
        // the line whose horizontal interval contains (or is closest to) `x_wpu`.
        let mut best_y_match: Option<(&LayoutLine, i32)> = None;
        for line in &self.lines {
            let bot = line.y_top_wpu + line.line_height_wpu;
            if y_wpu >= line.y_top_wpu && y_wpu < bot {
                let x_left = line.margin_left_wpu;
                let x_right = (self.page_width_wpu - line.margin_right_wpu).max(x_left);
                let dist_x = if x_wpu < x_left {
                    x_left - x_wpu
                } else if x_wpu > x_right {
                    x_wpu - x_right
                } else {
                    0
                };
                match best_y_match {
                    None => best_y_match = Some((line, dist_x)),
                    Some((_, best_d)) if dist_x < best_d => best_y_match = Some((line, dist_x)),
                    _ => {}
                }
            }
        }
        if let Some((line, _)) = best_y_match {
            return line;
        }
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

    /// The table cells on the page: a token inside of each, and left, top, right and bottom.
    pub fn cells(&self) -> impl Iterator<Item = (usize, [i32; 4])> + '_ {
        self.lines.iter().filter_map(|l| {
            let c = l.cell.as_ref()?;
            Some((l.start_token, c.rect(l)))
        })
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

    /// `true` if lines `a` and `b` are in one row of text beside graphics boxes: the text runs
    /// from each to the next at the same height.
    pub fn same_row(&self, a: usize, b: usize) -> bool {
        let (a, b) = (a.min(b), a.max(b));
        b < self.lines.len()
            && self.lines[a..=b].windows(2).all(|w| {
                w[0].ended_by == LineBreakKind::SoftReturn
                    && w[0].y_top_wpu == w[1].y_top_wpu
                    && w[0].end_token == w[1].start_token
                    && self.page_width_wpu - w[0].margin_right_wpu <= w[1].margin_left_wpu
            })
    }

    /// Return the index of the visual line owning `cursor_token`.
    pub fn line_index_for_cursor(&self, cursor_token: usize) -> usize {
        if self.lines.is_empty() {
            return 0;
        }
        for (i, line) in self.lines.iter().enumerate() {
            let owns = if matches!(
                line.ended_by,
                LineBreakKind::SoftReturn | LineBreakKind::SoftPage
            ) {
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
        let end = if matches!(
            line.ended_by,
            LineBreakKind::SoftReturn | LineBreakKind::SoftPage
        ) {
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
        let mut target_idx = (cur_idx as isize + delta_lines).clamp(0, max_idx) as usize;
        // The lines of one row beside a box are left together.
        while target_idx != cur_idx && self.same_row(cur_idx, target_idx) {
            let next = (target_idx as isize + delta_lines.signum()).clamp(0, max_idx) as usize;
            if next == target_idx {
                return None;
            }
            target_idx = next;
        }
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct TableResume {
    table_start_tok: usize,
    next_row_idx: usize,
    /// `true` when `next_row_idx` was started on an earlier page and only its `carry` cells remain.
    row_continued: bool,
    /// Cells with content still to place: `(origin_row, cell_index, consumed_wpu)`.
    carry: Vec<(usize, usize, i32)>,
}

/// Vertical limits for content that may continue on another page or column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PageFit {
    max_y_wpu: i32,
    /// Nothing has been placed yet, so deferring to a fresh page cannot gain space.
    page_is_empty: bool,
    /// Usable height of an empty page body.
    body_height_wpu: i32,
    /// Height taken at the foot of the page by the footnotes already on it.
    footnotes_h_wpu: i32,
}

impl PageFit {
    /// Lowest position usable for content above the footnotes.
    fn bottom_wpu(&self) -> i32 {
        self.max_y_wpu.saturating_sub(self.footnotes_h_wpu)
    }
}

/// An endnote waiting to be placed, or a footnote of parallel columns: WP 8.1 puts those at the end
/// of the document too.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingEndnote {
    kind: crate::codes::NoteKind,
    num: u32,
    pid: u16,
    /// Lines still to place when the note was started on an earlier page.
    rest: Vec<LayoutLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LayoutState {
    page_width_wpu: i32,
    page_height_wpu: i32,
    margin_left_wpu: i32,
    margin_right_wpu: i32,
    margin_top_wpu: i32,
    margin_bottom_wpu: i32,
    base_family: FontName,
    base_size_50pt: u32,
    justification: Justification,
    line_spacing_fp16: u32,
    attr_counts: [u16; 18],
    open_styles: Vec<OpenStyle>,
    /// Force Page code that ended an empty page; it is not to do that again.
    forced_page_at: Option<usize>,
    header_distance_wpu: i32,
    footer_distance_wpu: i32,
    headers_footers: [Option<(HeaderFooterOccurrence, u16)>; 4],
    /// Top margin of the page on which Header A and B were set.
    header_tops: [Option<i32>; 2],
    /// While a header is laid out: that margin and the one of this page. What stands at a set place on
    /// the paper moves with it.
    header_margins: Option<(i32, i32)>,
    page_number_pos: PageNumberPosition,
    page_number_size_50pt: u32,
    page_number_font_family: Option<FontName>,
    page_number_method: PageNumberMethod,
    page_number_format: Option<String>,
    displayed_page_number: u32,
    /// The secondary page, chapter and volume number that headers and page numbers show: like the
    /// page number, the last ones set on the page.
    part_numbers: PartNumbers,
    /// The page number and the others as they are at this place in the text.
    text_numbers: (u32, PartNumbers),
    active_columns: Option<ColumnDef>,
    table_resume: Option<TableResume>,
    /// Content heights already placed for each cell of a parallel-column row split across pages.
    parallel_resume: Vec<i32>,
    text_color_rgb: [u8; 3],
    highlight_rgb: Option<[u8; 3]>,
    hides_highlight: bool,
    size_ratios: crate::prefs::SizeAttributeRatios,
    // Phase 9 M1 state:
    tab_set: Option<crate::codes::TabSetDef>,
    decimal_align_char: char,
    /// Spaces (the default) and tabs (not the default) are underlined with the text around them.
    underlines: GapUnderline,
    dot_leader_char: char,
    dot_leader_spaces: u8,
    hyphenation_enabled: bool,
    /// Text in another language than English. WP 8.1 has no hyphenation for those.
    foreign_language: bool,
    hzone_left_pct: u8,
    /// Right hyphenation zone in 1/256 of the line width.
    hzone_right_256: u8,
    /// Binding offset for odd pages: the edge (0 left, 1 right, 2 top, 3 bottom) and its width.
    binding: (u8, i32),
    /// Faces in which the window draws the fonts of a printer so far: name in the layout, size, face. And the
    /// packet of the font in use.
    screen_faces: Arc<Vec<(FontName, u32)>>,
    font_pid: u16,
    /// Counts the codes for a face and for small capitals, to tell letters with one between them.
    font_codes: u8,
    /// What the binding offset adds to the margins now, in the same order.
    bound: [i32; 4],
    /// Widths of letters and spaces in percent of the normal ones.
    letter_word_spacing: (u16, u16),
    /// Line height set by a code instead of the font's; 0 = automatic.
    fixed_line_wpu: i32,
    /// Added to the height of every line (Line Height [Leading] Adjustment).
    leading_wpu: i32,
    widow_orphan: bool,
    center_current_page: bool,
    center_pages: bool,
    delayed_codes: Vec<(u16, u16)>,
    /// Delayed codes took effect with this page. WP writes them at its top, in front of the text.
    codes_came_due: bool,
    /// Paragraph format codes read last. They take effect where the next paragraph starts.
    para_format: ParagraphFormat,
    border: Option<Arc<para_border::ParagraphBorder>>,
    /// Left edge and width of the column whose footnote this is. Such notes have no margins of their own.
    note_column: Option<(i32, i32)>,
    /// The border whose frame is open at this place of the page.
    open_border: Option<Arc<para_border::ParagraphBorder>>,
    /// What moves the lines of the current paragraph in from the margins.
    indents: Indents,
    in_block_protect: bool,
    // Phase 9 M2 state:
    watermarks: [Option<(HeaderFooterOccurrence, u16)>; 2],
    text_shading_pct: u8,
    footnote_seq: u32,
    endnote_seq: u32,
    footnote_method: NoteNumbering,
    endnote_method: NoteNumbering,
    footnote_options: crate::codes::FootnoteOptions,
    pending_endnotes: Vec<PendingEndnote>,
    /// Footnote lines that did not fit on the previous page and continue at the foot of this one.
    footnote_carry: Vec<Vec<LayoutLine>>,
    active_hyperlink: Option<crate::codes::HyperlinkDef>,
    outline: crate::outline::OutlineState,
    counters: crate::outline::CounterState,
    last_outline_marker: String,
    /// Set while the text of a table cell is laid out.
    table_cell: Option<TableCellFlow>,
    merge: MergeView,
    sheet: Option<SheetGrid>,
    /// Place of the current page on its sheet.
    sheet_index: u16,
    /// A Col Border code draws lines around and between the columns.
    column_border: Option<Arc<para_border::ParagraphBorder>>,
    line_numbers: line_numbers::LineNumbers,
    /// A drop cap whose letters have not come yet.
    drop_cap: Option<Arc<crate::drop_cap::DropCap>>,
    /// What the large letters take from the lines of a header, footer or note.
    cap_area: Option<BoxExclusion>,
    page_border: Option<Arc<page_border::PageBorder>>,
    /// Page margins (left and right edge) while the margins above are those of a column or cell.
    box_frame: Option<(i32, i32)>,
    /// Font size in force before the first of the paired size codes (flag `0x87`) that are open.
    size_before_pair: Option<u32>,
    /// What to take from a height on the page to have one in the text of a cell, which is laid out
    /// from the top of its row. Set only where the cell has such a height.
    region_top_wpu: i32,
    /// In a footer: what takes a height from the top margin of the page to one in the footer.
    footer_origin_wpu: Option<i32>,
    /// View > Web Page.
    is_web: bool,
    /// Boxes of the page that the text of a table cell runs beside, with their heights counted
    /// from the top of its row. Set only for the layout of that cell.
    beside_boxes: Rc<[BoxExclusion]>,
}

/// Rules for text in a table cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct TableCellFlow {
    /// Position of the decimal point from the left of the text area, for decimal alignment.
    decimal_wpu: Option<i32>,
}

impl LayoutState {
    /// Apply a Counter code and return the text a display code shows.
    fn apply_counter(
        &mut self,
        doc: &Document,
        pid: u16,
        op: &crate::codes::CounterCode,
    ) -> Option<String> {
        let def = doc.wpd_prefix()?.counter_by_pid(pid)?;
        self.counters.apply(&def, op);
        match op {
            crate::codes::CounterCode::Display(level) => Some(self.counters.display(&def.name, *level)),
            _ => None,
        }
    }
}

fn hf_slot(kind: HeaderFooterKind) -> usize {
    match kind {
        HeaderFooterKind::HeaderA => 0,
        HeaderFooterKind::HeaderB => 1,
        HeaderFooterKind::FooterA => 2,
        HeaderFooterKind::FooterB => 3,
    }
}

fn wmk_slot(kind: crate::codes::WatermarkKind) -> usize {
    match kind {
        crate::codes::WatermarkKind::WatermarkA => 0,
        crate::codes::WatermarkKind::WatermarkB => 1,
    }
}

/// Whether a code changes the page, secondary page, chapter or volume number or the way it or the
/// number of pages is written. The method of the page number is not one of them.
fn is_number_code(raw: &crate::codes::RawVariableFunction) -> bool {
    raw.part_number_op().is_some() || raw.total_pages_method().is_some()
}

fn apply_number_code(raw: &crate::codes::RawVariableFunction, page: &mut u32, parts: &mut PartNumbers) -> bool {
    match raw.part_number_op() {
        Some((None, PartNumberOp::Set(num))) => *page = u32::from(num),
        Some((None, PartNumberOp::Increase)) => *page = page.saturating_add(1),
        Some((None, PartNumberOp::Decrease)) => *page = page.saturating_sub(1).max(1),
        _ => return parts.apply(raw),
    }
    true
}

/// The number shown for "total pages": WP 8.1 shows the number of the last page.
fn shown_total_pages(pages: &[Arc<PageLayout>]) -> usize {
    pages.last().map_or(1, |p| p.displayed_page_number as usize)
}

/// A header, footer or watermark definition.
fn sets_header_or_footer(token: &Token) -> bool {
    matches!(token, Token::RawVariable(raw) if raw.header_footer_def().is_some() || raw.watermark_def().is_some())
}

fn is_page_level_token(token: &Token) -> bool {
    match &*token.typed() {
        Token::MarginTop(_) | Token::MarginBottom(_) => true,
        Token::RawVariable(raw) => {
            raw.header_footer_def().is_some()
                || raw.watermark_def().is_some()
                || raw.header_distance_wpu().is_some()
                || raw.footer_distance_wpu().is_some()
                || raw.suppress_mask().is_some()
                || raw.page_number_position().is_some()
                || raw.page_number_format_pid().is_some()
                || raw.page_number_method().is_some()
                || is_number_code(raw)
                || raw.paper_size_wpu().is_some()
                || raw.widow_orphan().is_some()
                || raw.center_page_mode().is_some()
                || raw.delay_codes_spec().is_some()
                || raw.sheet_code().is_some()
                || page_border::is_code(raw)
        }
        _ => false,
    }
}

impl LayoutState {
    fn from_document(doc: &Document, options: &LayoutOptions) -> Self {
        let (init_family, init_size) = doc
            .wpd_prefix()
            .and_then(|p| p.initial_layout_face())
            .unwrap_or_else(|| {
                (
                    options.default_font_family.as_str().into(),
                    options.default_size_50pt,
                )
            });
        let page = doc.page();
        let size = init_size.max(50);
        let state = Self {
            page_width_wpu: page.width.0,
            page_height_wpu: page.height.0,
            margin_left_wpu: page.margin_left.0,
            margin_right_wpu: page.margin_right.0,
            margin_top_wpu: page.margin_top.0,
            margin_bottom_wpu: page.margin_bottom.0,
            base_family: init_family.into(),
            base_size_50pt: size,
            justification: Justification::Left,
            line_spacing_fp16: 65_536, // 1.0x
            attr_counts: [0u16; 18],
            open_styles: Vec::new(),
            forced_page_at: None,
            header_distance_wpu: DEFAULT_HEADER_FOOTER_DISTANCE_WPU,
            footer_distance_wpu: DEFAULT_HEADER_FOOTER_DISTANCE_WPU,
            headers_footers: [None; 4],
            header_tops: [None; 2],
            header_margins: None,
            page_number_pos: PageNumberPosition::None,
            page_number_size_50pt: size,
            page_number_font_family: None,
            page_number_method: PageNumberMethod::Arabic,
            page_number_format: None,
            displayed_page_number: 1,
            part_numbers: PartNumbers::default(),
            text_numbers: (1, PartNumbers::default()),
            active_columns: None,
            table_resume: None,
            parallel_resume: Vec::new(),
            text_color_rgb: [0, 0, 0],
            highlight_rgb: None,
            hides_highlight: options.hide_highlight,
            size_ratios: options.size_ratios,
            tab_set: None,
            decimal_align_char: '.',
            underlines: GapUnderline::default(),
            dot_leader_char: '.',
            dot_leader_spaces: 1,
            hyphenation_enabled: false,
            foreign_language: false,
            hzone_left_pct: 10,
            hzone_right_256: DEFAULT_HZONE_RIGHT_256,
            binding: (0, 0),
            bound: [0; 4],
            font_codes: 0,
            screen_faces: Arc::default(),
            font_pid: 0,
            letter_word_spacing: (100, 100),
            fixed_line_wpu: 0,
            leading_wpu: 0,
            widow_orphan: false,
            center_current_page: false,
            center_pages: false,
            delayed_codes: Vec::new(),
            codes_came_due: false,
            para_format: ParagraphFormat::default(),
            border: None,
            open_border: None,
            note_column: None,
            indents: Indents::default(),
            in_block_protect: false,
            watermarks: [None; 2],
            text_shading_pct: 100,
            footnote_seq: 1,
            endnote_seq: 1,
            footnote_method: NoteNumbering::default(),
            endnote_method: NoteNumbering::default(),
            footnote_options: crate::codes::FootnoteOptions::default(),
            pending_endnotes: Vec::new(),
            footnote_carry: Vec::new(),
            active_hyperlink: None,
            outline: crate::outline::OutlineState::default(),
            counters: crate::outline::CounterState::new(),
            last_outline_marker: String::new(),
            table_cell: None,
            merge: MergeView::new(doc.wpd_prefix()),
            sheet: None,
            sheet_index: 0,
            column_border: None,
            line_numbers: Default::default(),
            drop_cap: None,
            page_border: None,
            cap_area: None,
            box_frame: None,
            beside_boxes: Rc::default(),
            region_top_wpu: 0,
            footer_origin_wpu: None,
            size_before_pair: None,
            is_web: options.web_width_wpu > 0,
        };
        if state.is_web { state.as_web_page(options.web_width_wpu) } else { state }
    }

    /// The whole width of the window, less a small margin.
    fn as_web_page(self, width: i32) -> Self {
        let side = crate::web_page::SIDE_MARGIN_WPU;
        Self {
            page_width_wpu: width.max(600),
            margin_left_wpu: side,
            margin_right_wpu: side,
            margin_top_wpu: crate::web_page::PARAGRAPH_SPACE_WPU,
            margin_bottom_wpu: 0,
            ..self
        }
    }

    fn effective_text_color(&self) -> [u8; 3] {
        if self.text_shading_pct < 100 {
            let pct = self.text_shading_pct.clamp(0, 100) as u32;
            let blend = |c: u8| -> u8 { ((c as u32 * pct + 255 * (100 - pct) + 50) / 100).min(255) as u8 };
            return [
                blend(self.text_color_rgb[0]),
                blend(self.text_color_rgb[1]),
                blend(self.text_color_rgb[2]),
            ];
        }
        self.text_color_rgb
    }

    fn has(&self, attr: Attribute) -> bool {
        self.attr_counts[attr.to_wpd_code() as usize] > 0
    }

    /// The face and size of text in the font in force when `size_50pt` is asked for.
    fn face_at(&self, size_50pt: u32) -> (FontName, u32) {
        match crate::font_choice::narrow_face(&self.base_family, size_50pt) {
            Some((face, size)) => (FontName::new(face), size),
            None => (self.base_family, crate::font_choice::printer_size(&self.base_family, size_50pt)),
        }
    }

    /// The third value is -1 for superscript, 1 for subscript and 0 for other text.
    fn effective_style_and_offset(&self, ch: char) -> (char, FontStyle, i32) {
        if self.attr_counts == [0; 18] {
            let (family, size_50pt) = self.face_at(self.base_size_50pt.max(50));
            return (
                ch,
                FontStyle {
                    family,
                    bold: false,
                    italic: false,
                    size_50pt,
                },
                0,
            );
        }
        let mut draw_ch = ch;
        let mut pct = 100u32;
        let mut moved = 0i32;

        // WP 8.1 empirical size ratios (defaults: ExtraLarge=200%, VeryLarge=150%,
        // Large=120%, Small=80%, Fine=60%, Super/Sub=60%), configurable via Preferences -> Font.
        if self.has(Attribute::ExtraLarge) {
            pct = self.size_ratios.extra_large_pct.clamp(25, 400) as u32;
        } else if self.has(Attribute::VeryLarge) {
            pct = self.size_ratios.very_large_pct.clamp(25, 400) as u32;
        } else if self.has(Attribute::Large) {
            pct = self.size_ratios.large_pct.clamp(25, 400) as u32;
        } else if self.has(Attribute::SmallPrint) {
            pct = self.size_ratios.small_pct.clamp(25, 400) as u32;
        } else if self.has(Attribute::FinePrint) {
            pct = self.size_ratios.fine_pct.clamp(25, 400) as u32;
        }

        // A space is narrower too: 160 in place of 200 WPU at 36 point.
        if self.has(Attribute::SmallCaps) && (ch.is_lowercase() || ch == ' ') {
            let upper = ch.to_uppercase().next().unwrap_or(ch);
            draw_ch = upper;
            pct = (pct * 80) / 100;
        }

        let super_sub = self.size_ratios.super_sub_pct.clamp(25, 400) as u32;
        if self.has(Attribute::Superscript) {
            pct = (pct * super_sub) / 100;
            moved = -1;
        } else if self.has(Attribute::Subscript) {
            pct = (pct * super_sub) / 100;
            moved = 1;
        }

        let size_50pt = ((self.base_size_50pt as u64 * pct as u64 + 50) / 100).max(50) as u32;
        let (family, size_50pt) = self.face_at(size_50pt);
        let style = FontStyle {
            family,
            bold: self.has(Attribute::Bold),
            italic: self.has(Attribute::Italic),
            size_50pt,
        };
        (draw_ch, style, moved)
    }

    /// How far raised (`moved` = -1) or lowered (1) text stands below the baseline of its line. WP 8.1 raises
    /// it by a share of the font size that depends on the face, and lowers it by 0.543 of that.
    fn shift_wpu(&self, metrics: &dyn FontMetricsProvider, style: &FontStyle, moved: i32) -> i32 {
        if moved == 0 {
            return 0;
        }
        // The window does not go by the face (18 sizes of three faces); see `raised`.
        let marks = if printed::active() { metrics.face_marks(style) } else { FaceMarks::default() };
        let raise = i64::from(marks.raise_em) * i64::from(self.base_size_50pt);
        if moved < 0 {
            -div_round_i64(raise, SUB_WPU_PER_WPU) as i32
        } else {
            div_round_i64(raise * 543, SUB_WPU_PER_WPU * 1000) as i32
        }
    }

    /// The font `name` of packet `pid`. WP chooses the letters for the window once for each font of the printer and size: another
    /// description of the same font gets the letters of the first one, and another size of a description keeps them
    /// (live: 20 lines in three documents).
    fn drawn_as_before(&mut self, name: FontName, size_50pt: Option<u32>, pid: u16) -> FontName {
        let is_same = std::mem::replace(&mut self.font_pid, pid) == pid && self.base_family.as_str() == name.as_str();
        if name.screen().is_none() && (self.screen_faces.is_empty() || !name.starts_with("Printer ")) {
            self.font_pid = 0;
            return name;
        }
        let size = size_50pt.unwrap_or(self.base_size_50pt);
        let known = self.screen_faces.iter().find(|(n, s)| *s == size && n.as_str() == name.as_str()).map(|(n, _)| *n);
        let name = if is_same { self.base_family } else { known.unwrap_or(name) };
        self.keep_screen_face(name, size);
        name
    }

    /// Small capitals begin and end a run of columns, also where capitals and figures look the same inside and outside.
    fn begin_run_at(&mut self, attr: Attribute) {
        if attr == Attribute::SmallCaps {
            self.font_codes = self.font_codes.wrapping_add(1);
        }
    }

    fn keep_screen_face(&mut self, name: FontName, size_50pt: u32) {
        if name.screen().is_some() && !self.screen_faces.iter().any(|(n, s)| *s == size_50pt && n.as_str() == name.as_str()) {
            Arc::make_mut(&mut self.screen_faces).push((name, size_50pt));
        }
    }

    /// Add the binding offset to the margin of its edge, on even pages of the opposite one.
    fn bind(&mut self) {
        let (edge, width) = self.binding;
        let edge = usize::from(edge) ^ usize::from(self.displayed_page_number % 2 == 0);
        let margins = [
            &mut self.margin_left_wpu,
            &mut self.margin_right_wpu,
            &mut self.margin_top_wpu,
            &mut self.margin_bottom_wpu,
        ];
        for (i, margin) in margins.into_iter().enumerate() {
            let new = if i == edge { width } else { 0 };
            *margin += new - std::mem::replace(&mut self.bound[i], new);
        }
    }

    fn apply_sheet_code(&mut self, code: &SheetCode) {
        if self.is_web {
            return;
        }
        let page = (self.page_width_wpu, self.page_height_wpu);
        let margins = [
            self.margin_left_wpu,
            self.margin_right_wpu,
            self.margin_top_wpu,
            self.margin_bottom_wpu,
        ];
        let old = self.sheet;
        self.sheet = grid_after(code, old.as_ref(), page, margins);
        if self.sheet != old {
            // WP 8.1 counts the places that stay empty on the old sheet as pages.
            let used = self.sheet_index;
            if let Some(old) = old.filter(|_| used > 0) {
                let unused = u32::from(old.pages().saturating_sub(used));
                self.displayed_page_number = self.displayed_page_number.saturating_add(unused);
                self.part_numbers.add_pages(unused);
            }
            self.sheet_index = 0;
        }
        let new_margins = match code {
            SheetCode::Labels(form) => Some(form.page_margins()),
            _ => old.filter(|g| g.labels).map(|g| g.outer_margins),
        };
        if let Some([left, right, top, bottom]) = new_margins {
            self.margin_left_wpu = left;
            self.margin_right_wpu = right;
            self.margin_top_wpu = top;
            self.margin_bottom_wpu = bottom;
            self.bound = [0; 4];
            self.bind();
        }
        let size = match (code, &self.sheet) {
            (SheetCode::Labels(form), _) => form.label,
            (_, Some(grid)) => grid.step,
            _ => old.map_or(page, |g| g.sheet),
        };
        (self.page_width_wpu, self.page_height_wpu) = size;
    }

    /// Space between two rows of columns: the Line Spacing Between Rows of the definition, in lines of
    /// the font and the line spacing in force.
    fn space_between_column_rows(&self, def: &crate::codes::ColumnDef, metrics: &dyn FontMetricsProvider) -> i32 {
        let line = i64::from(default_metrics_for(self, metrics).line_height_wpu);
        let gap = div_round_i64(line * i64::from(def.row_spacing_fp16), 65_536).max(0);
        div_round_i64(gap * i64::from(self.line_spacing_fp16), 65_536) as i32
    }

    /// WP 8.1 keeps text this far from the edges of the paper, whatever the margin codes of the file say,
    /// and breaks pages by it. Labels and other small papers have no such edge.
    fn least_margin_wpu(&self, side: usize) -> i32 {
        let has_edge = self.page_width_wpu.min(self.page_height_wpu) > 2400 && self.sheet.is_none();
        if has_edge { advance::edges_wpu()[side] } else { 0 }
    }

    fn apply_page_token(&mut self, token: &Token, suppress_mask: &mut u8, doc: &Document) -> bool {
        match &*token.typed() {
            Token::MarginTop(_) | Token::MarginBottom(_) if self.is_web => true,
            Token::MarginTop(w) => {
                self.margin_top_wpu = (w.0 + self.bound[2]).max(self.least_margin_wpu(2));
                true
            }
            Token::MarginBottom(w) => {
                self.margin_bottom_wpu = (w.0 + self.bound[3]).max(self.least_margin_wpu(3));
                true
            }
            Token::RawVariable(raw) => {
                let mut handled = false;
                if let Some((kind, occ, pid)) = raw.header_footer_def() {
                    if let Some(top) = self.header_tops.get_mut(hf_slot(kind)) {
                        *top = None;
                    }
                    let slot = hf_slot(kind);
                    if occ == HeaderFooterOccurrence::Discontinue {
                        self.headers_footers[slot] = None;
                    } else if let Some(p) = pid {
                        self.headers_footers[slot] = Some((occ, p));
                    } else {
                        self.headers_footers[slot] = None;
                    }
                    handled = true;
                }
                if let Some((kind, occ, pid)) = raw.watermark_def() {
                    let slot = wmk_slot(kind);
                    if occ == HeaderFooterOccurrence::Discontinue {
                        self.watermarks[slot] = None;
                    } else if let Some(p) = pid {
                        self.watermarks[slot] = Some((occ, p));
                    } else {
                        self.watermarks[slot] = None;
                    }
                    handled = true;
                }
                if let Some(border) = page_border::PageBorder::read(raw, doc) {
                    self.page_border = border;
                    handled = true;
                }
                if let Some(d) = raw.header_distance_wpu() {
                    self.header_distance_wpu = d.max(0);
                    handled = true;
                }
                if let Some(d) = raw.footer_distance_wpu() {
                    self.footer_distance_wpu = d.max(0);
                    handled = true;
                }
                if let Some(mask) = raw.suppress_mask() {
                    *suppress_mask |= mask;
                    handled = true;
                }
                if let Some((pos, font_pid, size_opt)) = raw.page_number_position() {
                    self.page_number_pos = pos;
                    let prefix = doc.wpd_prefix();
                    let initial = || prefix.and_then(|p| p.initial_layout_face()).map(|f| f.1);
                    if let Some(size) = size_opt.or_else(initial) {
                        self.page_number_size_50pt = size.max(50);
                    }
                    self.page_number_font_family =
                        font_pid.and_then(|pid| prefix?.packet_by_id(pid)?.layout_face());
                    handled = true;
                }
                if let Some(pid) = raw.page_number_format_pid() {
                    if let Some(fmt) = doc.page_num_format_by_pid(pid) {
                        self.page_number_format = Some(fmt);
                    }
                    handled = true;
                }
                if let Some(method) = raw.page_number_method() {
                    self.page_number_method = method;
                    handled = true;
                }
                handled |= apply_number_code(raw, &mut self.displayed_page_number, &mut self.part_numbers);

                if let Some((w, h)) = raw.paper_size_wpu() {
                    // The size of the sheet of labels does not end them (buscard2.wpt in live WP 8.1);
                    // another size does, and the margins of the label stay.
                    let labels = self.sheet.filter(|g| g.labels);
                    if w >= 1200 && h >= 1200 && labels.is_none_or(|g| g.sheet != (w, h)) {
                        if labels.is_some() {
                            (self.sheet, self.sheet_index) = (None, 0);
                        }
                        self.page_width_wpu = w;
                        self.page_height_wpu = h;
                    }
                    handled = true;
                }
                if let Some(code) = raw.sheet_code() {
                    self.apply_sheet_code(&code);
                    handled = true;
                }
                if let Some(on) = raw.widow_orphan() {
                    self.widow_orphan = on;
                    handled = true;
                }
                if let Some(mode) = raw.center_page_mode() {
                    match mode {
                        crate::codes::CenterPageMode::CurrentOn => self.center_current_page = true,
                        crate::codes::CenterPageMode::CurrentOff => {
                            self.center_current_page = false
                        }
                        crate::codes::CenterPageMode::PagesOn => self.center_pages = true,
                        crate::codes::CenterPageMode::PagesOff => self.center_pages = false,
                    }
                    handled = true;
                }
                if let Some(dc) = raw.delay_codes_spec() {
                    self.delayed_codes.push((dc.pages_to_delay, dc.subdoc_pid));
                    handled = true;
                }
                handled
            }
            _ => false,
        }
    }

    /// The page number in its format: `Page 3 of 7`.
    fn formatted_page_number(&self, page: u32, total_pages: usize, uses_total_pages: &mut bool) -> String {
        let fmt = self.page_number_format.as_deref().unwrap_or("\u{F920}");
        *uses_total_pages |= fmt.contains(crate::wpd::FORMAT_TOTAL_PAGES);
        let mut expanded = fmt
            .replace('\u{F920}', &self.page_number_method.format_number(page))
            .replace(crate::wpd::FORMAT_TOTAL_PAGES, &self.part_numbers.total_pages_text(total_pages));
        for (part, mark) in PartNumber::ALL.into_iter().zip(crate::wpd::FORMAT_PARTS) {
            expanded = expanded.replace(mark, &self.part_numbers.text(part));
        }
        expanded
    }

    /// Whether delayed codes that come due on the next page switch Widow/Orphan on.
    fn turns_widow_orphan_on(&self, doc: &Document) -> bool {
        let due = self.delayed_codes.iter().filter(|(pages, _)| *pages <= 1);
        let codes = due.filter_map(|&(_, pid)| doc.subdocument_tokens(pid)).flatten();
        let set = codes.filter_map(|t| match &t {
            Token::RawVariable(v) => v.widow_orphan(),
            _ => None,
        });
        set.last() == Some(true)
    }

    /// Delay Codes in the cells of a table count from the page that shows the cell.
    fn delay_codes_of(&mut self, tokens: &TokenBuffer, lines: &[LayoutLine]) {
        let mut found = BTreeMap::new();
        for l in lines {
            // Codes behind the last letter of a cell belong to its last line.
            let behind = tokens.iter_range(l.end_token.min(tokens.len())..tokens.len());
            let codes = behind.take_while(|t| matches!(t, Token::RawVariable(v) if v.group != 0xD0)).count();
            for (i, tok) in tokens.iter_range(l.start_token..(l.end_token + codes).min(tokens.len())).enumerate() {
                let Token::RawVariable(rv) = tok else { continue };
                if let Some(d) = rv.delay_codes_spec() {
                    found.insert(l.start_token + i, (d.pages_to_delay, d.subdoc_pid));
                }
            }
        }
        self.delayed_codes.extend(found.into_values());
    }

    /// Apply the codes in table cells that stay in force after their cell.
    fn apply_table_codes(&mut self, doc: &Document, tokens: &TokenBuffer, range: std::ops::Range<usize>) {
        let mut undo_depth = 0usize;
        for tok in tokens.iter_range(range.start..range.end.min(tokens.len())) {
            match tok {
                Token::RawFixed { code: 0xF1, payload } => match payload.first() {
                    Some(0) => undo_depth += 1,
                    Some(1) => undo_depth = undo_depth.saturating_sub(1),
                    _ => {}
                },
                Token::AttrOn(_) | Token::AttrOff(_) if undo_depth == 0 => {
                    self.apply_inline_formatting_token(tok, doc);
                }
                Token::RawVariable(rv)
                    if undo_depth == 0
                        && (ParagraphFormat::default().read(rv)
                            || rv.font_face_pid().is_some()
                            || rv.font_size_50pt().is_some()
                            || rv.line_spacing_fp16().is_some()
                            || rv.text_color_rgb().is_some()
                            || rv.tab_set_def().is_some()
                            || rv.leading_adjustment().is_some()
                            || (rv.group, rv.subgroup) == (0xD3, 0x0F)
                            || line_numbers::is_code(rv)) =>
                {
                    self.apply_inline_formatting_token(tok, doc);
                }
                _ => {}
            }
        }
        self.start_paragraph();
    }

    /// Go over columns that have been laid out: the codes in them also apply to what follows.
    fn pass_columns(
        &mut self,
        doc: &Document,
        tokens: &TokenBuffer,
        range: std::ops::Range<usize>,
        indents: Option<Indents>,
    ) {
        let margins = (self.margin_left_wpu, self.margin_right_wpu);
        // Headers and footers set between the columns stand on the pages after this one; Delay Codes count
        // from it.
        for tok in range.clone().filter_map(|i| tokens.get(i)) {
            if sets_header_or_footer(tok) || matches!(tok, Token::RawVariable(rv) if rv.delay_codes_spec().is_some()) {
                self.apply_page_token(tok, &mut 0, doc);
            }
        }
        walk_codes(doc, tokens, range, true, self, |_, _| {});
        (self.margin_left_wpu, self.margin_right_wpu) = margins;
        match indents {
            Some(indents) => self.indents = indents,
            None => self.start_paragraph(),
        }
    }

    /// Text of the page itself with nothing around it that `kept_lines` cannot answer for: no
    /// column, cell, note, border, hyperlink or hidden text.
    fn is_plain_body(&self) -> bool {
        self.table_cell.is_none()
            && self.active_columns.is_none()
            && self.note_column.is_none()
            && self.box_frame.is_none()
            && self.border.is_none()
            && self.open_border.is_none()
            && self.active_hyperlink.is_none()
            && self.table_resume.is_none()
            && self.parallel_resume.is_empty()
            && self.merge.is_plain()
            && !self.line_numbers.is_on()
            && self.drop_cap.is_none()
    }

    /// Indents last to the end of their paragraph, where new paragraph format codes take over.
    fn start_paragraph(&mut self) {
        self.indents = Indents::of_paragraph(self.para_format);
    }

    /// Space below a paragraph that ends with the last of `lines`.
    fn space_below_paragraph(&self, lines: &[LayoutLine]) -> i32 {
        if self.is_web {
            return crate::web_page::PARAGRAPH_SPACE_WPU;
        }
        lines.last().map_or(0, |line| self.para_format.space_below(line.line_height_wpu)) + self.space_in_frame()
    }

    /// Take over formatting codes that stand before the text of a line.
    fn before_line(&mut self) {
        if self.indents.first_line && self.indents.back_to.is_none() {
            self.start_paragraph();
        }
    }

    /// Margins of a line that has no text yet.
    fn line_start_margins(&self) -> (i32, i32) {
        let (left, right) = self.line_margins();
        (self.indents.back_to.filter(|_| self.indents.first_line).unwrap_or(left), right)
    }

    /// This state for a table that stands beside `boxes` of the page.
    fn beside(&self, boxes: &[BoxExclusion]) -> std::borrow::Cow<'_, Self> {
        if boxes.is_empty() {
            return std::borrow::Cow::Borrowed(self);
        }
        std::borrow::Cow::Owned(Self { beside_boxes: boxes.into(), ..self.clone() })
    }

    /// Where the tab stops are counted from.
    fn tab_zero_wpu(&self) -> i32 {
        self.margin_left_wpu + self.indents.format.left
    }

    /// How far left of that the places of the stops of `set` begin: at the edge of the paper, or where the
    /// margin was when they were set. A binding offset moves both (61 lines of one file in WP's print).
    fn tab_origin(&self, set: &crate::codes::TabSetDef) -> i64 {
        i64::from(if set.relative { i32::from(set.origin_wpu) } else { self.tab_zero_wpu() - self.bound[0] })
    }

    /// Left and right margins of the line that starts here.
    fn line_margins(&self) -> (i32, i32) {
        let (left, right) = self.indents.line();
        (self.margin_left_wpu + left, self.margin_right_wpu + right)
    }

    fn apply_inline_formatting_token(&mut self, token: &Token, doc: &Document) -> bool {
        if let Token::RawVariable(rv) = token {
            if let Some(border) = para_border::ParagraphBorder::read(rv, doc) {
                if self.is_web {
                    return true;
                }
                self.border = border;
                return true;
            }
        }
        match &*token.typed() {
            Token::RawVariable(rv) if self.line_numbers.read(rv) => true,
            Token::RawVariable(rv) if self.para_format.read(rv) => true,
            Token::MarginLeft(_) | Token::MarginRight(_) if self.note_column.is_some() || self.is_web => true,
            Token::MarginLeft(w) => {
                self.margin_left_wpu = (w.0 + self.bound[0]).max(self.least_margin_wpu(0));
                true
            }
            Token::MarginRight(w) => {
                self.margin_right_wpu = (w.0 + self.bound[1]).max(self.least_margin_wpu(1));
                true
            }
            Token::AttrOn(attr) => {
                let slot = &mut self.attr_counts[attr.to_wpd_code() as usize];
                *slot = slot.saturating_add(1);
                self.begin_run_at(*attr);
                true
            }
            Token::RawFixed { code: 0xFB, payload } => {
                // Highlight: color and its strength in percent.
                if let ([r, g, b, shade], false) = (&payload[..], self.hides_highlight) {
                    let (r, g, b, shade) = (*r, *g, *b, *shade);
                    self.highlight_rgb = Some(crate::native_graphics::tint([r, g, b], shade));
                }
                true
            }
            Token::RawFixed { code: 0xFC, .. } => {
                self.highlight_rgb = None;
                true
            }
            Token::AttrOff(attr) => {
                let slot = &mut self.attr_counts[attr.to_wpd_code() as usize];
                *slot = slot.saturating_sub(1);
                self.begin_run_at(*attr);
                true
            }
            Token::RawVariable(raw) => {
                let mut handled = false;
                self.follow_style(raw, doc);
                if let Some(pid) = raw.font_face_pid() {
                    if let Some(name) = doc
                        .wpd_prefix()
                        .and_then(|p| p.packet_by_id(pid))
                        .and_then(|pkt| pkt.layout_face())
                    {
                        self.base_family = self.drawn_as_before(name, raw.font_size_50pt(), pid);
                        handled = true;
                    }
                }
                // A code for the face holds a size too. WP does not go by it (live: a file whose face code says
                // 10 point and that has no size code is shown in 12 point), but for the one with flags 0x87:
                // `336216fd04e5` has a size code of 10 point before such a one of 11 and goes on in 11.
                let by_face = raw.subgroup == 0x1A && raw.flags() != Some(0x87);
                if raw.subgroup == 0x1A {
                    self.font_codes = self.font_codes.wrapping_add(1);
                }
                if let Some(sz) = raw.font_size_50pt().filter(|_| !by_face) {
                    // WP 8.1 writes some size changes as a pair with flags 0x87 and 0x86. The
                    // second one brings back the size from before the first, whatever size it
                    // holds, and does nothing without a first one. Pairs do not nest: after
                    // several first codes one second code brings back the size from before the
                    // earliest of them, and a further second code does nothing.
                    let pair = if raw.subgroup == 0x1B { raw.flags() } else { None };
                    match pair {
                        Some(0x87) => {
                            self.size_before_pair.get_or_insert(self.base_size_50pt);
                            self.base_size_50pt = sz.max(50);
                        }
                        Some(0x86) => {
                            if let Some(before) = self.size_before_pair.take() {
                                self.base_size_50pt = before;
                            }
                        }
                        _ => self.base_size_50pt = sz.max(50),
                    }
                    // Another size of the same font keeps its letters.
                    self.keep_screen_face(self.base_family, self.base_size_50pt);
                    handled = true;
                }
                if let Some(leading) = raw.leading_adjustment() {
                    self.leading_wpu = leading.into();
                    handled = true;
                }
                if let Some(cap) = raw.drop_cap() {
                    self.drop_cap = Some(Arc::new(cap));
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
                if let Some(rgb) = raw.text_color_rgb() {
                    self.text_color_rgb = rgb;
                    handled = true;
                }
                if let Some(ts) = raw.tab_set_def() {
                    self.tab_set = Some(ts);
                    handled = true;
                }
                if let Some(ch) = raw.decimal_align_char() {
                    self.decimal_align_char = ch;
                    handled = true;
                }
                if let Some((tabs, on)) = raw.underlines_gaps() {
                    *(if tabs { &mut self.underlines.tabs } else { &mut self.underlines.spaces }) = on;
                    handled = true;
                }
                if let Some((ch, sp)) = raw.dot_leader_spec() {
                    self.dot_leader_char = ch;
                    self.dot_leader_spaces = sp;
                    handled = true;
                }
                if let Some(language) = raw.language() {
                    self.foreign_language = !crate::hyphen::ENGLISH.contains(&language);
                    handled = true;
                }
                if let Some(on) = raw.hyphenation_enabled() {
                    self.hyphenation_enabled = on;
                    handled = true;
                }
                if let Some(pct) = raw.hzone_left_pct() {
                    self.hzone_left_pct = pct;
                    handled = true;
                }
                if let Some(binding) = raw.binding_offset() {
                    self.binding = binding;
                    self.bind();
                    handled = true;
                }
                if let Some(percent) = raw.letter_word_spacing() {
                    self.letter_word_spacing = percent;
                    handled = true;
                }
                if let Some(height) = raw.fixed_line_height() {
                    self.fixed_line_wpu = height;
                    handled = true;
                }
                if let Some(zone) = raw.hzone_right_256() {
                    self.hzone_right_256 = zone;
                    handled = true;
                }
                if let Some(on) = raw.block_protect() {
                    self.in_block_protect = on;
                    handled = true;
                }
                if let Some(pct) = raw.text_shading_pct() {
                    self.text_shading_pct = pct.min(100);
                    handled = true;
                }
                if let Some((kind, val)) = raw.note_set_number() {
                    match kind {
                        crate::codes::NoteKind::Footnote => self.footnote_seq = val.max(1),
                        crate::codes::NoteKind::Endnote => self.endnote_seq = val.max(1),
                    }
                    handled = true;
                }
                if let Some((kind, step)) = raw.note_number_step() {
                    let seq = match kind {
                        crate::codes::NoteKind::Footnote => &mut self.footnote_seq,
                        crate::codes::NoteKind::Endnote => &mut self.endnote_seq,
                    };
                    *seq = crate::note_options::stepped(*seq, step, 1);
                    handled = true;
                }
                if let Some((kind, method)) = raw.note_numbering() {
                    match kind {
                        crate::codes::NoteKind::Footnote => self.footnote_method = method,
                        crate::codes::NoteKind::Endnote => self.endnote_method = method,
                    }
                    handled = true;
                }
                if let Some(opt) = raw.footnote_option() {
                    self.footnote_options.apply(opt);
                    handled = true;
                }
                if raw.outline_define().is_some() || raw.para_number_set().is_some() {
                    self.outline.apply(raw);
                    handled = true;
                }
                if let Some((pid, op @ crate::codes::CounterCode::Set(..))) = raw.counter_op() {
                    self.apply_counter(doc, pid, &op);
                    handled = true;
                }
                handled
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TabTarget {
    FixedWpu(i32),
    /// Place of the decimal point in a decimal-aligned table cell. No code stands for this tab.
    CellDecimal(i32),
    /// In the middle between the margins, on a line that begins so far right of the left one.
    MarginCenter { behind_margin: i32 },
    MarginRight,
}

impl TabTarget {
    /// Where text begins that would have to begin at `start_sub` to be aligned, on a line filled up to
    /// `before_sub`. Text that is too wide goes back over the text before it, at the margins no
    /// further than the left one.
    /// `floor_sub` is the leftmost place of text at such a tab stop.
    fn aligned_start_sub(self, start_sub: i64, before_sub: i64, floor_sub: i64) -> i64 {
        match self {
            Self::FixedWpu(_) => start_sub.max(floor_sub),
            Self::CellDecimal(_) => start_sub.max(before_sub),
            Self::MarginCenter { .. } | Self::MarginRight => start_sub.max(0),
        }
    }
}

/// Leftmost place WP's default printer reaches, from the left edge of the paper. Text that is too
/// wide for its place before a right or decimal tab stop goes no further left.
const PRINTER_LEFT_EDGE_WPU: i32 = 348;

#[inline]
fn resolve_tab_target_sub(target: TabTarget, avail_sub: i64) -> i64 {
    match target {
        TabTarget::FixedWpu(pos) | TabTarget::CellDecimal(pos) => pos as i64 * SUB_WPU_PER_WPU,
        TabTarget::MarginCenter { behind_margin } => (avail_sub - i64::from(behind_margin) * SUB_WPU_PER_WPU) / 2,
        TabTarget::MarginRight => avail_sub,
    }
}

#[derive(Debug, Clone)]
struct TabMeta {
    align: crate::codes::TabAlign,
    dot_leader: bool,
    target: TabTarget,
    dot_leader_char: char,
    dot_adv_wpu: i32,
    dot_step_wpu: i32,
    /// A space of the font, which in a proportional one is a ninth of the size.
    dot_space_wpu: i32,
    /// The left margin, from which the places of the dots count in print.
    dot_zero_wpu: i32,
    dot_style: FontStyle,
    dot_dec: Decorations,
    dot_lm: FontLineMetrics,
    decimal_align_char: char,
    /// A Flush Right in a header or footer: it counts in the height of a line that ends with it
    /// and a hard return.
    high_at_line_end: bool,
    /// Leftmost place of the text at a center, right or decimal tab stop, from the start of the line:
    /// the left edge of what WP's printer reaches. `i32::MIN` for other tabs.
    floor_wpu: i32,
    /// At a center tab, how much of the text after it stays on the line if not all (`center_tab.rs`).
    room_sub: Option<i64>,
}

impl TabMeta {
    fn floor_sub(&self) -> i64 {
        if self.floor_wpu == i32::MIN { i64::MIN } else { i64::from(self.floor_wpu) * SUB_WPU_PER_WPU }
    }
}

#[derive(Debug, Clone)]
struct PendingItem {
    token_index: usize,
    kind: PendingKind,
    sub_wpu_width: i64,
    /// How much narrower WP's window draws it (`drawn.rs`).
    drawn_less_sub: i32,
    advance_wpu: i32,
    y_shift_wpu: i32,
    line_metrics: FontLineMetrics,
    can_break_after: bool,
    suppress_at_wrap: bool,
    /// When `kind == Glyph`, holds styled glyph info.
    glyph: Option<(char, FontStyle, Decorations)>,
    tab_meta: Option<Box<TabMeta>>,
    hyperlink_slot: Option<usize>,
}

impl PendingItem {
    /// Whether the item takes part in the height of its line. Tabs and codes that center text or
    /// move it to the right margin do not.
    fn has_height(&self) -> bool {
        !matches!(self.kind, PendingKind::Tab | PendingKind::Gap)
    }

    /// Whether the item is only room on the line: a tab, or a gap without a letter.
    fn is_room(&self) -> bool {
        !self.has_height()
    }

    /// Whether the item is a letter or a space, and not the blank that underlines a tab.
    fn has_letter(&self) -> bool {
        self.glyph.is_some() && self.kind != PendingKind::Tab
    }

    /// Whether the item counts in the height of a line that ends with it and a hard return.
    fn has_height_at_line_end(&self) -> bool {
        self.tab_meta.as_ref().is_some_and(|m| m.high_at_line_end)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingKind {
    Glyph,
    Space,
    HardSpace,
    /// A tab, an indent, or a code that aligns what follows it.
    Tab,
    /// Room without a letter in the text: a soft hyphen that is not used, the steps between the
    /// characters of an Overstrike code, an Advance to the side. Aligned text goes on behind it.
    Gap,
}

/// Which gaps in underlined text are underlined: `[Undrln Space]` and `[Undrln Tab]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GapUnderline {
    spaces: bool,
    tabs: bool,
}

impl Default for GapUnderline {
    fn default() -> Self {
        Self { spaces: true, tabs: false }
    }
}

impl GapUnderline {
    /// Take the underline from a space, or give a tab one, as the codes in front of it say.
    fn apply(self, item: &mut PendingItem, state: &LayoutState) {
        match item.kind {
            PendingKind::Space | PendingKind::HardSpace if !self.spaces => {
                if let Some((_, _, dec)) = &mut item.glyph {
                    (dec.underline, dec.double_underline) = (false, false);
                }
            }
            PendingKind::Tab if self.tabs && (item.tab_meta.is_some() || item.sub_wpu_width != 0) => {
                let dec = Decorations::from_state(state);
                if dec.underline || dec.double_underline {
                    // A blank as wide as the tab, only to carry the line.
                    let only_lines = Decorations {
                        underline: dec.underline,
                        double_underline: dec.double_underline,
                        color_rgb: dec.color_rgb,
                        ..Decorations::default()
                    };
                    let (_, style, _) = state.effective_style_and_offset(' ');
                    item.glyph = Some((' ', style, only_lines));
                    if let Some(meta) = &mut item.tab_meta {
                        (meta.dot_dec.underline, meta.dot_dec.double_underline) = (false, false);
                    }
                }
            }
            _ => {}
        }
    }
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
    color_rgb: [u8; 3],
    highlight_rgb: Option<[u8; 3]>,
    /// See `LayoutState::font_codes`.
    font_codes: u8,
}

impl Decorations {
    fn from_state(state: &LayoutState) -> Self {
        if state.attr_counts == [0; 18] {
            let color_rgb = state.effective_text_color();
            return Self {
                color_rgb,
                highlight_rgb: state.highlight_rgb,
                font_codes: state.font_codes,
                ..Self::default()
            };
        }
        Self {
            underline: state.has(Attribute::Underline),
            double_underline: state.has(Attribute::DoubleUnderline),
            strikeout: state.has(Attribute::Strikeout),
            redline: state.has(Attribute::Redline),
            reverse_video: state.has(Attribute::ReverseVideo),
            outline: state.has(Attribute::Outline),
            shadow: state.has(Attribute::Shadow),
            color_rgb: state.effective_text_color(),
            highlight_rgb: state.highlight_rgb,
            font_codes: state.font_codes,
        }
    }
}

fn default_metrics_for(state: &LayoutState, metrics: &dyn FontMetricsProvider) -> FontLineMetrics {
    let (_, style, _) = state.effective_style_and_offset('M');
    state.line_metrics(metrics, &style)
}

fn compute_line_height_and_baseline(
    items: &[PendingItem],
    spacing_fp16: u32,
    fallback_metrics: FontLineMetrics,
) -> (i32, i32, i32) {
    line_height_and_baseline(items, spacing_fp16, fallback_metrics, false)
}

/// [`compute_line_height_and_baseline`] for a line that ends with a hard return or not.
fn line_height_and_baseline(
    items: &[PendingItem],
    spacing_fp16: u32,
    fallback_metrics: FontLineMetrics,
    hard_end: bool,
) -> (i32, i32, i32) {
    let at_end = items.last().filter(|it| hard_end && it.has_height_at_line_end());
    let mut max_asc = 0i32;
    // The part below the baseline. Below 2.6 point it is negative: the baseline lies under the line.
    let mut max_below = i32::MIN;
    let mut max_lh = 0i32;
    for it in items.iter().filter(|it| it.has_height()).chain(at_end) {
        if it.line_metrics.ascender_wpu > max_asc {
            max_asc = it.line_metrics.ascender_wpu;
        }
        max_below = max_below.max(-it.line_metrics.descender_wpu);
        if it.line_metrics.line_height_wpu > max_lh {
            max_lh = it.line_metrics.line_height_wpu;
        }
    }
    // A line that mixes faces is as high as their largest ascent and descent together.
    if max_below != i32::MIN {
        max_lh = max_lh.max(max_asc + max_below);
    }
    // A row with nothing but a hairline has no height at all (`boxes::place_line`).
    if max_below == 0 && max_lh == 0 {
        return (0, 0, 0);
    }
    if max_lh == 0 {
        max_asc = fallback_metrics.ascender_wpu;
        max_lh = fallback_metrics.line_height_wpu;
        if max_lh == 0 {
            return (0, 0, 0);
        }
    }
    let line_height_wpu = spaced(max_lh, spacing_fp16);
    // Line spacing adds its space below the text.
    (line_height_wpu, max_asc, max_lh)
}

fn compute_tab_widths_override(
    items: &[PendingItem],
    extra: Option<&PendingItem>,
    vis_end: usize,
    avail_sub: i64,
) -> Vec<Option<i64>> {
    let total = vis_end;
    let item_at = |idx: usize| -> &PendingItem {
        if idx < items.len() {
            &items[idx]
        } else {
            extra.expect("extra index out of bounds")
        }
    };
    let mut overrides: Vec<Option<i64>> = vec![None; total];
    let mut prefix_sub = 0i64;
    let mut had_override = false;
    for i in 0..total {
        let it = item_at(i);
        if let Some(ref tm) = it.tab_meta {
            let target_sub = resolve_tab_target_sub(tm.target, avail_sub);
            if tm.align == crate::codes::TabAlign::Left {
                if matches!(tm.target, TabTarget::FixedWpu(_)) && had_override {
                    let w = (target_sub - prefix_sub).max(0);
                    overrides[i] = Some(w);
                    prefix_sub += w;
                    continue;
                }
                prefix_sub += it.sub_wpu_width;
                continue;
            }
            let mut seg_end = total;
            for j in (i + 1)..total {
                if item_at(j).kind == PendingKind::Tab {
                    seg_end = j;
                    break;
                }
            }
            let seg_w_sub: i64 = match tm.align {
                crate::codes::TabAlign::Center => {
                    let mut full = 0i64;
                    for j in (i + 1)..seg_end {
                        full += item_at(j).sub_wpu_width;
                    }
                    full / 2
                }
                crate::codes::TabAlign::Right => {
                    let mut full = 0i64;
                    for j in (i + 1)..seg_end {
                        full += item_at(j).sub_wpu_width;
                    }
                    full
                }
                crate::codes::TabAlign::Decimal => {
                    let mut dec_pos = seg_end;
                    for j in (i + 1)..seg_end {
                        if item_at(j)
                            .glyph
                            .as_ref()
                            .is_some_and(|(ch, _, _)| *ch == tm.decimal_align_char)
                        {
                            dec_pos = j;
                            break;
                        }
                    }
                    let mut pre = 0i64;
                    for j in (i + 1)..dec_pos {
                        pre += item_at(j).sub_wpu_width;
                    }
                    pre
                }
                crate::codes::TabAlign::Left => 0,
            };
            // WP's window moves text that would begin left of the paper to the printer's edge. Its print
            // does not, and the text runs off the paper.
            let floor = if printed::active() { i64::MIN } else { tm.floor_sub() };
            let w = tm.target.aligned_start_sub(target_sub - seg_w_sub, prefix_sub, floor) - prefix_sub;
            overrides[i] = Some(w);
            had_override = true;
            prefix_sub += w;
            continue;
        }
        prefix_sub += it.sub_wpu_width;
    }
    overrides
}

#[allow(clippy::too_many_arguments)]
fn finalize_line_into(
    lines: &mut Vec<LayoutLine>,
    y_top_wpu: &mut i32,
    page_width_wpu: i32,
    items: PendingLine,
    start_tok: usize,
    end_tok: usize,
    ml: i32,
    mr: i32,
    just: Justification,
    spacing_fp16: u32,
    ended_by: LineBreakKind,
    fallback_metrics: FontLineMetrics,
    cursor_tok: Option<usize>,
    cursor_pos: &mut Option<LayoutCursor>,
) {
    finalize_line_core(
        lines,
        y_top_wpu,
        page_width_wpu,
        items,
        start_tok,
        end_tok,
        ml,
        mr,
        just,
        spacing_fp16,
        ended_by,
        fallback_metrics,
        cursor_tok,
        cursor_pos,
        None,
    );
}

/// How far a raised (negative) or lowered letter stands from the baseline of a line that reaches
/// `depth_wpu` below it. WP's print uses the full share of the size. Its window is nearer to the baseline by
/// what the small letter itself needs less below it: 60 in place of 78 WPU for a superscript in 12
/// point Roman-WP.
fn raised(item: &PendingItem, depth_wpu: i32) -> i32 {
    if item.y_shift_wpu == 0 || printed::active() {
        return item.y_shift_wpu;
    }
    let less = (depth_wpu + item.line_metrics.descender_wpu).max(0);
    item.y_shift_wpu.signum() * (item.y_shift_wpu.abs() - less).max(0)
}

/// Justifying widens the spaces of a line by up to this much. What is left then goes between all
/// characters. Measured in WP's PostScript: 400 (Courier) to 427 (24-point Times).
const MAX_SPACE_STRETCH_WPU: i64 = 415;

#[allow(clippy::too_many_arguments)]
fn finalize_line_core(
    lines: &mut Vec<LayoutLine>,
    y_top_wpu: &mut i32,
    page_width_wpu: i32,
    mut items: PendingLine,
    start_tok: usize,
    end_tok: usize,
    ml: i32,
    mr: i32,
    just: Justification,
    spacing_fp16: u32,
    ended_by: LineBreakKind,
    fallback_metrics: FontLineMetrics,
    cursor_tok: Option<usize>,
    cursor_pos: &mut Option<LayoutCursor>,
    mut hyperlinks_out: Option<(&mut Vec<LayoutHyperlink>, &[crate::codes::HyperlinkDef])>,
) {
    let mut plain = None;
    let mut measured = Vec::new();
    if !printed::active() && drawn::differs(&items) {
        measured = drawn::places(&items, ml, (page_width_wpu - ml - mr).max(0), just, ended_by);
        if measured.is_empty() {
            let mut lines = Vec::new();
            finalize_line_core(
                &mut lines, &mut y_top_wpu.clone(), page_width_wpu, drawn::by_layout(&items), start_tok, end_tok, ml, mr,
                just, spacing_fp16, ended_by, fallback_metrics, None, &mut None, None,
            );
            plain = lines.pop();
        }
        drawn::swap_widths(items.items_mut());
    }
    let hard_end = matches!(ended_by, LineBreakKind::HardReturn);
    let (line_height_wpu, baseline_rel_wpu, plain_height_wpu) =
        line_height_and_baseline(&items, spacing_fp16, fallback_metrics, hard_end);
    let depth_wpu = plain_height_wpu - baseline_rel_wpu;
    // WP 8.1 places the line's leading above the baseline (baseline sits descender height
    // above the bottom of the line box), verified within < 0.7 px across all 3 gate fixtures.
    let baseline_y_wpu = *y_top_wpu + baseline_rel_wpu;

    // Visible items for justification/width (suppress trailing spaces on soft wraps).
    let mut vis_end = items.len();
    if matches!(ended_by, LineBreakKind::SoftReturn | LineBreakKind::SoftPage) {
        while vis_end > 0 && items[vis_end - 1].suppress_at_wrap {
            vis_end -= 1;
        }
    }

    let vis_sub_w: i64 = items[..vis_end].iter().map(|it| it.sub_wpu_width).sum();
    let vis_w_wpu = div_round_i64(vis_sub_w, SUB_WPU_PER_WPU) as i32;
    let avail_w_wpu = (page_width_wpu - ml - mr).max(0);
    let avail_sub = avail_w_wpu as i64 * SUB_WPU_PER_WPU;
    let slack_wpu = (avail_w_wpu - vis_w_wpu).max(0);
    // The spaces of a justified line can also be narrower than usual.
    let just_slack_sub = i64::from(avail_w_wpu - vis_w_wpu) * SUB_WPU_PER_WPU;

    let has_margin_align = items[..vis_end].iter().any(|it| {
        matches!(
            it.tab_meta.as_ref().map(|m| m.target),
            Some(TabTarget::MarginCenter { .. } | TabTarget::MarginRight)
        )
    });
    let reported_just = match items.first().and_then(|it| it.tab_meta.as_ref()).map(|m| m.target) {
        Some(TabTarget::MarginCenter { .. })
            if !items[1.min(vis_end)..vis_end]
                .iter()
                .any(|it| it.kind == PendingKind::Tab) =>
        {
            Justification::Center
        }
        Some(TabTarget::MarginRight)
            if !items[1.min(vis_end)..vis_end]
                .iter()
                .any(|it| it.kind == PendingKind::Tab) =>
        {
            Justification::Right
        }
        _ => just,
    };

    let mut x_offset_wpu = 0i32;
    let mut extra_per_letter_sub = 0i64;
    let mut space_extra = measure::SpaceExtra::default();
    let mut spread = None;
    // Only what stands behind the last tab is justified.
    let just_from = items[..vis_end].iter().rposition(PendingItem::is_room).map_or(0, |i| i + 1);
    let space_count = items[just_from..vis_end]
        .iter()
        .filter(|it| it.kind == PendingKind::Space)
        .count() as i64;

    if !has_margin_align {
        match just {
            Justification::Left => {}
            Justification::Center => x_offset_wpu = slack_wpu / 2,
            Justification::Right => x_offset_wpu = slack_wpu,
            // The last line of a paragraph is only ever pushed together, when it is too wide.
            Justification::Full
                if !matches!(ended_by, LineBreakKind::SoftReturn | LineBreakKind::SoftPage)
                    && vis_w_wpu <= avail_w_wpu => {}
            Justification::Full | Justification::All => {
                let mut slack_sub = just_slack_sub;
                let between = items[just_from..vis_end].iter().filter(|it| it.has_letter()).count().saturating_sub(1) as i64;
                let over = slack_sub - space_count * MAX_SPACE_STRETCH_WPU * SUB_WPU_PER_WPU;
                if over > 0 && between > 0 {
                    extra_per_letter_sub = over / between;
                    slack_sub -= extra_per_letter_sub * between;
                }
                space_extra = if extra_per_letter_sub > 0 {
                    measure::SpaceExtra::exact(slack_sub, space_count)
                } else {
                    let of_line = Spread { room_wpu: avail_w_wpu, text_wpu: vis_w_wpu, spaces: space_count as i32 };
                    spread = (space_count > 0 && !printed::active()).then_some(of_line);
                    measure::SpaceExtra::of_line(avail_w_wpu, vis_w_wpu, space_count)
                };
            }
        }
    }

    let mut glyphs = Vec::with_capacity(items.len());
    let mut tab_ends = Vec::new();
    let mut run_sub = x_offset_wpu as i64 * SUB_WPU_PER_WPU;
    let mut seen_spaces = 0i64;
    let line_idx = lines.len();
    let has_tab_meta = items.iter().any(|it| it.tab_meta.is_some());

    let tab_widths_override: Vec<Option<i64>> = if has_tab_meta {
        compute_tab_widths_override(&items, None, vis_end, avail_sub)
    } else {
        vec![None; items.len()]
    };
    let in_print = printed::active().then(|| {
        let natural: Vec<i64> = (0..vis_end)
            .map(|i| tab_widths_override[i].unwrap_or(items[i].sub_wpu_width))
            .map(|sub| div_round_i64(sub, SUB_WPU_PER_WPU))
            .collect();
        let stretch = just == Justification::All
            || matches!(ended_by, LineBreakKind::SoftReturn | LineBreakKind::SoftPage);
        printed::place(&items[..vis_end], &natural, i64::from(avail_w_wpu), just, stretch)
    });
    if let Some(p) = &in_print {
        x_offset_wpu = (p.offset / SUB_WPU_PER_WPU) as i32;
        run_sub = p.offset;
    }

    // The character that the decimal tab before it aligns.
    let mut point = None;
    let mut font_codes = None;
    for (i, it) in items.iter().enumerate() {
        let gx = ml + div_round_i64(run_sub, SUB_WPU_PER_WPU) as i32;
        if let Some(ctok) = cursor_tok {
            let is_code = !it
                .tab_meta
                .as_ref()
                .is_some_and(|t| matches!(t.target, TabTarget::CellDecimal(_)));
            if cursor_pos.is_none()
                && is_code
                && it.token_index >= ctok
                && it.token_index >= start_tok
            {
                *cursor_pos = Some(LayoutCursor {
                    token_index: ctok,
                    line_index: line_idx,
                    x_wpu: gx,
                    y_top_wpu: *y_top_wpu,
                    baseline_y_wpu,
                    line_height_wpu,
                });
            }
        }

        let mut step = if i < tab_widths_override.len() {
            tab_widths_override[i].unwrap_or(it.sub_wpu_width)
        } else {
            it.sub_wpu_width
        };
        let mut stretched = false;
        if (just_from..vis_end).contains(&i) && it.kind == PendingKind::Space && !space_extra.is_none() {
            step += space_extra.of_space(seen_spaces);
            seen_spaces += 1;
            stretched = true;
        }
        if i >= just_from && i + 1 < vis_end && extra_per_letter_sub > 0 && it.has_letter() {
            step += extra_per_letter_sub;
            stretched = true;
        }
        if let Some(&sub) = in_print.as_ref().and_then(|p| p.steps.get(i)) {
            step = sub;
            stretched = true;
        }

        if it.kind == PendingKind::Tab {
            point = it.tab_meta.as_ref().filter(|t| t.align == crate::codes::TabAlign::Decimal).map(|t| t.decimal_align_char);
        }
        if i < vis_end {
            if let Some(ref tm) = it.tab_meta {
                if tm.dot_leader && tm.dot_step_wpu > 0 {
                    let gap_wpu = div_round_i64(step, SUB_WPU_PER_WPU) as i32;
                    let mut end_gx = gx + gap_wpu;
                    // WP 8.1 sets the dots on a grid that starts at the left edge of the paper:
                    // every place from the end of the text on that has room for a dot.
                    let mut dx = gx + (tm.dot_step_wpu - gx.rem_euclid(tm.dot_step_wpu)) % tm.dot_step_wpu;
                    let (mut dot_step, mut dot_room) = (tm.dot_step_wpu, tm.dot_adv_wpu);
                    if in_print.is_some() {
                        // In print the grid starts at the left margin, and there is a space between text and the
                        // first dot and room for one more behind the last.
                        let natural = i64::from(tm.dot_space_wpu).max(1);
                        let gaps = div_round_i64(i64::from(tm.dot_step_wpu - tm.dot_adv_wpu), natural);
                        let (dot, space) = printed::leader(&tm.dot_style, i64::from(tm.dot_adv_wpu), natural);
                        dot_step = (dot + gaps * space).max(1) as i32;
                        // Behind every dot there is room for a space, in front of the place where the text begins
                        // in the layout (2,100 leaders in soft fonts). The margin needs none.
                        let to_margin = tm.target == TabTarget::MarginRight && items[i + 1..vis_end].iter().all(|it| it.glyph.is_none());
                        // The dots of two leaders in a row are one row without a gap (live probe, 24 documents).
                        let is_leader = |i: usize| items.get(i).and_then(|it| it.tab_meta.as_ref()).is_some_and(|m| m.dot_leader);
                        dot_room = match is_leader(i + 1) {
                            true => 1,
                            false => tm.dot_adv_wpu + if to_margin { 0 } else { natural as i32 - 1 },
                        };
                        end_gx += in_print.as_ref().and_then(|p| p.back.get(i)).map_or(0, |&back| back as i32);
                        let gap = if i == 0 || is_leader(i - 1) { 0 } else { space as i32 };
                        let zero = tm.dot_zero_wpu;
                        dx = zero + (gx + gap - zero + dot_step - 1).div_euclid(dot_step) * dot_step;
                    }
                    let lost = if in_print.is_some() { printed::lost_by_letter(&tm.dot_style, tm.dot_leader_char) } else { 0 };
                    for n in 0i64.. {
                        if dx + dot_room > end_gx {
                            break;
                        }
                        glyphs.push(PositionedGlyph {
                            token_index: it.token_index,
                            ch: tm.dot_leader_char,
                            style: tm.dot_style.clone(),
                            // The dots are one text, in which the exact widths add up.
                            x_wpu: dx + div_round_i64(n * lost, SUB_WPU_PER_WPU) as i32,
                            baseline_y_wpu,
                            advance_wpu: tm.dot_adv_wpu,
                            is_space: false,
                            underline: tm.dot_dec.underline,
                            double_underline: tm.dot_dec.double_underline,
                            strikeout: tm.dot_dec.strikeout,
                            redline: tm.dot_dec.redline,
                            reverse_video: tm.dot_dec.reverse_video,
                            outline: tm.dot_dec.outline,
                            shadow: tm.dot_dec.shadow,
                            underline_offset_wpu: tm.dot_lm.underline_offset_wpu,
                            underline_thickness_wpu: tm.dot_lm.underline_thickness_wpu,
                            strikeout_offset_wpu: tm.dot_lm.strikeout_offset_wpu,
                            color_rgb: tm.dot_dec.color_rgb,
                            highlight_rgb: tm.dot_dec.highlight_rgb,
                            run: RunStart::GoesOn,
                        });
                        dx += dot_step;
                    }
                }
            }
            if let Some((ch, ref style, dec)) = it.glyph {
                let lm = &it.line_metrics;
                let bars = if in_print.is_some() {
                    printed::bars(style.size_50pt)
                } else {
                    (lm.underline_offset_wpu, lm.underline_thickness_wpu, lm.strikeout_offset_wpu)
                };
                // The blank of an underlined tab is as wide as the tab, to either side.
                let advance_wpu = if it.kind == PendingKind::Tab {
                    (div_round_i64(run_sub + step, SUB_WPU_PER_WPU) as i32 + ml - gx).max(0)
                } else if stretched {
                    let next_gx = ml + div_round_i64(run_sub + step, SUB_WPU_PER_WPU) as i32;
                    (next_gx - gx).max(0)
                } else {
                    it.advance_wpu
                };
                glyphs.push(PositionedGlyph {
                    token_index: it.token_index,
                    ch,
                    style: style.clone(),
                    x_wpu: gx,
                    baseline_y_wpu: baseline_y_wpu + raised(it, depth_wpu),
                    advance_wpu,
                    is_space: matches!(it.kind, PendingKind::Space | PendingKind::HardSpace),
                    underline: dec.underline,
                    double_underline: dec.double_underline,
                    strikeout: dec.strikeout,
                    redline: dec.redline,
                    reverse_video: dec.reverse_video,
                    outline: dec.outline,
                    shadow: dec.shadow,
                    underline_offset_wpu: bars.0,
                    underline_thickness_wpu: bars.1,
                    strikeout_offset_wpu: bars.2,
                    color_rgb: dec.color_rgb,
                    highlight_rgb: dec.highlight_rgb,
                    run: if point == Some(ch) {
                        RunStart::Point
                    } else if font_codes.is_some_and(|n| n != dec.font_codes) {
                        RunStart::Font
                    } else {
                        RunStart::GoesOn
                    },
                });
                font_codes = Some(dec.font_codes);
                point = point.filter(|p| *p != ch);
            }
        }
        if i < vis_end {
            run_sub += step;
            if it.kind == PendingKind::Tab && it.tab_meta.is_none() {
                tab_ends.push((it.token_index, ml + div_round_i64(run_sub, SUB_WPU_PER_WPU) as i32));
            }
        }
    }

    if let Some(ctok) = cursor_tok {
        let owns_end = if matches!(ended_by, LineBreakKind::SoftReturn | LineBreakKind::SoftPage) {
            ctok >= start_tok && ctok < end_tok
        } else {
            ctok >= start_tok && ctok <= end_tok
        };
        if cursor_pos.is_none() && owns_end {
            let end_x = ml + div_round_i64(run_sub, SUB_WPU_PER_WPU) as i32;
            *cursor_pos = Some(LayoutCursor {
                token_index: ctok,
                line_index: line_idx,
                x_wpu: end_x,
                y_top_wpu: *y_top_wpu,
                baseline_y_wpu,
                line_height_wpu,
            });
        }
    }

    let final_w_wpu = if has_tab_meta || in_print.is_some() {
        div_round_i64(run_sub - x_offset_wpu as i64 * SUB_WPU_PER_WPU, SUB_WPU_PER_WPU) as i32
    } else {
        vis_w_wpu
    };

    let line_y_top = *y_top_wpu;
    if let Some((out_links, defs)) = hyperlinks_out.as_mut() {
        let mut active_slot: Option<(usize, i32, i32)> = None;
        let mut hx_sub = x_offset_wpu as i64 * SUB_WPU_PER_WPU;
        let mut hseen = 0i64;
        for (i, it) in items.iter().enumerate() {
            if i >= vis_end {
                break;
            }
            let gx0 = ml + div_round_i64(hx_sub, SUB_WPU_PER_WPU) as i32;
            let mut step = if i < tab_widths_override.len() {
                tab_widths_override[i].unwrap_or(it.sub_wpu_width)
            } else {
                it.sub_wpu_width
            };
            if let Some(p) = &in_print {
                step = p.steps[i];
            } else if i >= just_from && it.kind == PendingKind::Space && !space_extra.is_none() {
                step += space_extra.of_space(hseen);
                hseen += 1;
            }
            let gx1 = ml + div_round_i64(hx_sub + step, SUB_WPU_PER_WPU) as i32;
            hx_sub += step;
            match (active_slot, it.hyperlink_slot) {
                (Some((s, x0, _)), Some(ns)) if s == ns => {
                    active_slot = Some((s, x0, gx1.max(x0)));
                }
                (Some((s, x0, x1)), other) => {
                    if let Some(def) = defs.get(s) {
                        if x1 > x0 {
                            out_links.push(LayoutHyperlink {
                                x0_wpu: x0,
                                y0_wpu: line_y_top,
                                x1_wpu: x1,
                                y1_wpu: line_y_top + line_height_wpu,
                                target: def.target.clone(),
                                bookmark: def.bookmark.clone(),
                            });
                        }
                    }
                    active_slot = other.map(|ns| (ns, gx0, gx1.max(gx0)));
                }
                (None, Some(ns)) => {
                    active_slot = Some((ns, gx0, gx1.max(gx0)));
                }
                (None, None) => {}
            }
        }
        if let Some((s, x0, x1)) = active_slot {
            if let Some(def) = defs.get(s) {
                if x1 > x0 {
                    out_links.push(LayoutHyperlink {
                        x0_wpu: x0,
                        y0_wpu: line_y_top,
                        x1_wpu: x1,
                        y1_wpu: line_y_top + line_height_wpu,
                        target: def.target.clone(),
                        bookmark: def.bookmark.clone(),
                    });
                }
            }
        }
    }

    lines.push(LayoutLine {
        line_index: line_idx,
        start_token: start_tok,
        end_token: end_tok,
        x_start_wpu: ml + x_offset_wpu,
        y_top_wpu: line_y_top,
        baseline_y_wpu,
        line_height_wpu,
        width_wpu: final_w_wpu,
        margin_left_wpu: ml,
        margin_right_wpu: mr,
        justification: reported_just,
        ended_by,
        glyphs,
        tab_ends,
        boxes: Vec::new(),
        end_x_wpu: ml + div_round_i64(run_sub, SUB_WPU_PER_WPU) as i32,
        grown_wpu: 0,
        measured: Vec::new(),
        cell: None,
        spread,
        part: None,
    });

    if let Some(line) = lines.last_mut() {
        if let Some(plain) = plain {
            // The dots of a leader fill the room that is left: there can be one more or less.
            if plain.glyphs.len() == line.glyphs.len() {
                measured = plain.glyphs.iter().map(|g| g.x_wpu).chain([plain.end_x_wpu]).collect();
            }
            line.tab_ends = plain.tab_ends;
        }
        line.measured = measured;
    }
    *y_top_wpu += line_height_wpu;
}

/// One character of the name of a merge command.
fn make_merge_pending_item(
    token_index: usize,
    ch: char,
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> PendingItem {
    let mut item = make_char_pending_item(token_index, ch, state, metrics, options, None);
    if let Some((_, _, dec)) = &mut item.glyph {
        dec.color_rgb = MERGE_CODE_RGB;
    }
    space_letters(&mut item, state, metrics);
    // A line can also end before the parameters and after the closing bracket.
    item.can_break_after |= ch == '(' || ch == ')';
    item
}

/// Whether the word that `item` goes on, and that began behind the text of a merge code at `last_break`, is longer than
/// a line. Words end at spaces; the text of codes belongs to them. WP moves such a word to the next line
/// only if it fits there, and else divides it where the line is full (print of the shipped forms).
#[allow(clippy::too_many_arguments)]
fn word_behind_merge_code_is_too_long(
    line: &[PendingItem],
    last_break: Option<usize>,
    tokens: &TokenBuffer,
    idx: usize,
    max_sub: i64,
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    read: &mut usize,
) -> bool {
    let is_code = |it: &PendingItem| it.glyph.as_ref().is_some_and(|(_, _, dec)| dec.color_rgb == MERGE_CODE_RGB);
    let Some(at) = last_break.filter(|&at| line.get(at).is_some_and(is_code)) else { return false };
    let mut width: i64 = line[at + 1..].iter().map(|it| it.sub_wpu_width).sum();
    let mut merge = state.merge.clone();
    let wide = |ch: char| make_char_pending_item(idx, ch, state, metrics, options, None).sub_wpu_width;
    // No real word is that long; damaged files can have many codes without a width.
    for (at, tok) in (idx..).zip(tokens.iter_range(idx..tokens.len())).take(4096) {
        *read = (*read).max(at);
        width += match merge.show(tok) {
            MergeShown::Nothing => continue,
            MergeShown::Text(text) => text.chars().map(wide).sum(),
            MergeShown::NotMerge => match tok {
                Token::Char(' ') | Token::HardReturn | Token::SoftReturn | Token::HardPage | Token::Tab => return false,
                Token::Char(ch) => wide(*ch),
                Token::RawVariable(rv) if matches!(rv.group, 0xD0 | 0xE0) => return false,
                tok => tok.to_plain_text().map_or(0, wide),
            },
        };
        if width > max_sub {
            return true;
        }
    }
    false
}

/// The items of an Overstrike code: WP 8.1 prints its characters over each other, each centered
/// in the room of the widest, which is what the code takes on the line.
fn overstrike_items(
    token_index: usize,
    parts: &[OverstrikePart],
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> Vec<PendingItem> {
    // Attributes count for the characters behind them, inside the code only.
    let mut own: Option<Box<LayoutState>> = None;
    let mut glyphs: Vec<PendingItem> = Vec::with_capacity(parts.len());
    for &part in parts {
        let (attribute, on) = match part {
            OverstrikePart::Char(ch) => {
                let state = own.as_deref().unwrap_or(state);
                glyphs.push(make_char_pending_item(token_index, ch, state, metrics, options, None));
                continue;
            }
            OverstrikePart::On(a) => (a, true),
            OverstrikePart::Off(a) => (a, false),
        };
        let own = own.get_or_insert_with(|| Box::new(state.clone()));
        let count = &mut own.attr_counts[usize::from(attribute.to_wpd_code())];
        *count = if on { *count + 1 } else { count.saturating_sub(1) };
    }
    let widest = glyphs.iter().map(|g| g.sub_wpu_width).max().unwrap_or(0);
    let lm = default_metrics_for(state, metrics);
    let gap = |sub: i64| PendingItem {
        token_index,
        kind: PendingKind::Gap,
        sub_wpu_width: sub,
        drawn_less_sub: 0,
        advance_wpu: div_round_i64(sub, SUB_WPU_PER_WPU) as i32,
        y_shift_wpu: 0,
        line_metrics: lm,
        can_break_after: false,
        suppress_at_wrap: false,
        glyph: None,
        tab_meta: None,
        hyperlink_slot: None,
    };
    let mut out = Vec::with_capacity(glyphs.len() * 2 + 1);
    let mut pen = 0i64;
    for mut g in glyphs {
        // Whole WPU, so that the characters stand where WP's do.
        let at = (widest - g.sub_wpu_width) / 2 / SUB_WPU_PER_WPU * SUB_WPU_PER_WPU;
        if at != pen {
            out.push(gap(at - pen));
        }
        pen = at + g.sub_wpu_width;
        g.can_break_after = false;
        g.kind = PendingKind::Glyph;
        out.push(g);
    }
    if pen != widest {
        out.push(gap(widest - pen));
    }
    out
}

fn make_char_pending_item(
    token_index: usize,
    ch: char,
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    last_char: Option<&(char, FontStyle)>,
) -> PendingItem {
    let (draw_ch, style, moved) = state.effective_style_and_offset(ch);
    let y_shift_wpu = state.shift_wpu(metrics, &style, moved);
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
    let mut em = metrics.char_width_em(&metric_style, draw_ch);
    if options.enable_kerning && !is_space {
        if let Some((prev_ch, prev_style)) = last_char {
            if prev_style == &style {
                em += metrics.kern_em(&style, *prev_ch, draw_ch);
            }
        }
    }
    let sub_w = if is_space {
        space_sub(metrics, &metric_style)
    } else {
        letter_sub(&metric_style, em, style.size_50pt)
    };
    printed::note_width(metrics, &style, draw_ch, em);
    // Small capitals do not make a line lower: it is as high as one with full letters.
    let small_caps = state.has(Attribute::SmallCaps);
    let line_style = if small_caps { state.effective_style_and_offset('M').1 } else { style };
    let lm = state.line_metrics(metrics, &line_style);
    let dec = Decorations::from_state(state);
    PendingItem {
        token_index,
        kind: if is_space {
            PendingKind::Space
        } else {
            PendingKind::Glyph
        },
        sub_wpu_width: sub_w,
        drawn_less_sub: if is_space { 0 } else { drawn::narrower_by(metrics, &style, draw_ch, sub_w) },
        advance_wpu: div_round_i64(sub_w, SUB_WPU_PER_WPU) as i32,
        y_shift_wpu,
        line_metrics: lm,
        // Live WP 8.1 does NOT break on ASCII 0x2D '-'; only 0x84 breaks.
        can_break_after: is_space,
        suppress_at_wrap: is_space,
        glyph: Some((draw_ch, style, dec)),
        tab_meta: None,
        hyperlink_slot: None,
    }
}

/// Position given to a tab behind the last tab stop, so that it does not fit on its line.
const TAB_ON_NEXT_LINE_WPU: i64 = 1_000_000;

/// Next tab stop at least a space to the right of `cur_wpu`. Positions count from the left end of
/// the line, which is at `line_left_wpu` on the page. `None` when all stops are to the left: the
/// tab then goes to the next line.
fn resolve_next_tab_stop(
    cur_wpu: i64,
    sp_wpu: i64,
    line_left_wpu: i32,
    state: &LayoutState,
    options: &LayoutOptions,
) -> Option<(i64, crate::codes::TabAlign, bool)> {
    let indent = i64::from(line_left_wpu - state.tab_zero_wpu());
    let min_target = cur_wpu + indent + sp_wpu;
    if let Some(ref ts) = state.tab_set {
        let origin = state.tab_origin(ts);
        let next = ts
            .stops
            .iter()
            .map(|stop| (i64::from(stop.pos_wpu) - origin, stop))
            .find(|&(at, _)| at >= min_target)
            .map(|(at, stop)| (at - indent, stop.align, stop.dot_leader));
        if next.is_some() || cur_wpu > 0 {
            return next;
        }
    }
    let interval_wpu = i64::from(options.tab_interval_wpu.max(120));
    // A stop exactly a space away is near enough, as with the stops of a tab set.
    let next = ((min_target - 1).div_euclid(interval_wpu) + 1) * interval_wpu;
    Some((next - indent, crate::codes::TabAlign::Left, false))
}

/// Where the lines after an indent begin, from the left margin.
fn indent_stop(
    cur_wpu: i64,
    sp_wpu: i64,
    line_left_wpu: i32,
    state: &LayoutState,
    options: &LayoutOptions,
) -> i64 {
    let from = |cur: i64, left: i32| {
        let (stop, _, _) = resolve_next_tab_stop(cur, sp_wpu, left, state, options)?;
        Some(stop + i64::from(left - state.tab_zero_wpu()))
    };
    let width = i64::from(state.page_width_wpu - state.tab_zero_wpu() - state.margin_right_wpu);
    from(cur_wpu, line_left_wpu)
        .filter(|&stop| stop < width)
        .or_else(|| from(0, state.line_margins().0).filter(|&stop| stop < width))
        // An indent that finds no more room starts over at the margin of the paragraph.
        .or_else(|| from(0, state.tab_zero_wpu() + state.indents.format.left).filter(|&stop| stop < width))
        .unwrap_or(0)
}

fn build_tab_meta(
    align: crate::codes::TabAlign,
    dot_leader: bool,
    target: TabTarget,
    sp_wpu: i64,
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
) -> TabMeta {
    let (dot_ch, dot_style, _) = state.effective_style_and_offset(state.dot_leader_char);
    // In the window a dot is as wide as the letters there have it.
    let drawn = dot_style.family.screen().filter(|_| !printed::active()).and_then(|_| metrics.drawn_width_em(&dot_style, dot_ch));
    let dot_em = i64::from(drawn.unwrap_or_else(|| metrics.char_width_em(&dot_style, dot_ch)));
    printed::note_width(metrics, &dot_style, dot_ch, dot_em as i32);
    let dot_adv_wpu = div_round_i64(dot_em * dot_style.size_50pt as i64, SUB_WPU_PER_WPU) as i32;
    let dot_step_wpu =
        (dot_adv_wpu + sp_wpu as i32 * state.dot_leader_spaces as i32).max(dot_adv_wpu.max(24));
    let dot_lm = state.line_metrics(metrics, &dot_style);
    let dot_dec = Decorations::from_state(state);
    TabMeta {
        align,
        dot_leader,
        target,
        dot_leader_char: dot_ch,
        dot_adv_wpu,
        dot_step_wpu,
        dot_space_wpu: (space_sub(metrics, &FontStyle { bold: false, ..dot_style }) / SUB_WPU_PER_WPU) as i32,
        dot_zero_wpu: state.margin_left_wpu - state.bound[0],
        dot_style,
        dot_dec,
        dot_lm,
        decimal_align_char: state.decimal_align_char,
        floor_wpu: i32::MIN,
        room_sub: None,
        high_at_line_end: false,
    }
}

fn make_margin_align_pending_item(
    token_index: usize,
    align: crate::codes::TabAlign,
    target: TabTarget,
    dot_leader: bool,
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
) -> PendingItem {
    let (_, sp_style, _) = state.effective_style_and_offset(' ');
    let sp_metric_style = FontStyle {
        bold: false,
        ..sp_style
    };
    let sp_wpu = space_sub(metrics, &sp_metric_style) / SUB_WPU_PER_WPU;
    let lm = default_metrics_for(state, metrics);
    PendingItem {
        token_index,
        kind: PendingKind::Tab,
        sub_wpu_width: 0,
        drawn_less_sub: 0,
        advance_wpu: 0,
        y_shift_wpu: 0,
        line_metrics: lm,
        can_break_after: true,
        suppress_at_wrap: false,
        glyph: None,
        tab_meta: Some(Box::new(build_tab_meta(
            align, dot_leader, target, sp_wpu, state, metrics,
        ))),
        hyperlink_slot: None,
    }
}

fn make_tab_pending_item_with_action(
    token_index: usize,
    cur_sub_wpu: i64,
    line_left_wpu: i32,
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    override_align: Option<(crate::codes::TabAlign, bool)>,
) -> PendingItem {
    let (_, sp_style, _) = state.effective_style_and_offset(' ');
    let sp_metric_style = FontStyle {
        bold: false,
        ..sp_style
    };
    let sp_wpu = space_sub(metrics, &sp_metric_style) / SUB_WPU_PER_WPU;
    let cur_wpu = div_round_i64(cur_sub_wpu, SUB_WPU_PER_WPU);
    let (next_stop_wpu, stop_align, stop_dot) =
        resolve_next_tab_stop(cur_wpu, sp_wpu, line_left_wpu, state, options)
            .unwrap_or((TAB_ON_NEXT_LINE_WPU, crate::codes::TabAlign::Left, false));
    let (align, dot_leader) = match override_align {
        Some((a, d)) => (a, d || stop_dot),
        None => (stop_align, stop_dot),
    };
    let tab_sub = (next_stop_wpu * SUB_WPU_PER_WPU - cur_sub_wpu).max(0);
    let lm = default_metrics_for(state, metrics);
    let tab_meta = if align != crate::codes::TabAlign::Left || dot_leader {
        let mut meta = build_tab_meta(
            align,
            dot_leader,
            TabTarget::FixedWpu(next_stop_wpu as i32),
            sp_wpu,
            state,
            metrics,
        );
        if align != crate::codes::TabAlign::Left {
            meta.floor_wpu = (PRINTER_LEFT_EDGE_WPU - line_left_wpu).min(0);
        }
        Some(Box::new(meta))
    } else {
        None
    };
    PendingItem {
        token_index,
        kind: PendingKind::Tab,
        sub_wpu_width: tab_sub,
        drawn_less_sub: 0,
        advance_wpu: div_round_i64(tab_sub, SUB_WPU_PER_WPU) as i32,
        y_shift_wpu: 0,
        line_metrics: lm,
        can_break_after: true,
        suppress_at_wrap: false,
        glyph: None,
        tab_meta,
        hyperlink_slot: None,
    }
}

fn make_tab_pending_item(
    token_index: usize,
    cur_sub_wpu: i64,
    line_left_wpu: i32,
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> PendingItem {
    make_tab_pending_item_with_action(token_index, cur_sub_wpu, line_left_wpu, state, metrics, options, None)
}

/// Widen or narrow a letter or space by the code for letter and word spacing.
fn space_letters(item: &mut PendingItem, state: &LayoutState, metrics: &dyn FontMetricsProvider) {
    if state.letter_word_spacing != (100, 100) {
        if let Some((ch, style, _)) = &item.glyph {
            let extra = spacing_extra(state.letter_word_spacing, metrics, style, *ch == ' ');
            let width = (item.advance_wpu + extra).max(0);
            item.advance_wpu = width;
            item.sub_wpu_width = i64::from(width) * SUB_WPU_PER_WPU;
        }
    }
}

/// The next part of the line that `tok` gives, if any.
fn make_token_pending_item(
    tok: &Token,
    token_index: usize,
    cur_sub_wpu: i64,
    line_left_wpu: i32,
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    last_char: Option<&(char, FontStyle)>,
) -> Option<PendingItem> {
    let mut item =
        unspaced_token_item(tok, token_index, cur_sub_wpu, line_left_wpu, state, metrics, options, last_char)?;
    space_letters(&mut item, state, metrics);
    if state.underlines != GapUnderline::default() {
        state.underlines.apply(&mut item, state);
    }
    Some(item)
}

fn unspaced_token_item(
    tok: &Token,
    token_index: usize,
    cur_sub_wpu: i64,
    line_left_wpu: i32,
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    last_char: Option<&(char, FontStyle)>,
) -> Option<PendingItem> {
    // WP 8.1 marks a tab behind flush-right text with this flag: it has no effect.
    if matches!(tok, Token::RawVariable(v) if v.group == 0xE0 && v.body.first().is_some_and(|f| f & 0x40 != 0)) {
        return None;
    }
    // A hard left tab (`0x10`, with dots `0x12`) stays one at stops of another kind. The soft ones
    // that the Tab key makes (`0x11`, `0x13`) follow the kind of their stop.
    let tab = match tok {
        Token::RawVariable(v) if v.group == 0xE0 => Some(v.subgroup),
        Token::Tab => Some(0x11),
        _ => None,
    };
    // A soft tab to a stop in the room of a double indent, between the line's end and the margin, does nothing.
    if matches!(tab, Some(0x11 | 0x13)) && state.indents.right > 0 && cur_sub_wpu > 0 {
        let cur = div_round_i64(cur_sub_wpu, SUB_WPU_PER_WPU);
        let stop = resolve_next_tab_stop(cur, 0, line_left_wpu, state, options).map(|s| s.0);
        let end = i64::from(state.page_width_wpu - state.line_margins().1 - line_left_wpu);
        if stop.is_some_and(|at| at > end && at <= end + i64::from(state.indents.right)) {
            return None;
        }
    }
    if let Some(sub @ (0x10 | 0x12)) = tab {
        let hard = Some((crate::codes::TabAlign::Left, sub & 2 != 0));
        return Some(make_tab_pending_item_with_action(
            token_index, cur_sub_wpu, line_left_wpu, state, metrics, options, hard,
        ));
    }
    if tab == Some(0x48) {
        // Centered on the place where the code stands, over the text in front of it if need be.
        let here = TabTarget::FixedWpu(div_round_i64(cur_sub_wpu, SUB_WPU_PER_WPU) as i32);
        let mut item = make_margin_align_pending_item(
            token_index, crate::codes::TabAlign::Center, here, false, state, metrics,
        );
        item.can_break_after = false;
        if let Some(meta) = item.tab_meta.as_mut() {
            meta.floor_wpu = (PRINTER_LEFT_EDGE_WPU - line_left_wpu).min(0);
        }
        return Some(item);
    }
    match &*tok.typed() {
        Token::Tab => Some(make_tab_pending_item(
            token_index,
            cur_sub_wpu,
            line_left_wpu,
            state,
            metrics,
            options,
        )),
        Token::RawVariable(raw) if raw.group == 0xE0 => match raw.tab_action() {
            Some(crate::codes::TabAction::LeftTab { dot_leader }) => {
                Some(make_tab_pending_item_with_action(
                    token_index,
                    cur_sub_wpu,
                    line_left_wpu,
                    state,
                    metrics,
                    options,
                    Some((crate::codes::TabAlign::Left, dot_leader)),
                ))
            }
            Some(crate::codes::TabAction::CenterTab { dot_leader }) => {
                Some(make_tab_pending_item_with_action(
                    token_index,
                    cur_sub_wpu,
                    line_left_wpu,
                    state,
                    metrics,
                    options,
                    Some((crate::codes::TabAlign::Center, dot_leader)),
                ))
            }
            Some(crate::codes::TabAction::RightTab { dot_leader }) => {
                Some(make_tab_pending_item_with_action(
                    token_index,
                    cur_sub_wpu,
                    line_left_wpu,
                    state,
                    metrics,
                    options,
                    Some((crate::codes::TabAlign::Right, dot_leader)),
                ))
            }
            Some(crate::codes::TabAction::DecimalTab { dot_leader }) => {
                Some(make_tab_pending_item_with_action(
                    token_index,
                    cur_sub_wpu,
                    line_left_wpu,
                    state,
                    metrics,
                    options,
                    Some((crate::codes::TabAlign::Decimal, dot_leader)),
                ))
            }
            Some(crate::codes::TabAction::CenterOnMargins { dot_leader }) => {
                Some(make_margin_align_pending_item(
                    token_index,
                    crate::codes::TabAlign::Center,
                    TabTarget::MarginCenter { behind_margin: state.indents.behind_margin },
                    dot_leader,
                    state,
                    metrics,
                ))
            }
            Some(crate::codes::TabAction::FlushRight { dot_leader }) => {
                Some(make_margin_align_pending_item(
                    token_index,
                    crate::codes::TabAlign::Right,
                    TabTarget::MarginRight,
                    dot_leader,
                    state,
                    metrics,
                ))
            }
            Some(crate::codes::TabAction::LeftIndent | crate::codes::TabAction::DoubleIndent) => {
                let mut item =
                    make_tab_pending_item(token_index, cur_sub_wpu, line_left_wpu, state, metrics, options);
                let (left, right) = state.line_margins();
                let room = max_sub_of(state.page_width_wpu, line_left_wpu, right);
                if cur_sub_wpu == 0 && (!state.indents.first_line || item.sub_wpu_width >= room) {
                    // The left margin of the line can have the indent in it already.
                    let by = if state.indents.first_line { 0 } else { (left - line_left_wpu).max(0) };
                    item.sub_wpu_width = i64::from(by) * SUB_WPU_PER_WPU;
                    (item.advance_wpu, item.tab_meta) = (by, None);
                }
                Some(item)
            }
            _ => None,
        },
        Token::HardSpace => {
            let (draw_ch, style, moved) = state.effective_style_and_offset(' ');
            let y_shift_wpu = state.shift_wpu(metrics, &style, moved);
            let metric_style = FontStyle {
                bold: false,
                ..style.clone()
            };
            let sub_w = space_sub(metrics, &metric_style);
            let lm = state.line_metrics(metrics, &style);
            let dec = Decorations::from_state(state);
            Some(PendingItem {
                token_index,
                kind: PendingKind::HardSpace,
                sub_wpu_width: sub_w,
                drawn_less_sub: 0,
                advance_wpu: div_round_i64(sub_w, SUB_WPU_PER_WPU) as i32,
                y_shift_wpu,
                line_metrics: lm,
                can_break_after: false,
                suppress_at_wrap: false,
                glyph: Some((draw_ch, style, dec)),
                tab_meta: None,
                hyperlink_slot: None,
            })
        }
        Token::SoftReturn => {
            let (draw_ch, style, moved) = state.effective_style_and_offset(' ');
            let y_shift_wpu = state.shift_wpu(metrics, &style, moved);
            let metric_style = FontStyle {
                bold: false,
                ..style.clone()
            };
            let sub_w = space_sub(metrics, &metric_style);
            let lm = state.line_metrics(metrics, &style);
            let dec = Decorations::from_state(state);
            Some(PendingItem {
                token_index,
                kind: PendingKind::Space,
                sub_wpu_width: sub_w,
                drawn_less_sub: 0,
                advance_wpu: div_round_i64(sub_w, SUB_WPU_PER_WPU) as i32,
                y_shift_wpu,
                line_metrics: lm,
                can_break_after: true,
                suppress_at_wrap: true,
                glyph: Some((draw_ch, style, dec)),
                tab_meta: None,
                hyperlink_slot: None,
            })
        }
        Token::RawVariable(raw) if raw.is_soft_eol_without_space() => None,
        Token::RawVariable(raw) if raw.is_soft_eol() || raw.is_soft_eol_soft_page() => {
            let (draw_ch, style, moved) = state.effective_style_and_offset(' ');
            let y_shift_wpu = state.shift_wpu(metrics, &style, moved);
            let metric_style = FontStyle {
                bold: false,
                ..style.clone()
            };
            let sub_w = space_sub(metrics, &metric_style);
            let lm = state.line_metrics(metrics, &style);
            let dec = Decorations::from_state(state);
            Some(PendingItem {
                token_index,
                kind: PendingKind::Space,
                sub_wpu_width: sub_w,
                drawn_less_sub: 0,
                advance_wpu: div_round_i64(sub_w, SUB_WPU_PER_WPU) as i32,
                y_shift_wpu,
                line_metrics: lm,
                can_break_after: true,
                suppress_at_wrap: true,
                glyph: Some((draw_ch, style, dec)),
                tab_meta: None,
                hyperlink_slot: None,
            })
        }
        Token::RawSingleByte(crate::codes::HYPH_HARD) => {
            // WP 6/7/8 breakable hyphen (`- Hyphen`); ASCII 0x2D is non-breaking (`[-]`).
            let (draw_ch, style, moved) = state.effective_style_and_offset('-');
            let y_shift_wpu = state.shift_wpu(metrics, &style, moved);
            let mut em = metrics.char_width_em(&style, draw_ch);
            if options.enable_kerning {
                if let Some((prev_ch, prev_style)) = last_char {
                    if prev_style == &style {
                        em += metrics.kern_em(&style, *prev_ch, draw_ch);
                    }
                }
            }
            let sub_w = advance_sub(em, style.size_50pt);
            let lm = state.line_metrics(metrics, &style);
            let dec = Decorations::from_state(state);
            Some(PendingItem {
                token_index,
                kind: PendingKind::Glyph,
                sub_wpu_width: sub_w,
                drawn_less_sub: drawn::narrower_by(metrics, &style, draw_ch, sub_w),
                advance_wpu: div_round_i64(sub_w, SUB_WPU_PER_WPU) as i32,
                y_shift_wpu,
                line_metrics: lm,
                can_break_after: true,
                suppress_at_wrap: false,
                glyph: Some((draw_ch, style, dec)),
                tab_meta: None,
                hyperlink_slot: None,
            })
        }
        // What an alignment code or an aligning tab governs ends here: as a tab without width.
        Token::RawSingleByte(crate::codes::END_CENTER_ALIGN) => Some(PendingItem {
            token_index,
            kind: PendingKind::Tab,
            sub_wpu_width: 0,
            drawn_less_sub: 0,
            advance_wpu: 0,
            y_shift_wpu: 0,
            line_metrics: default_metrics_for(state, metrics),
            can_break_after: false,
            suppress_at_wrap: false,
            glyph: None,
            tab_meta: None,
            hyperlink_slot: None,
        }),
        Token::RawSingleByte(
            crate::codes::HYPH_SOFT | crate::codes::HYPH_SOFT_AT_END | crate::codes::HYPH_SOFT_RETURN,
        ) => {
            let lm = default_metrics_for(state, metrics);
            Some(PendingItem {
                token_index,
                kind: PendingKind::Gap,
                sub_wpu_width: 0,
                drawn_less_sub: 0,
                advance_wpu: 0,
                y_shift_wpu: 0,
                line_metrics: lm,
                can_break_after: true,
                suppress_at_wrap: false,
                glyph: None,
                tab_meta: None,
                hyperlink_slot: None,
            })
        }
        _ => tok
            .to_plain_text()
            .map(|ch| make_char_pending_item(token_index, ch, state, metrics, options, last_char)),
    }
}

/// Narrowest line that takes text. Beside a graphics box WP 8.1 fills a gap of 90 WPU, letter by
/// letter if need be, and leaves one of 85 empty.
const MIN_LINE_WPU: i32 = 90;

/// Width between the margins, never less than `MIN_LINE_WPU`.
fn max_sub_of(page_width_wpu: i32, left_wpu: i32, right_wpu: i32) -> i64 {
    i64::from((page_width_wpu - left_wpu - right_wpu).max(MIN_LINE_WPU)) * SUB_WPU_PER_WPU
}

/// Measure a tab again that did not fit on its line and now follows `current` on the next one.
#[allow(clippy::too_many_arguments)]
fn move_tab(
    item: &mut PendingItem,
    tok: &Token,
    current: &mut PendingLine,
    avail_sub: i64,
    line_left_wpu: i32,
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) {
    if item.kind != PendingKind::Tab {
        return;
    }
    let at = current.end_sub(None, avail_sub);
    let moved = make_token_pending_item(tok, item.token_index, at, line_left_wpu, state, metrics, options, None);
    if let Some(moved) = moved {
        *item = PendingItem { hyperlink_slot: item.hyperlink_slot, ..moved };
    }
}

/// Laid-out text of a header, footer, note or watermark.
#[derive(Default)]
struct SubdocumentText {
    lines: Vec<LayoutLine>,
    /// Lines and shades of its tables.
    rules: Vec<LayoutRule>,
    fills: Vec<LayoutRect>,
    end_y_wpu: i32,
}

#[allow(clippy::too_many_arguments)]
fn layout_subdocument_lines(
    doc: &Document,
    sub_tokens: &[Token],
    page_state: &LayoutState,
    initial_font_family: &str,
    initial_size_50pt: u32,
    displayed_page_num: u32,
    total_pages: usize,
    start_y_wpu: i32,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    uses_total_pages: &mut bool,
    note_num_override: Option<(crate::codes::NoteKind, u32, NoteNumbering)>,
) -> Vec<LayoutLine> {
    let mut lines = layout_subdocument(
        doc,
        sub_tokens,
        page_state,
        initial_font_family,
        initial_size_50pt,
        displayed_page_num,
        total_pages,
        start_y_wpu,
        metrics,
        options,
        uses_total_pages,
        note_num_override,
    )
    .lines;
    let footnote = matches!(note_num_override, Some((crate::codes::NoteKind::Footnote, ..)));
    // Line spacing below 1 from the style of footnotes takes nothing from the last line of one (WP's print of `c717`);
    // from a code in the text of the note it does (`4a1d`).
    let code = |t: &Token| if let Token::RawVariable(rv) = t { (rv.group, rv.subgroup) } else { (0, 0) };
    let text = sub_tokens.iter().skip_while(|t| code(t) != (0xDD, 0x0B));
    let in_text = text.map(code).any(|c| c == (0xD3, 0x01));
    if let Some(last) = lines.last_mut().filter(|_| footnote && !in_text) {
        let whole = last.glyphs.iter().map(|g| measure::line_metrics(metrics, &g.style).line_height_wpu).max();
        last.line_height_wpu = last.line_height_wpu.max(whole.unwrap_or(0));
    }
    lines
}

#[allow(clippy::too_many_arguments)]
fn layout_subdocument(
    doc: &Document,
    sub_tokens: &[Token],
    page_state: &LayoutState,
    initial_font_family: &str,
    initial_size_50pt: u32,
    displayed_page_num: u32,
    total_pages: usize,
    start_y_wpu: i32,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    uses_total_pages: &mut bool,
    note_num_override: Option<(crate::codes::NoteKind, u32, NoteNumbering)>,
) -> SubdocumentText {
    let default_page = crate::document::PageGeometry::default();
    let mut state = LayoutState {
        page_width_wpu: page_state.page_width_wpu,
        page_height_wpu: page_state.page_height_wpu,
        // WP 8.1 starts these texts with margins of 1 inch, whatever the document or its style sets.
        margin_left_wpu: default_page.margin_left.0 + page_state.bound[0],
        margin_right_wpu: default_page.margin_right.0 + page_state.bound[1],
        margin_top_wpu: page_state.margin_top_wpu,
        margin_bottom_wpu: page_state.margin_bottom_wpu,
        base_family: initial_font_family.into(),
        base_size_50pt: initial_size_50pt.max(50),
        justification: Justification::Left,
        line_spacing_fp16: 65_536,
        attr_counts: [0u16; 18],
        open_styles: Vec::new(),
        forced_page_at: None,
        header_distance_wpu: page_state.header_distance_wpu,
        footer_distance_wpu: page_state.footer_distance_wpu,
        headers_footers: [None; 4],
        header_tops: [None; 2],
        header_margins: None,
        page_number_pos: PageNumberPosition::None,
        page_number_size_50pt: initial_size_50pt.max(50),
        page_number_font_family: None,
        page_number_method: page_state.page_number_method,
        page_number_format: None,
        displayed_page_number: displayed_page_num,
        part_numbers: page_state.part_numbers,
        text_numbers: (displayed_page_num, page_state.part_numbers),
        active_columns: None,
        table_resume: None,
        parallel_resume: Vec::new(),
        text_color_rgb: [0, 0, 0],
        highlight_rgb: None,
        hides_highlight: options.hide_highlight,
        size_ratios: options.size_ratios,
        tab_set: None,
        decimal_align_char: '.',
        underlines: GapUnderline::default(),
        dot_leader_char: '.',
        dot_leader_spaces: 1,
        hyphenation_enabled: false,
        foreign_language: false,
        hzone_left_pct: 10,
        hzone_right_256: DEFAULT_HZONE_RIGHT_256,
        binding: page_state.binding,
        bound: page_state.bound,
        font_codes: 0,
        screen_faces: page_state.screen_faces.clone(),
        font_pid: page_state.font_pid,
        letter_word_spacing: (100, 100),
        fixed_line_wpu: 0,
        leading_wpu: 0,
        widow_orphan: false,
        center_current_page: false,
        center_pages: false,
        delayed_codes: Vec::new(),
        codes_came_due: false,
        para_format: ParagraphFormat::default(),
        border: None,
        open_border: None,
        note_column: page_state.note_column,
        indents: Indents::default(),
        in_block_protect: false,
        watermarks: [None; 2],
        text_shading_pct: 100,
        footnote_seq: 1,
        endnote_seq: 1,
        footnote_method: page_state.footnote_method,
        endnote_method: page_state.endnote_method,
        footnote_options: page_state.footnote_options,
        pending_endnotes: Vec::new(),
        footnote_carry: Vec::new(),
        active_hyperlink: None,
        outline: crate::outline::OutlineState::default(),
        counters: crate::outline::CounterState::new(),
        last_outline_marker: String::new(),
        table_cell: None,
        merge: MergeView::new(doc.wpd_prefix()),
        sheet: None,
        sheet_index: 0,
        column_border: None,
        line_numbers: Default::default(),
        drop_cap: None,
        page_border: None,
        cap_area: None,
        box_frame: None,
        beside_boxes: Rc::default(),
        region_top_wpu: 0,
        footer_origin_wpu: None,
        size_before_pair: None,
        is_web: false,
    };

    state.header_margins = page_state.header_margins;
    state.footer_origin_wpu = page_state.footer_origin_wpu.map(|_| start_y_wpu - state.margin_top_wpu);
    if let Some((x, width)) = state.note_column {
        state.margin_left_wpu = x;
        state.margin_right_wpu = state.page_width_wpu - x - width;
    }

    let mut y_top_wpu = start_y_wpu;
    let mut lines: Vec<LayoutLine> = Vec::new();
    let mut current = PendingLine::default();
    let mut cur_sub_wpu = 0i64;
    let (mut line_margin_left, mut line_margin_right) = state.line_margins();
    let mut line_just = state.justification;
    let mut line_spacing_fp16 = state.line_spacing_fp16;
    let mut last_char: Option<(char, FontStyle)> = None;
    let mut last_break_after: Option<usize> = None;
    let mut f1_skip_depth = 0usize;
    let mut skip_inline_number: Option<InlineNumberKind> = None;
    let mut dummy_cursor = None;
    let mut boxes = boxes::RegionBoxes::default();
    let mut art = SubdocumentText::default();
    let mut frames: Vec<para_border::Frame> = Vec::new();
    let mut table_tokens: Option<TokenBuffer> = None;
    let (mut table_end, mut cap_end) = (0, 0);

    let push_pending = |mut item: PendingItem,
                        tok: &Token,
                        current: &mut PendingLine,
                        cur_sub_wpu: &mut i64,
                        last_char: &mut Option<(char, FontStyle)>,
                        last_break_after: &mut Option<usize>,
                        lines: &mut Vec<LayoutLine>,
                        y_top_wpu: &mut i32,
                        line_margin_left: &mut i32,
                        line_margin_right: &mut i32,
                        line_just: &mut Justification,
                        line_spacing_fp16: &mut u32,
                        state: &mut LayoutState,
                        dummy_cursor: &mut Option<LayoutCursor>,
                        boxes: &mut boxes::RegionBoxes| {
        if item.is_room() {
            *last_char = None;
        } else if let Some((ch, ref st, _)) = item.glyph {
            *last_char = Some((ch, st.clone()));
        }
        if current.ignores(&item) {
            return;
        }
        let line_count = lines.len();
        let max_sub = (state.page_width_wpu - *line_margin_left - *line_margin_right).max(MIN_LINE_WPU) as i64
            * SUB_WPU_PER_WPU;
        let would_overflow = overflows(
            current.end_sub(Some(&item), max_sub),
            current.end_sub(None, max_sub),
            max_sub,
            *line_just,
            *last_break_after,
            &current,
            state.hzone_right_256,
            state.indents.on_line(state.line_margins().0 - *line_margin_left),
        );
        let tab_starts_line = tab_starts_line(&item, current, max_sub);
        if tab_starts_line {
            *last_break_after = Some(current.len() - 1);
        }
        let would_overflow = would_overflow || tab_starts_line;
        let ends_line = spaces_end_line(&item, current, max_sub, would_overflow, std::iter::empty(), (state, doc));
        if ends_line {
            *last_break_after = Some(current.len());
            current.push(item.clone());
        }
        if would_overflow && (ends_line || !item.suppress_at_wrap) && !current.is_empty() {
            state.indents.first_line = false;
            let fb = default_metrics_for(state, metrics);
            if let Some(break_after) = *last_break_after {
                let tail = current.split_off(break_after + 1);
                finalize_line_into(
                    lines,
                    y_top_wpu,
                    state.page_width_wpu,
                    std::mem::take(current),
                    0,
                    0,
                    *line_margin_left,
                    *line_margin_right,
                    *line_just,
                    *line_spacing_fp16,
                    LineBreakKind::SoftReturn,
                    fb,
                    None,
                    dummy_cursor,
                );
                (*line_margin_left, *line_margin_right) = boxes.line_margins(state, metrics, lines, y_top_wpu);
                *line_just = state.justification;
                *line_spacing_fp16 = state.line_spacing_fp16;
                *current = tail;
                *cur_sub_wpu = current.iter().map(|it| it.sub_wpu_width).sum();
                *last_break_after = current.iter().rposition(|it| it.can_break_after);
            } else {
                finalize_line_into(
                    lines,
                    y_top_wpu,
                    state.page_width_wpu,
                    std::mem::take(current),
                    0,
                    0,
                    *line_margin_left,
                    *line_margin_right,
                    *line_just,
                    *line_spacing_fp16,
                    LineBreakKind::SoftReturn,
                    fb,
                    None,
                    dummy_cursor,
                );
                *cur_sub_wpu = 0;
                *last_break_after = None;
                (*line_margin_left, *line_margin_right) = boxes.line_margins(state, metrics, lines, y_top_wpu);
                *line_just = state.justification;
                *line_spacing_fp16 = state.line_spacing_fp16;
            }
        }
        // A room beside a box that is narrower than the word cuts it, as on a page.
        while !boxes.is_empty() && lines.len() != line_count && !current.is_empty() {
            let max_sub = max_sub_of(state.page_width_wpu, *line_margin_left, *line_margin_right);
            if current.end_sub(None, max_sub) + item.sub_wpu_width <= max_sub {
                break;
            }
            let rest = current.split_off(items_that_fit(current, max_sub));
            finalize_line_into(
                lines,
                y_top_wpu,
                state.page_width_wpu,
                std::mem::take(current),
                0,
                0,
                *line_margin_left,
                *line_margin_right,
                *line_just,
                *line_spacing_fp16,
                LineBreakKind::SoftReturn,
                default_metrics_for(state, metrics),
                None,
                dummy_cursor,
            );
            (*line_margin_left, *line_margin_right) = boxes.line_margins(state, metrics, lines, y_top_wpu);
            *current = rest;
            *cur_sub_wpu = current.iter().map(|it| it.sub_wpu_width).sum();
            *last_break_after = None;
        }
        if ends_line {
            return;
        }
        if would_overflow {
            let max_sub = max_sub_of(state.page_width_wpu, *line_margin_left, *line_margin_right);
            move_tab(&mut item, tok, current, max_sub, *line_margin_left, state, metrics, options);
        }
        *cur_sub_wpu += item.sub_wpu_width;
        if item.can_break_after {
            *last_break_after = Some(current.len());
        }
        current.push(item);
    };

    for (tok_index, tok) in sub_tokens.iter().map(page_end::wake).enumerate() {
        if tok_index < table_end.max(cap_end) {
            continue;
        }
        if let Token::RawFixed { code: 0xF1, payload } = tok {
            if let Some(&sub) = payload.first() {
                if sub == 0x00 {
                    f1_skip_depth = f1_skip_depth.saturating_add(1);
                } else if sub == 0x01 {
                    f1_skip_depth = f1_skip_depth.saturating_sub(1);
                }
            }
            continue;
        }
        if f1_skip_depth > 0 {
            continue;
        }

        match state.merge.show(tok) {
            MergeShown::NotMerge => {}
            MergeShown::Nothing => continue,
            MergeShown::Text(text) => {
                for ch in text.chars() {
                    push_pending(
                        make_merge_pending_item(tok_index, ch, &state, metrics, options),
                        tok,
                        &mut current,
                        &mut cur_sub_wpu,
                        &mut last_char,
                        &mut last_break_after,
                        &mut lines,
                        &mut y_top_wpu,
                        &mut line_margin_left,
                        &mut line_margin_right,
                        &mut line_just,
                        &mut line_spacing_fp16,
                        &mut state,
                        &mut dummy_cursor,
                &mut boxes,
            );
                }
                continue;
            }
        }

        if let Token::RawVariable(raw) = tok {
            if raw.is_table_def_on() {
                let fb = default_metrics_for(&state, metrics);
                if !current.is_empty() {
                    finalize_line_into(
                        &mut lines,
                        &mut y_top_wpu,
                        state.page_width_wpu,
                        std::mem::take(&mut current),
                        0,
                        0,
                        line_margin_left,
                        line_margin_right,
                        line_just,
                        line_spacing_fp16,
                        LineBreakKind::HardReturn,
                        fb,
                        None,
                        &mut dummy_cursor,
                    );
                    (cur_sub_wpu, last_char, last_break_after) = (0, None, None);
                }
                state.leave_frame_for_table(&mut y_top_wpu, &mut frames, &lines);
                let tokens = &*table_tokens.get_or_insert_with(|| TokenBuffer::from_vec(sub_tokens.to_vec()));
                let width = state.page_width_wpu - state.margin_left_wpu - state.margin_right_wpu;
                let table = parse_table_at(doc, tokens, tok_index, width.max(120)).into();
                let notes = BlockNotes::none(doc, &state, metrics, options);
                let out = layout_table_on_page(
                    doc, tokens, &table, None, y_top_wpu, None, &state, metrics, options, None, 1, &notes,
                );
                lines.extend(out.lines);
                art.rules.extend(out.rules);
                art.fills.extend(out.fills);
                y_top_wpu = out.end_y_wpu;
                table_end = table.end_tok.max(tok_index + 1);
                state.apply_table_codes(doc, tokens, tok_index..table_end.min(tokens.len()));
                continue;
            }
            if let Some(g) = boxes::Graphics::read(raw, doc) {
                let at = boxes::Place {
                    doc,
                    state: &state,
                    metrics,
                    options,
                    // Text here has token index 0, so this one finds the place in the line.
                    token: tok_index + 1,
                    paragraph_top: boxes::paragraph_top(&lines, y_top_wpu),
                    page: (state.margin_top_wpu, state.page_height_wpu - state.margin_bottom_wpu),
                    depth: 2,
                    room: None,
                };
                if let Some(item) = boxes.add(&g, &at, &lines, current.is_empty(), y_top_wpu) {
                    cur_sub_wpu += item.sub_wpu_width;
                    current.push(item);
                }
                // Text before the code on its line, such as the number of a note, moves beside the box.
                if !boxes.is_empty() {
                    (line_margin_left, line_margin_right) = boxes.line_margins(&state, metrics, &lines, &mut y_top_wpu);
                }
                continue;
            }
            if let Some(off_kind) = raw.inline_number_off() {
                if skip_inline_number == Some(off_kind) {
                    skip_inline_number = None;
                }
                continue;
            }
            if skip_inline_number == Some(InlineNumberKind::FormattedPage) {
                continue; // the page number is a code of its own in the cached text
            }
            if let Some(on_kind) = raw.inline_number_on() {
                // Guard against unclosed previous tag by overriding cleanly.
                if current.is_empty() {
                    state.enter_frame(&mut y_top_wpu, &mut frames);
                }
                let expanded = match on_kind {
                    InlineNumberKind::PageNumber => {
                        state.page_number_method.format_number(displayed_page_num)
                    }
                    InlineNumberKind::Part(part) => page_state.part_numbers.text(part),
                    InlineNumberKind::FormattedPage => {
                        page_state.formatted_page_number(displayed_page_num, total_pages, uses_total_pages)
                    }
                    InlineNumberKind::TotalPages => {
                        *uses_total_pages = true;
                        page_state.part_numbers.total_pages_text(total_pages)
                    }
                    InlineNumberKind::FootnoteNumber => match note_num_override {
                        Some((crate::codes::NoteKind::Footnote, n, m)) => m.format_number(n),
                        _ => "1".to_string(),
                    },
                    InlineNumberKind::EndnoteNumber => match note_num_override {
                        Some((crate::codes::NoteKind::Endnote, n, m)) => m.format_number(n),
                        _ => "1".to_string(),
                    },
                };
                for ch in expanded.chars() {
                    let it = make_char_pending_item(
                        tok_index,
                        ch,
                        &state,
                        metrics,
                        options,
                        last_char.as_ref(),
                    );
                    push_pending(
                        it,
                        tok,
                        &mut current,
                        &mut cur_sub_wpu,
                        &mut last_char,
                        &mut last_break_after,
                        &mut lines,
                        &mut y_top_wpu,
                        &mut line_margin_left,
                        &mut line_margin_right,
                        &mut line_just,
                        &mut line_spacing_fp16,
                        &mut state,
                        &mut dummy_cursor,
                &mut boxes,
            );
                }
                skip_inline_number = Some(on_kind);
                continue;
            }
        }

        let is_brk = matches!(tok, Token::HardReturn | Token::HardPage)
            || matches!(tok, Token::RawVariable(r) if r.is_hard_eol() || r.is_hard_page() || r.is_hard_eol_soft_page());
        // WP notes in an endnote where it began a new page; that is no line of its own.
        if current.is_empty() && matches!(tok, Token::RawVariable(rv) if (rv.group, rv.subgroup) == (0xD0, 0x1C)) {
            continue;
        }
        if is_brk {
            // Unclosed inline number tag ends cleanly at line break.
            skip_inline_number = None;
            if current.is_empty() {
                state.enter_frame(&mut y_top_wpu, &mut frames);
            }
            let fb = default_metrics_for(&state, metrics);
            finalize_line_into(
                &mut lines,
                &mut y_top_wpu,
                state.page_width_wpu,
                std::mem::take(&mut current),
                0,
                0,
                line_margin_left,
                line_margin_right,
                line_just,
                line_spacing_fp16,
                LineBreakKind::HardReturn,
                fb,
                None,
                &mut dummy_cursor,
            );
            y_top_wpu += state.space_below_paragraph(&lines);
            cur_sub_wpu = 0;
            last_char = None;
            last_break_after = None;
            state.start_paragraph();
            (line_margin_left, line_margin_right) = boxes.line_margins(&state, metrics, &lines, &mut y_top_wpu);
            line_just = state.justification;
            line_spacing_fp16 = state.line_spacing_fp16;
            continue;
        }

        if skip_inline_number.is_some() {
            continue;
        }

        if let Token::RawVariable(rv) = tok {
            if let Some(new_j) = rv.justification_code().and_then(Justification::from_wpd_code) {
                if new_j != state.justification && !current.is_empty() {
                    let fb = default_metrics_for(&state, metrics);
                    finalize_line_into(
                        &mut lines,
                        &mut y_top_wpu,
                        state.page_width_wpu,
                        std::mem::take(&mut current),
                        0,
                        0,
                        line_margin_left,
                        line_margin_right,
                        line_just,
                        line_spacing_fp16,
                        LineBreakKind::HardReturn,
                        fb,
                        None,
                        &mut dummy_cursor,
                    );
                    cur_sub_wpu = 0;
                    last_char = None;
                    last_break_after = None;
                    (line_margin_left, line_margin_right) = boxes.line_margins(&state, metrics, &lines, &mut y_top_wpu);
                    line_spacing_fp16 = state.line_spacing_fp16;
                }
            }
        }

        let advance = match tok {
            Token::RawVariable(rv) => rv.advance_spec(),
            _ => None,
        };
        if let Some((kind, amount)) = advance {
            let fb = default_metrics_for(&state, metrics);
            let max_sub = max_sub_of(state.page_width_wpu, line_margin_left, line_margin_right);
            if let Some(gap) = advance::gap_to_side(kind, amount, tok_index, &mut current, max_sub, line_margin_left, state.page_width_wpu, fb) {
                cur_sub_wpu += gap.sub_wpu_width;
                current.push(gap);
                continue;
            }
            let end_sub = current.end_sub(None, max_sub);
            if !current.is_empty() {
                let row = std::mem::take(&mut current);
                finalize_line_into(
                    &mut lines,
                    &mut y_top_wpu,
                    state.page_width_wpu,
                    row,
                    0,
                    0,
                    line_margin_left,
                    line_margin_right,
                    line_just,
                    line_spacing_fp16,
                    LineBreakKind::SoftReturn,
                    fb,
                    None,
                    &mut dummy_cursor,
                );
                y_top_wpu = lines.last().map_or(y_top_wpu, |l| l.y_top_wpu);
                (last_char, last_break_after) = (None, None);
                current.push(advance::gap(tok_index, end_sub, fb));
            }
            cur_sub_wpu = end_sub;
            let area = (start_y_wpu, start_y_wpu + state.page_height_wpu);
            // A header counts from the top of the page. A footer or a note stands as if it began at the top margin.
            let at_foot = page_state.footer_origin_wpu.is_some() || note_num_override.is_some();
            let origin = if at_foot { state.margin_top_wpu - start_y_wpu } else { 0 };
            let foot = state.page_height_wpu - state.margin_bottom_wpu - origin;
            y_top_wpu = advance::vertical(kind, amount, y_top_wpu, area, foot, origin);
            continue;
        }
        let spacing_before = state.line_spacing_fp16;
        if state.apply_inline_formatting_token(tok, doc) {
            if state.line_spacing_fp16 != spacing_before && note_num_override.is_none() {
                // A new line spacing holds for the whole line that the code stands in, but not in a note.
                line_spacing_fp16 = state.line_spacing_fp16;
            }
            if current.is_empty() {
                state.before_line();
                line_just = state.justification;
                (line_margin_left, line_margin_right) = boxes.line_margins(&state, metrics, &lines, &mut y_top_wpu);
                if boxes.is_empty() && state.indents.back_to.is_some() {
                    (line_margin_left, line_margin_right) = state.line_start_margins();
                }
                line_spacing_fp16 = state.line_spacing_fp16;
            }
            continue;
        }

        if matches!(tok, Token::RawSingleByte(0xBC | 0x8C | 0x88)) {
            continue;
        }

        if indent::is_ignored(tok, &mut current, (line_margin_left, line_margin_right), &state, metrics, options) {
            continue;
        }
        if let Token::RawVariable(rv) = tok {
            let margins = indent::LineMargins { left: &mut line_margin_left, right: &mut line_margin_right };
            if indent::apply(rv, 0, &mut current, margins, &mut state, metrics, options) {
                cur_sub_wpu = current.iter().map(|it| it.sub_wpu_width).sum();
                last_break_after = current.iter().rposition(|it| it.can_break_after);
                continue;
            }
        }

        if current.is_empty() && takes_room(tok) {
            state.enter_frame(&mut y_top_wpu, &mut frames);
        }
        if let Some(cap) = drop_cap::due(&mut state, &current, tok) {
            let tokens = &*table_tokens.get_or_insert_with(|| TokenBuffer::from_vec(sub_tokens.to_vec()));
            let place = (line_margin_left + div_round_i64(cur_sub_wpu, SUB_WPU_PER_WPU) as i32, y_top_wpu);
            let room = drop_cap::place(&cap, doc, tokens, tok_index, place, lines.len(), &state, metrics, options);
            if let Some(room) = room {
                y_top_wpu += room.text_down_wpu;
                state.cap_area = Some(room.area);
                boxes.add_cap(room.cap, room.area);
                for gap in room.gaps {
                    cur_sub_wpu += gap.sub_wpu_width;
                    current.push(gap);
                }
                cap_end = room.next;
                continue;
            }
        }
        let eff_max_sub = (state.page_width_wpu - line_margin_left - line_margin_right).max(MIN_LINE_WPU)
            as i64
            * SUB_WPU_PER_WPU;
        let eff_cur_sub = current.end_sub(None, eff_max_sub);
        let struck = match tok {
            Token::RawVariable(rv) => rv.overstrike_parts().filter(|c| !c.is_empty()),
            _ => None,
        };
        let items = struck.as_deref().map(|chars| overstrike_items(tok_index, chars, &state, metrics, options));
        for item in items.into_iter().flatten() {
            push_pending(
                item,
                tok,
                &mut current,
                &mut cur_sub_wpu,
                &mut last_char,
                &mut last_break_after,
                &mut lines,
                &mut y_top_wpu,
                &mut line_margin_left,
                &mut line_margin_right,
                &mut line_just,
                &mut line_spacing_fp16,
                &mut state,
                &mut dummy_cursor,
                &mut boxes,
            );
        }
        if struck.is_some() {
            continue;
        }
        if let Some(mut it) = make_token_pending_item(
            tok,
            tok_index,
            eff_cur_sub,
            line_margin_left,
            &state,
            metrics,
            options,
            last_char.as_ref(),
        ) {
            // In a header or footer a Flush Right with only a hard return after it has the
            // height of the font in force, so a font size code in front of it raises the line.
            if let Some(meta) = it.tab_meta.as_mut().filter(|m| m.target == TabTarget::MarginRight) {
                meta.high_at_line_end = note_num_override.is_none();
            }
            push_pending(
                it,
                tok,
                &mut current,
                &mut cur_sub_wpu,
                &mut last_char,
                &mut last_break_after,
                &mut lines,
                &mut y_top_wpu,
                &mut line_margin_left,
                &mut line_margin_right,
                &mut line_just,
                &mut line_spacing_fp16,
                &mut state,
                &mut dummy_cursor,
                &mut boxes,
            );
        }
    }

    // Text that ends with a hard return or a table has an empty line below it.
    let open_line = table_end == sub_tokens.len()
        || lines.last().is_some_and(|line| line.ended_by == LineBreakKind::HardReturn);
    if !current.is_empty() || lines.is_empty() || open_line {
        if current.is_empty() {
            state.enter_frame(&mut y_top_wpu, &mut frames);
        }
        let fb = default_metrics_for(&state, metrics);
        finalize_line_into(
            &mut lines,
            &mut y_top_wpu,
            state.page_width_wpu,
            current,
            0,
            0,
            line_margin_left,
            line_margin_right,
            line_just,
            line_spacing_fp16,
            LineBreakKind::EndOfDocument,
            fb,
            None,
            &mut dummy_cursor,
        );
    }

    drop_cap::finish(boxes.take_caps(), &mut lines, &mut art.fills, &mut art.rules);
    boxes.finish(&mut lines);
    on_page::number(&mut lines, sub_tokens);
    let lines_end = lines.last().map_or(start_y_wpu, |l| l.y_top_wpu + l.line_height_wpu);
    let mut end_y_wpu = if table_end > 0 { y_top_wpu.max(lines_end) } else { lines_end };
    state.leave_frame(&mut end_y_wpu, &mut frames, &lines);
    para_border::draw_in_lines(frames, &mut lines);
    SubdocumentText { lines, end_y_wpu, ..art }
}

fn shift_lines_y(lines: &mut [LayoutLine], dy_wpu: i32) {
    if dy_wpu == 0 {
        return;
    }
    for line in lines {
        line.y_top_wpu += dy_wpu;
        line.baseline_y_wpu += dy_wpu;
        shift_boxes(line, 0, dy_wpu);
        for g in &mut line.glyphs {
            g.baseline_y_wpu += dy_wpu;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_page_number_line(
    state: &LayoutState,
    effective_pos: PageNumberPosition,
    initial_font_family: &str,
    displayed_page_num: u32,
    total_pages: usize,
    y_top_wpu: i32,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    uses_total_pages: &mut bool,
) -> LayoutLine {
    let expanded = state.formatted_page_number(displayed_page_num, total_pages, uses_total_pages);
    let pn_family = state
        .page_number_font_family
        .as_deref()
        .unwrap_or(initial_font_family);
    let pn_state = LayoutState {
        page_width_wpu: state.page_width_wpu,
        page_height_wpu: state.page_height_wpu,
        margin_left_wpu: state.margin_left_wpu,
        margin_right_wpu: state.margin_right_wpu,
        margin_top_wpu: state.margin_top_wpu,
        margin_bottom_wpu: state.margin_bottom_wpu,
        base_family: pn_family.into(),
        base_size_50pt: state.page_number_size_50pt.max(50),
        justification: match effective_pos {
            PageNumberPosition::TopLeft | PageNumberPosition::BottomLeft => Justification::Left,
            PageNumberPosition::TopCenter | PageNumberPosition::BottomCenter => {
                Justification::Center
            }
            PageNumberPosition::TopRight | PageNumberPosition::BottomRight => Justification::Right,
            PageNumberPosition::AlternatingTop | PageNumberPosition::AlternatingBottom => {
                if displayed_page_num % 2 == 1 {
                    Justification::Right
                } else {
                    Justification::Left
                }
            }
            PageNumberPosition::None => Justification::Left,
        },
        line_spacing_fp16: 65_536,
        attr_counts: [0u16; 18],
        open_styles: Vec::new(),
        forced_page_at: None,
        header_distance_wpu: state.header_distance_wpu,
        footer_distance_wpu: state.footer_distance_wpu,
        headers_footers: [None; 4],
        header_tops: [None; 2],
        header_margins: None,
        page_number_pos: effective_pos,
        page_number_size_50pt: state.page_number_size_50pt.max(50),
        page_number_font_family: None,
        page_number_method: state.page_number_method,
        page_number_format: None,
        displayed_page_number: displayed_page_num,
        part_numbers: state.part_numbers,
        text_numbers: (displayed_page_num, state.part_numbers),
        active_columns: None,
        table_resume: None,
        parallel_resume: Vec::new(),
        text_color_rgb: [0, 0, 0],
        highlight_rgb: None,
        hides_highlight: options.hide_highlight,
        size_ratios: options.size_ratios,
        tab_set: None,
        decimal_align_char: '.',
        underlines: GapUnderline::default(),
        dot_leader_char: '.',
        dot_leader_spaces: 1,
        hyphenation_enabled: false,
        foreign_language: false,
        hzone_left_pct: 10,
        hzone_right_256: DEFAULT_HZONE_RIGHT_256,
        binding: (0, 0),
        bound: [0; 4],
        font_codes: 0,
        screen_faces: Arc::default(),
        font_pid: 0,
        letter_word_spacing: (100, 100),
        fixed_line_wpu: 0,
        leading_wpu: 0,
        widow_orphan: false,
        center_current_page: false,
        center_pages: false,
        delayed_codes: Vec::new(),
        codes_came_due: false,
        para_format: ParagraphFormat::default(),
        border: None,
        open_border: None,
        note_column: None,
        indents: Indents::default(),
        in_block_protect: false,
        watermarks: [None; 2],
        text_shading_pct: 100,
        footnote_seq: 1,
        endnote_seq: 1,
        footnote_method: NoteNumbering::default(),
        endnote_method: NoteNumbering::default(),
        footnote_options: crate::codes::FootnoteOptions::default(),
        pending_endnotes: Vec::new(),
        footnote_carry: Vec::new(),
        active_hyperlink: None,
        outline: crate::outline::OutlineState::default(),
        counters: crate::outline::CounterState::new(),
        last_outline_marker: String::new(),
        table_cell: None,
        merge: MergeView::default(),
        sheet: None,
        sheet_index: 0,
        column_border: None,
        line_numbers: Default::default(),
        drop_cap: None,
        page_border: None,
        cap_area: None,
        box_frame: None,
        beside_boxes: Rc::default(),
        region_top_wpu: 0,
        footer_origin_wpu: None,
        size_before_pair: None,
        is_web: false,
    };

    let mut items = Vec::with_capacity(expanded.len());
    let mut last_char: Option<(char, FontStyle)> = None;
    for ch in expanded.chars() {
        let it = make_char_pending_item(0, ch, &pn_state, metrics, options, last_char.as_ref());
        if let Some((c, ref st, _)) = it.glyph {
            last_char = Some((c, st.clone()));
        }
        items.push(it);
    }
    let fb = default_metrics_for(&pn_state, metrics);
    let mut y = y_top_wpu;
    let mut lines = Vec::with_capacity(1);
    let mut dummy_cursor = None;
    finalize_line_into(
        &mut lines,
        &mut y,
        pn_state.page_width_wpu,
        items.into(),
        0,
        0,
        pn_state.margin_left_wpu,
        pn_state.margin_right_wpu,
        pn_state.justification,
        65_536,
        LineBreakKind::EndOfDocument,
        fb,
        None,
        &mut dummy_cursor,
    );
    lines.pop().expect("page number line")
}

struct PageChrome {
    body_top_wpu: i32,
    body_bottom_wpu: i32,
    header_separator_y_wpu: Option<i32>,
    footer_separator_y_wpu: Option<i32>,
    header_lines: Vec<LayoutLine>,
    footer_lines: Vec<LayoutLine>,
    /// Lines and shades of tables in headers and footers.
    rules: Vec<LayoutRule>,
    fills: Vec<LayoutRect>,
    page_number_line: Option<LayoutLine>,
    watermark: WatermarkText,
}

#[allow(clippy::too_many_arguments)]
fn compute_page_chrome(
    doc: &Document,
    state: &LayoutState,
    suppress_mask: u8,
    initial_font_family: &str,
    initial_size_50pt: u32,
    total_pages: usize,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    uses_total_pages: &mut bool,
    scratch: &LayoutScratch,
) -> PageChrome {
    let disp_num = state.displayed_page_number;
    // A page of the Web has no headers, footers, page numbers and watermarks.
    let suppress_mask = if state.is_web { !SUPPRESS_PRINT_BOTTOM_CENTER } else { suppress_mask };
    let mut body_top_wpu = state.margin_top_wpu;
    let mut body_bottom_wpu = state.page_height_wpu - state.margin_bottom_wpu;
    let mut header_separator_y_wpu = None;
    let mut footer_separator_y_wpu = None;

    // Active footers (Footer A, Footer B), measured from y=0 and shifted flush above bottom margin, each by itself.
    let mut footer_lines = Vec::new();
    let (mut footer_rules, mut footer_fills) = (Vec::new(), Vec::new());
    let mut ftr_h = 0i32;
    let in_footer = LayoutState { footer_origin_wpu: Some(0), ..state.clone() };
    for kind in [HeaderFooterKind::FooterA, HeaderFooterKind::FooterB] {
        if (suppress_mask & kind.suppress_bit()) != 0 {
            continue;
        }
        if let Some((occ, pid)) = state.headers_footers[hf_slot(kind)] {
            if occ.matches_page(disp_num) {
                if let Some(sub_toks) = doc.subdocument_tokens(pid) {
                    let mut footer = layout_subdocument(
                        doc,
                        &sub_toks,
                        &in_footer,
                        initial_font_family,
                        initial_size_50pt,
                        disp_num,
                        total_pages,
                        0,
                        metrics,
                        options,
                        uses_total_pages,
                        None,
                    );
                    ftr_h = ftr_h.max(footer.end_y_wpu);
                    // From the foot, so far.
                    shift_lines_y(&mut footer.lines, -footer.end_y_wpu);
                    shift_rects_rules(&mut footer.fills, &mut footer.rules, 0, -footer.end_y_wpu);
                    on_page::belong_to(&mut footer.lines, pid);
                    footer_lines.append(&mut footer.lines);
                    footer_rules.append(&mut footer.rules);
                    footer_fills.append(&mut footer.fills);
                }
            }
        }
    }

    // Active headers (Header A, Header B). Both begin at the top margin: WP prints them over each other.
    let mut header_lines = Vec::new();
    let (mut rules, mut fills) = (Vec::new(), Vec::new());
    // Graphics as high as the page end in front of the footers.
    let foot_of_header = if footer_lines.is_empty() { state.margin_bottom_wpu } else { state.margin_bottom_wpu + ftr_h + state.footer_distance_wpu };
    let mut hdr_y = state.margin_top_wpu;
    for kind in [HeaderFooterKind::HeaderA, HeaderFooterKind::HeaderB] {
        if (suppress_mask & kind.suppress_bit()) != 0 {
            continue;
        }
        if let Some((occ, pid)) = state.headers_footers[hf_slot(kind)] {
            if occ.matches_page(disp_num) {
                if let Some(sub_toks) = doc.subdocument_tokens(pid) {
                    let set_at = state.header_tops.get(hf_slot(kind)).copied().flatten().unwrap_or(state.margin_top_wpu);
                    let in_header = LayoutState { margin_bottom_wpu: foot_of_header, header_margins: Some((set_at, state.margin_top_wpu)), ..state.clone() };
                    let mut header = layout_subdocument(
                        doc,
                        &sub_toks,
                        &in_header,
                        initial_font_family,
                        initial_size_50pt,
                        disp_num,
                        total_pages,
                        state.margin_top_wpu,
                        metrics,
                        options,
                        uses_total_pages,
                        None,
                    );
                    if let Some(first) = header.lines.first().filter(|_| doc.baseline_placement()) {
                        let up = state.margin_top_wpu - first.baseline_y_wpu;
                        shift_lines_y(&mut header.lines, up);
                        shift_rects_rules(&mut header.fills, &mut header.rules, 0, up);
                    }
                    hdr_y = hdr_y.max(header.end_y_wpu);
                    on_page::belong_to(&mut header.lines, pid);
                    header_lines.append(&mut header.lines);
                    rules.append(&mut header.rules);
                    fills.append(&mut header.fills);
                }
            }
        }
    }
    if !header_lines.is_empty() {
        let sep_y = hdr_y + state.header_distance_wpu;
        header_separator_y_wpu = Some(sep_y);
        body_top_wpu = body_top_wpu.max(sep_y);
    }

    // Effective page number position (0x02 overrides to BottomCenter; 0x01 hides and reclaims space).
    let effective_pn_pos = if (suppress_mask & SUPPRESS_PRINT_BOTTOM_CENTER) != 0 {
        PageNumberPosition::BottomCenter
    } else if (suppress_mask & SUPPRESS_PAGE_NUMBER) != 0 {
        PageNumberPosition::None
    } else {
        state.page_number_pos
    };

    let mut page_number_line = None;
    if effective_pn_pos != PageNumberPosition::None {
        let pn_y = if effective_pn_pos.is_top() {
            state.margin_top_wpu
        } else {
            0
        };
        let mut pn_line = build_page_number_line(
            state,
            effective_pn_pos,
            initial_font_family,
            disp_num,
            total_pages,
            pn_y,
            metrics,
            options,
            uses_total_pages,
        );
        let pn_lh = pn_line.line_height_wpu;
        if effective_pn_pos.is_top() {
            body_top_wpu = body_top_wpu.max(pn_y + pn_lh + DEFAULT_HEADER_FOOTER_DISTANCE_WPU);
        } else {
            let target_y = state.page_height_wpu - state.margin_bottom_wpu - pn_lh;
            let dy = target_y - pn_line.y_top_wpu;
            shift_lines_y(std::slice::from_mut(&mut pn_line), dy);
            body_bottom_wpu =
                body_bottom_wpu.min(target_y - DEFAULT_HEADER_FOOTER_DISTANCE_WPU);
        }
        page_number_line = Some(pn_line);
    }

    if !footer_lines.is_empty() {
        let foot = state.page_height_wpu - state.margin_bottom_wpu;
        let footer_top_y = foot - ftr_h;
        shift_lines_y(&mut footer_lines, foot);
        shift_rects_rules(&mut footer_fills, &mut footer_rules, 0, foot);
        rules.append(&mut footer_rules);
        fills.append(&mut footer_fills);
        let sep_y = footer_top_y - state.footer_distance_wpu;
        footer_separator_y_wpu = Some(sep_y);
        body_bottom_wpu = body_bottom_wpu.min(sep_y);
    }

    // Active watermarks (Watermark A, Watermark B). They start at the top margin and are black, like
    // any text, unless codes in them say otherwise; WP 8.1 puts a shade and Center Page into new ones.
    let watermark_pids: Vec<u16> =
        [crate::codes::WatermarkKind::WatermarkA, crate::codes::WatermarkKind::WatermarkB]
            .into_iter()
            .filter(|kind| (suppress_mask & kind.suppress_bit()) == 0)
            .filter_map(|kind| state.watermarks[wmk_slot(kind)])
            .filter(|(occ, _)| occ.matches_page(disp_num))
            .map(|(_, pid)| pid)
            .collect();
    let lay_watermarks = |uses_total_pages: &mut bool| {
        let mut lines = Vec::new();
        for sub_toks in watermark_pids.iter().filter_map(|&pid| doc.subdocument_tokens(pid)) {
            let mut wlines = layout_subdocument_lines(
                doc,
                &sub_toks,
                state,
                initial_font_family,
                initial_size_50pt,
                disp_num,
                total_pages,
                0,
                metrics,
                options,
                uses_total_pages,
                None,
            );
            shift_lines_y(&mut wlines, state.margin_top_wpu);
            let centered = sub_toks.iter().fold(false, |on, t| match t {
                Token::RawVariable(rv) => rv.center_page_mode().map_or(on, |m| {
                    use crate::codes::CenterPageMode::{CurrentOn, PagesOn};
                    matches!(m, CurrentOn | PagesOn)
                }),
                _ => on,
            });
            if centered {
                let boxes = wlines.iter().flat_map(|l| &l.boxes).map(|b| b.y_wpu + b.height_wpu);
                let text = wlines.iter().map(|l| l.y_top_wpu + l.line_height_wpu);
                let foot = text.chain(boxes).max().unwrap_or(0);
                let dy = (state.page_height_wpu - state.margin_bottom_wpu - foot).max(0) / 2;
                shift_lines_y(&mut wlines, dy);
                let page_boxes = wlines.iter_mut().flat_map(|l| &mut l.boxes);
                page_boxes.filter(|b| b.anchor == crate::codes::BoxAnchor::Page).for_each(|b| b.shift(0, dy));
            }
            lines.append(&mut wlines);
        }
        lines
    };
    let watermark =
        scratch.watermark(doc, state, &watermark_pids, total_pages, uses_total_pages, lay_watermarks);

    PageChrome {
        rules,
        fills,
        body_top_wpu,
        body_bottom_wpu,
        header_separator_y_wpu,
        footer_separator_y_wpu,
        header_lines,
        footer_lines,
        page_number_line,
        watermark,
    }
}

struct ParsedCell {
    /// The Row or Cell code of the cell.
    code_tok: usize,
    start_tok: usize,
    end_tok: usize,
    col_idx: usize,
    col_span: usize,
    row_span: usize,
    covered_from_above: bool,
}

struct ParsedRow {
    cells: Vec<ParsedCell>,
    hard_page_before: bool,
    format: RowFormat,
}

struct ParsedTable {
    look: TableLook,
    columns: Vec<ColumnFormat>,
    rows: Vec<ParsedRow>,
    /// First and last row of each Block Protect in the table.
    protected: Vec<(usize, usize)>,
    /// First code after the table definition.
    rows_tok: usize,
    end_tok: usize,
}

fn parse_table_at(
    doc: &Document,
    tokens: &TokenBuffer,
    start_idx: usize,
    default_content_w: i32,
) -> ParsedTable {
    let mut i = start_idx;
    let mut columns: Vec<ColumnFormat> = Vec::new();
    let mut look = TableLook::default();
    let mut undo = UndoText::default();
    if let Some(Token::RawVariable(r)) = tokens.get(i) {
        if r.is_table_def_on() {
            look = TableLook::parse(r, doc.wpd_prefix());
            i += 1;
            while i < tokens.len() {
                if undo.hides(&tokens[i]) {
                    i += 1;
                    continue;
                }
                match &tokens[i] {
                    Token::RawVariable(rv) if rv.is_table_col_def() => {
                        columns.extend(ColumnFormat::parse(rv));
                        i += 1;
                    }
                    Token::RawVariable(rv) if rv.is_table_def_off() => {
                        i += 1;
                        break;
                    }
                    Token::RawVariable(rv) if rv.is_table_row() || rv.is_table_off() => {
                        break;
                    }
                    _ => {
                        // Guard against malformed corpus headers missing 0xD4 0x2B.
                        if tokens[i].to_plain_text().is_some() {
                            break;
                        }
                        i += 1;
                    }
                }
            }
        }
    }
    let rows_tok = i;

    let mut rows: Vec<ParsedRow> = Vec::new();
    let mut open = false;
    let mut depth = 1usize;
    let mut end_tok = tokens.len();
    let close = |rows: &mut Vec<ParsedRow>, open: &mut bool, end: usize| {
        if std::mem::take(open) {
            if let Some(c) = rows.last_mut().and_then(|r| r.cells.last_mut()) {
                c.end_tok = end;
            }
        }
    };

    while i < tokens.len() {
        let rv = match &tokens[i] {
            tok if undo.hides(tok) => {
                i += 1;
                continue;
            }
            Token::RawVariable(rv) => rv,
            _ => {
                i += 1;
                continue;
            }
        };
        if rv.is_table_def_on() {
            depth += 1;
        } else if rv.is_table_off() {
            depth -= 1;
            if depth == 0 {
                close(&mut rows, &mut open, i);
                end_tok = i + 1;
                break;
            }
        } else if depth == 1 && (rv.is_table_row() || rv.is_table_cell()) {
            close(&mut rows, &mut open, i);
            if rv.is_table_row() || rows.is_empty() {
                rows.push(ParsedRow {
                    cells: Vec::new(),
                    hard_page_before: rv.is_table_row_hard_page(),
                    format: crate::native_table::row_format(rv),
                });
            }
            let span = rv.table_cell_meta().span;
            if let Some(row) = rows.last_mut() {
                row.cells.push(ParsedCell {
                    code_tok: i,
                    start_tok: i + 1,
                    end_tok: tokens.len(),
                    col_idx: row.cells.last().map_or(0, |c| c.col_idx + c.col_span),
                    col_span: span.col_span.max(1) as usize,
                    row_span: span.row_span.max(1) as usize,
                    covered_from_above: span.covered_from_above,
                });
                open = true;
            }
        }
        i += 1;
    }

    let max_cols = rows
        .iter()
        .flat_map(|r| r.cells.last().map(|c| c.col_idx + c.col_span))
        .max()
        .unwrap_or(1)
        .max(1);
    if columns.is_empty() {
        let width = (default_content_w / max_cols as i32).clamp(MIN_COLUMN_WPU, i32::from(u16::MAX));
        columns.resize(max_cols, ColumnFormat { width_wpu: width as u16, ..ColumnFormat::default() });
    } else if columns.len() < max_cols {
        let last = columns[columns.len() - 1].clone();
        columns.resize(max_cols, last);
    }
    let protected = protected_rows(tokens, &rows, rows_tok, end_tok);
    ParsedTable { look, columns, rows, protected, rows_tok, end_tok }
}

/// Rows that Block Protect codes in a table keep together. One without end goes to the last row.
fn protected_rows(tokens: &TokenBuffer, rows: &[ParsedRow], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut open = None;
    let row_of = |tok: usize| {
        rows.partition_point(|r| r.cells.first().is_some_and(|c| c.start_tok <= tok)).saturating_sub(1)
    };
    for (i, tok) in tokens.iter_range(from..to.min(tokens.len())).enumerate() {
        match (tok, open) {
            (Token::RawVariable(rv), None) if rv.block_protect() == Some(true) => open = Some(row_of(from + i)),
            (Token::RawVariable(rv), Some(first)) if rv.block_protect() == Some(false) => {
                found.push((first, row_of(from + i)));
                open = None;
            }
            _ => {}
        }
    }
    found.extend(open.map(|first| (first, rows.len().saturating_sub(1))));
    found
}

/// Left edge of every column and the right edge of the last one.
fn table_column_edges(tbl: &ParsedTable, state: &LayoutState) -> Vec<i32> {
    let widths = || tbl.columns.iter().map(|c| i32::from(c.width_wpu).max(MIN_COLUMN_WPU));
    let total: i64 = widths().map(i64::from).sum();
    let room = i64::from(state.page_width_wpu - state.margin_left_wpu - state.margin_right_wpu);
    let left = i64::from(state.margin_left_wpu);
    let stretch = tbl.look.position == TablePosition::Full && room > 0;
    let start = match tbl.look.position {
        TablePosition::Left | TablePosition::Full => left,
        // A table wider than its room begins at the left margin (`8ee3`; live probe for both).
        TablePosition::Right => left + (room - total).max(0),
        TablePosition::Center => left + ((room - total) / 2).max(0),
        TablePosition::Absolute(at) => i64::from(at),
    };
    // Far beyond any page; keeps the sums of damaged files in range.
    const LIMIT: i64 = 1 << 24;
    let mut edges = vec![start.clamp(-LIMIT, LIMIT) as i32];
    let mut x = edges[0];
    for w in widths() {
        let w = if stretch { (i64::from(w) * room / total) as i32 } else { w };
        x = (x + w.max(MIN_COLUMN_WPU)).min(LIMIT as i32);
        edges.push(x);
    }
    edges
}

pub(crate) fn shift_line_xy(line: &mut LayoutLine, dx_wpu: i32, dy_wpu: i32, new_index: usize) {
    line.line_index = new_index;
    line.x_start_wpu += dx_wpu;
    line.end_x_wpu += dx_wpu;
    line.margin_left_wpu += dx_wpu;
    line.margin_right_wpu -= dx_wpu;
    line.y_top_wpu += dy_wpu;
    line.baseline_y_wpu += dy_wpu;
    for g in &mut line.glyphs {
        g.x_wpu += dx_wpu;
        g.baseline_y_wpu += dy_wpu;
    }
    shift_boxes(line, dx_wpu, dy_wpu);
}

/// Boxes placed on the page itself do not move with the text.
fn shift_boxes(line: &mut LayoutLine, dx_wpu: i32, dy_wpu: i32) {
    for b in line.boxes.iter_mut().filter(|b| b.anchor != crate::codes::BoxAnchor::Page) {
        b.shift(dx_wpu, dy_wpu);
    }
}

pub(crate) fn shift_rects_rules(
    fills: &mut [LayoutRect],
    rules: &mut [LayoutRule],
    dx_wpu: i32,
    dy_wpu: i32,
) {
    if dx_wpu == 0 && dy_wpu == 0 {
        return;
    }
    for r in fills {
        r.x_wpu += dx_wpu;
        r.y_wpu += dy_wpu;
    }
    for l in rules {
        l.x0_wpu += dx_wpu;
        l.y0_wpu += dy_wpu;
        l.x1_wpu += dx_wpu;
        l.y1_wpu += dy_wpu;
    }
}

struct RegionLayoutOutput {
    /// Frames of Paragraph Border, for balanced columns, which divide the lines again.
    frames: Vec<para_border::Frame>,
    lines: Vec<LayoutLine>,
    fills: Vec<LayoutRect>,
    rules: Vec<LayoutRule>,
    end_y_wpu: i32,
    cursor: Option<LayoutCursor>,
    /// First token index not placed when stopped early by `fit` or `break_on_hcol`.
    stopped_at_tok: usize,
    stopped_reason: RegionStopReason,
    /// Set when a table starting at `stopped_at_tok` must continue in the next column or page.
    table_resume: Option<TableResume>,
    line_tops: LineTops,
    /// Left and right indents of the paragraph that goes on at `stopped_at_tok`.
    indents: Indents,
}

/// Part of a region's content that fits into one page segment, shifted so the segment starts at 0.
struct RegionSlice {
    lines: Vec<LayoutLine>,
    fills: Vec<LayoutRect>,
    rules: Vec<LayoutRule>,
    cursor: Option<LayoutCursor>,
    /// Content offset where the next segment starts, or `None` when everything is placed.
    next_from: Option<i32>,
}

/// Cut region content (laid out from y = 0) to the segment `from..from + avail` without splitting
/// any line. With `force`, at least one line is placed even when none fits.
fn slice_region(out: &RegionLayoutOutput, from: i32, avail: i32, force: bool) -> RegionSlice {
    let bottom = |l: &LayoutLine| l.y_top_wpu + l.line_height_wpu;
    let whole = out.end_y_wpu.saturating_sub(from) <= avail;
    // Look only at the lines around this segment: the region can run over thousands of pages.
    // An Advance can have taken text up out of its cell: it goes with the first segment.
    let first = if from <= 0 { 0 } else { out.line_tops.first_from(&out.lines, from) };
    let end = |cut: i32| out.line_tops.end_before(&out.lines, cut).max(first);
    let mut cut = i32::MAX;
    if !whole {
        cut = from.saturating_add(avail.max(0));
        while let Some(y) = out.lines[first..end(cut)]
            .iter()
            .filter(|l| l.y_top_wpu >= from && l.y_top_wpu < cut && bottom(l) > cut)
            .map(|l| l.y_top_wpu)
            .min()
        {
            cut = y;
        }
        let placed = out.lines[first..end(cut)]
            .iter()
            .any(|l| l.y_top_wpu >= from && l.y_top_wpu < cut);
        if force && !placed {
            // Nothing starts between `from` and `cut`: the next line down is the first one.
            let next = out.line_tops.next_top(&out.lines, first, from);
            if let Some(first) = next.and_then(|y| {
                out.lines[first..end(y.saturating_add(1))]
                    .iter()
                    .filter(|l| l.y_top_wpu == y)
                    .min_by_key(|l| bottom(l))
            }) {
                cut = bottom(first).max(from.saturating_add(avail)).max(first.y_top_wpu + 1);
            }
        }
    }
    let next_from = out.line_tops.any_from(&out.lines, cut).then_some(cut);
    let last = next_from.is_none();
    if last && !whole {
        // Only trailing rules or fills are left over: clamp them to this segment.
        cut = out.end_y_wpu.min(from.saturating_add(avail)).max(from);
    }
    let keep = |y: i32| (y >= from || from <= 0) && (last || y < cut);

    let mut lines = Vec::new();
    let mut cursor = None;
    let end = if last { out.lines.len() } else { end(cut) };
    for (i, l) in out.lines.iter().enumerate().take(end).skip(first) {
        if !keep(l.y_top_wpu) {
            continue;
        }
        let new_index = lines.len();
        if let Some(mut c) = out.cursor.filter(|c| c.line_index == i) {
            c.line_index = new_index;
            c.y_top_wpu -= from;
            c.baseline_y_wpu -= from;
            cursor = Some(c);
        }
        let mut l = l.clone();
        shift_line_xy(&mut l, 0, -from, new_index);
        lines.push(l);
    }
    let mut fills = Vec::new();
    for f in &out.fills {
        let y0 = f.y_wpu.max(from);
        let y1 = f.y_wpu.saturating_add(f.height_wpu).min(cut);
        if y1 > y0 {
            let mut f = f.clone();
            f.y_wpu = y0 - from;
            f.height_wpu = y1 - y0;
            fills.push(f);
        }
    }
    let mut rules = Vec::new();
    for r in &out.rules {
        let (y0, y1) = if r.y0_wpu == r.y1_wpu {
            if !keep(r.y0_wpu) {
                continue;
            }
            (r.y0_wpu.min(cut), r.y0_wpu.min(cut))
        } else {
            let (y0, y1) = (r.y0_wpu.max(from), r.y1_wpu.min(cut));
            if y1 <= y0 {
                continue;
            }
            (y0, y1)
        };
        let mut r = r.clone();
        r.y0_wpu = y0 - from;
        r.y1_wpu = y1 - from;
        rules.push(r);
    }
    RegionSlice {
        lines,
        fills,
        rules,
        cursor,
        next_from,
    }
}

/// `true` if the text of a column, cell or box ends with a return, so that one empty line follows its `lines`.
fn ends_in_empty_line(tokens: &TokenBuffer, lines: &[LayoutLine]) -> bool {
    lines.last().is_some_and(|l| {
        l.ended_by == LineBreakKind::HardReturn
            && tokens.get(l.end_token).map(page_end::wake).is_some_and(|t| match t {
                Token::HardReturn => true,
                Token::RawVariable(rv) => rv.is_hard_eol() || rv.is_hard_eol_soft_page(),
                _ => false,
            })
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RegionStopReason {
    EndOfSlice,
    HardColumn,
    TerminatingHardColumn,
    OverflowY,
}

#[allow(clippy::too_many_arguments)]
fn layout_region_lines(
    doc: &Document,
    tokens: &TokenBuffer,
    start_tok: usize,
    end_tok: usize,
    x_left_wpu: i32,
    x_right_wpu: i32,
    start_y_wpu: i32,
    fit: Option<PageFit>,
    break_on_hcol: bool,
    base_state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    cursor_tok: Option<usize>,
    nest_depth: usize,
    notes: &BlockNotes,
) -> RegionLayoutOutput {
    let stop_at_y = fit.map(|f| f.bottom_wpu());
    let mut state = base_state.clone();
    state.open_border = None;
    let mut frames: Vec<para_border::Frame> = Vec::new();
    let mut table_resume_in = state.table_resume.take();
    let mut table_resume_out: Option<TableResume> = None;
    let mr = (state.page_width_wpu - x_right_wpu).max(0);
    state
        .box_frame
        .get_or_insert((state.margin_left_wpu, state.page_width_wpu - state.margin_right_wpu));
    let mut boxes = boxes::RegionBoxes::beside(&std::mem::take(&mut state.beside_boxes));
    let mut margins_line = 0;
    if !break_on_hcol {
        state.start_paragraph();
    }
    // Indents in force where the line at `line_start_tok` begins.
    let mut line_indents = state.indents;
    state.margin_left_wpu = x_left_wpu;
    state.margin_right_wpu = mr;

    let mut y_top_wpu = start_y_wpu;
    let mut lines: Vec<LayoutLine> = Vec::new();
    let mut fills: Vec<LayoutRect> = Vec::new();
    let mut rules: Vec<LayoutRule> = Vec::new();
    let mut current = PendingLine::default();
    let mut line_start_tok = start_tok;
    state.before_line();
    let (mut line_margin_left, mut line_margin_right) = state.line_margins();
    let mut line_just = state.justification;
    let table_cell = state.table_cell.take();
    let mut line_spacing_fp16 = state.line_spacing_fp16;
    let mut last_char: Option<(char, FontStyle)> = None;
    let mut last_break_after: Option<usize> = None;
    let mut f1_skip_depth = 0usize;
    let mut cursor_pos: Option<LayoutCursor> = None;
    let mut idx = page_end::text_start(tokens, start_tok);
    let mut stopped_reason = RegionStopReason::EndOfSlice;
    let mut stopped_at_tok = end_tok;
    let mut note_label: Option<String> = None;
    let mut skip_note_number: Option<InlineNumberKind> = None;

    // In a cell with amounts of money `E0 C0` stands behind the currency sign: the sign is at the
    // left of the cell, the amount where it always is.
    let sign_tab = |tok: &Token| matches!(tok, Token::RawVariable(v) if v.group == 0xE0 && matches!(v.subgroup, 0xC0 | 0xC2));
    let decimal_tab = |state: &LayoutState, idx: usize| {
        let signed = (idx..end_tok).map(|i| &tokens[i]).take_while(|t| !t.is_line_break()).any(sign_tab);
        if signed && !sign_tab(&tokens[idx]) {
            return None;
        }
        let target = TabTarget::CellDecimal(table_cell?.decimal_wpu?);
        let align = crate::codes::TabAlign::Decimal;
        let mut tab = make_margin_align_pending_item(idx, align, target, false, state, metrics);
        tab.can_break_after = false;
        Some(tab)
    };

    'tokens: while idx < end_tok {
        let tok = page_end::wake_at(tokens, idx);

        if let Token::RawFixed { code: 0xF1, payload } = tok {
            if let Some(&sub) = payload.first() {
                if sub == 0x00 {
                    f1_skip_depth = f1_skip_depth.saturating_add(1);
                } else if sub == 0x01 {
                    f1_skip_depth = f1_skip_depth.saturating_sub(1);
                }
            }
            idx += 1;
            continue;
        }
        if f1_skip_depth > 0 {
            idx += 1;
            continue;
        }

        let merge_text = match state.merge.show(tok) {
            MergeShown::NotMerge => None,
            MergeShown::Nothing => {
                idx += 1;
                continue;
            }
            MergeShown::Text(text) => {
                if !current.is_empty() {
                    last_break_after = Some(current.len() - 1);
                }
                Some(text)
            }
        };

        // Note references show their live number instead of the text cached in the file.
        if let Some(kind) = skip_note_number {
            let ends = tok.is_line_break()
                || matches!(tok, Token::RawVariable(rv)
                    if rv.note_off().is_some() || rv.inline_number_off() == Some(kind));
            if !ends {
                idx += 1;
                continue;
            }
            skip_note_number = None;
        }
        if let Token::RawVariable(rv) = tok {
            if rv.note_on().is_some() {
                note_label = notes.label(idx);
                idx += 1;
                continue;
            }
            if rv.note_off().is_some() {
                note_label = None;
                idx += 1;
                continue;
            }
        }
        let note_text = match tok {
            Token::RawVariable(rv)
                if matches!(rv.inline_number_on(),
                    Some(InlineNumberKind::FootnoteNumber | InlineNumberKind::EndnoteNumber)) =>
            {
                note_label.take()
            }
            // The number of the page or a part of it: the text cached in the file is old.
            Token::RawVariable(rv) => match rv.inline_number_on() {
                Some(InlineNumberKind::PageNumber) => Some(state.page_number_method.format_number(state.text_numbers.0)),
                Some(InlineNumberKind::Part(part)) => Some(state.text_numbers.1.text(part)),
                // Without the number of pages, which the text of a cell or a box does not know.
                Some(InlineNumberKind::FormattedPage) => {
                    Some(state.formatted_page_number(state.text_numbers.0, 1, &mut false))
                }
                _ => None,
            },
            _ => None,
        };
        skip_note_number = match tok {
            Token::RawVariable(rv) if note_text.is_some() => rv.inline_number_on(),
            _ => None,
        };

        if let Token::RawVariable(rv) = tok {
            if let Some(g) = boxes::Graphics::read(rv, doc) {
                let at = boxes::Place {
                    doc,
                    state: &state,
                    metrics,
                    options,
                    token: idx,
                    paragraph_top: boxes::paragraph_top(&lines, y_top_wpu),
                    page: (state.margin_top_wpu, state.page_height_wpu - state.margin_bottom_wpu),
                    depth: nest_depth,
                    room: None,
                };
                if let Some(item) = boxes.add(&g, &at, &lines, current.is_empty(), y_top_wpu) {
                    current.push(item);
                }
                // Text before the code on its line moves beside the box.
                margins_line = usize::MAX;
                idx += 1;
                continue;
            }
            if break_on_hcol && ends_the_columns(tokens, idx) {
                if !current.is_empty() || ends_in_empty_line(tokens, &lines) {
                    let fb = default_metrics_for(&state, metrics);
                    if let Some(max_y) = stop_at_y {
                        let (_, _, lh) = compute_line_height_and_baseline(&current, line_spacing_fp16, fb);
                        if !lines.is_empty() && y_top_wpu + lh + state.foot_of_line() > max_y {
                            stopped_reason = RegionStopReason::OverflowY;
                            stopped_at_tok = line_start_tok;
                            current.clear();
                            break;
                        }
                    }
                    finalize_line_into(
                        &mut lines,
                        &mut y_top_wpu,
                        state.page_width_wpu,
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
                }
                stopped_reason = RegionStopReason::TerminatingHardColumn;
                stopped_at_tok = idx + 1;
                break;
            }
            if break_on_hcol && rv.is_hard_column() {
                if !current.is_empty() || lines.is_empty() || ends_in_empty_line(tokens, &lines) {
                    let fb = default_metrics_for(&state, metrics);
                    if let Some(max_y) = stop_at_y {
                        let (_, _, lh) = compute_line_height_and_baseline(&current, line_spacing_fp16, fb);
                        if !lines.is_empty() && y_top_wpu + lh + state.foot_of_line() > max_y {
                            stopped_reason = RegionStopReason::OverflowY;
                            stopped_at_tok = line_start_tok;
                            current.clear();
                            break;
                        }
                    }
                    finalize_line_into(
                        &mut lines,
                        &mut y_top_wpu,
                        state.page_width_wpu,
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
                }
                stopped_reason = RegionStopReason::HardColumn;
                stopped_at_tok = idx + 1;
                break;
            }
            if rv.is_table_def_on() && nest_depth < 8 {
                if !current.is_empty() {
                    let fb = default_metrics_for(&state, metrics);
                    finalize_line_into(
                        &mut lines,
                        &mut y_top_wpu,
                        state.page_width_wpu,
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
                    last_char = None;
                    last_break_after = None;
                }
                if table_resume_in.as_ref().is_none_or(|tr| tr.table_start_tok != idx) {
                    state.leave_frame_for_table(&mut y_top_wpu, &mut frames, &lines);
                }
                let content_w = (x_right_wpu - x_left_wpu).max(120);
                let tbl = match notes.scratch.filter(|_| fit.is_some()) {
                    Some(scratch) => scratch.table(doc, tokens, idx, content_w),
                    None => parse_table_at(doc, tokens, idx, content_w).into(),
                };
                let tbl_end = tbl.end_tok.min(end_tok);
                let resume = table_resume_in.take().filter(|tr| tr.table_start_tok == idx);
                let out = layout_table_on_page(
                    doc,
                    tokens,
                    &tbl,
                    resume.as_ref(),
                    y_top_wpu,
                    fit.map(|f| PageFit {
                        page_is_empty: f.page_is_empty && lines.is_empty(),
                        ..f
                    }),
                    &state,
                    metrics,
                    options,
                    if cursor_pos.is_none() { cursor_tok } else { None },
                    nest_depth + 1,
                    notes,
                );
                if out.deferred_to_next_page {
                    stopped_reason = RegionStopReason::OverflowY;
                    stopped_at_tok = idx;
                    table_resume_out = resume;
                    break;
                }
                let base_li = lines.len();
                for (k, mut l) in out.lines.into_iter().enumerate() {
                    l.line_index = base_li + k;
                    lines.push(l);
                }
                if cursor_pos.is_none() {
                    if let Some(mut c) = out.cursor {
                        c.line_index += base_li;
                        cursor_pos = Some(c);
                    }
                }
                fills.extend(out.fills);
                rules.extend(out.rules);
                y_top_wpu = out.end_y_wpu;
                if let Some(mut tr) = out.resume {
                    tr.table_start_tok = idx;
                    table_resume_out = Some(tr);
                    stopped_reason = RegionStopReason::OverflowY;
                    stopped_at_tok = idx;
                    break;
                }
                let table_tok = idx;
                idx = tbl_end.max(idx + 1);
                state.apply_table_codes(doc, tokens, table_tok..idx);
                line_start_tok = idx;
                line_spacing_fp16 = state.line_spacing_fp16;
                continue;
            }
        }

        if let Token::RawVariable(rv) = tok {
            if let Some(new_j) = rv.justification_code().and_then(Justification::from_wpd_code) {
                if new_j != state.justification && !current.is_empty() {
                    let fb = default_metrics_for(&state, metrics);
                    if let Some(max_y) = stop_at_y {
                        let (lh, _, _) =
                            compute_line_height_and_baseline(&current, line_spacing_fp16, fb);
                        if !lines.is_empty() && y_top_wpu + lh + state.foot_of_line() > max_y {
                            stopped_reason = RegionStopReason::OverflowY;
                            stopped_at_tok = line_start_tok;
                            current.clear();
                            break;
                        }
                    }
                    finalize_line_into(
                        &mut lines,
                        &mut y_top_wpu,
                        state.page_width_wpu,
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
                    last_char = None;
                    last_break_after = None;
                    line_start_tok = idx;
                    line_spacing_fp16 = state.line_spacing_fp16;
                }
            }
        }

        let advance = match tok {
            Token::RawVariable(rv) => rv.advance_spec(),
            _ => None,
        };
        if let Some((kind, amount)) = advance {
            let fb = default_metrics_for(&state, metrics);
            let max_sub = max_sub_of(state.page_width_wpu, line_margin_left, line_margin_right);
            if let Some(gap) = advance::gap_to_side(kind, amount, idx, &mut current, max_sub, line_margin_left, state.page_width_wpu, fb) {
                current.push(gap);
                idx += 1;
                continue;
            }
            let end_sub = current.end_sub(None, max_sub);
            if !current.is_empty() {
                let row = std::mem::take(&mut current);
                finalize_line_into(
                    &mut lines,
                    &mut y_top_wpu,
                    state.page_width_wpu,
                    row,
                    line_start_tok,
                    idx,
                    line_margin_left,
                    line_margin_right,
                    line_just,
                    line_spacing_fp16,
                    LineBreakKind::SoftReturn,
                    fb,
                    cursor_tok,
                    &mut cursor_pos,
                );
                y_top_wpu = lines.last().map_or(y_top_wpu, |l| l.y_top_wpu);
                (last_char, last_break_after) = (None, None);
                line_start_tok = idx + 1;
                current.push(advance::gap(idx, end_sub, fb));
            }
            let (top, foot) = match stop_at_y {
                Some(bottom) => (advance::edges_wpu()[2], bottom),
                // A cell: its text can also go up out of it.
                None => (i32::MIN / 2, i32::MAX / 2),
            };
            y_top_wpu = advance::vertical(kind, amount, y_top_wpu, (top, i32::MAX / 2), foot, state.region_top_wpu);
            idx += 1;
            continue;
        }
        let spacing_before = state.line_spacing_fp16;
        if state.apply_inline_formatting_token(tok, doc) {
            if state.line_spacing_fp16 != spacing_before {
                // A new line spacing holds for the whole line that the code stands in.
                line_spacing_fp16 = state.line_spacing_fp16;
            }
            if current.is_empty() {
                line_just = state.justification;
                line_spacing_fp16 = state.line_spacing_fp16;
            }
            // Keep cell/column horizontal bounds fixed inside this region.
            state.margin_left_wpu = x_left_wpu;
            state.margin_right_wpu = mr;
            if current.is_empty() {
                state.before_line();
                (line_margin_left, line_margin_right) = state.line_start_margins();
            }
            idx += 1;
            continue;
        }

        if matches!(tok, Token::RawSingleByte(0xBC | 0x8C | 0x88)) {
            idx += 1;
            continue;
        }

        if indent::is_ignored(tok, &mut current, (line_margin_left, line_margin_right), &state, metrics, options) {
            idx += 1;
            continue;
        }
        if let Token::RawVariable(rv) = tok {
            let margins = indent::LineMargins { left: &mut line_margin_left, right: &mut line_margin_right };
            if indent::apply(rv, idx, &mut current, margins, &mut state, metrics, options) {
                last_break_after = current.iter().rposition(|it| it.can_break_after);
                idx += 1;
                continue;
            }
        }

        let is_brk = matches!(tok, Token::HardReturn | Token::HardPage)
            || matches!(tok, Token::RawVariable(r) if r.is_hard_eol() || r.is_hard_page() || r.is_hard_eol_soft_page());
        if current.is_empty() && (is_brk || takes_room(tok)) {
            state.enter_frame(&mut y_top_wpu, &mut frames);
        }
        if is_brk {
            let fb = default_metrics_for(&state, metrics);
            if let Some(max_y) = stop_at_y {
                let (_, _, lh) = compute_line_height_and_baseline(&current, line_spacing_fp16, fb);
                if !lines.is_empty() && y_top_wpu + lh + state.foot_of_line() > max_y {
                    stopped_reason = RegionStopReason::OverflowY;
                    stopped_at_tok = line_start_tok;
                    current.clear();
                    break;
                }
            }
            finalize_line_into(
                &mut lines,
                &mut y_top_wpu,
                state.page_width_wpu,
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
            y_top_wpu += state.space_below_paragraph(&lines);
            last_char = None;
            last_break_after = None;
            state.start_paragraph();
            (line_margin_left, line_margin_right) = state.line_margins();
            margins_line = usize::MAX;
            line_indents = state.indents;
            line_start_tok = idx + 1;
            line_just = state.justification;
            line_spacing_fp16 = state.line_spacing_fp16;
            idx += 1;
            continue;
        }

        if !boxes.is_empty() && (margins_line != lines.len() || current.is_empty()) {
            margins_line = lines.len();
            let h = spaced(default_metrics_for(&state, metrics).line_height_wpu, state.line_spacing_fp16);
            (line_margin_left, line_margin_right) =
                boxes.margins(
                    &mut y_top_wpu,
                    h,
                    state.page_width_wpu,
                    state.line_margins().0,
                    state.line_margins().1,
                    &lines,
                    min_room_wpu(&state, metrics),
                );
        }
        if let Some(cap) = drop_cap::due(&mut state, &current, tok) {
            let before: i64 = current.iter().map(|it| it.sub_wpu_width).sum();
            let x = line_margin_left + div_round_i64(before, SUB_WPU_PER_WPU) as i32;
            let place = (x, y_top_wpu);
            if let Some(room) = drop_cap::place(&cap, doc, tokens, idx, place, lines.len(), &state, metrics, options) {
                y_top_wpu += room.text_down_wpu;
                boxes.add_cap(room.cap, room.area);
                room.gaps.into_iter().for_each(|gap| current.push(gap));
                margins_line = lines.len();
                idx = room.next;
                continue;
            }
        }
        let mut max_sub = (state.page_width_wpu - line_margin_right - line_margin_left).max(120)
            as i64
            * SUB_WPU_PER_WPU;
        let eff_cur_sub = current.end_sub(None, max_sub);
        let overstrike = match tok {
            Token::RawVariable(rv) => rv.overstrike_parts().filter(|c| !c.is_empty()),
            _ => None,
        };
        let items: Vec<PendingItem> = match note_text {
            _ if merge_text.is_some() => merge_text
                .iter()
                .flat_map(|t| t.chars())
                .map(|ch| make_merge_pending_item(idx, ch, &state, metrics, options))
                .collect(),
            Some(text) => {
                let mut prev = last_char.clone();
                text.chars()
                    .map(|ch| {
                        let it = make_char_pending_item(idx, ch, &state, metrics, options, prev.as_ref());
                        prev = it.glyph.as_ref().map(|(c, st, _)| (*c, st.clone()));
                        it
                    })
                    .collect()
            }
            None if sign_tab(tok) => decimal_tab(&state, idx).into_iter().collect(),
            None if overstrike.is_some() => {
                overstrike_items(idx, overstrike.as_deref().unwrap_or_default(), &state, metrics, options)
            }
            None => make_token_pending_item(
                tok,
                idx,
                eff_cur_sub,
                line_margin_left,
                &state,
                metrics,
                options,
                last_char.as_ref(),
            )
            .into_iter()
            .collect(),
        };
        for mut item in items {
            if current.ignores(&item) {
                continue;
            }
            if item.is_room() {
                let at = (tokens, idx);
                center_tab::limit(&mut item, at, line_margin_left, max_sub, &state, doc, metrics, options);
                last_char = None;
            } else if let Some((ch, ref st, _)) = item.glyph {
                last_char = Some((ch, st.clone()));
            }

            let current_line = lines.len();
            let would_overflow = overflows(
                current.end_sub(Some(&item), max_sub),
                current.end_sub(None, max_sub),
                max_sub,
                line_just,
                last_break_after,
                &current,
                state.hzone_right_256,
                state.indents.on_line(state.line_margins().0 - line_margin_left),
            );
            let tab_starts_line = tab_starts_line(&item, &mut current, max_sub);
            if tab_starts_line {
                last_break_after = Some(current.len() - 1);
            }
            let would_overflow = would_overflow || tab_starts_line;
            if would_overflow
                && merge_text.is_none()
                && word_behind_merge_code_is_too_long(&current, last_break_after, tokens, idx, max_sub, &state, metrics, options, &mut 0)
            {
                last_break_after = None;
            }
            let ends_line = spaces_end_line(&item, &mut current, max_sub, would_overflow, tokens.iter_range(idx + 1..tokens.len()), (&state, doc));
            if ends_line {
                last_break_after = Some(current.len());
                current.push(item.clone());
            }
            if would_overflow && (ends_line || !item.suppress_at_wrap) && !current.is_empty() {
                state.indents.first_line = false;
                let fb = default_metrics_for(&state, metrics);
                let head_len = last_break_after.map(|b| b + 1).unwrap_or(current.len());
                if let Some(max_y) = stop_at_y {
                    let (_, _, lh) =
                        compute_line_height_and_baseline(&current[..head_len], line_spacing_fp16, fb);
                    if !lines.is_empty() && y_top_wpu + lh + state.foot_of_line() > max_y {
                        stopped_reason = RegionStopReason::OverflowY;
                        stopped_at_tok = line_start_tok;
                        current.clear();
                        break 'tokens;
                    }
                }
                if let Some(break_after) = last_break_after {
                    let resume_tok = current[break_after].token_index + 1;
                    let tail = current.split_off(break_after + 1);
                    let line_end_tok = current.last().map(|it| it.token_index + 1).unwrap_or(idx);
                    finalize_line_into(
                        &mut lines,
                        &mut y_top_wpu,
                        state.page_width_wpu,
                        std::mem::take(&mut current),
                        line_start_tok,
                        line_end_tok,
                        line_margin_left,
                        line_margin_right,
                        line_just,
                        line_spacing_fp16,
                        LineBreakKind::SoftReturn,
                        fb,
                        cursor_tok,
                        &mut cursor_pos,
                    );
                    line_indents = state.indents;
                    line_start_tok = tail
                        .first()
                        .map_or(idx + usize::from(ends_line), |it| it.token_index)
                        .min(resume_tok);
                    line_just = state.justification;
                    line_spacing_fp16 = state.line_spacing_fp16;
                    current = tail;
                    if let (Some(tab), Some(first)) = (decimal_tab(&state, idx), current.first()) {
                        if first.kind != PendingKind::Tab {
                            current.insert(0, tab);
                        }
                    }
                    last_break_after = current.iter().rposition(|it| it.can_break_after);
                } else {
                    let line_end_tok = current.last().map(|it| it.token_index + 1).unwrap_or(idx);
                    finalize_line_into(
                        &mut lines,
                        &mut y_top_wpu,
                        state.page_width_wpu,
                        std::mem::take(&mut current),
                        line_start_tok,
                        line_end_tok,
                        line_margin_left,
                        line_margin_right,
                        line_just,
                        line_spacing_fp16,
                        LineBreakKind::SoftReturn,
                        fb,
                        cursor_tok,
                        &mut cursor_pos,
                    );
                    last_break_after = None;
                    line_indents = state.indents;
                    line_start_tok = line_end_tok.min(item.token_index);
                    line_just = state.justification;
                    line_spacing_fp16 = state.line_spacing_fp16;
                }
            }
            if boxes.is_empty() && would_overflow && current_line != lines.len() {
                (line_margin_left, line_margin_right) = state.line_margins();
                max_sub = (state.page_width_wpu - line_margin_right - line_margin_left).max(120) as i64
                    * SUB_WPU_PER_WPU;
            }
            if !boxes.is_empty() && margins_line != lines.len() {
                margins_line = lines.len();
                let h = spaced(default_metrics_for(&state, metrics).line_height_wpu, state.line_spacing_fp16);
                (line_margin_left, line_margin_right) =
                    boxes.margins(
                    &mut y_top_wpu,
                    h,
                    state.page_width_wpu,
                    state.line_margins().0,
                    state.line_margins().1,
                    &lines,
                    min_room_wpu(&state, metrics),
                );
                max_sub = (state.page_width_wpu - line_margin_right - line_margin_left).max(120)
                    as i64
                    * SUB_WPU_PER_WPU;
            }
            // Beside a box the next room can be narrower than the word that was taken along: WP cuts
            // it where the room ends, as on a page.
            while !boxes.is_empty() && current_line != lines.len() && !current.is_empty() {
                if current.end_sub(None, max_sub) + item.sub_wpu_width <= max_sub {
                    break;
                }
                let fits = items_that_fit(&current, max_sub);
                let fb = default_metrics_for(&state, metrics);
                let (_, _, lh) = compute_line_height_and_baseline(&current[..fits], line_spacing_fp16, fb);
                if stop_at_y.is_some_and(|max_y| !lines.is_empty() && y_top_wpu + lh > max_y) {
                    break;
                }
                let rest = current.split_off(fits);
                let end_tok = current.last().map_or(idx, |it| it.token_index + 1);
                finalize_line_into(
                    &mut lines,
                    &mut y_top_wpu,
                    state.page_width_wpu,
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
                line_start_tok = rest.first().map_or(item.token_index, |it| it.token_index);
                margins_line = lines.len();
                (line_margin_left, line_margin_right) = boxes.margins(
                    &mut y_top_wpu,
                    spaced(fb.line_height_wpu, state.line_spacing_fp16),
                    state.page_width_wpu,
                    state.line_margins().0,
                    state.line_margins().1,
                    &lines,
                    min_room_wpu(&state, metrics),
                );
                max_sub = max_sub_of(state.page_width_wpu, line_margin_left, line_margin_right);
                current = rest;
                last_break_after = None;
            }
            if ends_line {
                continue;
            }
            if would_overflow {
                move_tab(&mut item, tok, &mut current, max_sub, line_margin_left, &state, metrics, options);
            }
            if current.is_empty() && item.kind != PendingKind::Tab {
                if let Some(tab) = decimal_tab(&state, idx) {
                    current.push(tab);
                }
            }
            if item.can_break_after {
                last_break_after = Some(current.len());
            }
            current.push(item);
        }
        idx += 1;
    }

    if stopped_reason == RegionStopReason::EndOfSlice
        && (!current.is_empty()
            || lines.is_empty()
            || ends_in_empty_line(tokens, &lines))
    {
        if current.is_empty() {
            state.enter_frame(&mut y_top_wpu, &mut frames);
        }
        // The last line of a table cell is never spaced.
        if table_cell.is_some() {
            line_spacing_fp16 = 65_536;
        }
        let fb = default_metrics_for(&state, metrics);
        if let Some(max_y) = stop_at_y {
            let (_, _, lh) = compute_line_height_and_baseline(&current, line_spacing_fp16, fb);
            if !lines.is_empty() && y_top_wpu + lh + state.foot_of_line() > max_y {
                stopped_reason = RegionStopReason::OverflowY;
                stopped_at_tok = line_start_tok;
                finish_region(boxes, &mut lines, &mut y_top_wpu, &mut fills, &mut rules, (&mut state, &mut frames), break_on_hcol);
                return RegionLayoutOutput {
                    frames,
                    lines,
                    fills,
                    rules,
                    end_y_wpu: y_top_wpu,
                    cursor: cursor_pos,
                    stopped_at_tok,
                    stopped_reason,
                    table_resume: None,
                    line_tops: LineTops::default(),
                    indents: line_indents,
                };
            }
        }
        finalize_line_into(
            &mut lines,
            &mut y_top_wpu,
            state.page_width_wpu,
            current,
            line_start_tok,
            end_tok,
            line_margin_left,
            line_margin_right,
            line_just,
            line_spacing_fp16,
            LineBreakKind::EndOfDocument,
            fb,
            cursor_tok,
            &mut cursor_pos,
        );
        // Nor does it have the leading adjustment.
        if let Some(line) = lines.last_mut().filter(|_| table_cell.is_some()) {
            let leading = state.leading_wpu.max(1 - line.line_height_wpu);
            line.line_height_wpu -= leading.max(0);
            y_top_wpu -= leading.max(0);
            if let Some(c) = cursor_pos.as_mut().filter(|c| c.line_index == line.line_index) {
                c.line_height_wpu = line.line_height_wpu;
            }
        }
    }

    finish_region(boxes, &mut lines, &mut y_top_wpu, &mut fills, &mut rules, (&mut state, &mut frames), break_on_hcol);
    RegionLayoutOutput {
        frames,
        lines,
        fills,
        rules,
        end_y_wpu: y_top_wpu,
        cursor: cursor_pos,
        stopped_at_tok,
        stopped_reason,
        table_resume: table_resume_out,
        line_tops: LineTops::default(),
        indents: line_indents,
    }
}

/// Put drop caps, boxes and frames where they belong once all lines of a region stand.
#[allow(clippy::too_many_arguments)]
fn finish_region(
    mut boxes: boxes::RegionBoxes,
    lines: &mut [LayoutLine],
    y_top_wpu: &mut i32,
    fills: &mut Vec<LayoutRect>,
    rules: &mut Vec<LayoutRule>,
    (state, frames): (&mut LayoutState, &mut Vec<para_border::Frame>),
    in_columns: bool,
) {
    if in_columns {
        drop_cap::finish_in_lines(boxes.take_caps(), lines);
    } else {
        drop_cap::finish(boxes.take_caps(), lines, fills, rules);
    }
    *y_top_wpu += boxes.finish(lines);
    state.leave_frame(y_top_wpu, frames, lines);
    if !in_columns {
        para_border::draw_in_region(std::mem::take(frames), lines, fills, rules);
    }
}

/// Whether a token stands for something on its line, so that the line has begun with it.
fn takes_room(tok: &Token) -> bool {
    match tok {
        Token::RawVariable(rv) => {
            rv.group == 0xE0
                || rv.is_hard_eol()
                || rv.is_hard_eol_soft_page()
                || rv.inline_number_on().is_some()
                || rv.overstrike_chars().is_some()
                || boxes::is_drawn(rv)
        }
        _ => true,
    }
}

/// Collects everything one page segment of a table draws, and what is left for the next page.
#[derive(Default)]
struct TableSink {
    lines: Vec<LayoutLine>,
    fills: Vec<LayoutRect>,
    rules: BTreeSet<LayoutRule>,
    cursor: Option<LayoutCursor>,
    carry: Vec<(usize, usize, i32)>,
}

impl TableSink {
    /// Place the part of cell `(row, cell_index)` that fits in `avail` at `dy`.
    fn place(
        &mut self,
        rect: [i32; 4],
        out: &RegionLayoutOutput,
        (row, cell_index): (usize, usize),
        from: i32,
        avail: i32,
        dy: i32,
        force: bool,
    ) {
        let mut part = slice_region(out, from, avail, force);
        if let Some(next) = part.next_from {
            self.carry.push((row, cell_index, next));
        }
        let base_li = self.lines.len();
        for (k, mut l) in part.lines.into_iter().enumerate() {
            shift_line_xy(&mut l, 0, dy, base_li + k);
            if k == 0 {
                l.cell = Some(Box::new(CellPlace {
                    left_wpu: rect[0] - l.margin_left_wpu,
                    top_wpu: rect[1] - l.y_top_wpu,
                    width_wpu: rect[2] - rect[0],
                    height_wpu: rect[3] - rect[1],
                }));
            }
            self.lines.push(l);
        }
        shift_rects_rules(&mut part.fills, &mut part.rules, 0, dy);
        self.fills.extend(part.fills);
        self.rules.extend(part.rules);
        if self.cursor.is_none() {
            if let Some(mut c) = part.cursor {
                c.line_index += base_li;
                c.y_top_wpu += dy;
                c.baseline_y_wpu += dy;
                self.cursor = Some(c);
            }
        }
    }
}

struct TablePageOutput {
    lines: Vec<LayoutLine>,
    fills: Vec<LayoutRect>,
    rules: Vec<LayoutRule>,
    end_y_wpu: i32,
    cursor: Option<LayoutCursor>,
    /// Leading entries of `lines` that repeat the header rows of an earlier page.
    repeated_lines: usize,
    /// Set when the table continues on the next page.
    resume: Option<TableResume>,
    deferred_to_next_page: bool,
}

/// The attributes a cell is laid out with: those of its own, else those of its column.
fn table_cell_state(
    flow: &LayoutState,
    column: &ColumnFormat,
    text: &CellText,
    width_wpu: i32,
    metrics: &dyn FontMetricsProvider,
) -> LayoutState {
    let mut state = flow.clone();
    let justify = text.justify.unwrap_or(column.justify);
    state.justification = justify.paragraph();
    let own = text.attributes.map(crate::native_table::attribute_list);
    for attr in own.as_ref().unwrap_or(&column.attributes) {
        let slot = &mut state.attr_counts[attr.to_wpd_code() as usize];
        *slot = slot.saturating_add(1);
    }
    let decimal_wpu = (justify == CellJustify::Decimal).then(|| {
        let after_point = match column.decimal_distance_wpu {
            Some(distance) => i64::from(distance),
            None => {
                let (_, style, _) = state.effective_style_and_offset('0');
                let em = metrics.char_width_em(&style, '0') as i64;
                let digit = div_round_i64(em * style.size_50pt as i64, SUB_WPU_PER_WPU);
                (i64::from(column.decimal_digits) + 1) * digit
            }
        };
        (i64::from(width_wpu) - after_point).max(0) as i32
    });
    state.table_cell = Some(TableCellFlow { decimal_wpu });
    state
}

/// Keep only the lines that end above `bottom_wpu`; the first line always stays.
fn clip_cell(cell: &mut Rc<RegionLayoutOutput>, bottom_wpu: i32) {
    let fits = |l: &LayoutLine| l.y_top_wpu + l.line_height_wpu <= bottom_wpu;
    let keep = cell.lines.iter().skip(1).position(|l| !fits(l)).map_or(cell.lines.len(), |n| n + 1);
    if keep >= cell.lines.len() {
        return;
    }
    // The whole cell may be kept for other pages, so the cut one is a new one.
    let lines = cell.lines[..keep].to_vec();
    let Some(last) = lines.last() else { return };
    let end_y_wpu = last.y_top_wpu + last.line_height_wpu;
    let mut cursor = cell.cursor;
    if let Some(c) = cursor.as_mut().filter(|c| c.line_index >= keep) {
        // The cursor stands in text that is not shown: put it at the last line that is.
        c.line_index = keep - 1;
        c.y_top_wpu = last.y_top_wpu;
        c.baseline_y_wpu = last.baseline_y_wpu;
        c.line_height_wpu = last.line_height_wpu;
    }
    *cell = Rc::new(RegionLayoutOutput {
        frames: Vec::new(),
        fills: cell.fills.iter().filter(|f| f.y_wpu < end_y_wpu).cloned().collect(),
        rules: cell.rules.iter().filter(|r| r.y1_wpu < end_y_wpu).cloned().collect(),
        lines,
        end_y_wpu,
        cursor,
        stopped_at_tok: cell.stopped_at_tok,
        stopped_reason: cell.stopped_reason,
        table_resume: cell.table_resume.clone(),
        indents: cell.indents,
        line_tops: LineTops::default(),
    });
}

/// Top and foot of the boxes that the guidelines draw around columns. They end with their text; the room WP
/// leaves below is not theirs. Each row of parallel columns has its own. `all`: top and foot of the whole.
fn column_rooms(lines: &[LayoutLine], kind: crate::codes::ColumnType, all: (i32, i32)) -> Vec<(i32, i32)> {
    use crate::codes::ColumnType;
    let mut spans: Vec<(i32, i32)> = lines.iter().map(|l| (l.y_top_wpu, l.y_top_wpu + l.line_height_wpu)).collect();
    let foot = spans.iter().map(|s| s.1).max().unwrap_or(all.1);
    if !matches!(kind, ColumnType::Parallel | ColumnType::ParallelBlockProtect) {
        return vec![(all.0, foot)];
    }
    spans.sort_unstable();
    let mut rooms: Vec<(i32, i32)> = vec![(all.0, all.0)];
    for (top, bottom) in spans {
        match rooms.last_mut() {
            Some(room) if top <= room.1 || room.1 == all.0 => room.1 = room.1.max(bottom),
            _ => rooms.push((top, bottom)),
        }
    }
    rooms
}

/// The cells of the rows on one page, for finding neighbours.
struct TableGrid {
    /// Rows from top to bottom.
    rows: Vec<usize>,
    /// For every cell of every row: the row and index of the cell it is part of.
    origins: Vec<Vec<(usize, usize)>>,
    looks: BTreeMap<(usize, usize), CellLook>,
}

impl TableGrid {
    fn new(tbl: &ParsedTable, rows: Vec<usize>, tokens: &TokenBuffer, doc: &Document) -> Self {
        let mut grid = Self { origins: Vec::with_capacity(rows.len()), looks: BTreeMap::new(), rows };
        for (k, &r) in grid.rows.iter().enumerate() {
            let mut above = match k.checked_sub(1) {
                Some(p) if grid.rows[p] + 1 == r => {
                    tbl.rows[r - 1].cells.iter().zip(&grid.origins[p]).peekable()
                }
                _ => [].iter().zip(&[]).peekable(),
            };
            let mut origins = Vec::with_capacity(tbl.rows[r].cells.len());
            for (ci, cell) in tbl.rows[r].cells.iter().enumerate() {
                while above.next_if(|(c, _)| c.col_idx < cell.col_idx).is_some() {}
                let upper = above.peek().filter(|(c, _)| c.col_idx == cell.col_idx).map(|(_, o)| **o);
                origins.push(match (cell.covered_from_above, upper) {
                    (false, _) => (r, ci),
                    (true, Some(origin)) => origin,
                    // The cell starts on an earlier page.
                    (true, None) => span_origin(tbl, r, cell.col_idx).unwrap_or((r, ci)),
                });
            }
            for &(r, ci) in &origins {
                grid.looks.entry((r, ci)).or_insert_with(|| match &tokens[tbl.rows[r].cells[ci].code_tok] {
                    Token::RawVariable(rv) => {
                        CellCode::parse(rv).map(|c| c.look(doc.wpd_prefix())).unwrap_or_default()
                    }
                    _ => CellLook::default(),
                });
            }
            grid.origins.push(origins);
        }
        grid
    }

    /// Last grid row of the cell that starts or continues at grid row `k`.
    fn span_end(&self, tbl: &ParsedTable, k: usize, ci: usize) -> usize {
        let origin = self.origins[k][ci];
        let col = tbl.rows[self.rows[k]].cells[ci].col_idx;
        let mut end = k;
        while let Some(&r) = self.rows.get(end + 1) {
            let at = tbl.rows[r].cells.partition_point(|c| c.col_idx < col);
            if r != self.rows[end] + 1 || self.origins[end + 1].get(at) != Some(&origin) {
                break;
            }
            end += 1;
        }
        end
    }

    /// For both ends of each side of the cell in the rows `k..=end` and columns `c0..c1`: whether the line
    /// across that end goes on into the neighbour behind the side.
    fn crossings(&self, tbl: &ParsedTable, k: usize, end: usize, (c0, c1): (usize, usize), columns: usize) -> [[bool; 2]; 4] {
        // A line between the cells of row `k` stands at the left edge of column `c`.
        let upright = |k: Option<usize>, c: usize| {
            k.and_then(|k| self.rows.get(k)).is_some_and(|&r| {
                c == 0 || c == columns || tbl.rows[r].cells.iter().any(|cell| cell.col_idx == c)
            })
        };
        // A cell with a line of its own there, one stroke thick, has none that goes on.
        let is_thin = |k: Option<usize>, c: usize, side: usize| {
            k.and_then(|k| self.rows.get(k).zip(self.origins.get(k))).is_some_and(|(&r, origins)| {
                let at = tbl.rows[r].cells.iter().position(|x| (x.col_idx..x.col_idx + x.col_span).contains(&c));
                let look = at.and_then(|i| self.looks.get(origins.get(i)?));
                look.is_some_and(|l| matches!(&l.sides[side], Side::Line(l) if l.is_one_stroke()))
            })
        };
        // The cell in column `c` of row `k` begins there, or the table ends above it.
        let level = |k: usize, c: Option<usize>| {
            c.filter(|&c| c < columns && !is_thin(Some(k), c, TOP) && !is_thin(k.checked_sub(1), c, BOTTOM)).is_some_and(|c| {
                self.rows.get(k).is_none_or(|&r| {
                    k == 0 || tbl.rows[r].cells.iter().any(|x| (x.col_idx..x.col_idx + x.col_span).contains(&c) && !x.covered_from_above)
                })
            })
        };
        let mut out = [[false; 2]; 4];
        out[TOP] = [upright(k.checked_sub(1), c0), upright(k.checked_sub(1), c1)];
        out[BOTTOM] = [upright(Some(end + 1), c0), upright(Some(end + 1), c1)];
        out[LEFT] = [level(k, c0.checked_sub(1)), level(end + 1, c0.checked_sub(1))];
        out[RIGHT] = [level(k, Some(c1)), level(end + 1, Some(c1))];
        out
    }

    /// The pieces of a horizontal side between the columns `c0..c1` next to grid row `k`.
    fn row_sides(
        &self,
        tbl: &ParsedTable,
        k: Option<usize>,
        (c0, c1): (usize, usize),
        x_edges: &[i32],
        side: usize,
    ) -> Vec<(i32, i32, Option<&Side>)> {
        let mut out = Vec::new();
        let mut at = c0;
        if let Some(k) = k.filter(|&k| k < self.rows.len()) {
            let cells = &tbl.rows[self.rows[k]].cells;
            let first = cells.partition_point(|c| c.col_idx + c.col_span <= c0);
            for (cell, origin) in cells.iter().zip(&self.origins[k]).skip(first) {
                if cell.col_idx >= c1 {
                    break;
                }
                let end = (cell.col_idx + cell.col_span).min(c1);
                out.push((x_edges[at], x_edges[end], self.looks.get(origin).map(|l| &l.sides[side])));
                at = end;
            }
        }
        if at < c1 {
            out.push((x_edges[at], x_edges[c1], None));
        }
        out
    }
}

/// The cell above `row` that covers column `col`.
fn span_origin(tbl: &ParsedTable, row: usize, col: usize) -> Option<(usize, usize)> {
    for r in (row.saturating_sub(255)..row).rev() {
        let ci = tbl.rows[r].cells.binary_search_by_key(&col, |c| c.col_idx).ok()?;
        let cell = &tbl.rows[r].cells[ci];
        if !cell.covered_from_above {
            return (r + cell.row_span > row).then_some((r, ci));
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn layout_table_on_page(
    doc: &Document,
    tokens: &TokenBuffer,
    tbl: &ParsedTable,
    resume: Option<&TableResume>,
    start_y_wpu: i32,
    fit: Option<PageFit>,
    base_state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    cursor_tok: Option<usize>,
    nest_depth: usize,
    notes: &BlockNotes,
) -> TablePageOutput {
    // Boxes of the page beside the table: WP 8.1 sets the text of each cell in the room they
    // leave in it, and below them if there is none.
    let beside = base_state.beside_boxes.clone();
    let without_boxes;
    let base_state = if beside.is_empty() {
        base_state
    } else {
        without_boxes = LayoutState { beside_boxes: Rc::default(), ..base_state.clone() };
        &without_boxes
    };
    let start_row = resume.map_or(0, |tr| tr.next_row_idx);
    let row_continued = resume.is_some_and(|tr| tr.row_continued);
    let carry_in: &[(usize, usize, i32)] = resume.map_or(&[], |tr| &tr.carry);
    let carried_from = |r: usize, ci: usize| -> Option<i32> {
        carry_in.iter().find(|c| c.0 == r && c.1 == ci).map(|c| c.2)
    };
    let page_lines_empty = fit.map_or(true, |f| f.page_is_empty);
    let stop_at_y = fit.map(|f| f.bottom_wpu());

    let x_edges = table_column_edges(tbl, base_state);
    let num_cols = tbl.columns.len();
    let fb = default_metrics_for(base_state, metrics);
    let num_rows = tbl.rows.len();
    let margins = |r: usize| -> (i32, i32) {
        let f = &tbl.rows[r].format;
        (
            f.margin_top_wpu.map_or(DEFAULT_ROW_MARGIN_TOP, i32::from),
            f.margin_bottom_wpu.map_or(DEFAULT_ROW_MARGIN_BOTTOM, i32::from),
        )
    };
    let fixed_height =
        |r: usize| tbl.rows[r].format.fixed_height_wpu.map(|h| i32::from(h).max(MIN_ROW_WPU));

    // Every header row above the first row of this page is repeated.
    let mut header_rows: Vec<usize> =
        (0..start_row.min(num_rows)).filter(|&r| tbl.rows[r].format.is_header).collect();
    if carry_in.iter().any(|c| tbl.rows[c.0].format.is_header) {
        header_rows.clear();
    }

    // Lay out the rows relative to y=0 to compute exact row heights (incl. row_span).
    let mut cell_outs: Vec<Vec<Option<Rc<RegionLayoutOutput>>>> = Vec::with_capacity(num_rows);
    let mut row_heights = vec![MIN_ROW_WPU; num_rows];
    let mut cursor_claimed = false;
    // Fonts, line spacing, colours and tabs set in a cell stay in force in the cells after it.
    let mut flow = base_state.clone();
    let mut flow_tok = tbl.rows_tok;
    // What an earlier page has laid out is not laid out again.
    let scratch = notes.scratch.filter(|_| fit.is_some());
    let mut earlier_flow = scratch.and_then(|s| s.table_flow(tbl.rows_tok, base_state));
    let mut row_flows: Vec<(usize, usize, LayoutState)> = Vec::new();
    let mut header_h = 0;
    let mut body_h = 0;
    let mut open_until = 0;
    // Cells that span rows: last row, first row and index.
    let mut open_spans: Vec<(usize, usize, usize)> = Vec::new();

    for (r, row) in tbl.rows.iter().enumerate() {
        let mut row_outs = Vec::with_capacity(row.cells.len());
        let is_repeated_hdr = header_rows.binary_search(&r).is_ok();
        let row_done = r < start_row && !is_repeated_hdr;
        if row_done && !carry_in.iter().any(|c| c.0 == r) {
            cell_outs.push(row_outs);
            continue;
        }
        if let Some(f) = fit {
            // Rows that cannot start on this page are not needed.
            if r > start_row && body_h > f.body_height_wpu && r >= open_until {
                break;
            }
            // Headers that fill the page would block all progress.
            if is_repeated_hdr && header_h > f.body_height_wpu {
                header_rows.clear();
                cell_outs.push(row_outs);
                continue;
            }
        }
        let (pad_top, pad_bottom) = margins(r);
        let mut height = MIN_ROW_WPU;
        let mut has_text = false;
        for (ci, cell) in row.cells.iter().enumerate() {
            // Cells finished on an earlier page are not laid out again.
            let started_earlier = row_done || (r == start_row && row_continued);
            let from = carried_from(r, ci);
            if cell.covered_from_above || (started_earlier && from.is_none()) {
                row_outs.push(None);
                continue;
            }
            let c0 = cell.col_idx.min(num_cols - 1);
            let c1 = (cell.col_idx + cell.col_span).clamp(c0 + 1, num_cols);
            let x0 = x_edges[c0] + i32::from(tbl.columns[c0].margin_left_wpu);
            // A cell over several columns has both margins of its first (print of `invoice1.wpt`).
            let x1 = (x_edges[c1] - i32::from(tbl.columns[c0].margin_right_wpu)).max(x0 + 12);
            if !is_repeated_hdr {
                if let Some((tok, state)) = earlier_flow.take().filter(|e| e.0 <= cell.start_tok) {
                    (flow_tok, flow) = (tok, state);
                }
            }
            flow.apply_table_codes(doc, tokens, flow_tok..cell.start_tok);
            flow_tok = cell.start_tok;
            if scratch.is_some() && row_flows.last().is_none_or(|f| f.0 != r) {
                row_flows.push((r, flow_tok, flow.clone()));
            }
            let text = match &tokens[cell.code_tok] {
                Token::RawVariable(rv) => crate::native_table::text_format(rv),
                _ => CellText::default(),
            };
            let mut state = table_cell_state(&flow, &tbl.columns[c0], &text, x1 - x0, metrics);
            if !beside.is_empty() && from.is_none() {
                let row_top = start_y_wpu + header_h + if is_repeated_hdr { 0 } else { body_h };
                let in_cell = beside.iter().filter(|e| e.x1_wpu > x0 && e.x0_wpu < x1 && e.y1_wpu > row_top);
                state.beside_boxes =
                    in_cell.map(|e| BoxExclusion { y0_wpu: e.y0_wpu - row_top, y1_wpu: e.y1_wpu - row_top, ..*e }).collect();
            }
            if advance::to_height_on_page(tokens, cell.start_tok..cell.end_tok) {
                state.region_top_wpu += start_y_wpu + header_h + if is_repeated_hdr { 0 } else { body_h };
            }
            let cursor = if is_repeated_hdr || cursor_claimed { None } else { cursor_tok };
            let lay = || {
                layout_region_lines(
                    doc,
                    tokens,
                    cell.start_tok,
                    cell.end_tok,
                    x0,
                    x1,
                    pad_top,
                    None,
                    false,
                    &state,
                    metrics,
                    options,
                    cursor,
                    nest_depth,
                    notes,
                )
            };
            let mut out = match scratch {
                Some(s) => {
                    let key = (cell.start_tok, cell.end_tok, x0, x1, pad_top, cursor);
                    s.region(key, &state, notes, lay)
                }
                None => Rc::new(lay()),
            };
            // Only one cell owns the cursor, even when its line is placed on a later page.
            cursor_claimed |= out.cursor.is_some();
            if row.format.single_line {
                clip_cell(&mut out, 0);
            } else if let Some(h) = fixed_height(r).filter(|_| cell.row_span <= 1) {
                clip_cell(&mut out, h - pad_bottom);
            }
            if cell.row_span <= 1 {
                has_text = true;
                height = height.max(out.end_y_wpu - from.unwrap_or(0) + pad_bottom);
            }
            row_outs.push(Some(out));
        }
        if !has_text && !(r == start_row && row_continued) {
            height = height.max(pad_top + fb.line_height_wpu + pad_bottom);
        }
        row_heights[r] = match fixed_height(r) {
            Some(h) if !(r == start_row && row_continued) => h,
            _ => height,
        };
        cell_outs.push(row_outs);

        // Apply the deficits of vertical spans that end here to the last row that can grow.
        for (ci, c) in row.cells.iter().enumerate() {
            open_until = open_until.max(r + c.row_span);
            if c.row_span > 1 && !c.covered_from_above {
                open_spans.push(((r + c.row_span).min(num_rows) - 1, r, ci));
            }
        }
        let first_of_page = if is_repeated_hdr { r } else { start_row };
        let ending: Vec<_> = open_spans.iter().filter(|s| s.0 == r).copied().collect();
        open_spans.retain(|s| s.0 != r);
        for (_, or, oci) in ending {
            let Some(Some(out)) = cell_outs.get_mut(or).and_then(|v| v.get_mut(oci)) else {
                continue;
            };
            let bottom_pad = margins(or).1;
            let need = out.end_y_wpu - carried_from(or, oci).unwrap_or(0) + bottom_pad;
            let first = or.max(first_of_page).min(r);
            let have: i32 = row_heights[first..=r].iter().sum();
            if have < need {
                match (first..=r).rev().find(|&k| fixed_height(k).is_none()) {
                    Some(k) => row_heights[k] += need - have,
                    None => clip_cell(out, carried_from(or, oci).unwrap_or(0) + have - bottom_pad),
                }
            }
        }
        if is_repeated_hdr {
            header_h += row_heights[r];
        } else if r >= start_row {
            body_h += row_heights[r];
        }
    }
    cell_outs.resize_with(num_rows, Vec::new);

    let mut cur_y = start_y_wpu;
    let mut row_y_pos = vec![0i32; num_rows];
    let mut end_row = start_row;

    if !header_rows.is_empty() {
        let next_h = row_heights.get(start_row).copied().unwrap_or(0);
        let one_line = fb.line_height_wpu + DEFAULT_ROW_MARGIN_TOP + DEFAULT_ROW_MARGIN_BOTTOM;
        if stop_at_y.is_some_and(|max_y| start_y_wpu + header_h + next_h.min(one_line) > max_y) {
            // Headers that leave no room for a body row would block all progress.
            header_rows.clear();
        } else {
            for &r in &header_rows {
                row_y_pos[r] = cur_y;
                cur_y += row_heights[r];
            }
        }
    }

    // Rows joined by a vertical span move to the next page together when they fit on one.
    let group_end = |r: usize| -> usize {
        let mut end = r + 1;
        let mut k = r;
        while k < end {
            for cell in tbl.rows[k].cells.iter().filter(|c| !c.covered_from_above) {
                end = end.max((k + cell.row_span).min(num_rows));
            }
            k += 1;
        }
        // So do rows under Block Protect.
        let protected = tbl.protected.iter().filter(|p| p.0 == r).map(|p| (p.1 + 1).min(num_rows)).max();
        match (protected, fit) {
            (Some(to), Some(f)) if to > end && row_heights[r..to].iter().sum::<i32>() <= f.body_height_wpu => to,
            _ => end,
        }
    };
    let mut cur_group_end = start_row;
    let mut force_slice = false;
    // Footnotes referred to in the rows placed so far take their room from the rows below.
    let note_gap = NoteSpace::of(&base_state.footnote_options, doc);
    let mut footnotes_h = fit.map_or(0, |f| f.footnotes_h_wpu);
    let row_footnotes = |rows: std::ops::Range<usize>| -> Vec<Vec<LayoutLine>> {
        let cells = || tbl.rows[rows.clone()].iter().flat_map(|r| r.cells.iter());
        let first = cells().map(|c| c.start_tok).min().unwrap_or(0);
        let last = cells().map(|c| c.end_tok).max().unwrap_or(0);
        notes.footnotes_in(first..last.max(first))
    };
    for r in start_row..num_rows {
        let rh = row_heights[r];
        let pad_bottom = margins(r).1;
        if let Some(f) = fit {
            let bottom = f.max_y_wpu.saturating_sub(footnotes_h);
            let can_break = r > start_row || !page_lines_empty;
            if tbl.rows[r].hard_page_before && r > start_row {
                break;
            }
            // A row taller than a page is divided; every other row stays whole.
            let mut must_divide = rh > f.body_height_wpu;
            if r >= cur_group_end {
                cur_group_end = group_end(r);
                let group_h: i32 = row_heights[r..cur_group_end].iter().sum();
                let start_in_place =
                    must_divide && tbl.rows[r].format.divide_across_pages && cur_group_end == r + 1;
                let group_fits = footnotes_allow_line(
                    footnotes_h,
                    &row_footnotes(r..cur_group_end),
                    note_gap,
                    f.max_y_wpu.saturating_sub(cur_y + group_h),
                );
                if can_break && !start_in_place && !group_fits {
                    break;
                }
            }
            if cur_y + rh > bottom {
                must_divide |= !can_break;
                let mut avail = bottom - cur_y;
                if must_divide {
                    // Leave up to half of the space to the notes of the part placed here.
                    let mut part_notes = Vec::new();
                    for (ci, o) in cell_outs[r].iter().enumerate() {
                        let Some(o) = o else { continue };
                        let from = carried_from(r, ci).unwrap_or(0);
                        let part = slice_region(o, from, avail - pad_bottom, false);
                        notes.add_to_page(&part.lines, &mut part_notes, &mut Vec::new(), &mut false);
                    }
                    let notes_h = footnote_block_add(footnotes_h, &part_notes, note_gap) - footnotes_h;
                    avail -= notes_h.min(avail.max(0) / 2);
                }
                let line_fits = |out: &RegionLayoutOutput, from: i32| {
                    !slice_region(out, from, avail - pad_bottom, false).lines.is_empty()
                };
                let any_fits = cell_outs[r].iter().enumerate().any(|(ci, o)| {
                    o.as_ref().is_some_and(|o| line_fits(o, carried_from(r, ci).unwrap_or(0)))
                });
                if can_break && (!must_divide || !any_fits) {
                    break;
                }
                force_slice = r == start_row && !any_fits;
                row_heights[r] = avail.max(120);
                row_y_pos[r] = cur_y;
                cur_y += row_heights[r];
                end_row = r + 1;
                break;
            }
        }
        row_y_pos[r] = cur_y;
        cur_y += rh;
        end_row = r + 1;
        // Notes of a continued row may stand on an earlier page already.
        if fit.is_some() && !(r == start_row && row_continued) {
            footnotes_h = footnote_block_add(footnotes_h, &row_footnotes(r..r + 1), note_gap);
        }
    }

    if end_row == start_row && num_rows > start_row {
        return TablePageOutput {
            lines: Vec::new(),
            fills: Vec::new(),
            rules: Vec::new(),
            end_y_wpu: start_y_wpu,
            cursor: None,
            repeated_lines: 0,
            resume: None,
            deferred_to_next_page: true,
        };
    }

    let mut sink = TableSink::default();
    let first_body = header_rows.len();
    let mut page_rows = header_rows;
    page_rows.extend(start_row..end_row);
    let grid = TableGrid::new(tbl, page_rows, tokens, doc);

    let mut repeated_lines = 0usize;
    for k in 0..grid.rows.len() {
        let r = grid.rows[k];
        if k == first_body {
            repeated_lines = sink.lines.len();
        }
        let ry = row_y_pos[r];
        for (ci, cell) in tbl.rows[r].cells.iter().enumerate() {
            let origin = grid.origins[k][ci];
            let is_continued = k == first_body && cell.covered_from_above;
            if cell.covered_from_above && !is_continued {
                continue;
            }
            let c0 = cell.col_idx.min(num_cols - 1);
            let c1 = (cell.col_idx + cell.col_span).clamp(c0 + 1, num_cols);
            let end = grid.span_end(tbl, k, ci);
            let end_r = grid.rows[end];
            let by1 = row_y_pos[end_r] + row_heights[end_r];
            let rect = [x_edges[c0], ry, x_edges[c1], by1];
            let Some(look) = grid.looks.get(&origin) else { continue };
            let mut neighbors: [Vec<(i32, i32, Option<&Side>)>; 4] = Default::default();
            neighbors[TOP] = grid.row_sides(tbl, k.checked_sub(1), (c0, c1), &x_edges, BOTTOM);
            neighbors[BOTTOM] = grid.row_sides(tbl, Some(end + 1), (c0, c1), &x_edges, TOP);
            for kk in k..=end {
                let row = &tbl.rows[grid.rows[kk]].cells;
                let at = row.partition_point(|c| c.col_idx < cell.col_idx);
                let y = row_y_pos[grid.rows[kk]];
                let y1 = y + row_heights[grid.rows[kk]];
                let side = |i: Option<usize>, side: usize| {
                    grid.looks.get(grid.origins[kk].get(i?)?).map(|l| &l.sides[side])
                };
                neighbors[LEFT].push((y, y1, side(at.checked_sub(1), RIGHT)));
                neighbors[RIGHT].push((y, y1, side(Some(at + 1), LEFT)));
            }
            // The fill begins inside the border of the table, with the lines of the cells (WP's print); the room
            // between the strokes of a line stays free.
            let crossed = grid.crossings(tbl, k, end, (c0, c1), num_cols);
            let frame = CellFrame { rect, look, neighbors, crossed };
            if let Some(rgb) = look.fill.unwrap_or(tbl.look.fill) {
                let [left, top, right, bottom] = tbl.look.inside(&frame);
                sink.fills.push(LayoutRect {
                    x_wpu: left,
                    y_wpu: top,
                    width_wpu: (right - left).max(1),
                    height_wpu: (bottom - top).max(1),
                    rgb,
                });
            }
            tbl.look.draw_lines(&frame, &mut sink.rules);

            // A cell that started on an earlier page goes on where it stopped.
            let from = carried_from(origin.0, origin.1);
            if is_continued && from.is_none() {
                continue;
            }
            let Some(out) = cell_outs[origin.0].get_mut(origin.1).and_then(Option::take) else {
                continue;
            };
            let pad_bottom = margins(origin.0).1;
            let from = from.unwrap_or(0);
            let mut dy = ry;
            let spare = by1 - ry - pad_bottom - out.end_y_wpu;
            if from == 0 && spare > 0 {
                dy += match look.text.vert_align {
                    crate::codes::TableVertAlign::Top => 0,
                    crate::codes::TableVertAlign::Center => spare / 2,
                    crate::codes::TableVertAlign::Bottom => spare,
                };
            }
            let is_cut = fit.is_some() && by1 - dy < out.end_y_wpu - from + pad_bottom;
            // The first line of a row with a fixed height is shown even if it does not fit.
            let is_whole = fixed_height(origin.0).is_some() && row_heights[r] == fixed_height(r).unwrap_or(0);
            let avail = if is_cut && !is_whole { by1 - dy - pad_bottom } else { i32::MAX };
            sink.place(rect, &out, origin, from, avail, dy, force_slice);
        }
    }

    // The last row stays open while a cell that ends in it still has content to place.
    let last_row_open = end_row > start_row
        && sink
            .carry
            .iter()
            .any(|&(r, ci, _)| r + tbl.rows[r].cells[ci].row_span <= end_row || end_row == num_rows);
    let resume = (last_row_open || end_row < num_rows).then(|| TableResume {
        table_start_tok: 0,
        next_row_idx: if last_row_open { end_row - 1 } else { end_row },
        row_continued: last_row_open,
        carry: sink.carry,
    });
    if let Some(s) = scratch {
        // Keep the cells later pages show again, and the state before the first one still open.
        let mut keep = BTreeSet::new();
        let mut first = usize::MAX;
        if let Some(res) = &resume {
            let next = res.carry.iter().map(|c| c.0).fold(res.next_row_idx, usize::min);
            let at = row_flows.partition_point(|f| f.0 <= next);
            if let Some((_, tok, flow)) = row_flows.drain(..at).next_back() {
                s.keep_table_flow(tbl.rows_tok, base_state, tok, flow);
            }
            first = tbl.rows.get(end_row).and_then(|r| r.cells.first()).map_or(first, |c| c.start_tok);
            let headers = tbl.rows[..end_row].iter().filter(|r| r.format.is_header);
            keep.extend(headers.flat_map(|r| r.cells.iter()).map(|c| c.start_tok));
            keep.extend(res.carry.iter().map(|&(r, ci, _)| tbl.rows[r].cells[ci].start_tok));
        }
        s.retain_regions(|tok| tok >= first || keep.contains(&tok));
    }

    TablePageOutput {
        lines: sink.lines,
        fills: sink.fills,
        rules: sink.rules.into_iter().collect(),
        end_y_wpu: cur_y,
        cursor: sink.cursor,
        repeated_lines,
        resume,
        deferred_to_next_page: false,
    }
}

struct ColumnsPageOutput {
    lines: Vec<LayoutLine>,
    fills: Vec<LayoutRect>,
    rules: Vec<LayoutRule>,
    end_y_wpu: i32,
    cursor: Option<LayoutCursor>,
    next_tok: usize,
    overflowed: bool,
    turn_off_columns: bool,
    /// Table split at `next_tok` that continues on the next page.
    table_resume: Option<TableResume>,
    /// Consumed heights of a parallel row split at `next_tok` (empty when the row starts fresh).
    parallel_resume: Vec<i32>,
    /// Indents of the paragraph that goes on at `next_tok`.
    indents: Indents,
    /// Footnotes that stand below the columns, not at the foot of the page.
    notes: ColumnNotes,
}

/// Whether the code at `at` is one of the hard columns WP writes where columns end (`D0 1A`): only
/// codes stand between it and the end of the columns. With text behind it, it is a break like any
/// other. WP 8.1 writes such files when it opens a WP 5.1 file with margins set within columns.
fn ends_the_columns(tokens: &TokenBuffer, at: usize) -> bool {
    let code = |i: usize| match &tokens[i] {
        Token::RawVariable(rv) => Some(rv),
        _ => None,
    };
    if !code(at).is_some_and(|rv| rv.is_terminating_hard_column()) {
        return false;
    }
    for i in at + 1..tokens.len() {
        match (code(i), &tokens[i]) {
            (_, Token::HardPage) => return true,
            (Some(rv), _) if rv.is_hard_page() || rv.column_def_info().is_some() => return true,
            (Some(rv), _) if rv.is_terminating_hard_column() => {}
            (_, t) if t.is_paragraph_end() || t.to_plain_text().is_some() => return false,
            _ => {}
        }
    }
    true
}

/// End of the column text that starts at `start_tok` (next Column Define/Off, HardPage, or EOF).
fn columns_region_end(tokens: &TokenBuffer, start_tok: usize) -> usize {
    (start_tok..tokens.len())
        .find(|&i| match &tokens[i] {
            Token::HardPage => true,
            Token::RawVariable(rv) => rv.is_hard_page() || rv.column_def_info().is_some(),
            _ => false,
        })
        .unwrap_or(tokens.len())
}

#[allow(clippy::too_many_arguments)]
fn layout_columns_on_page(
    doc: &Document,
    tokens: &TokenBuffer,
    start_tok: usize,
    def: &ColumnDef,
    start_y_wpu: i32,
    fit: PageFit,
    base_state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    cursor_tok: Option<usize>,
    notes: &BlockNotes,
) -> ColumnsPageOutput {
    let body_bottom_wpu = fit.bottom_wpu();
    // Find end of this column region (next Column Define/Off, HardPage, or EOF).
    let mut region_end = start_tok;
    let mut turn_off_columns = false;
    let mut region_end_after = start_tok;
    while region_end < tokens.len() {
        match &tokens[region_end] {
            Token::HardPage => {
                region_end_after = region_end;
                break;
            }
            Token::RawVariable(rv) if rv.is_hard_page() => {
                region_end_after = region_end;
                break;
            }
            Token::RawVariable(rv) => {
                if let Some(opt_def) = rv.column_def_info() {
                    if opt_def.is_none() {
                        turn_off_columns = true;
                        region_end_after = region_end + 1;
                    } else {
                        region_end_after = region_end;
                    }
                    break;
                }
            }
            _ => {}
        }
        region_end += 1;
        region_end_after = region_end;
    }

    let cols = def.resolve_columns(
        base_state.margin_left_wpu,
        base_state.margin_right_wpu,
        base_state.page_width_wpu,
    );
    let num_cols = cols.len().max(1);
    let mut out_lines = Vec::new();
    let mut out_fills = Vec::new();
    let mut out_rules = Vec::new();
    let mut cursor_pos: Option<LayoutCursor> = None;
    let fb = default_metrics_for(base_state, metrics);
    // Space below each row of columns, also below the last one when other text follows: lines in the
    // font at the end of the row.
    let row_gap_wpu = |at_end: &LayoutState| {
        at_end.space_between_column_rows(def, metrics)
    };
    let ends_with_code = tokens.get(region_end).is_some_and(
        |t| matches!(t, Token::RawVariable(rv) if !rv.is_hard_page()),
    );
    let below_last_row = |y: i32, at_end: &LayoutState| {
        if ends_with_code { (y + row_gap_wpu(at_end)).min(body_bottom_wpu.max(y)) } else { y }
    };

    match def.col_type {
        ColumnType::Newspaper | ColumnType::BalancedNewspaper => {
            let mut pos = start_tok;
            let mut cur_y = start_y_wpu;
            let mut overflowed = false;
            let mut table_resume = base_state.table_resume.clone();
            let mut col_state = base_state.clone();
            let mut column_notes = ColumnNotes::default();
            // A break behind the last column starts a new row of columns below the longest one.
            while pos < region_end {
                let row_fit = PageFit { page_is_empty: fit.page_is_empty && out_lines.is_empty(), ..fit };
                if !row_fit.page_is_empty && cur_y + fb.line_height_wpu > body_bottom_wpu && cur_y > start_y_wpu {
                    overflowed = true;
                    break;
                }
                if def.col_type == ColumnType::BalancedNewspaper {
                    // Here every break ends the row.
                    let row = balanced_row(
                        doc, tokens, pos..region_end, &cols, cur_y, row_fit, &col_state, metrics, options,
                        if cursor_pos.is_none() { cursor_tok } else { None }, notes, &mut column_notes,
                    );
                    if let Some(row) = row {
                        let base_li = out_lines.len();
                        out_lines.extend(row.lines.into_iter().map(|mut l| {
                            l.line_index += base_li;
                            l
                        }));
                        out_fills.extend(row.fills);
                        out_rules.extend(row.rules);
                        cursor_pos = cursor_pos.or(row.cursor.map(|mut c| {
                            c.line_index += base_li;
                            c
                        }));
                        col_state.pass_columns(doc, tokens, pos..row.next_tok, Some(row.indents));
                        pos = row.next_tok;
                        let empty = row.end_y_wpu <= cur_y;
                        cur_y = row.end_y_wpu;
                        if row.overflowed {
                            column_notes.finish_row(cur_y);
                            overflowed = true;
                            break;
                        }
                        column_notes.finish_row(cur_y);
                        if pos < region_end && !column_notes.is_empty() {
                            // As behind the columns, other text starts on the next page.
                            overflowed = true;
                            break;
                        }
                        if !empty {
                            cur_y = if pos < region_end { cur_y + row_gap_wpu(&col_state) } else { below_last_row(cur_y, &col_state) };
                        }
                        continue;
                    }
                }
                col_state.table_resume = table_resume.take();
                let mut max_y = cur_y;
                for (ci, &(cx, cw)) in cols.iter().enumerate() {
                    if pos >= region_end {
                        break;
                    }
                    let fill = |fit: PageFit| {
                        layout_region_lines(
                            doc,
                            tokens,
                            pos,
                            region_end,
                            cx,
                            cx + cw,
                            cur_y,
                            Some(fit),
                            true,
                            &col_state,
                            metrics,
                            options,
                            if cursor_pos.is_none() { cursor_tok } else { None },
                            0,
                            notes,
                        )
                    };
                    let out = column_notes.fill((cx, cw), row_fit, notes, fill);
                    // The text of one code, such as a merge command, may need more lines than a column
                    // has. The rest is left out: starting again with the code would never end.
                    let code_is_cut =
                        out.stopped_at_tok <= pos && !out.lines.is_empty() && out.table_resume.is_none();
                    let base_li = out_lines.len();
                    let mut out = out;
                    para_border::draw_in_region(out.frames, &mut out.lines, &mut out.fills, &mut out.rules);
                    for (k, mut l) in out.lines.into_iter().enumerate() {
                        l.line_index = base_li + k;
                        out_lines.push(l);
                    }
                    out_fills.extend(out.fills);
                    out_rules.extend(out.rules);
                    if cursor_pos.is_none() {
                        if let Some(mut c) = out.cursor {
                            c.line_index += base_li;
                            cursor_pos = Some(c);
                        }
                    }
                    max_y = max_y.max(out.end_y_wpu);
                    let from = pos;
                    let indents = out.indents;
                    col_state.table_resume = out.table_resume;
                    match out.stopped_reason {
                        RegionStopReason::EndOfSlice | RegionStopReason::TerminatingHardColumn => {
                            pos = region_end;
                        }
                        RegionStopReason::HardColumn => {
                            pos = out.stopped_at_tok;
                            if def.col_type == ColumnType::BalancedNewspaper {
                                break;
                            }
                        }
                        RegionStopReason::OverflowY => {
                            pos = if code_is_cut { pos + 1 } else { out.stopped_at_tok };
                            overflowed = ci + 1 == num_cols && pos < region_end;
                        }
                    }
                    col_state.pass_columns(doc, tokens, from..pos, Some(indents));
                }
                table_resume = col_state.table_resume.take();
                let empty = max_y <= cur_y;
                cur_y = max_y;
                column_notes.finish_row(cur_y);
                overflowed |= pos < region_end && !column_notes.is_empty();
                if overflowed {
                    break;
                }
                if !empty {
                    cur_y = if pos < region_end { cur_y + row_gap_wpu(&col_state) } else { below_last_row(cur_y, &col_state) };
                }
            }
            if !column_notes.is_empty() {
                if fit.footnotes_h_wpu > 0 {
                    // Notes of the page and of a column do not stand on one page.
                    return ColumnsPageOutput {
                        lines: Vec::new(),
                        fills: Vec::new(),
                        rules: Vec::new(),
                        end_y_wpu: start_y_wpu,
                        cursor: None,
                        next_tok: start_tok,
                        overflowed: true,
                        turn_off_columns: false,
                        table_resume: base_state.table_resume.clone(),
                        parallel_resume: Vec::new(),
                        indents: base_state.indents,
                        notes: ColumnNotes::default(),
                    };
                }
                if region_end < tokens.len() {
                    // Text after the columns starts on the next page.
                    cur_y = body_bottom_wpu;
                }
            }
            ColumnsPageOutput {
                lines: out_lines,
                fills: out_fills,
                rules: out_rules,
                end_y_wpu: cur_y,
                cursor: cursor_pos,
                next_tok: if overflowed { pos } else { region_end_after },
                overflowed,
                turn_off_columns: !overflowed && turn_off_columns,
                table_resume,
                parallel_resume: Vec::new(),
                indents: col_state.indents,
                notes: column_notes,
            }
        }
        ColumnType::Parallel | ColumnType::ParallelBlockProtect => {
            // Split region on [HCol] (0xD0 0x07/0x08), stripping [THCol] (0xD0 0x1A).
            let mut cells: Vec<(usize, usize)> = Vec::new();
            let mut cs = start_tok;
            for i in start_tok..region_end {
                if let Token::RawVariable(rv) = &tokens[i] {
                    if ends_the_columns(tokens, i) {
                        if i > cs || cells.is_empty() {
                            cells.push((cs, i));
                        }
                        cs = region_end;
                        break;
                    }
                    if rv.is_hard_column() {
                        cells.push((cs, i));
                        cs = i + 1;
                    }
                }
            }
            if cs < region_end {
                cells.push((cs, region_end));
            }
            let mut cur_y = start_y_wpu;
            let mut overflowed = false;
            let mut next_tok = region_end_after;
            let num_rows = (cells.len() + num_cols - 1) / num_cols;
            let mut parallel_resume: Vec<i32> = Vec::new();
            let mut cursor_claimed = false;
            let mut col_state = base_state.clone();
            let mut passed = start_tok;
            for ri in 0..num_rows {
                let row_slice = &cells[ri * num_cols..((ri + 1) * num_cols).min(cells.len())];
                let mut row_outs = Vec::with_capacity(row_slice.len());
                let mut row_h = fb.line_height_wpu;
                for (ci, &(s, e)) in row_slice.iter().enumerate() {
                    let (cx, cw) = cols[ci];
                    let cursor = if cursor_claimed { None } else { cursor_tok };
                    col_state.pass_columns(doc, tokens, passed..s, None);
                    passed = s;
                    let lay = || {
                        let mut out = layout_region_lines(
                            doc,
                            tokens,
                            s,
                            e,
                            cx,
                            cx + cw,
                            0,
                            None,
                            true,
                            &col_state,
                            metrics,
                            options,
                            cursor,
                            0,
                            notes,
                        );
                        let frames = std::mem::take(&mut out.frames);
                        para_border::draw_in_region(frames, &mut out.lines, &mut out.fills, &mut out.rules);
                        out
                    };
                    let out = match notes.scratch {
                        Some(scr) => scr.region((s, e, cx, cx + cw, 0, cursor), &col_state, notes, lay),
                        None => Rc::new(lay()),
                    };
                    row_h = row_h.max(out.end_y_wpu);
                    cursor_claimed |= out.cursor.is_some();
                    row_outs.push(out);
                }
                // Content heights already placed on earlier pages.
                let consumed: &[i32] = if ri == 0 { &base_state.parallel_resume } else { &[] };
                let from = |ci: usize| consumed.get(ci).copied().unwrap_or(0);
                if !consumed.is_empty() {
                    row_h = row_outs
                        .iter()
                        .enumerate()
                        .map(|(ci, o)| (o.end_y_wpu - from(ci)).max(0))
                        .max()
                        .unwrap_or(0);
                }
                let mut split_avail = i32::MAX;
                let mut force = false;
                if cur_y + row_h > body_bottom_wpu {
                    let can_break = ri > 0 || !fit.page_is_empty;
                    let avail = body_bottom_wpu - cur_y;
                    let any_fits = row_outs.iter().enumerate().any(|(ci, o)| {
                        !slice_region(o, from(ci), avail, false).lines.is_empty()
                    });
                    // WP 8.1 lets parallel columns run on to the next page; block-protected rows
                    // move down whole and are divided only when taller than a page.
                    let protect = def.col_type == ColumnType::ParallelBlockProtect;
                    if can_break && (protect || !any_fits) {
                        overflowed = true;
                        next_tok = row_slice[0].0;
                        break;
                    }
                    split_avail = avail;
                    force = !any_fits;
                }
                let mut nexts = Vec::with_capacity(row_outs.len());
                let mut row_unfinished = false;
                for (ci, out) in row_outs.iter().enumerate() {
                    let mut part = slice_region(out, from(ci), split_avail, force);
                    row_unfinished |= part.next_from.is_some();
                    nexts.push(part.next_from.unwrap_or(i32::MAX));
                    let base_li = out_lines.len();
                    for (k, mut l) in part.lines.into_iter().enumerate() {
                        shift_line_xy(&mut l, 0, cur_y, base_li + k);
                        out_lines.push(l);
                    }
                    shift_rects_rules(&mut part.fills, &mut part.rules, 0, cur_y);
                    out_fills.extend(part.fills);
                    out_rules.extend(part.rules);
                    if cursor_pos.is_none() {
                        if let Some(mut c) = part.cursor {
                            c.line_index += base_li;
                            c.y_top_wpu += cur_y;
                            c.baseline_y_wpu += cur_y;
                            cursor_pos = Some(c);
                        }
                    }
                }
                if row_unfinished {
                    overflowed = true;
                    next_tok = row_slice[0].0;
                    parallel_resume = nexts;
                    cur_y = body_bottom_wpu;
                    break;
                }
                cur_y += row_h;
                let row_end = row_slice.last().map_or(passed, |cell| cell.1);
                col_state.pass_columns(doc, tokens, passed..row_end, None);
                passed = row_end;
                cur_y = if ri + 1 < num_rows { cur_y + row_gap_wpu(&col_state) } else { below_last_row(cur_y, &col_state) };
            }
            if let Some(scr) = notes.scratch {
                scr.retain_regions(|tok| overflowed && tok >= next_tok);
            }
            ColumnsPageOutput {
                lines: out_lines,
                fills: out_fills,
                rules: out_rules,
                end_y_wpu: cur_y,
                cursor: cursor_pos,
                next_tok,
                overflowed,
                turn_off_columns: !overflowed && turn_off_columns,
                table_resume: None,
                parallel_resume,
                indents: Indents::default(),
                notes: ColumnNotes::default(),
            }
        }
    }
}

/// Lay out the row of balanced columns that starts at `range.start` and ends at the next column
/// break. As in WP 8.1, each column takes lines until it is as high as the average of what is left
/// for it and the columns behind it, or until the page is full. Footnotes count with their column.
/// `None` if the columns have to be filled one after the other instead, because a table has to be split.
#[allow(clippy::too_many_arguments)]
fn balanced_row(
    doc: &Document,
    tokens: &TokenBuffer,
    range: std::ops::Range<usize>,
    cols: &[(i32, i32)],
    start_y_wpu: i32,
    fit: PageFit,
    base_state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    cursor_tok: Option<usize>,
    notes: &BlockNotes,
    column_notes: &mut ColumnNotes,
) -> Option<ColumnsPageOutput> {
    let variable = |i: usize| match &tokens[i] {
        Token::RawVariable(rv) => Some(rv),
        _ => None,
    };
    let is_break =
        |i: &usize| variable(*i).is_some_and(|rv| rv.is_hard_column() || (rv.group, rv.subgroup) == (0xD0, 0x1A));
    let row_end = range.clone().find(is_break).unwrap_or(range.end);
    if base_state.table_resume.is_some()
        || (range.start..row_end).any(|i| variable(i).is_some_and(|rv| rv.is_table_def_on()))
    {
        return None;
    }
    let (col0_x, col0_w) = cols[0];
    // The code that ends the row is included, so that an empty line before it counts.
    let flow_end = (row_end + 1).min(range.end);
    let flow_to = |bottom_wpu: i32| {
        layout_region_lines(
            doc,
            tokens,
            range.start,
            flow_end,
            col0_x,
            col0_x + col0_w,
            0,
            Some(PageFit { max_y_wpu: bottom_wpu, footnotes_h_wpu: 0, ..fit }),
            true,
            base_state,
            metrics,
            options,
            cursor_tok,
            0,
            notes,
        )
    };
    let room = (fit.bottom_wpu() - start_y_wpu).max(1);
    let count = i32::try_from(cols.len()).unwrap_or(1).max(1);
    // Text that cannot get on this page does not change where the columns end.
    let flow = flow_to(room.saturating_mul(count.saturating_add(1)));
    let total = flow.lines.len();
    let height = |i: usize| match flow.lines.get(i + 1) {
        Some(next) => next.y_top_wpu - flow.lines[i].y_top_wpu,
        None => flow.lines[i].line_height_wpu,
    };
    let space = NoteSpace::of(&notes.page_state.footnote_options, doc);
    let notes_at = |i: usize, column: (i32, i32)| notes.in_column(std::slice::from_ref(&flow.lines[i]), column);
    let mut left = (0..total).fold(0i32, |sum, i| sum.saturating_add(height(i)));
    left = left.saturating_add((0..total).fold(0, |block, i| footnote_block_add(block, &notes_at(i, cols[0]), space)));

    let mut lines = Vec::with_capacity(total);
    let (mut fills, mut rules) = (flow.fills.clone(), flow.rules.clone());
    let mut cursor = None;
    let mut max_y = start_y_wpu;
    let mut from = 0;
    for (ci, &(cx, cw)) in cols.iter().enumerate() {
        if from >= total {
            break;
        }
        let above = para_border::room_above(&flow.frames, &flow.lines[from]);
        let target = match count - ci as i32 {
            ..=1 => i32::MAX,
            n => left.saturating_add(above).saturating_add(n - 1) / n,
        };
        let (mut to, mut used, mut block) = (from, above, 0);
        while to < total && used.saturating_add(block) < target {
            used = used.saturating_add(height(to));
            block = footnote_block_add(block, &notes_at(to, (cx, cw)), space);
            to += 1;
        }
        // On an empty page a line stands even if it is higher than the page.
        let force = fit.page_is_empty && ci == 0;
        let fill = |fit: PageFit| {
            let mut placed: Vec<LayoutLine> = Vec::new();
            let mut y = start_y_wpu + above;
            for (li, line) in flow.lines.iter().enumerate().take(to).skip(from) {
                if y + line.line_height_wpu > fit.bottom_wpu() && !(force && placed.is_empty()) {
                    break;
                }
                let mut l = line.clone();
                shift_line_xy(&mut l, cx - col0_x, y - line.y_top_wpu, 0);
                y += height(li);
                placed.push(l);
            }
            let (own, end) = para_border::frames_in_column(&flow.frames, &flow.lines[from..], &placed, cx - col0_x);
            let (mut fills, mut rules) = (Vec::new(), Vec::new());
            para_border::draw_in_region(own, &mut placed, &mut fills, &mut rules);
            RegionLayoutOutput {
                frames: Vec::new(),
                lines: placed,
                fills,
                rules,
                end_y_wpu: y.max(end.unwrap_or(y)),
                cursor: None,
                stopped_at_tok: range.start,
                stopped_reason: RegionStopReason::EndOfSlice,
                table_resume: None,
                line_tops: LineTops::default(),
                indents: Indents::default(),
            }
        };
        let out = column_notes.fill((cx, cw), fit, notes, fill);
        let next = from + out.lines.len();
        if let Some(c) = flow.cursor.filter(|c| (from..next).contains(&c.line_index)) {
            let dy = out.lines[c.line_index - from].y_top_wpu - flow.lines[c.line_index].y_top_wpu;
            cursor = Some(LayoutCursor {
                line_index: lines.len() + c.line_index - from,
                x_wpu: c.x_wpu + cx - col0_x,
                y_top_wpu: c.y_top_wpu + dy,
                baseline_y_wpu: c.baseline_y_wpu + dy,
                ..c
            });
        }
        left = left.saturating_sub(out.end_y_wpu - start_y_wpu);
        max_y = max_y.max(out.end_y_wpu);
        fills.extend(out.fills);
        rules.extend(out.rules);
        for mut l in out.lines {
            l.line_index = lines.len();
            lines.push(l);
        }
        from = next;
    }
    let mut out = ColumnsPageOutput {
        lines,
        fills,
        rules,
        end_y_wpu: max_y,
        cursor,
        next_tok: flow_end,
        overflowed: false,
        turn_off_columns: false,
        table_resume: None,
        parallel_resume: Vec::new(),
        indents: Indents::default(),
        notes: ColumnNotes::default(),
    };
    if from < total {
        let next = &flow.lines[from];
        out.overflowed = true;
        out.next_tok = if from == 0 { range.start } else { next.start_token.max(range.start + 1) };
        if from > 0 {
            // Only a line that does not fit tells how far its paragraph is indented.
            out.indents = flow_to(next.y_top_wpu).indents;
        }
    } else if flow.stopped_reason == RegionStopReason::OverflowY {
        out.overflowed = true;
        out.next_tok = flow.stopped_at_tok.max(range.start + 1);
        out.indents = flow.indents;
    }
    Some(out)
}

/// The border that the last Col Border code (`0xD2 0x03`) in `range` asks for.
fn column_border(
    doc: &Document,
    tokens: &TokenBuffer,
    range: std::ops::Range<usize>,
) -> Option<Option<Arc<para_border::ParagraphBorder>>> {
    let border = |t: &Token| match t {
        Token::RawVariable(rv) => para_border::ParagraphBorder::around_columns(rv, doc),
        _ => None,
    };
    tokens.iter_range(range).filter_map(border).last()
}

/// Draw the border around columns and between them. A code within the columns (`changed`) counts from here on; only
/// the lines between the columns can still come from it, as no room was left for more.
fn draw_column_border(
    border: &mut Option<Arc<para_border::ParagraphBorder>>,
    changed: Option<Option<Arc<para_border::ParagraphBorder>>>,
    columns: &[(i32, i32)],
    top: i32,
    out: &mut ColumnsPageOutput,
) {
    let around = changed.is_none();
    if let Some(new) = changed {
        *border = new;
    }
    let Some(border) = border else { return };
    if around {
        border.draw_columns(columns, (top, out.end_y_wpu), &mut out.lines, &mut out.fills, &mut out.rules);
    }
    if let Some(style) = border.between_columns() {
        // The empty line behind the end of the last column does not count.
        let text = out.lines.iter().filter(|l| !l.glyphs.is_empty()).map(|l| l.y_top_wpu + l.line_height_wpu).max();
        out.rules.extend(column_border_rules(style, columns, top, text.unwrap_or(out.end_y_wpu)));
    }
}

/// The border whose code stands among the codes in front of the one at `define` that begins columns, where WP
/// writes it.
fn column_border_in_front(doc: &Document, tokens: &TokenBuffer, define: usize) -> Option<Option<Arc<para_border::ParagraphBorder>>> {
    let code = |i: &usize| matches!(tokens.get(*i), Some(Token::RawVariable(rv)) if (0xD1..=0xD4).contains(&rv.group));
    let from = (0..define).rev().take_while(code).last()?;
    column_border(doc, tokens, from..define)
}

/// Place of the next Block Protect code from `from` on, and whether it is a start.
fn next_block_protect(tokens: &TokenBuffer, from: usize) -> Option<(usize, bool)> {
    let codes = tokens.iter_range(from..tokens.len()).enumerate();
    codes.filter_map(|(i, t)| match t {
        Token::RawVariable(rv) => rv.block_protect().map(|on| (from + i, on)),
        _ => None,
    }).next()
}

/// The last Block Protect code among `range`, for blocks that end or start inside columns.
fn last_block_protect(tokens: &TokenBuffer, range: std::ops::Range<usize>) -> Option<bool> {
    tokens
        .iter_range(range.start..range.end.min(tokens.len()))
        .filter_map(|t| match t {
            Token::RawVariable(rv) => rv.block_protect(),
            _ => None,
        })
        .last()
}

/// Lines in the middle of the space between columns.
fn column_border_rules(style: &LineStyle, columns: &[(i32, i32)], top: i32, bottom: i32) -> Vec<LayoutRule> {
    let mut rules = Vec::new();
    for pair in columns.windows(2) {
        let mut x = (pair[0].0 + pair[0].1 + pair[1].0 - style.thickness()) / 2;
        for line in &style.lines {
            let mid = x + i32::from(line.width) / 2;
            rules.push(LayoutRule {
                x0_wpu: mid,
                y0_wpu: top,
                x1_wpu: mid,
                y1_wpu: bottom,
                dash: line.dash,
                part: None,
                // The usual thin line is as thick as those of tables.
                thickness_wpu: if line.width <= 0x10 { 12 } else { i32::from(line.width) },
                rgb: line.rgb,
            });
            x += i32::from(line.width) + i32::from(line.gap);
        }
    }
    rules
}

struct SinglePageOutcome {
    page_layout: PageLayout,
    next_page_start_tok: usize,
    next_page_state: LayoutState,
    next_f1: usize,
    ended_by_hpg: bool,
    ended_by_overflow: bool,
    max_inspected_tok: usize,
    page_uses_total_pages: bool,
    /// Lines of the page were placed from `kept_lines` and have no glyphs.
    sparse: bool,
}

/// Place pending endnotes from `y_top_wpu` down. Returns `true` when some must continue on the
/// next page. An empty page always takes at least one line, so repeated calls make progress.
#[allow(clippy::too_many_arguments)]
fn layout_pending_endnotes_into(
    doc: &Document,
    pending: &mut Vec<PendingEndnote>,
    out_lines: &mut Vec<LayoutLine>,
    y_top_wpu: &mut i32,
    eff_body_bottom_wpu: i32,
    mut page_is_empty: bool,
    state: &LayoutState,
    initial_font_family: &str,
    initial_size_50pt: u32,
    estimated_total_pages: usize,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    uses_total_pages: &mut bool,
) -> bool {
    let gap = state.footnote_options.endnote_space_wpu.max(0);
    while !pending.is_empty() {
        let mut note = pending.remove(0);
        let elines = if !note.rest.is_empty() {
            std::mem::take(&mut note.rest)
        } else if let Some(sub_toks) = doc.subdocument_tokens(note.pid) {
            let method = match note.kind {
                crate::codes::NoteKind::Footnote => state.footnote_method,
                crate::codes::NoteKind::Endnote => state.endnote_method,
            };
            let mut lines = layout_subdocument_lines(
                doc,
                &sub_toks,
                state,
                initial_font_family,
                initial_size_50pt,
                state.displayed_page_number,
                estimated_total_pages,
                0,
                metrics,
                options,
                uses_total_pages,
                Some((note.kind, note.num, method)),
            );
            on_page::belong_to(&mut lines, note.pid);
            lines
        } else {
            continue;
        };
        let avail = eff_body_bottom_wpu - *y_top_wpu;
        let least = least_lines(&elines, state.footnote_options.endnote_keep_wpu);
        let (mut head, rest) = split_note(elines, avail, least, page_is_empty);
        let eh = note_height_wpu(&head);
        shift_lines_y(&mut head, *y_top_wpu);
        out_lines.append(&mut head);
        if !rest.is_empty() {
            note.rest = rest;
            pending.insert(0, note);
            return true;
        }
        *y_top_wpu = y_top_wpu.saturating_add(eh).saturating_add(gap);
        page_is_empty = false;
    }
    false
}

/// One footnote or endnote reference inside a table or a column region.
struct BlockNote {
    kind: crate::codes::NoteKind,
    pid: u16,
    num: u32,
    method: NoteNumbering,
}

/// Numbered note references of a table or column region, keyed by the token of their On code.
///
/// Cells and columns are laid out independently of each other, so the numbers are assigned in
/// document order up front.
struct BlockNotes<'a> {
    notes: BTreeMap<usize, BlockNote>,
    doc: &'a Document,
    page_state: LayoutState,
    initial_font_family: &'a str,
    initial_size_50pt: u32,
    total_pages: usize,
    metrics: &'a dyn FontMetricsProvider,
    options: &'a LayoutOptions,
    scratch: Option<&'a LayoutScratch>,
}

/// Call `f` for every live note reference in `range`, keeping the note counters of `state`.
fn walk_note_refs(
    doc: &Document,
    tokens: &TokenBuffer,
    range: std::ops::Range<usize>,
    state: &mut LayoutState,
    f: impl FnMut(usize, BlockNote),
) {
    walk_codes(doc, tokens, range, false, state, f);
}

/// Like [`walk_note_refs`]. With `all`, every formatting code changes `state`.
fn walk_codes(
    doc: &Document,
    tokens: &TokenBuffer,
    range: std::ops::Range<usize>,
    all: bool,
    state: &mut LayoutState,
    mut f: impl FnMut(usize, BlockNote),
) {
    let mut undo_depth = 0usize;
    // Text below the end of a row of fixed height is hidden, with its notes.
    let mut hidden = false;
    for idx in range.start..range.end.min(tokens.len()) {
        match &tokens[idx] {
            Token::RawFixed { code: 0xF1, payload } => match payload.first() {
                Some(0x00) => undo_depth += 1,
                Some(0x01) => undo_depth = undo_depth.saturating_sub(1),
                _ => {}
            },
            _ if undo_depth > 0 => {}
            Token::RawSingleByte(byte @ (HIDDEN_TEXT_ON | HIDDEN_TEXT_OFF)) => hidden = *byte == HIDDEN_TEXT_ON,
            tok @ Token::RawVariable(rv) => {
                let hidden = state.merge.hides(tok) || hidden;
                if let Some((kind, pid)) = rv.note_on() {
                    if hidden {
                        continue;
                    }
                    let (seq, method) = match kind {
                        crate::codes::NoteKind::Footnote => (&mut state.footnote_seq, state.footnote_method),
                        crate::codes::NoteKind::Endnote => (&mut state.endnote_seq, state.endnote_method),
                    };
                    let num = *seq;
                    *seq = num.saturating_add(1);
                    f(idx, BlockNote { kind, pid, num, method });
                } else if all {
                    // Paragraph and counter numbers go on behind the text.
                    if let Some((pid, op)) = rv.counter_op() {
                        state.apply_counter(doc, pid, &op);
                    } else if !state.outline.apply(rv) {
                        state.apply_inline_formatting_token(tok, doc);
                    }
                } else if rv.note_set_number().is_some()
                    || rv.note_number_step().is_some()
                    || rv.note_numbering().is_some()
                {
                    state.apply_inline_formatting_token(tok, doc);
                }
            }
            tok if all => {
                state.apply_inline_formatting_token(tok, doc);
            }
            _ => {}
        }
    }
}

impl<'a> BlockNotes<'a> {
    #[allow(clippy::too_many_arguments)]
    fn collect(
        doc: &'a Document,
        tokens: &TokenBuffer,
        range: std::ops::Range<usize>,
        state: &LayoutState,
        initial_font_family: &'a str,
        initial_size_50pt: u32,
        total_pages: usize,
        metrics: &'a dyn FontMetricsProvider,
        options: &'a LayoutOptions,
        scratch: &'a LayoutScratch,
    ) -> Self {
        let mut page_state = state.clone();
        let mut notes = BTreeMap::new();
        walk_note_refs(doc, tokens, range, &mut page_state, |idx, note| {
            notes.insert(idx, note);
        });
        Self {
            notes,
            doc,
            page_state,
            initial_font_family,
            initial_size_50pt,
            total_pages,
            metrics,
            options,
            scratch: Some(scratch),
        }
    }

    /// For regions that cannot refer to notes, such as text boxes.
    fn none(
        doc: &'a Document,
        state: &LayoutState,
        metrics: &'a dyn FontMetricsProvider,
        options: &'a LayoutOptions,
    ) -> Self {
        Self {
            notes: BTreeMap::new(),
            doc,
            page_state: state.clone(),
            initial_font_family: "",
            initial_size_50pt: 0,
            total_pages: 0,
            metrics,
            options,
            scratch: None,
        }
    }

    /// Number footnotes from 1 again, counting only those from token `first` on.
    fn restart_footnotes_at(&mut self, first: usize) {
        let mut num = 0;
        for (_, n) in self
            .notes
            .range_mut(first..)
            .filter(|(_, n)| n.kind == crate::codes::NoteKind::Footnote)
        {
            num += 1;
            n.num = num;
        }
    }

    /// Reference text shown for the note whose On code is token `idx`.
    fn label(&self, idx: usize) -> Option<String> {
        self.notes.get(&idx).map(|n| n.method.format_number(n.num))
    }

    /// Reference texts of all notes in `range`.
    fn labels_in(&self, range: std::ops::Range<usize>) -> Vec<String> {
        self.notes.range(range).map(|(_, n)| n.method.format_number(n.num)).collect()
    }

    /// Lines of a footnote, laid out from y = 0. `column` is the place of the column it belongs to.
    fn footnote_lines(
        &self,
        note: &BlockNote,
        uses_total_pages: &mut bool,
        column: Option<(i32, i32)>,
    ) -> Vec<LayoutLine> {
        let Some(sub_toks) = self.doc.subdocument_tokens(note.pid) else {
            return Vec::new();
        };
        let page_state = LayoutState { note_column: column, ..self.page_state.clone() };
        let mut lines = layout_subdocument_lines(
            self.doc,
            &sub_toks,
            &page_state,
            self.initial_font_family,
            self.initial_size_50pt,
            self.page_state.displayed_page_number,
            self.total_pages,
            0,
            self.metrics,
            self.options,
            uses_total_pages,
            Some((note.kind, note.num, note.method)),
        );
        on_page::belong_to(&mut lines, note.pid);
        lines
    }

    /// Laid-out footnotes referred to between two tokens.
    fn footnotes_in(&self, range: std::ops::Range<usize>) -> Vec<Vec<LayoutLine>> {
        if self.notes.is_empty() || range.is_empty() {
            return Vec::new();
        }
        self.notes
            .range(range)
            .filter(|(_, n)| n.kind == crate::codes::NoteKind::Footnote)
            .map(|(_, n)| self.footnote_lines(n, &mut false, None))
            .filter(|l| !l.is_empty())
            .collect()
    }

    /// The notes referred to on `lines`.
    fn on_lines(&self, lines: &[LayoutLine]) -> Vec<&BlockNote> {
        if self.notes.is_empty() {
            return Vec::new();
        }
        let placed: BTreeSet<usize> = lines
            .iter()
            .filter(|l| l.start_token < l.end_token)
            .flat_map(|l| self.notes.range(l.start_token..l.end_token).map(|(&i, _)| i))
            .collect();
        placed.iter().map(|idx| &self.notes[idx]).collect()
    }

    /// Hand the notes referred to on `lines` over to the page.
    fn add_to_page(
        &self,
        lines: &[LayoutLine],
        page_footnotes: &mut Vec<Vec<LayoutLine>>,
        pending_endnotes: &mut Vec<PendingEndnote>,
        uses_total_pages: &mut bool,
    ) {
        let columns = self.page_state.active_columns.as_ref().map(|def| def.col_type);
        let at_end = matches!(columns, Some(ColumnType::Parallel | ColumnType::ParallelBlockProtect));
        for note in self.on_lines(lines) {
            match note.kind {
                crate::codes::NoteKind::Footnote if !at_end => {
                    let flines = self.footnote_lines(note, uses_total_pages, None);
                    if !flines.is_empty() {
                        page_footnotes.push(flines);
                    }
                }
                kind => {
                    // The other column can have placed later notes on an earlier page.
                    let later = |p: &PendingEndnote| {
                        kind == crate::codes::NoteKind::Footnote && p.kind == kind && p.num > note.num
                    };
                    let at = pending_endnotes.iter().rposition(|p| !later(p)).map_or(0, |i| i + 1);
                    pending_endnotes.insert(at, PendingEndnote { kind, num: note.num, pid: note.pid, rest: Vec::new() });
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_single_page(
    doc: &Document,
    tokens: &TokenBuffer,
    page_index: usize,
    page_start_tok: usize,
    page_entry_state: &LayoutState,
    f1_skip_depth_at_page_start: usize,
    initial_font_family: &str,
    initial_size_50pt: u32,
    estimated_total_pages: usize,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    cursor_tok: Option<usize>,
    scratch: &LayoutScratch,
) -> SinglePageOutcome {
    let metrics: &dyn FontMetricsProvider = &measure::CachedMetrics::new(metrics);
    let mut accepted_hoists: BTreeSet<usize> = BTreeSet::new();
    let mut reverted_hoists: BTreeSet<usize> = BTreeSet::new();
    let mut retries = 0usize;
    // Boxes whose code comes after text that they stand beside.
    let mut page_boxes: BTreeMap<usize, BoxExclusion> = BTreeMap::new();
    let mut late_boxes: BTreeSet<usize> = BTreeSet::new();
    let mut box_retries = 0usize;
    let mut max_inspected_tok = page_start_tok;
    let mut page_uses_total_pages = false;

    // Line ends of plain paragraphs are kept, and used if the page is not to be shown.
    let keeps_lines = scratch.kept.borrow().is_some() && !options.enable_kerning;
    let places_kept = keeps_lines && scratch.sparse.get() && cursor_tok.is_none();

    loop {
        let mut state = page_entry_state.clone();
        let mut suppress_mask = 0u8;
        let mut f1_skip_depth = f1_skip_depth_at_page_start;
        let mut new_run: Option<kept_lines::NewRun> = None;
        // The run being made goes on with the lines of one kept before.
        let mut joins_run = false;
        let mut sparse = false;

        // Pre-scan leading non-visible formatting tokens before the first content token or break
        // so page chrome (headers, footers, page numbers, top/bottom margins, paper size) takes
        // effect immediately on this page without requiring a hoist retry.
        // Behind delayed codes that came due a return at the top of the page does not go dormant.
        let mut pre_idx =
            if state.codes_came_due { page_start_tok } else { page_end::text_start(tokens, page_start_tok) };
        let mut pre_f1 = f1_skip_depth;
        // Footnotes continued from the previous page stand at the foot of this one. When they
        // leave no room for text, the page holds only notes and the text goes on after it.
        let mut page_footnotes = std::mem::take(&mut state.footnote_carry);
        let mut column_notes = ColumnNotes::default();
        let mut only_footnotes = false;
        if !page_footnotes.is_empty() {
            let chrome = compute_page_chrome(
                doc,
                &state,
                suppress_mask,
                initial_font_family,
                initial_size_50pt,
                estimated_total_pages,
                metrics,
                options,
                &mut page_uses_total_pages,
                scratch,
            );
            let text_h = if page_start_tok < tokens.len() {
                default_metrics_for(&state, metrics).line_height_wpu
            } else {
                0
            };
            let notes_h = footnote_block_height_wpu(
                &page_footnotes,
                NoteSpace::of(&state.footnote_options, doc),
            );
            only_footnotes =
                notes_h.saturating_add(text_h) > chrome.body_bottom_wpu - chrome.body_top_wpu;
        }
        if !only_footnotes && state.table_resume.is_none() && state.parallel_resume.is_empty() {
            while pre_idx < tokens.len() {
                max_inspected_tok = max_inspected_tok.max(pre_idx);
                if let Some(end) = page_end::repeated_codes_end(tokens, pre_idx) {
                    pre_idx = end;
                    max_inspected_tok = max_inspected_tok.max(end);
                    continue;
                }
                let tok = page_end::wake_at(tokens, pre_idx);
                if let Token::RawFixed { code: 0xF1, payload } = tok {
                    if let Some(&sub) = payload.first() {
                        if sub == 0x00 {
                            pre_f1 = pre_f1.saturating_add(1);
                        } else if sub == 0x01 {
                            pre_f1 = pre_f1.saturating_sub(1);
                        }
                    }
                    pre_idx += 1;
                    continue;
                }
                if pre_f1 > 0 {
                    pre_idx += 1;
                    continue;
                }
                if tok.is_line_break()
                    || tok.to_plain_text().is_some()
                    || matches!(
                        tok,
                        Token::RawSingleByte(
                                crate::codes::HYPH_SOFT
                                    | crate::codes::HYPH_SOFT_AT_END
                                    | crate::codes::HYPH_HARD
                                    | crate::codes::HYPH_SOFT_RETURN
                                    | crate::codes::HYPH_CANCEL
                            )
                    )
                {
                    break;
                }
                if let Token::RawVariable(rv) = tok {
                    if rv.is_table_def_on()
                        || rv.is_table_row()
                        || rv.column_def_info().is_some()
                        || rv.group == 0xE0
                        || rv.advance_spec().is_some()
                        || rv.cond_eop_lines().is_some()
                        || rv.block_protect().is_some()
                        || rv.force_page().is_some()
                        || rv.note_on().is_some()
                        || rv.is_endnote_placement()
                        || rv.comment_pid().is_some()
                        || rv.bookmark_pid().is_some()
                        || (rv.group, rv.subgroup) == (0xD4, 0x34)
                        || rv.outline_item_on().is_some()
                        || rv.para_number_display_on().is_some()
                        || rv.counter_op().is_some_and(|(_, op)| !matches!(op, crate::codes::CounterCode::Set(..)))
                        || rv.inline_number_on().is_some()
                        || rv.graphics_box_full().is_some()
                        || boxes::is_drawn(rv)
                        || rv.merge_code().is_some()
                        || rv.hidden_text().is_some()
                        || rv.overstrike_chars().is_some()
                    {
                        break;
                    }
                }
                if is_page_level_token(tok) {
                    if !accepted_hoists.contains(&pre_idx) {
                        state.apply_page_token(tok, &mut suppress_mask, doc);
                    }
                    pre_idx += 1;
                    continue;
                }
                if state.apply_inline_formatting_token(tok, doc) {
                    pre_idx += 1;
                    continue;
                }
                pre_idx += 1;
            }
            if pre_idx >= tokens.len() {
                max_inspected_tok = max_inspected_tok.max(tokens.len());
            }
        }

        // Behind the code that begins columns at the top of the page, headers and footers still count for it.
        if matches!(tokens.get(pre_idx), Some(Token::RawVariable(rv)) if rv.column_def_info().is_some()) {
            let codes = (pre_idx + 1..tokens.len()).map_while(|i| match &tokens[i] {
                tok @ Token::RawVariable(rv) if rv.group != 0xE0 && tok.to_plain_text().is_none() => Some((i, tok)),
                _ => None,
            });
            accepted_hoists.extend(codes.filter(|(_, tok)| sets_header_or_footer(tok)).map(|(i, _)| i));
        }

        state.text_numbers = (state.displayed_page_number, state.part_numbers);
        // Apply mid-page hoisted page-level tokens after the leading pre-scan so later
        // tokens on the same page override earlier leading tokens before computing chrome.
        for &h_idx in &accepted_hoists {
            max_inspected_tok = max_inspected_tok.max(h_idx);
            if let Some(htok) = tokens.get(h_idx) {
                state.apply_page_token(htok, &mut suppress_mask, doc);
            }
        }

        // The page has its number now, which decides the side of the binding offset.
        state.bind();
        for top in &mut state.header_tops {
            top.get_or_insert(state.margin_top_wpu);
        }

        if state.footnote_options.restart_each_page {
            state.footnote_seq = 1;
        }

        let mut chrome_uses_total = false;
        let mut chrome = compute_page_chrome(
            doc,
            &state,
            suppress_mask,
            initial_font_family,
            initial_size_50pt,
            estimated_total_pages,
            metrics,
            options,
            &mut chrome_uses_total,
            scratch,
        );
        page_uses_total_pages |= chrome_uses_total;

        let page_border = page_border::draw(&state);
        let page_margin_left = state.margin_left_wpu;
        let page_margin_right = state.margin_right_wpu;
        let page_margin_top = state.margin_top_wpu;
        let page_margin_bottom = state.margin_bottom_wpu;
        let page_width_wpu = state.page_width_wpu;
        let page_height_wpu = state.page_height_wpu;
        let sheet_slot = state.sheet.map(|g| g.slot(state.sheet_index));
        let displayed_page_number = state.displayed_page_number;
        let page_number_method = state.page_number_method;

        let mut y_top_wpu = chrome.body_top_wpu;
        if doc.baseline_placement() {
            // The first baseline of the page stands at the margin, not the top of the line.
            y_top_wpu -= default_metrics_for(&state, metrics).ascender_wpu;
        }
        let mut lines: Vec<LayoutLine> = Vec::new();
        let mut table_fills: Vec<LayoutRect> = Vec::new();
        let mut table_rules: Vec<LayoutRule> = Vec::new();
        let mut graphics_boxes: Vec<LayoutGraphicsBox> = Vec::new();
        // Empty lines before the end of the page stay beside the boxes when there is no room below.
        let mut empty_to_page_end = false;
        let mut active_exclusions: Vec<BoxExclusion> = page_boxes.values().copied().collect();
        // Line count and top of the line that begins with boxes, before it made room for them.
        let mut boxes_top: Option<(usize, i32)> = None;
        let mut box_row = BoxRow::default();
        // Margins of the line before the indent code at this token changed them.
        let mut indent_base: Option<(usize, (i32, i32))> = None;
        let mut endnote_lines: Vec<LayoutLine> = Vec::new();
        let mut column_frames: Vec<[i32; 4]> = Vec::new();
        let mut comments: Vec<LayoutComment> = Vec::new();
        let mut hyperlinks: Vec<LayoutHyperlink> = Vec::new();
        let mut hyperlink_defs: Vec<crate::codes::HyperlinkDef> = Vec::new();
        let mut active_hyperlink_slot: Option<usize> = state.active_hyperlink.as_ref().map(|d| {
            hyperlink_defs.push(d.clone());
            hyperlink_defs.len() - 1
        });
        let mut bookmark_log: Vec<(usize, String, i32)> = Vec::new();
        let mut current_note_ref: Option<(crate::codes::NoteKind, u32)> = None;
        let mut skip_inline_number: Option<InlineNumberKind> = None;
        let mut skip_para_number = false;
        let mut skip_counter_off = false;
        let mut skip_endnote_place_off = false;

        let mut current = PendingLine::default();
        let mut line_start_tok = page_start_tok;
        let mut line_start_state = state.clone();
        let mut line_start_f1 = f1_skip_depth_at_page_start;
        let mut paragraph_lines = page_end::LastLines::default();
        let mut line_start_footnotes_len = page_footnotes.len();
        let mut last_break_footnotes_len = page_footnotes.len();
        state.before_line();
        state.open_border = None;
        let (mut line_margin_left, mut line_margin_right) = state.line_margins();
        let mut line_just = state.justification;
        let mut line_spacing_fp16 = state.line_spacing_fp16;
        let mut cur_sub_wpu = 0i64;
        let mut last_char: Option<(char, FontStyle)> = None;
        let mut last_break_after: Option<usize> = None;
        let mut last_break_state = state.clone();
        let mut last_break_f1 = f1_skip_depth_at_page_start;
        let mut cursor_pos: Option<LayoutCursor> = None;
        let mut idx = pre_idx;
        f1_skip_depth = pre_f1;

        let mut trigger_hoist = false;
        let mut page_ended_by_overflow = false;
        let mut page_ended_by_hpg = false;
        let mut ended_after_block = false;
        let mut next_page_start_tok = tokens.len();
        let mut next_page_state = state.clone();
        let mut next_page_f1 = f1_skip_depth;
        let mut deferred_page_tokens: Vec<usize> = Vec::new();
        // Start of the line where Block Protect was turned on: token, state and skip depth.
        // Number of lines up to a row in which an advance up or down stands.
    let mut rest_of_row: Option<usize> = None;
    // Top of the rest of a row behind an Advance: it stays on the page of the row.
    let row_goes_on_at: std::cell::Cell<Option<i32>> = std::cell::Cell::new(None);
    let mut block_protect_start: Option<(usize, LayoutState, usize)> = None;
        let mut block_protect_end: Option<usize> = None;
        // Paragraph borders on this page.
        let mut frames: Vec<para_border::Frame> = Vec::new();
        let mut caps: Vec<drop_cap::PlacedCap> = Vec::new();
        // Lines, rules, fills and footnotes on the page above that line.
        let mut above_block_protect = [0usize; 4];
        let mut cancel_next_hyphen = false;
        // Characters of a merge command still to be placed, last one first, with its token.
        let mut merge_text: Option<(usize, Vec<char>)> = None;
        // The number that is shown at a token, with its characters still to come in reverse.
        let mut number_text: Option<(usize, Vec<char>)> = None;

        if only_footnotes {
            page_ended_by_overflow = true;
            next_page_start_tok = page_start_tok;
            next_page_state = page_entry_state.clone();
            next_page_state.footnote_carry.clear();
            next_page_f1 = f1_skip_depth_at_page_start;
            idx = tokens.len();
        }

        // Resume a multi-page split table before normal token dispatch.
        let body_height_wpu = chrome.body_bottom_wpu - chrome.body_top_wpu;
        let note_gap = |state: &LayoutState| NoteSpace::of(&state.footnote_options, doc);
        // A split table inside columns is resumed by the column layout below.
        let page_table_resume = if state.active_columns.is_none() && !only_footnotes {
            state.table_resume.take()
        } else {
            None
        };
        if let Some(tr) = page_table_resume {
            let default_cw =
                (page_width_wpu - state.margin_left_wpu - state.margin_right_wpu).max(120);
            let tbl = scratch.table(doc, tokens, tr.table_start_tok, default_cw);
            max_inspected_tok = max_inspected_tok.max(tbl.end_tok);
            let mut notes = BlockNotes::collect(
                doc,
                tokens,
                tr.table_start_tok..tbl.end_tok,
                &state,
                initial_font_family,
                initial_size_50pt,
                estimated_total_pages,
                metrics,
                options,
                scratch,
            );
            if state.footnote_options.restart_each_page {
                let first_cell = tbl.rows.get(tr.next_row_idx).and_then(|r| r.cells.first());
                notes.restart_footnotes_at(first_cell.map_or(0, |c| c.start_tok));
            }
            let out = layout_table_on_page(
                doc,
                tokens,
                &tbl,
                Some(&tr),
                y_top_wpu,
                Some(PageFit {
                    max_y_wpu: chrome.body_bottom_wpu,
                    page_is_empty: page_footnotes.is_empty(),
                    body_height_wpu,
                    footnotes_h_wpu: footnote_block_height_wpu(&page_footnotes, note_gap(&state)),
                }),
                &state.beside(&active_exclusions),
                metrics,
                options,
                cursor_tok,
                0,
                &notes,
            );
            notes.add_to_page(
                &out.lines[out.repeated_lines..],
                &mut page_footnotes,
                &mut state.pending_endnotes,
                &mut page_uses_total_pages,
            );
            line_start_footnotes_len = page_footnotes.len();
            last_break_footnotes_len = page_footnotes.len();
            state.delay_codes_of(tokens, &out.lines[out.repeated_lines..]);
            let base_li = lines.len();
            for (k, mut l) in out.lines.into_iter().enumerate() {
                l.line_index = base_li + k;
                lines.push(l);
            }
            if cursor_pos.is_none() {
                if let Some(mut c) = out.cursor {
                    c.line_index += base_li;
                    cursor_pos = Some(c);
                }
            }
            table_fills.extend(out.fills);
            table_rules.extend(out.rules);
            y_top_wpu = out.end_y_wpu;
            // Nothing fitted above continued footnotes: go on where this page should have started.
            let next_resume = if out.deferred_to_next_page { Some(tr.clone()) } else { out.resume };
            if let Some(next_resume) = next_resume {
                page_ended_by_overflow = true;
                next_page_start_tok = tr.table_start_tok;
                next_page_state = state.clone();
                next_page_state.table_resume = Some(TableResume {
                    table_start_tok: tr.table_start_tok,
                    ..next_resume
                });
                next_page_f1 = f1_skip_depth;
                idx = tokens.len();
            } else {
                idx = tbl.end_tok.max(tr.table_start_tok + 1);
                walk_note_refs(doc, tokens, tr.table_start_tok..idx, &mut state, |_, _| {});
                state.apply_table_codes(doc, tokens, tr.table_start_tok..idx);
                if let Some(on) = last_block_protect(tokens, tr.table_start_tok..idx) {
                    state.in_block_protect = on;
                    block_protect_start = None;
                }
                line_spacing_fp16 = state.line_spacing_fp16;
                line_start_tok = idx;
                line_start_state = state.clone();
                line_start_f1 = f1_skip_depth;
                ended_after_block = true;
            }
        }

        // Resume active columns across page boundaries.
        if !page_ended_by_overflow && idx < tokens.len() {
            if let Some(active_col) = state.active_columns.clone() {
                max_inspected_tok = tokens.len();
                let columns_tok = idx;
                let notes = BlockNotes::collect(
                    doc,
                    tokens,
                    columns_tok..columns_region_end(tokens, columns_tok),
                    &state,
                    initial_font_family,
                    initial_size_50pt,
                    estimated_total_pages,
                    metrics,
                    options,
                    scratch,
                );
                let (above, below) = state.column_border.as_ref().map_or((0, 0), |b| (b.above_columns(), b.below_columns()));
                let y_columns = y_top_wpu + above;
                let mut out = layout_columns_on_page(
                    doc,
                    tokens,
                    columns_tok,
                    &active_col,
                    y_columns,
                    PageFit {
                        max_y_wpu: chrome.body_bottom_wpu - below,
                        page_is_empty: lines.is_empty() && page_footnotes.is_empty(),
                        body_height_wpu,
                        footnotes_h_wpu: footnote_block_height_wpu(&page_footnotes, note_gap(&state)),
                    },
                    &state,
                    metrics,
                    options,
                    if cursor_pos.is_none() { cursor_tok } else { None },
                    &notes,
                );
                let columns = active_col.resolve_columns(state.margin_left_wpu, state.margin_right_wpu, state.page_width_wpu);
                draw_column_border(&mut state.column_border, column_border(doc, tokens, columns_tok..out.next_tok), &columns, y_columns, &mut out);
                let placed_to = out.lines.iter().map(|l| l.end_token).fold(out.next_tok, usize::max);
                if let Some(on) = last_block_protect(tokens, columns_tok..placed_to) {
                    state.in_block_protect = on;
                    block_protect_start = None;
                }
                let mut below_columns = Vec::new();
                let own_notes = !out.notes.is_empty();
                notes.add_to_page(
                    &out.lines,
                    if own_notes { &mut below_columns } else { &mut page_footnotes },
                    &mut state.pending_endnotes,
                    &mut page_uses_total_pages,
                );
                line_start_footnotes_len = page_footnotes.len();
                last_break_footnotes_len = page_footnotes.len();
                state.table_resume = None;
                state.parallel_resume.clear();
                // The columns end with their text; the room WP leaves below is not theirs.
                let rooms = column_rooms(&out.lines, active_col.col_type, (y_top_wpu, out.end_y_wpu));
                let base_li = lines.len();
                for (k, mut l) in out.lines.into_iter().enumerate() {
                    l.line_index = base_li + k;
                    lines.push(l);
                }
                if cursor_pos.is_none() {
                    if let Some(mut c) = out.cursor {
                        c.line_index += base_li;
                        cursor_pos = Some(c);
                    }
                }
                table_fills.extend(out.fills);
                table_rules.extend(out.rules);
                column_notes.lines.extend(out.notes.lines);
                column_notes.rules.extend(out.notes.rules);
                column_notes.rest.extend(out.notes.rest);
                let frame = |(x, w): (i32, i32)| rooms.iter().map(move |r| [x, r.0, x + w, r.1]);
                column_frames.extend(active_col.resolve_columns(
                    state.margin_left_wpu,
                    state.margin_right_wpu,
                    state.page_width_wpu,
                ).into_iter().flat_map(frame));
                y_top_wpu = out.end_y_wpu + below;
                if out.overflowed {
                    page_ended_by_overflow = true;
                    // Skip a token only when this empty page could not place anything at all.
                    let min_next =
                        if lines.is_empty() && page_footnotes.is_empty() { idx + 1 } else { idx };
                    next_page_start_tok = out.next_tok.max(min_next).min(tokens.len());
                    state.pass_columns(doc, tokens, columns_tok..next_page_start_tok, Some(out.indents));
                    next_page_state = state.clone();
                    next_page_state.active_columns = Some(active_col);
                    next_page_state.table_resume = out.table_resume;
                    next_page_state.parallel_resume = out.parallel_resume;
                    next_page_f1 = f1_skip_depth;
                    idx = tokens.len();
                } else {
                    if out.turn_off_columns {
                        state.active_columns = None;
                        state.column_border = None;
                    }
                    idx = out.next_tok;
                    state.pass_columns(doc, tokens, columns_tok..idx, None);
                    line_start_tok = idx;
                    line_start_state = state.clone();
                    line_start_f1 = f1_skip_depth;
                    ended_after_block = true;
                }
            }
        }

        // Height of a line in the font in force where the line begins, in front of its codes. WP takes the larger
        // of this and the height of the line when it sees whether the line fits on the page (live probe).
        let start_height = std::cell::Cell::new((usize::MAX, 0));
        // Whether a line of height `lh` (before line spacing) leaves the page.
        let overflows_page = |lines_empty: bool,
                              y_top: i32,
                              lh: i32,
                              footnotes: &[Vec<LayoutLine>],
                              earlier_footnotes: usize,
                              state: &LayoutState|
         -> bool {
            if lines_empty || row_goes_on_at.get() == Some(y_top) {
                return false;
            }
            // The leading adjustment of the last line may reach into the margin.
            let lh = lh.max(start_height.get().1) - state.leading_wpu.max(0);
            let (earlier, new) = footnotes.split_at(earlier_footnotes.min(footnotes.len()));
            let gap = NoteSpace::of(&state.footnote_options, doc);
            !footnotes_allow_line(
                footnote_block_height_wpu(earlier, gap),
                new,
                gap,
                chrome.body_bottom_wpu - (y_top + lh) - state.frame_foot(),
            )
        };
        let check_overflow = |lines_empty: bool,
                              y_top: i32,
                              items: &[PendingItem],
                              spacing_fp16: u32,
                              fb: FontLineMetrics,
                              footnotes: &[Vec<LayoutLine>],
                              earlier_footnotes: usize,
                              state: &LayoutState|
         -> bool {
            if lines_empty {
                return false;
            }
            let (_, _, lh) = compute_line_height_and_baseline(items, spacing_fp16, fb);
            overflows_page(lines_empty, y_top, lh, footnotes, earlier_footnotes, state)
        };

        while idx < tokens.len() {
            max_inspected_tok = max_inspected_tok.max(idx);
            if start_height.get().0 != line_start_tok {
                start_height.set((line_start_tok, default_metrics_for(&line_start_state, metrics).line_height_wpu));
            }
            if let Some(end) = page_end::repeated_codes_end(tokens, idx) {
                idx = end;
                max_inspected_tok = max_inspected_tok.max(end);
                continue;
            }
            let tok = page_end::wake_at(tokens, idx);
            // A run of kept lines is plain characters up to a hard return.
            if new_run.is_some() && !matches!(&tokens[idx], Token::Char(_) | Token::HardReturn) {
                new_run = None;
            }

            if let Token::RawFixed { code: 0xF1, payload } = tok {
                if let Some(&sub) = payload.first() {
                    if sub == 0x00 {
                        f1_skip_depth = f1_skip_depth.saturating_add(1);
                    } else if sub == 0x01 {
                        f1_skip_depth = f1_skip_depth.saturating_sub(1);
                    }
                }
                idx += 1;
                continue;
            }
            if f1_skip_depth > 0 {
                idx += 1;
                continue;
            }

            // Phase 9 M2 skip-cached-expansion guards (cleared defensively at any line break).
            let is_hard_brk = tok.is_line_break();
            if is_hard_brk {
                skip_inline_number = None;
                skip_para_number = false;
                skip_counter_off = false;
                skip_endnote_place_off = false;
            }
            if let Token::RawVariable(rv) = tok {
                if skip_para_number {
                    if rv.is_para_number_display_off() {
                        skip_para_number = false;
                    }
                    idx += 1;
                    continue;
                }
                if skip_counter_off {
                    if rv.is_counter_display_off() {
                        skip_counter_off = false;
                    }
                    idx += 1;
                    continue;
                }
                if skip_endnote_place_off {
                    if rv.is_endnote_placement_off() {
                        skip_endnote_place_off = false;
                    }
                    idx += 1;
                    continue;
                }
                if let Some(sk) = skip_inline_number {
                    if rv.inline_number_off() == Some(sk) || rv.note_off().is_some() {
                        skip_inline_number = None;
                        if rv.note_off().is_some() {
                            current_note_ref = None;
                        }
                    }
                    idx += 1;
                    continue;
                }
            } else if skip_para_number || skip_counter_off || skip_endnote_place_off || skip_inline_number.is_some() {
                idx += 1;
                continue;
            }

            // Phase 9 M2 inline token handlers.
            if let Token::RawVariable(rv) = tok {
                if let Some(pid) = rv.comment_pid() {
                    let preview = doc
                        .comment_text(pid)
                        .unwrap_or_default()
                        .trim()
                        .chars()
                        .take(48)
                        .collect();
                    comments.push(LayoutComment {
                        token_index: idx,
                        comment_pid: pid,
                        y_top_wpu,
                        preview,
                    });
                    idx += 1;
                    continue;
                }
                if rv.bookmark_pid().is_some() {
                    if let Some(bm) = doc.wpd_prefix().and_then(|p| p.bookmark_of(rv)) {
                        if !bm.is_quickmark && !bm.is_selected_end && !bm.name.is_empty() {
                            bookmark_log.push((idx, bm.name.to_ascii_lowercase(), y_top_wpu));
                        }
                    }
                    idx += 1;
                    continue;
                }
                if let Some(crate::refs::RefCode::LinkBegin(def)) = doc.ref_code(rv) {
                    let slot = hyperlink_defs.len();
                    hyperlink_defs.push(def.clone());
                    state.active_hyperlink = Some(def);
                    active_hyperlink_slot = Some(slot);
                    idx += 1;
                    continue;
                }
                if (rv.group, rv.subgroup) == (0xD4, 0x36) {
                    state.active_hyperlink = None;
                    active_hyperlink_slot = None;
                    idx += 1;
                    continue;
                }
                if let Some((kind, pid)) = rv.note_on().filter(|_| !state.merge.hides_text()) {
                    match kind {
                        crate::codes::NoteKind::Footnote => {
                            let num = state.footnote_seq;
                            if let Some(sub_toks) = doc.subdocument_tokens(pid) {
                                let mut flines = layout_subdocument_lines(
                                    doc,
                                    &sub_toks,
                                    &state,
                                    initial_font_family,
                                    initial_size_50pt,
                                    displayed_page_number,
                                    estimated_total_pages,
                                    0,
                                    metrics,
                                    options,
                                    &mut page_uses_total_pages,
                                    Some((crate::codes::NoteKind::Footnote, num, state.footnote_method)),
                                );
                                on_page::belong_to(&mut flines, pid);
                                page_footnotes.push(flines);
                                // Whether the line may stay with this note shows when the line is full.
                            }
                            state.footnote_seq = state.footnote_seq.saturating_add(1);
                            current_note_ref = Some((crate::codes::NoteKind::Footnote, num));
                        }
                        crate::codes::NoteKind::Endnote => {
                            let num = state.endnote_seq;
                            state.endnote_seq = state.endnote_seq.saturating_add(1);
                            state.pending_endnotes.push(PendingEndnote {
                                kind: crate::codes::NoteKind::Endnote,
                                num,
                                pid,
                                rest: Vec::new(),
                            });
                            current_note_ref = Some((crate::codes::NoteKind::Endnote, num));
                        }
                    }
                    idx += 1;
                    continue;
                }
                if rv.note_off().is_some() {
                    current_note_ref = None;
                    idx += 1;
                    continue;
                }
                let number_left = number_text.as_ref().filter(|n| n.0 == idx).map(|n| n.1.len());
                if let (Some(on_kind), None | Some(0)) = (rv.inline_number_on(), number_left) {
                    if current.is_empty() {
                        state.enter_frame(&mut y_top_wpu, &mut frames);
                    }
                    if number_left.is_some() {
                        skip_inline_number = Some(on_kind);
                        idx += 1;
                        continue;
                    }
                    let expanded = match on_kind {
                        InlineNumberKind::PageNumber => {
                            state.page_number_method.format_number(state.text_numbers.0)
                        }
                        InlineNumberKind::Part(part) => state.text_numbers.1.text(part),
                        InlineNumberKind::FormattedPage => {
                            state.formatted_page_number(state.text_numbers.0, estimated_total_pages, &mut page_uses_total_pages)
                        }
                        InlineNumberKind::TotalPages => {
                            page_uses_total_pages = true;
                            state.part_numbers.total_pages_text(estimated_total_pages)
                        }
                        InlineNumberKind::FootnoteNumber => {
                            let n = match current_note_ref {
                                Some((crate::codes::NoteKind::Footnote, v)) => v,
                                _ => state.footnote_seq.saturating_sub(1).max(1),
                            };
                            state.footnote_method.format_number(n)
                        }
                        InlineNumberKind::EndnoteNumber => {
                            let n = match current_note_ref {
                                Some((crate::codes::NoteKind::Endnote, v)) => v,
                                _ => state.endnote_seq.saturating_sub(1).max(1),
                            };
                            state.endnote_method.format_number(n)
                        }
                    };
                    number_text = Some((idx, expanded.chars().rev().collect()));
                }
                if rv.is_endnote_placement() {
                    if !current.is_empty() {
                        let fb = default_metrics_for(&state, metrics);
                        finalize_line_core(
                            &mut lines,
                            &mut y_top_wpu,
                            page_width_wpu,
                            std::mem::take(&mut current),
                            line_start_tok,
                            idx,
                            line_margin_left,
                            line_margin_right,
                            line_just,
                            line_spacing_fp16,
                            LineBreakKind::HardReturn,
                            fb,
                            if cursor_pos.is_none() { cursor_tok } else { None },
                            &mut cursor_pos,
                            Some((&mut hyperlinks, &hyperlink_defs)),
                        );
                        cur_sub_wpu = 0;
                        last_char = None;
                        last_break_after = None;
                        line_start_tok = idx;
                        line_start_state = state.clone();
                        line_start_f1 = f1_skip_depth;
                        line_start_footnotes_len = page_footnotes.len();
                    }
                    let eff_bot = (chrome.body_bottom_wpu
                        - footnote_block_height_wpu(
                            &page_footnotes,
                            NoteSpace::of(&state.footnote_options, doc),
                        ))
                    .max(chrome.body_top_wpu);
                    let mut pending_tmp = std::mem::take(&mut state.pending_endnotes);
                    let notes_before = endnote_lines.len();
                    let overflowed_en = layout_pending_endnotes_into(
                        doc,
                        &mut pending_tmp,
                        &mut endnote_lines,
                        &mut y_top_wpu,
                        eff_bot,
                        lines.is_empty() && page_footnotes.is_empty(),
                        &state,
                        initial_font_family,
                        initial_size_50pt,
                        estimated_total_pages,
                        metrics,
                        options,
                        &mut page_uses_total_pages,
                    );
                    state.pending_endnotes = pending_tmp;
                    if endnote_lines.len() > notes_before && !overflowed_en {
                        // The text goes on right below the last note.
                        y_top_wpu -= state.footnote_options.endnote_space_wpu.max(0);
                    }
                    skip_endnote_place_off = true;
                    let after_place = (idx + 1..tokens.len())
                        .take_while(|&i| !tokens[i].is_line_break())
                        .find(|&i| matches!(&tokens[i], Token::RawVariable(r) if r.is_endnote_placement_off()))
                        .map_or(idx + 1, |off| off + 1);
                    max_inspected_tok = max_inspected_tok.max(
                        (after_place..tokens.len()).find(|&i| tokens[i].is_line_break()).unwrap_or(tokens.len()),
                    );
                    let page_full = lines.is_empty()
                        && !endnote_lines.is_empty()
                        && after_place < tokens.len()
                        && y_top_wpu + default_metrics_for(&state, metrics).line_height_wpu > eff_bot;
                    if overflowed_en || page_full {
                        // The next page starts at this code again until all endnotes are placed.
                        page_ended_by_overflow = true;
                        next_page_start_tok = if overflowed_en { idx } else { after_place };
                        next_page_state = state.clone();
                        next_page_f1 = f1_skip_depth;
                        break;
                    }
                    ended_after_block = true;
                    idx += 1;
                    continue;
                }
                if rv.outline_item_on().is_some() {
                    state.outline.apply(rv);
                    state.last_outline_marker =
                        state.outline.marker_text(tokens.iter_range(idx + 1..tokens.len()));
                    max_inspected_tok = max_inspected_tok.max(
                        (idx + 1..tokens.len()).find(|&i| tokens[i].is_line_break()).unwrap_or(tokens.len()),
                    );
                    idx += 1;
                    continue;
                }
                let para_number = rv.para_number_display_on().map(|l| state.outline.format_level(l));
                let counter = rv.counter_op();
                if number_left == Some(0) {
                    skip_para_number = para_number.is_some();
                    skip_counter_off = !skip_para_number;
                    idx += 1;
                    continue;
                }
                if number_left.is_none() && (para_number.is_some() || counter.is_some()) {
                    let is_counter = para_number.is_none();
                    let shown = para_number.or_else(|| {
                        let (pid, op) = counter.as_ref()?;
                        state.apply_counter(doc, *pid, op)
                    });
                    let Some(txt) = shown else {
                        skip_para_number = !is_counter;
                        idx += 1;
                        continue;
                    };
                    number_text = Some((idx, txt.chars().rev().collect()));
                }
            }

            // A paper size behind anything on the page begins a new page, also one of the same size. Page codes
            // in front of it still count for this page (17 documents printed by live WP).
            if page_end::is_paper_size(tok)
                && !accepted_hoists.contains(&idx)
                && (!lines.is_empty() || !current.is_empty() || !table_rules.is_empty() || !graphics_boxes.is_empty())
            {
                let (follows, read) = page_end::anything_follows(tokens, idx + 1);
                max_inspected_tok = max_inspected_tok.max(read);
                if follows {
                    if !current.is_empty() {
                        finalize_line_core(
                            &mut lines,
                            &mut y_top_wpu,
                            page_width_wpu,
                            std::mem::take(&mut current),
                            line_start_tok,
                            idx,
                            line_margin_left,
                            line_margin_right,
                            line_just,
                            line_spacing_fp16,
                            LineBreakKind::SoftPage,
                            default_metrics_for(&state, metrics),
                            if cursor_pos.is_none() { cursor_tok } else { None },
                            &mut cursor_pos,
                            Some((&mut hyperlinks, &hyperlink_defs)),
                        );
                        state.start_paragraph();
                    }
                    page_ended_by_hpg = true;
                    next_page_start_tok = idx;
                    next_page_state = state.clone();
                    next_page_f1 = f1_skip_depth;
                    break;
                }
            }

            if is_page_level_token(tok) {
                if let Token::RawVariable(raw) = tok {
                    let (page, parts) = &mut state.text_numbers;
                    apply_number_code(raw, page, parts);
                }
                if accepted_hoists.contains(&idx) || reverted_hoists.contains(&idx) {
                    if reverted_hoists.contains(&idx) {
                        deferred_page_tokens.push(idx);
                    }
                    idx += 1;
                    continue;
                }
                if retries < MAX_HOIST_RETRIES_PER_PAGE {
                    // Batch contiguous hoistable tokens (e.g., MarginTop + MarginBottom).
                    let mut h = idx;
                    while h < tokens.len() && is_page_level_token(&tokens[h]) && (h == idx || !page_end::is_paper_size(&tokens[h])) {
                        max_inspected_tok = max_inspected_tok.max(h);
                        if !reverted_hoists.contains(&h) {
                            accepted_hoists.insert(h);
                        }
                        h += 1;
                    }
                    max_inspected_tok = max_inspected_tok.max(h.min(tokens.len()));
                    retries += 1;
                    trigger_hoist = true;
                    break;
                } else {
                    deferred_page_tokens.push(idx);
                    idx += 1;
                    continue;
                }
            }

            // Dispatch Tables (0xD4 0x2A), Columns (0xD2 0x02), and Phase 9 M3 Graphics Boxes / Table Pro meta.
            if merge_text.as_ref().is_none_or(|m| m.0 != idx) {
                match state.merge.show(tok) {
                    MergeShown::NotMerge => {}
                    MergeShown::Nothing => {
                        idx += 1;
                        continue;
                    }
                    MergeShown::Text(text) => {
                        // A line can end before the name of a command and before its closing bracket.
                        if !current.is_empty() {
                            last_break_after = Some(current.len() - 1);
                            last_break_state = state.clone();
                            last_break_f1 = f1_skip_depth;
                            last_break_footnotes_len = page_footnotes.len();
                        }
                        merge_text = Some((idx, text.chars().rev().collect()));
                    }
                }
            }
            if let Token::RawVariable(rv) = tok {
                if let Some(chars) = rv.overstrike_parts().filter(|c| !c.is_empty()) {
                    if current.is_empty() {
                        state.enter_frame(&mut y_top_wpu, &mut frames);
                    }
                    for item in overstrike_items(idx, &chars, &state, metrics, options) {
                        cur_sub_wpu += item.sub_wpu_width;
                        current.push(item);
                    }
                    idx += 1;
                    continue;
                }
                if let Some(g) = boxes::Graphics::read(rv, doc) {
                    let line_top = match boxes_top {
                        Some((n, y)) if n == lines.len() && current.is_empty() => y,
                        _ => y_top_wpu,
                    };
                    boxes_top = Some((lines.len(), line_top));
                    let at = boxes::Place {
                        doc,
                        state: &state,
                        metrics,
                        options,
                        token: idx,
                        paragraph_top: boxes::paragraph_top(&lines, line_top),
                        page: (chrome.body_top_wpu, chrome.body_bottom_wpu),
                        depth: 0,
                        room: None,
                    };
                    let mut placed = g.place(&at);
                    if let Some(item) = placed.inline_item(&state, active_hyperlink_slot) {
                        if current.is_empty() && !active_exclusions.is_empty() {
                            // A box that begins a line stands beside other boxes, as text does.
                            (line_margin_left, line_margin_right) = constrain_margins_for_exclusions(
                                &active_exclusions,
                                &mut y_top_wpu,
                                spaced(default_metrics_for(&state, metrics).line_height_wpu, state.line_spacing_fp16),
                                page_width_wpu,
                                state.line_margins().0,
                                state.line_margins().1,
                                &lines,
                                &mut box_row,
                                min_room_wpu(&state, metrics),
                            );
                        }
                        cur_sub_wpu += item.sub_wpu_width;
                        current.push(item);
                        boxes::push_box(placed.layout, &mut graphics_boxes);
                        idx += 1;
                        continue;
                    }
                    let in_paragraph = placed.layout.anchor == crate::codes::BoxAnchor::Paragraph;
                    let at_start = current.is_empty() && at.paragraph_top == line_top;
                    // Columns do not give way to page boxes here as they do in WP.
                    let on_columns = state.active_columns.is_some() || !column_frames.is_empty();
                    let mut fits = in_paragraph || !on_columns;
                    let known = page_boxes.contains_key(&idx);
                    if in_paragraph {
                        let mut before: Vec<BoxExclusion> = page_boxes.range(..idx).map(|(_, e)| *e).collect();
                        before.extend(active_exclusions.iter().skip(page_boxes.len()));
                        placed.avoid(&before, &g, &at);
                        // A box that does not fit moves up, also above its paragraph; text that
                        // stands before the code then runs beside it.
                        let over = placed.foot() - chrome.body_bottom_wpu;
                        let above = placed.exclusion.as_ref().map_or(placed.layout.y_wpu, |e| e.y0_wpu)
                            - chrome.body_top_wpu;
                        if over > 0 && above > 0 {
                            if at_start && !lines.is_empty() && late_boxes.contains(&idx) {
                                // That would push the code itself to the next page.
                                page_ended_by_overflow = true;
                                next_page_start_tok = idx;
                                next_page_state = state.clone();
                                next_page_f1 = f1_skip_depth;
                                break;
                            }
                            placed.shift_y(-over.min(above));
                        }
                        fits = over <= 0;
                    }
                    let covers_text = placed.exclusion.as_ref().is_some_and(|e| e.y0_wpu < y_top_wpu);
                    let text_before = !current.is_empty()
                        || if in_paragraph {
                            !at_start || covers_text && !lines.is_empty()
                        } else {
                            !lines.is_empty()
                        };
                    // The line of the code itself can stand over the box if it is empty. Text that reaches only into
                    // the space around the box stays too (seen once in WP's print, with 8 WPU).
                    let (box_top, box_foot) = (placed.layout.y_wpu, placed.layout.y_wpu + placed.layout.height_wpu);
                    let text_under = lines.iter().any(|l| l.y_top_wpu < box_foot && l.y_top_wpu + l.line_height_wpu > box_top)
                        || !current.is_empty() && y_top_wpu < box_foot;
                    if !in_paragraph
                        && late_boxes.contains(&idx)
                        && !on_columns
                        && placed.exclusion.is_some()
                        && text_under
                    {
                        // The text before the code has no room beside a page box: the page ends at the code,
                        // also inside a line, and the box begins the next one.
                        if !current.is_empty() {
                            finalize_line_core(
                                &mut lines,
                                &mut y_top_wpu,
                                page_width_wpu,
                                std::mem::take(&mut current),
                                line_start_tok,
                                idx,
                                line_margin_left,
                                line_margin_right,
                                if line_just == Justification::Full { Justification::Left } else { line_just },
                                line_spacing_fp16,
                                LineBreakKind::SoftPage,
                                default_metrics_for(&state, metrics),
                                if cursor_pos.is_none() { cursor_tok } else { None },
                                &mut cursor_pos,
                                Some((&mut hyperlinks, &hyperlink_defs)),
                            );
                            state.indents.first_line = false;
                        }
                        page_ended_by_overflow = true;
                        next_page_start_tok = idx;
                        next_page_state = state.clone();
                        next_page_f1 = f1_skip_depth;
                        break;
                    }
                    let fills_page = !in_paragraph
                        && placed.exclusion.as_ref().is_some_and(|e| {
                            e.y0_wpu <= chrome.body_top_wpu && e.y1_wpu >= chrome.body_bottom_wpu
                        });
                    if let Some(area) = placed.exclusion.take().filter(|_| !known) {
                        if text_before && !late_boxes.contains(&idx) && box_retries < MAX_BOX_RETRIES {
                            // Text that stands beside the box was laid out before its code.
                            page_boxes.insert(idx, area);
                            max_inspected_tok = max_inspected_tok.max(idx + 1);
                            box_retries += 1;
                            trigger_hoist = true;
                            break;
                        }
                        active_exclusions.push(area);
                    }
                    boxes::push_box(placed.layout, &mut graphics_boxes);
                    if current.is_empty() && !active_exclusions.is_empty() && !empty_to_page_end {
                        let fb = default_metrics_for(&state, metrics);
                        let box_line_top = y_top_wpu;
                        match line_start_beside_boxes(
                            &active_exclusions,
                            &mut y_top_wpu,
                            (fb.line_height_wpu, state.line_spacing_fp16),
                            page_width_wpu,
                            state.line_margins().0,
                            state.line_margins().1,
                            chrome.body_bottom_wpu,
                            (tokens, idx + 1, &mut max_inspected_tok),
                            &lines,
                            &mut box_row,
                            min_room_wpu(&state, metrics),
                        ) {
                            Some(m) => (line_margin_left, line_margin_right) = m,
                            // Not even empty lines stay over a page box as high as the text.
                            None if fills_page && !matches!(tokens.get(idx + 1), Some(Token::HardPage)) => y_top_wpu = y_top_wpu.max(chrome.body_bottom_wpu),
                            None => empty_to_page_end = true,
                        }
                        // A box that fits stays here when the rest of its line finds no room below it.
                        if fits
                            && !empty_to_page_end
                            && y_top_wpu > box_line_top
                            && y_top_wpu + fb.line_height_wpu > chrome.body_bottom_wpu
                        {
                            page_ended_by_overflow = true;
                            next_page_start_tok = idx + 1;
                            next_page_state = state.clone();
                            next_page_f1 = f1_skip_depth;
                            break;
                        }
                    }
                    idx += 1;
                    continue;
                }
                if rv.is_table_def_on() {
                    if !current.is_empty() {
                        let fb = default_metrics_for(&state, metrics);
                        finalize_line_core(
                            &mut lines,
                            &mut y_top_wpu,
                            page_width_wpu,
                            std::mem::take(&mut current),
                            line_start_tok,
                            idx,
                            line_margin_left,
                            line_margin_right,
                            line_just,
                            line_spacing_fp16,
                            LineBreakKind::HardReturn,
                            fb,
                            if cursor_pos.is_none() { cursor_tok } else { None },
                            &mut cursor_pos,
                        Some((&mut hyperlinks, &hyperlink_defs)),
                        );
                        cur_sub_wpu = 0;
                        last_char = None;
                        last_break_after = None;
                    }
                    let default_cw =
                        (page_width_wpu - state.margin_left_wpu - state.margin_right_wpu).max(120);
                    let tbl = scratch.table(doc, tokens, idx, default_cw);
                    max_inspected_tok = max_inspected_tok.max(tbl.end_tok);
                    state.leave_frame_for_table(&mut y_top_wpu, &mut frames, &lines);
                    let notes = BlockNotes::collect(
                        doc,
                        tokens,
                        idx..tbl.end_tok,
                        &state,
                        initial_font_family,
                        initial_size_50pt,
                        estimated_total_pages,
                        metrics,
                        options,
                        scratch,
                    );
                    let out = layout_table_on_page(
                        doc,
                        tokens,
                        &tbl,
                        None,
                        y_top_wpu,
                        Some(PageFit {
                            max_y_wpu: chrome.body_bottom_wpu,
                            page_is_empty: lines.is_empty() && page_footnotes.is_empty(),
                            body_height_wpu,
                            footnotes_h_wpu: footnote_block_height_wpu(
                                &page_footnotes,
                                note_gap(&state),
                            ),
                        }),
                        &state.beside(&active_exclusions),
                        metrics,
                        options,
                        if cursor_pos.is_none() { cursor_tok } else { None },
                        0,
                        &notes,
                    );
                    notes.add_to_page(
                        &out.lines,
                        &mut page_footnotes,
                        &mut state.pending_endnotes,
                        &mut page_uses_total_pages,
                    );
                    if out.deferred_to_next_page {
                        page_ended_by_overflow = true;
                        next_page_start_tok = idx;
                        next_page_state = state.clone();
                        next_page_f1 = f1_skip_depth;
                        break;
                    }
                    state.delay_codes_of(tokens, &out.lines);
                    // A block may end in a cell of a table that goes on over the page.
                    let placed_to = out.lines.iter().map(|l| l.end_token).fold(idx, usize::max);
                    if let Some(on) = last_block_protect(tokens, idx..placed_to) {
                        state.in_block_protect = on;
                        block_protect_start = None;
                    }
                    let base_li = lines.len();
                    for (k, mut l) in out.lines.into_iter().enumerate() {
                        l.line_index = base_li + k;
                        lines.push(l);
                    }
                    if cursor_pos.is_none() {
                        if let Some(mut c) = out.cursor {
                            c.line_index += base_li;
                            cursor_pos = Some(c);
                        }
                    }
                    table_fills.extend(out.fills);
                    table_rules.extend(out.rules);
                    y_top_wpu = out.end_y_wpu;
                    if let Some(next_resume) = out.resume {
                        page_ended_by_overflow = true;
                        next_page_start_tok = idx;
                        next_page_state = state.clone();
                        next_page_state.table_resume = Some(TableResume {
                            table_start_tok: idx,
                            ..next_resume
                        });
                        next_page_f1 = f1_skip_depth;
                        break;
                    }
                    let table_tok = idx;
                    idx = tbl.end_tok.max(idx + 1);
                    walk_note_refs(doc, tokens, table_tok..idx, &mut state, |_, _| {});
                    state.apply_table_codes(doc, tokens, table_tok..idx);
                    if let Some(on) = last_block_protect(tokens, table_tok..idx) {
                        state.in_block_protect = on;
                        block_protect_start = None;
                    }
                    line_start_tok = idx;
                    line_start_state = state.clone();
                    line_start_f1 = f1_skip_depth;
                    line_start_footnotes_len = page_footnotes.len();
                    last_break_state = state.clone();
                    last_break_f1 = f1_skip_depth;
                    last_break_footnotes_len = page_footnotes.len();
                    (line_margin_left, line_margin_right) = state.line_margins();
                    line_just = state.justification;
                    line_spacing_fp16 = state.line_spacing_fp16;
                    ended_after_block = true;
                    continue;
                }
                if let Some(opt_col) = rv.column_def_info() {
                    if !current.is_empty() {
                        let fb = default_metrics_for(&state, metrics);
                        finalize_line_core(
                            &mut lines,
                            &mut y_top_wpu,
                            page_width_wpu,
                            std::mem::take(&mut current),
                            line_start_tok,
                            idx,
                            line_margin_left,
                            line_margin_right,
                            line_just,
                            line_spacing_fp16,
                            LineBreakKind::HardReturn,
                            fb,
                            if cursor_pos.is_none() { cursor_tok } else { None },
                            &mut cursor_pos,
                        Some((&mut hyperlinks, &hyperlink_defs)),
                        );
                        cur_sub_wpu = 0;
                        last_char = None;
                        last_break_after = None;
                    }
                    let Some(col_def) = opt_col else {
                        state.active_columns = None;
                        idx += 1;
                        line_start_tok = idx;
                        continue;
                    };
                    let fb_col = default_metrics_for(&state, metrics);
                    if !lines.is_empty()
                        && y_top_wpu + fb_col.line_height_wpu > chrome.body_bottom_wpu
                    {
                        page_ended_by_overflow = true;
                        next_page_start_tok = idx;
                        next_page_state = state.clone();
                        next_page_f1 = f1_skip_depth;
                        break;
                    }
                    max_inspected_tok = tokens.len();
                    state.active_columns = Some(col_def.clone());
                    let columns_tok = idx + 1;
                    state.leave_frame(&mut y_top_wpu, &mut frames, &lines);
                    if let Some(border) = column_border_in_front(doc, tokens, idx) {
                        state.column_border = border;
                    }
                    let notes = BlockNotes::collect(
                        doc,
                        tokens,
                        columns_tok..columns_region_end(tokens, columns_tok),
                        &state,
                        initial_font_family,
                        initial_size_50pt,
                        estimated_total_pages,
                        metrics,
                        options,
                        scratch,
                    );
                    let (above, below) = state.column_border.as_ref().map_or((0, 0), |b| (b.above_columns(), b.below_columns()));
                    let y_columns = y_top_wpu + above;
                    let mut out = layout_columns_on_page(
                        doc,
                        tokens,
                        columns_tok,
                        &col_def,
                        y_columns,
                        PageFit {
                            max_y_wpu: chrome.body_bottom_wpu - below,
                            page_is_empty: lines.is_empty() && page_footnotes.is_empty(),
                            body_height_wpu,
                            footnotes_h_wpu: footnote_block_height_wpu(&page_footnotes, note_gap(&state)),
                        },
                        &state,
                        metrics,
                        options,
                        if cursor_pos.is_none() { cursor_tok } else { None },
                        &notes,
                    );
                    let columns = col_def.resolve_columns(state.margin_left_wpu, state.margin_right_wpu, state.page_width_wpu);
                    draw_column_border(&mut state.column_border, column_border(doc, tokens, columns_tok..out.next_tok), &columns, y_columns, &mut out);
                    let placed_to = out.lines.iter().map(|l| l.end_token).fold(out.next_tok, usize::max);
                    if let Some(on) = last_block_protect(tokens, columns_tok..placed_to) {
                        state.in_block_protect = on;
                        block_protect_start = None;
                    }
                    let mut below_columns = Vec::new();
                    let own_notes = !out.notes.is_empty();
                    notes.add_to_page(
                        &out.lines,
                        if own_notes { &mut below_columns } else { &mut page_footnotes },
                        &mut state.pending_endnotes,
                        &mut page_uses_total_pages,
                    );
                    line_start_footnotes_len = page_footnotes.len();
                    last_break_footnotes_len = page_footnotes.len();
                    // The columns end with their text; the room WP leaves below is not theirs.
                    let rooms = column_rooms(&out.lines, col_def.col_type, (y_top_wpu, out.end_y_wpu));
                    let base_li = lines.len();
                    for (k, mut l) in out.lines.into_iter().enumerate() {
                        l.line_index = base_li + k;
                        lines.push(l);
                    }
                    if cursor_pos.is_none() {
                        if let Some(mut c) = out.cursor {
                            c.line_index += base_li;
                            cursor_pos = Some(c);
                        }
                    }
                    table_fills.extend(out.fills);
                    table_rules.extend(out.rules);
                    column_notes.lines.extend(out.notes.lines);
                    column_notes.rules.extend(out.notes.rules);
                    column_notes.rest.extend(out.notes.rest);
                    let frame = |(x, w): (i32, i32)| rooms.iter().map(move |r| [x, r.0, x + w, r.1]);
                    column_frames.extend(col_def.resolve_columns(
                        state.margin_left_wpu,
                        state.margin_right_wpu,
                        state.page_width_wpu,
                    ).into_iter().flat_map(frame));
                    y_top_wpu = out.end_y_wpu + below;
                    if out.overflowed {
                        page_ended_by_overflow = true;
                        next_page_start_tok = out.next_tok.max(idx + 1).min(tokens.len());
                        state.pass_columns(doc, tokens, columns_tok..next_page_start_tok, Some(out.indents));
                        next_page_state = state.clone();
                        next_page_state.active_columns = Some(col_def);
                        next_page_state.table_resume = out.table_resume;
                        next_page_state.parallel_resume = out.parallel_resume;
                        next_page_f1 = f1_skip_depth;
                        break;
                    }
                    if out.turn_off_columns {
                        state.active_columns = None;
                        state.column_border = None;
                    }
                    idx = out.next_tok;
                    state.pass_columns(doc, tokens, columns_tok..idx, None);
                    line_start_tok = idx;
                    line_start_state = state.clone();
                    line_start_f1 = f1_skip_depth;
                    line_start_footnotes_len = page_footnotes.len();
                    last_break_state = state.clone();
                    last_break_f1 = f1_skip_depth;
                    last_break_footnotes_len = page_footnotes.len();
                    (line_margin_left, line_margin_right) = state.line_margins();
                    line_just = state.justification;
                    line_spacing_fp16 = state.line_spacing_fp16;
                    ended_after_block = true;
                    continue;
                }
                if rv.group == 0xD0 && rv.subgroup == 0x1A {
                    idx += 1;
                    continue;
                }
            }

            if let Token::RawVariable(rv) = tok {
                if let Some(new_j) = rv.justification_code().and_then(Justification::from_wpd_code) {
                    if new_j != state.justification && !current.is_empty() {
                        let fb = default_metrics_for(&state, metrics);
                        if check_overflow(
                            lines.is_empty(),
                            y_top_wpu,
                            &current,
                            line_spacing_fp16,
                            fb,
                            &page_footnotes,
                            line_start_footnotes_len,
                            &state,
                        ) {
                            page_ended_by_overflow = true;
                            next_page_start_tok = if line_start_tok <= page_start_tok {
                                idx + 1
                            } else {
                                line_start_tok
                            };
                            page_footnotes.truncate(line_start_footnotes_len);
                            next_page_state = line_start_state.clone();
                            next_page_f1 = line_start_f1;
                            break;
                        }
                        finalize_line_core(
                            &mut lines,
                            &mut y_top_wpu,
                            page_width_wpu,
                            std::mem::take(&mut current),
                            line_start_tok,
                            idx,
                            line_margin_left,
                            line_margin_right,
                            line_just,
                            line_spacing_fp16,
                            LineBreakKind::HardReturn,
                            fb,
                            if cursor_pos.is_none() { cursor_tok } else { None },
                            &mut cursor_pos,
                        Some((&mut hyperlinks, &hyperlink_defs)),
                        );
                        cur_sub_wpu = 0;
                        last_char = None;
                        last_break_after = None;
                        line_start_tok = idx;
                        line_start_state = state.clone();
                        line_start_f1 = f1_skip_depth;
                    line_start_footnotes_len = page_footnotes.len();
                        last_break_state = state.clone();
                        last_break_f1 = f1_skip_depth;
                last_break_footnotes_len = page_footnotes.len();
                        line_spacing_fp16 = state.line_spacing_fp16;
                    }
                }
            }

            if let Token::RawVariable(rv) = tok {
                if let Some(on) = rv.block_protect() {
                    // WP 5.x files have starts without an end. Only the last start before an end counts.
                    let next = on.then(|| next_block_protect(tokens, idx + 1)).flatten();
                    if on {
                        max_inspected_tok = max_inspected_tok.max(next.map_or(tokens.len(), |n| n.0));
                    }
                    if on && next.is_some_and(|n| n.1) {
                        idx += 1;
                        continue;
                    }
                    if on {
                        if block_protect_start.is_none() || block_protect_end.take().is_some() {
                            block_protect_start = Some((line_start_tok, line_start_state.clone(), line_start_f1));
                            above_block_protect =
                                [lines.len(), table_rules.len(), table_fills.len(), line_start_footnotes_len];
                        }
                    } else {
                        // The line this stands in belongs to the block, also an empty one.
                        block_protect_end = Some(idx);
                    }
                }
            }

            let spacing_before = state.line_spacing_fp16;
            if state.apply_inline_formatting_token(tok, doc) {
                if state.line_spacing_fp16 != spacing_before {
                    // A new line spacing holds for the whole line that the code stands in.
                    line_spacing_fp16 = state.line_spacing_fp16;
                }
                if current.is_empty() {
                    state.before_line();
                    line_just = state.justification;
                    (line_margin_left, line_margin_right) = state.line_start_margins();
                    line_spacing_fp16 = state.line_spacing_fp16;
                }
                idx += 1;
                continue;
            }

            if matches!(tok, Token::RawSingleByte(0x8C | 0x88)) {
                idx += 1;
                continue;
            }
            if matches!(tok, Token::RawSingleByte(crate::codes::HYPH_CANCEL)) {
                cancel_next_hyphen = true;
                idx += 1;
                continue;
            }
            if let Token::RawVariable(rv) = tok {
                if let Some(req_lines) = rv.cond_eop_lines() {
                    let fb = default_metrics_for(&state, metrics);
                    let (lh, _, _) =
                        compute_line_height_and_baseline(&current, line_spacing_fp16, fb);
                    let needed = (req_lines as i32).saturating_mul(lh.max(1));
                    if !lines.is_empty() && y_top_wpu + needed > chrome.body_bottom_wpu {
                        page_ended_by_overflow = true;
                        next_page_start_tok = if !current.is_empty() {
                            line_start_tok
                        } else {
                            idx
                        };
                        next_page_state = if !current.is_empty() {
                            line_start_state.clone()
                        } else {
                            state.clone()
                        };
                        next_page_f1 = if !current.is_empty() {
                            line_start_f1
                        } else {
                            f1_skip_depth
                        };
                        break;
                    }
                    idx += 1;
                    continue;
                }
                if let Some((adv_kind, amt_wpu)) = rv.advance_spec() {
                    match adv_kind {
                        crate::codes::AdvanceKind::Left
                        | crate::codes::AdvanceKind::Right
                        | crate::codes::AdvanceKind::FromLeftEdge => {
                            let cur_wpu = div_round_i64(cur_sub_wpu, SUB_WPU_PER_WPU) as i32;
                            let target_wpu = match adv_kind {
                                crate::codes::AdvanceKind::Left => {
                                    cur_wpu - amt_wpu
                                }
                                crate::codes::AdvanceKind::Right => {
                                    cur_wpu + amt_wpu
                                }
                                _ => amt_wpu - line_margin_left,
                            }
                            // Text can go left of the margin, but not off the paper.
                            .clamp(-line_margin_left, page_width_wpu);
                            let delta_sub = (target_wpu as i64 * SUB_WPU_PER_WPU) - cur_sub_wpu;
                            let lm = default_metrics_for(&state, metrics);
                            current.push(PendingItem {
                                token_index: idx,
                                kind: PendingKind::Gap,
                                sub_wpu_width: delta_sub,
                                drawn_less_sub: 0,
                                advance_wpu: div_round_i64(delta_sub, SUB_WPU_PER_WPU) as i32,
                                y_shift_wpu: 0,
                                line_metrics: lm,
                                can_break_after: false,
                                suppress_at_wrap: false,
                                glyph: None,
                                tab_meta: None,
                                hyperlink_slot: None,
                            });
                            cur_sub_wpu += delta_sub;
                        }
                        crate::codes::AdvanceKind::Up
                        | crate::codes::AdvanceKind::Down
                        | crate::codes::AdvanceKind::FromTopEdge => {
                            // Behind text on the line the rest goes on where that text ends,
                            // only higher or lower; the lines below follow from there.
                            let mut text_end_sub = 0;
                            if !current.is_empty() {
                                let avail = (page_width_wpu - line_margin_left - line_margin_right).max(MIN_LINE_WPU);
                                text_end_sub = current.end_sub(None, i64::from(avail) * SUB_WPU_PER_WPU);
                                // The row goes on behind the code: if nothing follows, the rest of it has no
                                // height. A row sent to a place on the page is as high as any other (shipped
                                // templates, print).
                                if adv_kind != crate::codes::AdvanceKind::FromTopEdge {
                                    rest_of_row = Some(lines.len() + 1);
                                }
                                let fb = default_metrics_for(&state, metrics);
                                if check_overflow(
                                    lines.is_empty(),
                                    y_top_wpu,
                                    &current,
                                    line_spacing_fp16,
                                    fb,
                                    &page_footnotes,
                                    line_start_footnotes_len,
                                    &state,
                                ) {
                                    page_ended_by_overflow = true;
                                    next_page_start_tok =
                                        if line_start_tok <= page_start_tok { idx + 1 } else { line_start_tok };
                                    page_footnotes.truncate(line_start_footnotes_len);
                                    next_page_state = line_start_state.clone();
                                    next_page_f1 = line_start_f1;
                                    break;
                                }
                                finalize_line_core(
                                    &mut lines,
                                    &mut y_top_wpu,
                                    page_width_wpu,
                                    std::mem::take(&mut current),
                                    line_start_tok,
                                    idx,
                                    line_margin_left,
                                    line_margin_right,
                                    line_just,
                                    line_spacing_fp16,
                                    LineBreakKind::HardReturn,
                                    fb,
                                    if cursor_pos.is_none() { cursor_tok } else { None },
                                    &mut cursor_pos,
                        Some((&mut hyperlinks, &hyperlink_defs)),
                                );
                                cur_sub_wpu = 0;
                                last_char = None;
                                last_break_after = None;
                                line_start_tok = idx + 1;
                                line_start_state = state.clone();
                                line_start_f1 = f1_skip_depth;
                    line_start_footnotes_len = page_footnotes.len();
                                last_break_state = state.clone();
                                last_break_f1 = f1_skip_depth;
                last_break_footnotes_len = page_footnotes.len();
                                y_top_wpu = lines.last().map_or(y_top_wpu, |l| l.y_top_wpu);
                            }
                            // In front of the code the caret stands where the line was (live WP 8.1).
                            if cursor_pos.is_none() && cursor_tok.is_some_and(|c| (line_start_tok..=idx).contains(&c)) {
                                let fb = default_metrics_for(&state, metrics);
                                let (height, baseline, _) = compute_line_height_and_baseline(&current, line_spacing_fp16, fb);
                                cursor_pos = Some(LayoutCursor {
                                    token_index: cursor_tok.unwrap_or(idx),
                                    line_index: lines.len(),
                                    x_wpu: line_margin_left,
                                    y_top_wpu,
                                    baseline_y_wpu: y_top_wpu + baseline,
                                    line_height_wpu: height,
                                });
                            }
                            let paper = (advance::edges_wpu()[2], page_height_wpu - advance::edges_wpu()[3]);
                            y_top_wpu = advance::vertical(adv_kind, amt_wpu, y_top_wpu, paper, chrome.body_bottom_wpu, 0);
                            if text_end_sub != 0 {
                                row_goes_on_at.set(Some(y_top_wpu));
                                current.push(PendingItem {
                                    token_index: idx,
                                    kind: PendingKind::Gap,
                                    sub_wpu_width: text_end_sub,
                                    drawn_less_sub: 0,
                                    advance_wpu: div_round_i64(text_end_sub, SUB_WPU_PER_WPU) as i32,
                                    y_shift_wpu: 0,
                                    line_metrics: default_metrics_for(&state, metrics),
                                    can_break_after: false,
                                    suppress_at_wrap: false,
                                    glyph: None,
                                    tab_meta: None,
                                    hyperlink_slot: None,
                                });
                                cur_sub_wpu = text_end_sub;
                            }
                        }
                    }
                    idx += 1;
                    continue;
                }
                indent_base = Some((idx, state.line_margins()));
                let ignored = indent::is_ignored(tok, &mut current, (line_margin_left, line_margin_right), &state, metrics, options);
                let margins = indent::LineMargins { left: &mut line_margin_left, right: &mut line_margin_right };
                if ignored
                    || indent::apply(rv, idx, &mut current, margins, &mut state, metrics, options)
                {
                    cur_sub_wpu = current.iter().map(|it| it.sub_wpu_width).sum();
                    last_break_after = current.iter().rposition(|it| it.can_break_after);
                    idx += 1;
                    continue;
                }
            }
            // Codes of this group were looked at above.
            let seen = matches!(tok, Token::RawVariable(rv) if rv.group == 0xE0);
            if !seen && indent::is_ignored(tok, &mut current, (line_margin_left, line_margin_right), &state, metrics, options) {
                idx += 1;
                continue;
            }
            ended_after_block = false;

            // Every line starts beside the boxes, also an empty one.
            let takes_room = takes_room(tok);
            if takes_room && current.is_empty() {
                state.enter_frame(&mut y_top_wpu, &mut frames);
            }
            if takes_room && current.is_empty() && !active_exclusions.is_empty() && !empty_to_page_end {
                let fb = default_metrics_for(&state, metrics);
                // An indent code at the start of the line is a tab on this line; only the lines
                // after it begin at the indent.
                let base = indent_base.filter(|b| b.0 == idx).map_or(state.line_margins(), |b| b.1);
                match line_start_beside_boxes(
                    &active_exclusions,
                    &mut y_top_wpu,
                    (fb.line_height_wpu, state.line_spacing_fp16),
                    page_width_wpu,
                    base.0,
                    base.1,
                    chrome.body_bottom_wpu,
                    (tokens, idx, &mut max_inspected_tok),
                    &lines,
                    &mut box_row,
                    min_room_wpu(&state, metrics),
                ) {
                    Some(m) => (line_margin_left, line_margin_right) = m,
                    None => empty_to_page_end = true,
                }
            }
            if let Some(cap) = drop_cap::due(&mut state, &current, tok) {
                let x = line_margin_left + div_round_i64(cur_sub_wpu, SUB_WPU_PER_WPU) as i32;
                let place = (x, y_top_wpu);
                let room = drop_cap::place(&cap, doc, tokens, idx, place, lines.len(), &state, metrics, options);
                if let Some(room) = room {
                    max_inspected_tok = max_inspected_tok.max(room.next);
                    if !lines.is_empty() && y_top_wpu + room.height_wpu > chrome.body_bottom_wpu {
                        page_ended_by_overflow = true;
                        next_page_start_tok = line_start_tok;
                        next_page_state = line_start_state.clone();
                        next_page_f1 = line_start_f1;
                        break;
                    }
                    y_top_wpu += room.text_down_wpu;
                    active_exclusions.push(room.area);
                    for gap in room.gaps {
                        cur_sub_wpu += gap.sub_wpu_width;
                        current.push(gap);
                    }
                    caps.push(room.cap);
                    idx = room.next;
                    continue;
                }
            }
            match tok {
                Token::HardReturn => {
                    let fb = match rest_of_row.take() {
                        Some(row) if row == lines.len() && current.is_empty() => FontLineMetrics {
                            line_height_wpu: 0,
                            ascender_wpu: 0,
                            descender_wpu: 0,
                            ..default_metrics_for(&state, metrics)
                        },
                        _ => default_metrics_for(&state, metrics),
                    };
                    if check_overflow(
                        lines.is_empty(),
                        y_top_wpu,
                        &current,
                        line_spacing_fp16,
                        fb,
                        &page_footnotes,
                        line_start_footnotes_len,
                        &state,
                    ) {
                        page_ended_by_overflow = true;
                        next_page_start_tok = if line_start_tok <= page_start_tok {
                            idx + 1
                        } else {
                            line_start_tok
                        };
                        page_footnotes.truncate(line_start_footnotes_len);
                        next_page_state = line_start_state.clone();
                        next_page_f1 = line_start_f1;
                        break;
                    }
                    let kept_h = new_run
                        .as_ref()
                        .map(|_| compute_line_height_and_baseline(&current, line_spacing_fp16, fb).2);
                    finalize_line_core(
                        &mut lines,
                        &mut y_top_wpu,
                        page_width_wpu,
                        std::mem::take(&mut current),
                        line_start_tok,
                        idx,
                        line_margin_left,
                        line_margin_right,
                        line_just,
                        line_spacing_fp16,
                        LineBreakKind::HardReturn,
                        fb,
                        if cursor_pos.is_none() { cursor_tok } else { None },
                        &mut cursor_pos,
                        Some((&mut hyperlinks, &hyperlink_defs)),
                    );
                    if let (Some(mut run), Some(h), Some(line)) = (new_run.take(), kept_h, lines.last()) {
                        if run.add(line, idx, idx + 1, h, true) {
                            if let Some(kept) = scratch.kept.borrow_mut().as_mut() {
                                kept.keep(run, &mut state);
                            }
                        }
                    }
                    cur_sub_wpu = 0;
                    last_char = None;
                    last_break_after = None;
                    y_top_wpu += state.space_below_paragraph(&lines);
                    cancel_next_hyphen = false;
                    state.start_paragraph();
                    line_start_tok = idx + 1;
                    line_start_state = state.clone();
                    line_start_f1 = f1_skip_depth;
                    line_start_footnotes_len = page_footnotes.len();
                    last_break_state = state.clone();
                    last_break_f1 = f1_skip_depth;
                    last_break_footnotes_len = page_footnotes.len();
                    (line_margin_left, line_margin_right) = state.line_margins();
                    line_just = state.justification;
                    line_spacing_fp16 = state.line_spacing_fp16;
                    idx += 1;
                    continue;
                }
                Token::RawVariable(raw) if raw.is_hard_eol() || raw.is_hard_eol_soft_page() => {
                    let fb = match rest_of_row.take() {
                        Some(row) if row == lines.len() && current.is_empty() => FontLineMetrics {
                            line_height_wpu: 0,
                            ascender_wpu: 0,
                            descender_wpu: 0,
                            ..default_metrics_for(&state, metrics)
                        },
                        _ => default_metrics_for(&state, metrics),
                    };
                    if check_overflow(
                        lines.is_empty(),
                        y_top_wpu,
                        &current,
                        line_spacing_fp16,
                        fb,
                        &page_footnotes,
                        line_start_footnotes_len,
                        &state,
                    ) {
                        page_ended_by_overflow = true;
                        next_page_start_tok = if line_start_tok <= page_start_tok {
                            idx + 1
                        } else {
                            line_start_tok
                        };
                        page_footnotes.truncate(line_start_footnotes_len);
                        next_page_state = line_start_state.clone();
                        next_page_f1 = line_start_f1;
                        break;
                    }
                    finalize_line_core(
                        &mut lines,
                        &mut y_top_wpu,
                        page_width_wpu,
                        std::mem::take(&mut current),
                        line_start_tok,
                        idx,
                        line_margin_left,
                        line_margin_right,
                        line_just,
                        line_spacing_fp16,
                        LineBreakKind::HardReturn,
                        fb,
                        if cursor_pos.is_none() { cursor_tok } else { None },
                        &mut cursor_pos,
                        Some((&mut hyperlinks, &hyperlink_defs)),
                    );
                    cur_sub_wpu = 0;
                    last_char = None;
                    last_break_after = None;
                    y_top_wpu += state.space_below_paragraph(&lines);
                    cancel_next_hyphen = false;
                    state.start_paragraph();
                    line_start_tok = idx + 1;
                    line_start_state = state.clone();
                    line_start_f1 = f1_skip_depth;
                    line_start_footnotes_len = page_footnotes.len();
                    last_break_state = state.clone();
                    last_break_f1 = f1_skip_depth;
                    last_break_footnotes_len = page_footnotes.len();
                    (line_margin_left, line_margin_right) = state.line_margins();
                    line_just = state.justification;
                    line_spacing_fp16 = state.line_spacing_fp16;
                    idx += 1;
                    continue;
                }
                Token::HardPage => {
                    let fb = default_metrics_for(&state, metrics);
                    let in_column = state.active_columns.is_some()
                        && current.is_empty()
                        && page_end::fits_in_column(&lines, &column_frames, fb.line_height_wpu, chrome.body_bottom_wpu);
                    if !in_column && check_overflow(
                        lines.is_empty(),
                        y_top_wpu,
                        &current,
                        line_spacing_fp16,
                        fb,
                        &page_footnotes,
                        line_start_footnotes_len,
                        &state,
                    ) {
                        page_ended_by_overflow = true;
                        next_page_start_tok = if line_start_tok <= page_start_tok {
                            idx + 1
                        } else {
                            line_start_tok
                        };
                        page_footnotes.truncate(line_start_footnotes_len);
                        next_page_state = line_start_state.clone();
                        next_page_f1 = line_start_f1;
                        break;
                    }
                    finalize_line_core(
                        &mut lines,
                        &mut y_top_wpu,
                        page_width_wpu,
                        std::mem::take(&mut current),
                        line_start_tok,
                        idx,
                        line_margin_left,
                        line_margin_right,
                        line_just,
                        line_spacing_fp16,
                        LineBreakKind::HardPage,
                        fb,
                        if cursor_pos.is_none() { cursor_tok } else { None },
                        &mut cursor_pos,
                        Some((&mut hyperlinks, &hyperlink_defs)),
                    );
                    page_ended_by_hpg = true;
                    state.start_paragraph();
                    next_page_start_tok = idx + 1;
                    next_page_state = state.clone();
                    next_page_f1 = f1_skip_depth;
                    break;
                }
                Token::RawVariable(raw) if raw.is_hard_page() => {
                    let fb = default_metrics_for(&state, metrics);
                    let in_column = state.active_columns.is_some()
                        && current.is_empty()
                        && page_end::fits_in_column(&lines, &column_frames, fb.line_height_wpu, chrome.body_bottom_wpu);
                    if !in_column && check_overflow(
                        lines.is_empty(),
                        y_top_wpu,
                        &current,
                        line_spacing_fp16,
                        fb,
                        &page_footnotes,
                        line_start_footnotes_len,
                        &state,
                    ) {
                        page_ended_by_overflow = true;
                        next_page_start_tok = if line_start_tok <= page_start_tok {
                            idx + 1
                        } else {
                            line_start_tok
                        };
                        page_footnotes.truncate(line_start_footnotes_len);
                        next_page_state = line_start_state.clone();
                        next_page_f1 = line_start_f1;
                        break;
                    }
                    finalize_line_core(
                        &mut lines,
                        &mut y_top_wpu,
                        page_width_wpu,
                        std::mem::take(&mut current),
                        line_start_tok,
                        idx,
                        line_margin_left,
                        line_margin_right,
                        line_just,
                        line_spacing_fp16,
                        LineBreakKind::HardPage,
                        fb,
                        if cursor_pos.is_none() { cursor_tok } else { None },
                        &mut cursor_pos,
                        Some((&mut hyperlinks, &hyperlink_defs)),
                    );
                    page_ended_by_hpg = true;
                    state.start_paragraph();
                    next_page_start_tok = idx + 1;
                    next_page_state = state.clone();
                    next_page_f1 = f1_skip_depth;
                    break;
                }
                Token::RawVariable(raw) if raw.force_page().is_some() => {
                    let wanted = raw.force_page().unwrap_or(ForcedPage::New);
                    let empty = current.is_empty()
                        && lines.is_empty()
                        && table_rules.is_empty()
                        && graphics_boxes.is_empty();
                    let first_line = empty || (lines.is_empty() && table_rules.is_empty());
                    if !page_end::must_leave(wanted, displayed_page_number, first_line)
                        || (empty && state.forced_page_at == Some(idx))
                    {
                        idx += 1;
                        continue;
                    }
                    if !current.is_empty() {
                        finalize_line_core(
                            &mut lines,
                            &mut y_top_wpu,
                            page_width_wpu,
                            std::mem::take(&mut current),
                            line_start_tok,
                            idx,
                            line_margin_left,
                            line_margin_right,
                            line_just,
                            line_spacing_fp16,
                            LineBreakKind::HardPage,
                            default_metrics_for(&state, metrics),
                            if cursor_pos.is_none() { cursor_tok } else { None },
                            &mut cursor_pos,
                            Some((&mut hyperlinks, &hyperlink_defs)),
                        );
                        state.start_paragraph();
                    }
                    page_ended_by_hpg = true;
                    state.forced_page_at = empty.then_some(idx);
                    next_page_start_tok = idx;
                    next_page_state = state.clone();
                    next_page_f1 = f1_skip_depth;
                    break;
                }
                Token::RawSingleByte(0xBC) => {
                    idx += 1;
                    continue;
                }
                _ => {}
            }

            // Plain characters at the start of a line: their lines may be known from an earlier
            // layout (`kept_lines`), or are kept for the next one.
            let joins = std::mem::take(&mut joins_run);
            if !joins && new_run.is_some() {
                // The run goes on with this character.
            } else if keeps_lines
                && current.is_empty()
                && last_break_after.is_none()
                && matches!(&tokens[idx], Token::Char(_))
                && active_exclusions.is_empty()
                && page_boxes.is_empty()
                && graphics_boxes.is_empty()
                && boxes_top.is_none()
                && !empty_to_page_end
                && !cancel_next_hyphen
                && active_hyperlink_slot.is_none()
                && merge_text.as_ref().is_none_or(|m| m.0 != idx)
                && number_text.as_ref().is_none_or(|n| n.0 != idx)
                && state.is_plain_body()
            {
                let frame = kept_lines::LineFrame {
                    left: line_margin_left,
                    right: line_margin_right,
                    just: line_just,
                    spacing_fp16: line_spacing_fp16,
                };
                let found = if places_kept {
                    scratch.kept.borrow().as_ref().and_then(|k| k.find(idx, &mut state, frame))
                } else {
                    None
                };
                if let Some((run, first, count)) = found {
                    let mut page_full = false;
                    let line_indents = state.indents;
                    for i in first..count {
                        let Some(l) = scratch.kept.borrow().as_ref().map(|k| k.line(run, i)) else {
                            break;
                        };
                        // The token the layout was at when it ended this line.
                        idx = l.seen;
                        max_inspected_tok = max_inspected_tok.max(idx);
                        if !l.last {
                            state.indents.first_line = false;
                        }
                        if overflows_page(
                            lines.is_empty(),
                            y_top_wpu,
                            l.raw_height_wpu,
                            &page_footnotes,
                            line_start_footnotes_len,
                            &state,
                        ) {
                            page_ended_by_overflow = true;
                            next_page_start_tok = if line_start_tok <= page_start_tok {
                                idx + 1
                            } else {
                                line_start_tok
                            };
                            page_footnotes.truncate(line_start_footnotes_len);
                            next_page_state = line_start_state.clone();
                            next_page_f1 = line_start_f1;
                            page_full = true;
                            break;
                        }
                        lines.push(LayoutLine {
                            line_index: lines.len(),
                            start_token: line_start_tok,
                            end_token: l.end,
                            x_start_wpu: line_margin_left,
                            y_top_wpu,
                            baseline_y_wpu: y_top_wpu + l.baseline_wpu,
                            line_height_wpu: l.height_wpu,
                            width_wpu: 0,
                            margin_left_wpu: line_margin_left,
                            margin_right_wpu: line_margin_right,
                            justification: line_just,
                            ended_by: if l.last { LineBreakKind::HardReturn } else { LineBreakKind::SoftReturn },
                            glyphs: Vec::new(),
                            tab_ends: Vec::new(),
                            boxes: Vec::new(),
                            end_x_wpu: line_margin_left,
                            grown_wpu: 0,
            measured: Vec::new(),
            cell: None,
            spread: None,
            part: None,
                        });
                        y_top_wpu += l.height_wpu;
                        sparse = true;
                        if let Some(new) = &mut new_run {
                            new.add_placed(&l);
                        }
                        if l.last {
                            y_top_wpu += state.space_below_paragraph(&lines);
                            state.start_paragraph();
                            line_start_state = state.clone();
                        } else {
                            let start_state = std::mem::replace(&mut line_start_state, state.clone());
                            paragraph_lines.push(LineStart {
                                token: line_start_tok,
                                state: start_state,
                                f1: line_start_f1,
                                footnotes: line_start_footnotes_len,
                            });
                        }
                        line_start_tok = l.next;
                        line_start_f1 = f1_skip_depth;
                        line_start_footnotes_len = page_footnotes.len();
                        (line_margin_left, line_margin_right) = state.line_margins();
                        line_just = state.justification;
                        line_spacing_fp16 = state.line_spacing_fp16;
                        idx = l.next;
                    }
                    let joined = new_run.take();
                    if page_full {
                        break;
                    }
                    if let (Some(run), Some(kept)) = (joined, scratch.kept.borrow_mut().as_mut()) {
                        // The state is that of the hard return but for the new paragraph's indents.
                        let indents = std::mem::replace(&mut state.indents, line_indents);
                        kept.keep(run, &mut state);
                        state.indents = indents;
                    }
                    // As after any hard return.
                    cur_sub_wpu = 0;
                    last_char = None;
                    last_break_state = state.clone();
                    last_break_f1 = f1_skip_depth;
                    last_break_footnotes_len = page_footnotes.len();
                    continue;
                }
                // A run that was to go on with kept lines ends here instead.
                new_run = (!joins).then(|| kept_lines::NewRun::new(idx, frame, state.indents.first_line));
            }

            let max_sub = (page_width_wpu - line_margin_left - line_margin_right).max(MIN_LINE_WPU) as i64
                * SUB_WPU_PER_WPU;
            let eff_cur_sub = current.end_sub(None, max_sub);
            let merge_char = merge_text.as_mut().filter(|m| m.0 == idx).and_then(|m| m.1.pop());
            let number = number_text.as_mut().filter(|n| n.0 == idx);
            let is_number = number.is_some();
            let item = match (merge_char, number) {
                (Some(ch), _) => Some(make_merge_pending_item(idx, ch, &state, metrics, options)),
                (None, Some(n)) => n
                    .1
                    .pop()
                    .map(|ch| make_char_pending_item(idx, ch, &state, metrics, options, last_char.as_ref())),
                (None, None) => make_token_pending_item(
                    tok,
                    idx,
                    eff_cur_sub,
                    line_margin_left,
                    &state,
                    metrics,
                    options,
                    last_char.as_ref(),
                ),
            };
            let Some(mut item) = item else {
                idx += usize::from(!is_number);
                continue;
            };
            if current.ignores(&item) {
                idx += usize::from(!is_number);
                continue;
            }
            item.hyperlink_slot = active_hyperlink_slot;

            if item.is_room() {
                let at = (tokens, idx);
                let read = center_tab::limit(&mut item, at, line_margin_left, max_sub, &state, doc, metrics, options);
                max_inspected_tok = max_inspected_tok.max(read);
                last_char = None;
            } else if let Some((ch, ref st, _)) = item.glyph {
                last_char = Some((ch, st.clone()));
            }

            let would_overflow = overflows(
                current.end_sub(Some(&item), max_sub),
                current.end_sub(None, max_sub),
                max_sub,
                line_just,
                last_break_after,
                &current,
                state.hzone_right_256,
                state.indents.on_line(state.line_margins().0 - line_margin_left),
            );
            let tab_starts_line = tab_starts_line(&item, &mut current, max_sub);
            if tab_starts_line {
                last_break_after = Some(current.len() - 1);
                last_break_state = state.clone();
                last_break_f1 = f1_skip_depth;
                last_break_footnotes_len = page_footnotes.len();
            }
            let would_overflow = would_overflow || tab_starts_line;
            if would_overflow
                && merge_char.is_none()
                && word_behind_merge_code_is_too_long(&current, last_break_after, tokens, idx, max_sub, &state, metrics, options, &mut max_inspected_tok)
            {
                last_break_after = None;
            }

            // Spaces at the right margin stay on the current line, but only two that do not fit.
            let rest = (idx + 1..).zip(tokens.iter_range(idx + 1..tokens.len())).map(|(at, tok)| {
                max_inspected_tok = max_inspected_tok.max(at);
                tok
            });
            let ends_line = spaces_end_line(&item, &mut current, max_sub, would_overflow, rest, (&state, doc));
            if ends_line {
                last_break_after = Some(current.len());
                last_break_state = state.clone();
                last_break_f1 = f1_skip_depth;
                last_break_footnotes_len = page_footnotes.len();
                current.push(item.clone());
            }
            if would_overflow && (ends_line || !item.suppress_at_wrap) && !current.is_empty() {
                state.indents.first_line = false;
                let fb = default_metrics_for(&state, metrics);
                // Auto H-Zone hyphenation when enabled and no explicit break sits inside the word.
                if state.hyphenation_enabled && !state.foreign_language && !cancel_next_hyphen {
                    if let Some((cur_ch, _, _)) = item.glyph {
                        if cur_ch.is_ascii_alphabetic() {
                            let w_start = current
                                .iter()
                                .rposition(|it| {
                                    !it.glyph
                                        .as_ref()
                                        .is_some_and(|(c, _, _)| c.is_ascii_alphabetic())
                                })
                                .map(|p| p + 1)
                                .unwrap_or(0);
                            let has_soft_in_word = current[w_start..].iter().any(|it| {
                                matches!(
                                    tokens.get(it.token_index),
                                    Some(Token::RawSingleByte(
                                        crate::codes::HYPH_SOFT
                                    | crate::codes::HYPH_SOFT_AT_END
                                            | crate::codes::HYPH_SOFT_RETURN
                                            | crate::codes::HYPH_HARD
                                    ))
                                )
                            });
                            if !has_soft_in_word && w_start < current.len() {
                                let w_start_sub: i64 =
                                    current[..w_start].iter().map(|it| it.sub_wpu_width).sum();
                                let hzone_left_sub =
                                    (state.hzone_left_pct.clamp(0, 50) as i64) * max_sub / 100;
                                if w_start_sub < max_sub - hzone_left_sub {
                                    let mut full_word: String = current[w_start..]
                                        .iter()
                                        .filter_map(|it| it.glyph.as_ref().map(|(c, _, _)| *c))
                                        .collect();
                                    let cur_word_len = full_word.len();
                                    let mut scan = idx;
                                    while scan < tokens.len() && full_word.len() < 48 {
                                        match tokens.get(scan) {
                                            Some(Token::Char(c)) if c.is_ascii_alphabetic() => {
                                                full_word.push(*c);
                                                scan += 1;
                                            }
                                            _ => break,
                                        }
                                    }
                                    let hyph_item = make_char_pending_item(
                                        current[current.len() - 1].token_index,
                                        '-',
                                        &state,
                                        metrics,
                                        options,
                                        None,
                                    );
                                    let pts = crate::hyphen::hyphenate_word(&full_word);
                                    let mut best_bp: Option<usize> = None;
                                    for bp in pts {
                                        if bp >= 2 && bp <= cur_word_len {
                                            let pref_sub: i64 = current[w_start..w_start + bp]
                                                .iter()
                                                .map(|it| it.sub_wpu_width)
                                                .sum();
                                            if w_start_sub + pref_sub + hyph_item.sub_wpu_width
                                                <= max_sub
                                            {
                                                best_bp = Some(bp);
                                            }
                                        }
                                    }
                                    if let Some(bp) = best_bp {
                                        let insert_at = w_start + bp;
                                        let mut h = hyph_item;
                                        h.can_break_after = true;
                                        current.insert(insert_at, h);
                                        last_break_after = Some(insert_at);
                                        last_break_state = state.clone();
                                        last_break_f1 = f1_skip_depth;
                last_break_footnotes_len = page_footnotes.len();
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(break_after) = last_break_after {
                    let head_slice = &current[..break_after + 1];
                    let kept_h = new_run
                        .as_ref()
                        .map(|_| compute_line_height_and_baseline(head_slice, line_spacing_fp16, fb).2);
                    if check_overflow(
                        lines.is_empty(),
                        y_top_wpu,
                        head_slice,
                        line_spacing_fp16,
                        fb,
                        &page_footnotes[..last_break_footnotes_len.max(line_start_footnotes_len)],
                        line_start_footnotes_len,
                        &state,
                    ) {
                        page_ended_by_overflow = true;
                        next_page_start_tok = if line_start_tok <= page_start_tok {
                            idx + 1
                        } else {
                            line_start_tok
                        };
                        page_footnotes.truncate(line_start_footnotes_len);
                        next_page_state = line_start_state.clone();
                        next_page_f1 = line_start_f1;
                        break;
                    }
                    let resume_tok = current[break_after].token_index + 1;
                    let broke_at_soft_hyph = matches!(
                        tokens.get(current[break_after].token_index),
                        Some(Token::RawSingleByte(crate::codes::HYPH_SOFT | crate::codes::HYPH_SOFT_AT_END))
                    );
                    let tail = current.split_off(break_after + 1);
                    if broke_at_soft_hyph {
                        let h = make_char_pending_item(
                            current[break_after].token_index,
                            '-',
                            &state,
                            metrics,
                            options,
                            None,
                        );
                        current.push(h);
                    }
                    let end_tok = current.last().map(|it| it.token_index + 1).unwrap_or(idx);
                    finalize_line_core(
                        &mut lines,
                        &mut y_top_wpu,
                        page_width_wpu,
                        std::mem::take(&mut current),
                        line_start_tok,
                        end_tok,
                        line_margin_left,
                        line_margin_right,
                        line_just,
                        line_spacing_fp16,
                        LineBreakKind::SoftReturn,
                        fb,
                        if cursor_pos.is_none() { cursor_tok } else { None },
                        &mut cursor_pos,
                        Some((&mut hyperlinks, &hyperlink_defs)),
                    );
                    let filled_from = line_start_tok;
                    line_start_tok = tail.first().map_or(idx + usize::from(ends_line), |it| it.token_index);
                    last_break_state.indents.first_line = false;
                    let start_state = std::mem::replace(&mut line_start_state, last_break_state.clone());
                    paragraph_lines.push(LineStart {
                        token: filled_from,
                        state: start_state,
                        f1: line_start_f1,
                        footnotes: line_start_footnotes_len,
                    });
                    line_start_f1 = last_break_f1;
                    line_start_footnotes_len = last_break_footnotes_len;
                    if line_start_tok > resume_tok {
                        line_start_tok = resume_tok;
                    }
                    (line_margin_left, line_margin_right) = state.line_margins();
                    if !active_exclusions.is_empty() {
                        let (eml, emr) = constrain_margins_for_exclusions(
                            &active_exclusions,
                            &mut y_top_wpu,
                            spaced(fb.line_height_wpu, state.line_spacing_fp16),
                            page_width_wpu,
                            line_margin_left,
                            line_margin_right,
                            &lines,
                            &mut box_row,
                            min_room_wpu(&last_break_state, metrics),
                        );
                        line_margin_left = eml;
                        line_margin_right = emr;
                    }
                    line_just = state.justification;
                    line_spacing_fp16 = state.line_spacing_fp16;
                    current = tail;
                    cur_sub_wpu = current.iter().map(|it| it.sub_wpu_width).sum();
                    last_break_after = current.iter().rposition(|it| it.can_break_after);
                    // Beside a box the next room can be narrower than the word that was taken
                    // along: WP 8.1 cuts it where the room ends and goes on in the next one.
                    while !active_exclusions.is_empty() && !current.is_empty() {
                        let max_sub = max_sub_of(page_width_wpu, line_margin_left, line_margin_right);
                        if cur_sub_wpu + item.sub_wpu_width <= max_sub {
                            break;
                        }
                        let fits = items_that_fit(&current, max_sub);
                        if check_overflow(
                            lines.is_empty(),
                            y_top_wpu,
                            &current,
                            line_spacing_fp16,
                            fb,
                            &page_footnotes,
                            line_start_footnotes_len,
                            &state,
                        ) {
                            break;
                        }
                        let rest = current.split_off(fits);
                        let end_tok = current.last().map_or(idx, |it| it.token_index + 1);
                        finalize_line_core(
                            &mut lines,
                            &mut y_top_wpu,
                            page_width_wpu,
                            std::mem::take(&mut current),
                            line_start_tok,
                            end_tok,
                            line_margin_left,
                            line_margin_right,
                            line_just,
                            line_spacing_fp16,
                            LineBreakKind::SoftReturn,
                            fb,
                            if cursor_pos.is_none() { cursor_tok } else { None },
                            &mut cursor_pos,
                            Some((&mut hyperlinks, &hyperlink_defs)),
                        );
                        paragraph_lines.push(LineStart {
                            token: line_start_tok,
                            state: line_start_state.clone(),
                            f1: line_start_f1,
                            footnotes: line_start_footnotes_len,
                        });
                        line_start_tok = rest.first().map_or(item.token_index, |it| it.token_index);
                        (line_margin_left, line_margin_right) = constrain_margins_for_exclusions(
                            &active_exclusions,
                            &mut y_top_wpu,
                            spaced(fb.line_height_wpu, state.line_spacing_fp16),
                            page_width_wpu,
                            state.line_margins().0,
                            state.line_margins().1,
                            &lines,
                            &mut box_row,
                            min_room_wpu(&last_break_state, metrics),
                        );
                        current = rest;
                        cur_sub_wpu = current.iter().map(|it| it.sub_wpu_width).sum();
                        last_break_after = None;
                    }
                    let _ = resume_tok;
                    if let Some(h) = kept_h {
                        // A run is kept only if each of its lines starts as a page would start
                        // there: with words carried over that fit on it.
                        let room = max_sub_of(page_width_wpu, line_margin_left, line_margin_right);
                        let fits = current.is_empty() || current.end_sub(None, room) <= room;
                        let kept = new_run.as_mut().zip(lines.last());
                        if !fits || !kept.is_some_and(|(run, line)| run.add(line, idx, line_start_tok, h, false)) {
                            new_run = None;
                        } else if places_kept {
                            // The rest of the paragraph may be known from here on.
                            let frame = kept_lines::LineFrame {
                                left: line_margin_left,
                                right: line_margin_right,
                                just: line_just,
                                spacing_fp16: line_spacing_fp16,
                            };
                            let kept = scratch.kept.borrow();
                            if kept.as_ref().is_some_and(|k| k.find(line_start_tok, &mut state, frame).is_some()) {
                                current.clear();
                                cur_sub_wpu = 0;
                                last_break_after = None;
                                last_char = None;
                                idx = line_start_tok;
                                joins_run = true;
                                continue;
                            }
                        }
                    }
                } else {
                    if check_overflow(
                        lines.is_empty(),
                        y_top_wpu,
                        &current,
                        line_spacing_fp16,
                        fb,
                        &page_footnotes,
                        line_start_footnotes_len,
                        &state,
                    ) {
                        page_ended_by_overflow = true;
                        next_page_start_tok = if line_start_tok <= page_start_tok {
                            idx + 1
                        } else {
                            line_start_tok
                        };
                        page_footnotes.truncate(line_start_footnotes_len);
                        next_page_state = line_start_state.clone();
                        next_page_f1 = line_start_f1;
                        break;
                    }
                    let kept_h = new_run
                        .as_ref()
                        .map(|_| compute_line_height_and_baseline(&current, line_spacing_fp16, fb).2);
                    let end_tok = current.last().map(|it| it.token_index + 1).unwrap_or(idx);
                    finalize_line_core(
                        &mut lines,
                        &mut y_top_wpu,
                        page_width_wpu,
                        std::mem::take(&mut current),
                        line_start_tok,
                        end_tok,
                        line_margin_left,
                        line_margin_right,
                        line_just,
                        line_spacing_fp16,
                        LineBreakKind::SoftReturn,
                        fb,
                        if cursor_pos.is_none() { cursor_tok } else { None },
                        &mut cursor_pos,
                        Some((&mut hyperlinks, &hyperlink_defs)),
                    );
                    cur_sub_wpu = 0;
                    last_break_after = None;
                    paragraph_lines.push(LineStart {
                        token: line_start_tok,
                        state: std::mem::replace(&mut line_start_state, state.clone()),
                        f1: line_start_f1,
                        footnotes: line_start_footnotes_len,
                    });
                    line_start_tok = item.token_index;
                    line_start_f1 = f1_skip_depth;
                    line_start_footnotes_len = page_footnotes.len();
                    last_break_state = state.clone();
                    last_break_f1 = f1_skip_depth;
                    last_break_footnotes_len = page_footnotes.len();
                    (line_margin_left, line_margin_right) = state.line_margins();
                    if !active_exclusions.is_empty() {
                        let (eml, emr) = constrain_margins_for_exclusions(
                            &active_exclusions,
                            &mut y_top_wpu,
                            spaced(fb.line_height_wpu, state.line_spacing_fp16),
                            page_width_wpu,
                            line_margin_left,
                            line_margin_right,
                            &lines,
                            &mut box_row,
                            min_room_wpu(&last_break_state, metrics),
                        );
                        line_margin_left = eml;
                        line_margin_right = emr;
                    }
                    line_just = state.justification;
                    line_spacing_fp16 = state.line_spacing_fp16;
                    if let Some(h) = kept_h {
                        // A run is kept only if each of its lines starts as a page would start
                        // there: with words carried over that fit on it.
                        let fits = current.is_empty();
                        let kept = new_run.as_mut().zip(lines.last());
                        if !fits || !kept.is_some_and(|(run, line)| run.add(line, idx, line_start_tok, h, false)) {
                            new_run = None;
                        } else if places_kept {
                            // The rest of the paragraph may be known from here on.
                            let frame = kept_lines::LineFrame {
                                left: line_margin_left,
                                right: line_margin_right,
                                just: line_just,
                                spacing_fp16: line_spacing_fp16,
                            };
                            let kept = scratch.kept.borrow();
                            if kept.as_ref().is_some_and(|k| k.find(line_start_tok, &mut state, frame).is_some()) {
                                current.clear();
                                cur_sub_wpu = 0;
                                last_break_after = None;
                                last_char = None;
                                idx = line_start_tok;
                                joins_run = true;
                                continue;
                            }
                        }
                    }
                }
            }

            if ends_line {
                idx += 1;
                continue;
            }
            if would_overflow {
                move_tab(&mut item, tok, &mut current, max_sub_of(page_width_wpu, line_margin_left, line_margin_right), line_margin_left, &state, metrics, options);
            }
            if item.kind == PendingKind::Space || item.kind == PendingKind::Tab {
                cancel_next_hyphen = false;
            }
            cur_sub_wpu += item.sub_wpu_width;
            if item.can_break_after {
                last_break_after = Some(current.len());
                last_break_state = state.clone();
                last_break_f1 = f1_skip_depth;
                last_break_footnotes_len = page_footnotes.len();
            }
            current.push(item);
            if !is_number && merge_text.as_ref().is_none_or(|m| m.0 != idx || m.1.is_empty()) {
                idx += 1;
            }
        }

        if trigger_hoist {
            continue;
        }

        if idx >= tokens.len() {
            max_inspected_tok = max_inspected_tok.max(tokens.len());
        }

        if page_start_tok >= tokens.len()
            && (!state.pending_endnotes.is_empty() || !page_footnotes.is_empty())
        {
            ended_after_block = true;
        }

        // Flush final line at EOF (not when stopped by overflow, HardPage, or right after a table/column block).
        if !page_ended_by_overflow && !page_ended_by_hpg {
            max_inspected_tok = max_inspected_tok.max(tokens.len());
            let fb = default_metrics_for(&state, metrics);
            if !current.is_empty()
                || (!ended_after_block
                    && (lines.is_empty()
                        || lines
                            .last()
                            .is_some_and(|l| l.ended_by == LineBreakKind::HardReturn)))
            {
                if check_overflow(
                    lines.is_empty(),
                    y_top_wpu,
                    &current,
                    line_spacing_fp16,
                    fb,
                    &page_footnotes,
                    line_start_footnotes_len,
                    &state,
                ) {
                    page_ended_by_overflow = true;
                    next_page_start_tok = if line_start_tok <= page_start_tok {
                        tokens.len()
                    } else {
                        line_start_tok
                    };
                    page_footnotes.truncate(line_start_footnotes_len);
                    next_page_state = line_start_state.clone();
                    next_page_f1 = line_start_f1;
                } else {
                    finalize_line_core(
                        &mut lines,
                        &mut y_top_wpu,
                        page_width_wpu,
                        current,
                        line_start_tok,
                        tokens.len(),
                        line_margin_left,
                        line_margin_right,
                        line_just,
                        line_spacing_fp16,
                        LineBreakKind::EndOfDocument,
                        fb,
                        if cursor_pos.is_none() { cursor_tok } else { None },
                        &mut cursor_pos,
                        Some((&mut hyperlinks, &hyperlink_defs)),
                    );
                    next_page_start_tok = tokens.len();
                    next_page_state = state.clone();
                    next_page_f1 = f1_skip_depth;
                }
            } else {
                next_page_start_tok = tokens.len();
                next_page_state = state.clone();
                next_page_f1 = f1_skip_depth;
            }
        }

        // Verify no hoisted token got pushed past this page's end.
        let out_of_range: Vec<usize> = accepted_hoists
            .iter()
            .copied()
            .filter(|&h| h >= next_page_start_tok)
            .collect();
        if !out_of_range.is_empty() && retries < MAX_HOIST_RETRIES_PER_PAGE {
            for h in out_of_range {
                accepted_hoists.remove(&h);
                reverted_hoists.insert(h);
            }
            retries += 1;
            continue;
        }

        let moved: Vec<usize> = page_boxes.range(next_page_start_tok..).map(|(&t, _)| t).collect();
        if !moved.is_empty() && box_retries < MAX_BOX_RETRIES {
            for t in moved {
                page_boxes.remove(&t);
                late_boxes.insert(t);
            }
            box_retries += 1;
            continue;
        }

        // Apply deferred tokens that ended up inside this page so the next page sees them.
        let mut dummy_sup = 0u8;
        for d_idx in deferred_page_tokens {
            if d_idx < next_page_start_tok {
                if let Some(dtok) = tokens.get(d_idx) {
                    next_page_state.apply_page_token(dtok, &mut dummy_sup, doc);
                }
            }
        }

        // Block Protect rewind: keep protected spans intact on the next page when possible.
        if page_ended_by_overflow && block_protect_end.is_none_or(|end| end >= line_start_tok) {
            if let Some((bp_tok, bp_state, bp_f1)) = block_protect_start {
                let [above, rules, fills, footnotes] = above_block_protect;
                if above > 0 && bp_tok > page_start_tok {
                    lines.truncate(above);
                    table_rules.truncate(rules);
                    table_fills.truncate(fills);
                    page_footnotes.truncate(footnotes);
                    next_page_start_tok = bp_tok;
                    // What was already placed of columns or a table is not on this page any more.
                    next_page_state = bp_state;
                    next_page_f1 = bp_f1;
                }
            }
        }

        // Widow/Orphan protection across soft page breaks (prevent 1-line orphan or widow split).
        // The rest of a table or of parallel columns continues beside what is already placed, so
        // no line of them can move alone.
        let continues =
            next_page_state.table_resume.is_some() || !next_page_state.parallel_resume.is_empty();
        if page_ended_by_overflow && (state.widow_orphan || state.turns_widow_orphan_on(doc)) && lines.len() >= 2 && !continues {
            let soft = lines.iter().rev().take_while(|l| l.ended_by == LineBreakKind::SoftReturn).count();
            let ends_with_next = tokens.get(idx).is_none_or(page_end::ends_paragraph);
            let moved = match state.widow_orphan {
                true => page_end::lines_to_move(soft, ends_with_next),
                // Switched on with the next page, it only keeps that from beginning with a last line (`97a7`).
                false => usize::from(ends_with_next && soft > 0),
            };
            if moved > 0 && moved < lines.len() {
                if let Some(start) = paragraph_lines.back(moved) {
                    lines.truncate(lines.len() - moved);
                    page_footnotes.truncate(start.footnotes);
                    next_page_start_tok = start.token;
                    next_page_state = start.state;
                    next_page_f1 = start.f1;
                    cursor_pos = cursor_pos.filter(|c| c.line_index < lines.len());
                }
            }
        }

        let mut patterns = para_border::draw(frames, &lines, &mut table_fills, &mut table_rules);
        drop_cap::finish(caps, &mut lines, &mut table_fills, &mut table_rules);

        // Center Current Page / Center Pages: vertically center body content between margins.
        if (state.center_current_page || state.center_pages) && !lines.is_empty() {
            let last_bottom = lines
                .last()
                .map(|l| l.y_top_wpu + l.line_height_wpu)
                .unwrap_or(chrome.body_top_wpu);
            // Boxes that text stands beside or below belong to what is centered (live WP 8.1, note 38).
            let moves = |b: &LayoutGraphicsBox| {
                !b.is_through() && b.token_index < next_page_start_tok
            };
            let box_bottom = active_exclusions.iter().map(|e| e.y1_wpu).max().filter(|_| graphics_boxes.iter().any(moves));
            let last_bottom = last_bottom.max(box_bottom.unwrap_or(0));
            let content_h = (last_bottom - chrome.body_top_wpu).max(0);
            // The footnotes of the page take their part of the height.
            let notes_h = footnote_block_height_wpu(&page_footnotes, NoteSpace::of(&state.footnote_options, doc));
            let avail_h = (chrome.body_bottom_wpu - chrome.body_top_wpu - notes_h).max(0);
            let shift_y = ((avail_h - content_h).max(0)) / 2;
            if shift_y > 0 {
                for l in &mut lines {
                    l.y_top_wpu += shift_y;
                    l.baseline_y_wpu += shift_y;
                    for g in &mut l.glyphs {
                        g.baseline_y_wpu += shift_y;
                    }
                }
                for f in &mut table_fills {
                    f.y_wpu += shift_y;
                }
                patterns.iter_mut().for_each(|b| b.shift(0, shift_y));
                graphics_boxes.iter_mut().filter(|b| moves(b)).for_each(|b| b.shift(0, shift_y));
                for r in &mut table_rules {
                    r.y0_wpu += shift_y;
                    r.y1_wpu += shift_y;
                }
                for hl in &mut hyperlinks {
                    hl.y0_wpu += shift_y;
                    hl.y1_wpu += shift_y;
                }
                for cm in &mut comments {
                    cm.y_top_wpu += shift_y;
                }
                for (_, _, by) in &mut bookmark_log {
                    *by += shift_y;
                }
                if let Some(ref mut c) = cursor_pos {
                    c.y_top_wpu += shift_y;
                    c.baseline_y_wpu += shift_y;
                }
            }
        }

        // Flush any remaining endnotes at EOF (after the final body page, spilling onto extra trailing pages if needed).
        if !page_ended_by_overflow
            && !page_ended_by_hpg
            && next_page_start_tok >= tokens.len()
            && !next_page_state.pending_endnotes.is_empty()
        {
            let eff_bot = (chrome.body_bottom_wpu
                - footnote_block_height_wpu(
                    &page_footnotes,
                    NoteSpace::of(&state.footnote_options, doc),
                ))
            .max(chrome.body_top_wpu);
            let page_is_empty = lines.is_empty() && page_footnotes.is_empty();
            // The notes start on the empty line behind the last Hard Return, and below columns as
            // other text does.
            let empty_end = lines.last().filter(|l| {
                l.glyphs.is_empty()
                    && l.ended_by == LineBreakKind::EndOfDocument
                    && (l.start_token >= tokens.len() || line_numbers::is_blank(l, tokens))
            });
            if let Some(line) = empty_end {
                y_top_wpu = line.y_top_wpu;
            } else if let Some(def) = state.active_columns.as_ref().filter(|_| ended_after_block && !lines.is_empty()) {
                let gap = state.space_between_column_rows(def, metrics);
                y_top_wpu = if column_notes.is_empty() { y_top_wpu + gap } else { chrome.body_bottom_wpu };
            }
            let mut pending_tmp = std::mem::take(&mut next_page_state.pending_endnotes);
            let overflowed_en = layout_pending_endnotes_into(
                doc,
                &mut pending_tmp,
                &mut endnote_lines,
                &mut y_top_wpu,
                eff_bot,
                page_is_empty,
                &next_page_state,
                initial_font_family,
                initial_size_50pt,
                estimated_total_pages,
                metrics,
                options,
                &mut page_uses_total_pages,
            );
            next_page_state.pending_endnotes = pending_tmp;
            if overflowed_en {
                page_ended_by_overflow = true;
            }
        }

        // Position collected footnotes flush above chrome.body_bottom_wpu; what does not fit below
        // the text continues on the next page.
        let mut footnote_lines = column_notes.lines;
        let mut footnote_rules = column_notes.rules;
        if !column_notes.rest.is_empty() {
            next_page_state.footnote_carry = column_notes.rest;
            page_ended_by_overflow |= !page_ended_by_hpg;
        }
        if !page_footnotes.is_empty() {
            let gap = NoteSpace::of(&state.footnote_options, doc);
            let line_bottom = |l: &LayoutLine| l.y_top_wpu + l.line_height_wpu;
            let content_end_y = lines
                .iter()
                .chain(&endnote_lines)
                .map(line_bottom)
                // The notes may begin in the space below the text of the last table row.
                .chain(table_rules.iter().map(|r| r.y1_wpu - crate::native_table::DEFAULT_ROW_MARGIN_BOTTOM))
                .fold(chrome.body_top_wpu, i32::max);
            let ends_with_endnote = endnote_lines.iter().map(line_bottom).max() == Some(content_end_y);
            // The line spacing of the last line of text does not hold for the notes below it.
            let last = lines.last().filter(|l| line_bottom(l) == content_end_y && !ends_with_endnote && l.cell.is_none());
            let spaced = last.map_or(0, |l| {
                // The spacing in force behind the line may be another one.
                let whole = l.glyphs.iter().map(|g| state.line_metrics(metrics, &g.style).line_height_wpu).max();
                let height = i64::from(l.line_height_wpu);
                let whole = whole.unwrap_or_else(|| div_round_i64(height * 65_536, i64::from(state.line_spacing_fp16.max(1))) as i32);
                l.line_height_wpu - whole
            });
            let messages = Messages {
                doc,
                state: &state,
                font: (initial_font_family, initial_size_50pt),
                metrics,
                options,
            };
            let (placed, rest) = fit_footnotes(
                std::mem::take(&mut page_footnotes),
                gap,
                chrome.body_bottom_wpu - content_end_y + spaced.max(0) + state.leading_wpu.max(0),
                only_footnotes,
                Some(&messages).filter(|_| state.footnote_options.continued_message),
            );
            page_footnotes = placed;
            if !rest.is_empty() {
                next_page_state.footnote_carry = rest;
                page_ended_by_overflow |= !page_ended_by_hpg;
            }
            let at_foot = chrome.body_bottom_wpu - footnote_block_height_wpu(&page_footnotes, gap);
            // WP leaves a line of the text free between endnotes and footnotes right below them.
            let after_endnotes =
                if ends_with_endnote { default_metrics_for(&state, metrics).line_height_wpu } else { 0 };
            let fn_block_top = match state.footnote_options.below_text {
                true => (content_end_y + after_endnotes - spaced).min(at_foot),
                false => at_foot,
            };
            if !page_footnotes.is_empty() {
                let margins = (page_margin_left, page_width_wpu - page_margin_right);
                footnote_rules.extend(separator_rules(doc, &state.footnote_options, margins, fn_block_top));
            }
            let mut fn_y = fn_block_top + gap.head;
            for (i, mut nlines) in page_footnotes.into_iter().enumerate() {
                if i > 0 {
                    fn_y = fn_y.saturating_add(gap.between);
                }
                let nh = nlines
                    .last()
                    .map(|l| (l.y_top_wpu + l.line_height_wpu).max(0))
                    .unwrap_or(0);
                shift_lines_y(&mut nlines, fn_y);
                footnote_lines.append(&mut nlines);
                fn_y = fn_y.saturating_add(nh);
            }
        }

        // Discard comments, bookmarks, and graphics boxes belonging to tokens pushed onto the next page.
        if page_ended_by_overflow || page_ended_by_hpg {
            comments.retain(|c| c.token_index < next_page_start_tok);
            bookmark_log.retain(|(ti, _, _)| *ti < next_page_start_tok);
            graphics_boxes.retain(|b| b.token_index < next_page_start_tok);
        }
        table_rules.append(&mut chrome.rules);
        table_fills.append(&mut chrome.fills);
        boxes::sync_inline_boxes(&lines, &mut graphics_boxes);
        graphics_boxes.splice(0..0, std::mem::take(&mut chrome.watermark.boxes));
        boxes::collect_boxes(&mut lines, &mut graphics_boxes);
        let body_boxes = graphics_boxes.len();
        for part in [
            &mut chrome.header_lines,
            &mut chrome.footer_lines,
            &mut footnote_lines,
            &mut endnote_lines,
        ] {
            boxes::collect_boxes(part, &mut graphics_boxes);
        }
        // Their tokens belong to other texts, not to that of the document.
        graphics_boxes[body_boxes..].iter_mut().for_each(|b| b.token_index = 0);
        graphics_boxes.extend(patterns);
        graphics_boxes.splice(0..0, page_border);
        graphics_boxes.sort_by_key(|b| b.layer);
        let mut bookmark_targets: BTreeMap<String, i32> = BTreeMap::new();
        for (_, name, by) in bookmark_log {
            bookmark_targets.entry(name).or_insert(by);
        }

        let numbered = line_numbers::NumberedPage {
            entry: page_entry_state,
            end: &state.line_numbers,
            undone: f1_skip_depth_at_page_start,
            tokens: page_start_tok..next_page_start_tok,
            lines: &lines,
        };
        let mut line_numbers = line_numbers::number_lines(
            doc,
            &numbered,
            &mut next_page_state.line_numbers,
            (initial_font_family, initial_size_50pt),
            metrics,
            options,
        );

        let redline_in_margin = doc.redline_method().0 != crate::prefs::RedlineMethod::PrinterDependent;
        if redline_in_margin {
            let marker = redline::Marker {
                doc,
                page_number: displayed_page_number,
                entry: page_entry_state,
                font: (initial_font_family, initial_size_50pt),
                metrics,
                options,
            };
            let margins = line_numbers::margins(doc, &numbered);
            let switches = redline::switches(doc, page_start_tok..next_page_start_tok, page_entry_state);
            // An empty line in redlined text has a mark as well.
            let redlined = |line: &LayoutLine| {
                let on = || switches.iter().rfind(|s| s.0 < line.start_token.max(1)).is_some_and(|s| s.1);
                redline::has_redline(line) || line.glyphs.is_empty() && on()
            };
            line_numbers.extend(marker.marks(lines.iter(), redlined, |line| {
                let page = margins.iter().rfind(|m| m.0 < line.end_token.max(1)).and_then(|m| m.1);
                page.unwrap_or((line.margin_left_wpu, line.margin_right_wpu))
            }));
            let others = [&chrome.header_lines, &chrome.footer_lines, &footnote_lines, &endnote_lines];
            let own = |line: &LayoutLine| (line.margin_left_wpu, line.margin_right_wpu);
            line_numbers.extend(marker.marks(others.into_iter().flatten(), redline::has_redline, own));
        }

        // Indents stand away from the margins too, and cells and columns have their own.
        let margins = (page_margin_left, page_margin_right);
        let has_others = column_frames.is_empty() && lines.iter().any(|l| (l.margin_left_wpu, l.margin_right_wpu) != margins);
        let margin_steps = if has_others && !state.is_web {
            margin_steps(tokens, page_start_tok..next_page_start_tok, &lines, margins, state.bound)
        } else {
            Vec::new()
        };

        // Center Current Page applies strictly to the single page where it was active.
        next_page_state.center_current_page = false;
        // It only tells letters of one line apart. Kept, a new font code would make every later page look changed.
        next_page_state.font_codes = 0;
        if let (Some(slot), Some(grid)) = (sheet_slot, next_page_state.sheet) {
            if next_page_state.sheet == state.sheet {
                next_page_state.sheet_index = (slot.index + 1) % grid.pages().max(1);
            }
        }

        break SinglePageOutcome {
            page_layout: PageLayout {
                outline_draft_bounds: None,
                page_index,
                displayed_page_number,
                page_number_method,
                page_width_wpu,
                page_height_wpu,
                sheet: sheet_slot,
                margin_left_wpu: page_margin_left,
                margin_right_wpu: page_margin_right,
                margin_top_wpu: page_margin_top,
                margin_bottom_wpu: page_margin_bottom,
                body_top_wpu: chrome.body_top_wpu,
                body_bottom_wpu: chrome.body_bottom_wpu,
                header_separator_y_wpu: chrome.header_separator_y_wpu,
                footer_separator_y_wpu: chrome.footer_separator_y_wpu,
                other_lines: Vec::new(),
                margin_steps,
                column_frames,
                initial_font_family: initial_font_family.to_string(),
                initial_size_50pt,
                header_lines: chrome.header_lines,
                footer_lines: chrome.footer_lines,
                page_number_line: chrome.page_number_line,
                line_numbers,
                redline_in_margin,
                binding_wpu: state.bound,
                printer_commands: crate::typesetting::commands_in(
                    doc,
                    page_start_tok..next_page_start_tok,
                    f1_skip_depth_at_page_start,
                ),
                lines,
                watermark_lines: chrome.watermark.lines,
                footnote_lines,
                footnote_rules,
                endnote_lines,
                comments,
                hyperlinks,
                bookmark_targets,
                table_fills,
                table_rules,
                graphics_boxes,
                ended_by_hard_page: page_ended_by_hpg,
                cursor: cursor_pos,
            },
            next_page_start_tok,
            next_page_state,
            next_f1: next_page_f1,
            ended_by_hpg: page_ended_by_hpg,
            ended_by_overflow: page_ended_by_overflow,
            max_inspected_tok,
            page_uses_total_pages,
            sparse,
        };
    }
}

/// Take the caret from a page that placed it on text it does not show. A page can read past its
/// own end (kept lines, columns, block protection), and the text there belongs to the next page.
fn drop_foreign_cursor(out: &mut SinglePageOutcome, page_start: usize, doc_len: usize) {
    let Some(tok) = out.page_layout.cursor.map(|c| c.token_index) else {
        return;
    };
    let next = out.next_page_start_tok;
    // A table or parallel columns that go on start on the next page at their first token again.
    let continues = out.next_page_state.table_resume.is_some()
        || !out.next_page_state.parallel_resume.is_empty();
    let shown = || {
        out.page_layout
            .lines
            .iter()
            .any(|l| l.start_token <= tok && tok <= l.end_token)
    };
    let own = if tok < page_start {
        shown()
    } else if tok >= next {
        next >= doc_len && !out.ended_by_hpg || continues && shown()
    } else {
        true
    };
    if !own {
        out.page_layout.cursor = None;
    }
}

/// Place the caret of a token that no page shows after the text before it, if `page` has lines.
fn place_lost_cursor(page: &mut Arc<PageLayout>, tok: usize) -> Option<DocumentCursor> {
    let line = page
        .lines
        .iter()
        .rev()
        .find(|l| l.start_token <= tok)
        .or(page.lines.last())?;
    let cursor = LayoutCursor {
        token_index: tok,
        line_index: line.line_index,
        x_wpu: line.x_start_wpu + line.width_wpu,
        y_top_wpu: line.y_top_wpu,
        baseline_y_wpu: line.baseline_y_wpu,
        line_height_wpu: line.line_height_wpu,
    };
    Arc::make_mut(page).cursor = Some(cursor);
    Some(page.document_cursor(cursor))
}

/// The state in which the page after `out` starts. `None` if there is no such page, else whether
/// it must exist even without text.
fn next_page_entry(doc: &Document, out: &SinglePageOutcome) -> (LayoutState, Option<bool>) {
    let mut state = out.next_page_state.clone();
    state.displayed_page_number = out.page_layout.displayed_page_number.saturating_add(1);
    state.part_numbers.add_pages(1);
    apply_due_delayed_codes(doc, &mut state);
    let at_end = out.next_page_start_tok >= doc.tokens().len();
    let force = out.ended_by_hpg
        || (at_end && (out.ended_by_overflow || !state.pending_endnotes.is_empty()));
    (state, (force || !at_end).then_some(force))
}

/// Count delayed codes down by one page and apply those that are due.
fn apply_due_delayed_codes(doc: &Document, next_state: &mut LayoutState) {
    next_state.codes_came_due = false;
    if !next_state.delayed_codes.is_empty() {
        let mut due_pids = Vec::new();
        let mut still_waiting = Vec::new();
        // A packet due on one page is applied once, in place of its last request: a packet
        // that delays itself several times would otherwise multiply on every page.
        let mut seen = BTreeSet::new();
        for (rem, pid) in next_state.delayed_codes.drain(..).rev() {
            let next_rem = rem.saturating_sub(1);
            if !seen.insert((next_rem, pid)) {
                continue;
            }
            if next_rem == 0 {
                due_pids.push(pid);
            } else {
                still_waiting.push((next_rem, pid));
            }
        }
        due_pids.reverse();
        still_waiting.reverse();
        next_state.codes_came_due = !due_pids.is_empty();
        next_state.delayed_codes = still_waiting;
        let mut dummy_sup = 0u8;
        for pid in due_pids {
            if let Some(sub_toks) = doc.subdocument_tokens(pid) {
                for stok in &sub_toks {
                    next_state.apply_page_token(stok, &mut dummy_sup, doc);
                    next_state.apply_inline_formatting_token(stok, doc);
                }
            }
        }
    }
}

/// How often a document that prints its page count is laid out again because the count changed.
const MAX_TOTAL_PAGE_PASSES: u8 = 3;

/// Lay out all pages; also returns whether one of them prints the page count.
fn layout_all_pages_pass(
    doc: &Document,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
    estimated_total_pages: usize,
) -> (DocumentLayout, bool) {
    printed::start_document();
    let tokens = doc.tokens();
    let cursor_tok = doc.cursor();
    let mut state = LayoutState::from_document(doc, options);
    let initial_font_family = state.base_family;
    let initial_size_50pt = state.base_size_50pt;
    let scratch = LayoutScratch::default();
    let mut start_tok = 0usize;
    let mut f1_skip_depth = 0usize;
    let mut uses_total_pages = false;
    let mut pages: Vec<Arc<PageLayout>> = Vec::new();
    let mut starts: Vec<usize> = Vec::new();
    let mut cursor: Option<DocumentCursor> = None;

    loop {
        let mut out = layout_single_page(
            doc,
            tokens,
            pages.len(),
            start_tok,
            &state,
            f1_skip_depth,
            &initial_font_family,
            initial_size_50pt,
            estimated_total_pages,
            metrics,
            options,
            if cursor.is_none() {
                Some(cursor_tok)
            } else {
                None
            },
            &scratch,
        );
        drop_foreign_cursor(&mut out, start_tok, tokens.len());
        uses_total_pages |= out.page_uses_total_pages;
        cursor = cursor.or(out
            .page_layout
            .cursor
            .map(|c| out.page_layout.document_cursor(c)));
        let (next_state, more) = next_page_entry(doc, &out);
        starts.push(start_tok);
        pages.push(Arc::new(out.page_layout));
        if more.is_none() {
            break;
        }
        start_tok = out.next_page_start_tok;
        state = next_state;
        f1_skip_depth = out.next_f1;
    }

    let holder = starts.partition_point(|&s| s <= cursor_tok);
    let cursor = cursor.or_else(|| {
        pages[..holder]
            .iter_mut()
            .rev()
            .find_map(|p| place_lost_cursor(p, cursor_tok))
    });
    let total_pages = pages.len();
    (
        DocumentLayout {
            pages,
            cursor,
            total_pages,
        },
        uses_total_pages,
    )
}

/// Lay out all pages of the document in WPU coordinates (1200 units/inch).
///
/// Lays the document out again when headers, footers, or page number formats reference
/// `[Total Pgs]` and the page count was another one.
pub fn layout_document_pages(
    doc: &Document,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> DocumentLayout {
    let _device = printed::DeviceScope::new(options.device);
    let mut printed = 1;
    let (mut layout, uses_total_pages) = layout_all_pages_pass(doc, metrics, options, printed);
    for _ in 0..MAX_TOTAL_PAGE_PASSES {
        if !uses_total_pages || shown_total_pages(&layout.pages) == printed {
            break;
        }
        printed = shown_total_pages(&layout.pages);
        layout = layout_all_pages_pass(doc, metrics, options, printed).0;
    }
    if options.device != OutputDevice::Screen && layout.pages.len() > 1 && layout.pages.last().is_some_and(|p| is_bare(p)) {
        layout.pages.pop();
    }
    layout
}

/// Nothing at all stands on `page`: WP 8.1 does not print a last page like that. One with a header or a
/// footer it prints, and its window shows both.
fn is_bare(page: &PageLayout) -> bool {
    let empty = |lines: &[LayoutLine]| lines.iter().all(|l| l.glyphs.is_empty() && l.boxes.is_empty());
    empty(&page.lines)
        && empty(&page.header_lines)
        && empty(&page.footer_lines)
        && empty(&page.footnote_lines)
        && empty(&page.endnote_lines)
        && empty(&page.watermark_lines)
        && page.page_number_line.is_none()
        && page.graphics_boxes.is_empty()
        && page.table_rules.is_empty()
        && page.table_fills.is_empty()
}

/// Collect TOC, Index, Table of Authorities, and Cross-Reference target metadata mapped onto
/// the exact displayed page numbers produced by `layout_document_pages()`.
pub fn collect_layout_index(
    doc: &Document,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> LayoutIndexData {
    layout_index_of(doc, &layout_document_pages(doc, metrics, options))
}

/// [`collect_layout_index`] for a document that is laid out already.
pub fn layout_index_of(doc: &Document, layout: &DocumentLayout) -> LayoutIndexData {
    use crate::refs::RefCode;
    let tokens = doc.tokens();
    let tok_len = tokens.len();

    let default_pg = layout
        .pages
        .first()
        .map(|p| (p.displayed_page_number, p.page_number_method))
        .unwrap_or((1, PageNumberMethod::Arabic));
    let mut page_for_tok = vec![default_pg; tok_len + 1];
    let mut assigned = vec![false; tok_len + 1];
    for p in &layout.pages {
        let info = (p.displayed_page_number, p.page_number_method);
        for line in &p.lines {
            let lo = line.start_token.min(tok_len);
            let hi = line.end_token.min(tok_len);
            for ti in lo..=hi {
                if !assigned[ti] {
                    page_for_tok[ti] = info;
                    assigned[ti] = true;
                }
            }
        }
    }
    let mut last_pg = default_pg;
    for ti in 0..=tok_len {
        if assigned[ti] {
            last_pg = page_for_tok[ti];
        } else {
            page_for_tok[ti] = last_pg;
        }
    }

    let mut data = LayoutIndexData::default();
    let mut footnote_seq = 0u32;
    let mut endnote_seq = 0u32;
    let mut outline = crate::outline::OutlineState::default();
    let mut last_outline_marker = String::new();
    let mut counters = crate::outline::CounterState::new();
    let mut part_numbers = PartNumbers::default();
    let mut page_starts = layout.pages.iter().skip(1).map(|p| p.lines.first().map_or(0, |l| l.start_token)).peekable();
    let mut active_toc: Option<(u8, Vec<Token>, MarkPlace)> = None;
    let mut active_list: Option<(String, Vec<Token>, MarkPlace)> = None;
    let mut page_format: Option<String> = None;
    let mut boxes = [0u32; 5];
    let mut box_number: Vec<Token> = Vec::new();
    let mut gen_depth = 0usize;
    let mut deleted_depth = 0usize;
    let mut hidden_text = MergeView::new(doc.wpd_prefix());

    for (idx, tok) in tokens.iter().enumerate() {
        while page_starts.next_if(|&start| start <= idx).is_some() {
            part_numbers.add_pages(1);
        }
        if let Token::RawFixed { code: 0xF1, payload } = tok {
            match payload.first() {
                Some(0) => deleted_depth += 1,
                Some(1) => deleted_depth = deleted_depth.saturating_sub(1),
                _ => {}
            }
            continue;
        }
        if deleted_depth > 0 {
            continue;
        }
        if let Token::RawVariable(rv) = tok {
            hidden_text.hides(tok);
            if rv.is_gen_txt_begin() {
                gen_depth = gen_depth.saturating_add(1);
                continue;
            }
            if rv.is_gen_txt_end() {
                gen_depth = gen_depth.saturating_sub(1);
                continue;
            }
            if gen_depth > 0 {
                continue;
            }
            if let Some((kind, val)) = rv.note_set_number() {
                match kind {
                    crate::codes::NoteKind::Footnote => footnote_seq = val.saturating_sub(1),
                    crate::codes::NoteKind::Endnote => endnote_seq = val.saturating_sub(1),
                }
            } else if let Some((kind, step)) = rv.note_number_step() {
                let seq = match kind {
                    crate::codes::NoteKind::Footnote => &mut footnote_seq,
                    crate::codes::NoteKind::Endnote => &mut endnote_seq,
                };
                *seq = crate::note_options::stepped(*seq, step, 0);
            } else if let Some((kind, _)) = rv.note_on().filter(|_| !hidden_text.hides_text()) {
                match kind {
                    crate::codes::NoteKind::Footnote => footnote_seq = footnote_seq.saturating_add(1),
                    crate::codes::NoteKind::Endnote => endnote_seq = endnote_seq.saturating_add(1),
                }
            } else if is_number_code(rv) {
                part_numbers.apply(rv);
            } else if outline.apply(rv) {
                if let Some(level) = rv.outline_item_on() {
                    last_outline_marker = outline.reference_text(level);
                }
            } else if let Some((pid, op)) = rv.counter_op() {
                if let Some(def) = doc.wpd_prefix().and_then(|p| p.counter_by_pid(pid)) {
                    counters.apply(&def, &op);
                }
            }
            if let Some(pid) = rv.page_number_format_pid() {
                page_format = doc.page_num_format_by_pid(pid);
            }
            let place = || MarkPlace {
                page: page_for_tok[idx].0,
                method: page_for_tok[idx].1,
                parts: PartNumber::ALL.map(|p| part_numbers.text(p)),
                total: part_numbers.total_pages_text(layout.pages.len()),
                format: page_format.clone(),
                at: idx,
                link: None,
            };
            if let Some((counter, caption)) = doc.wpd_prefix().and_then(|p| crate::native_graphics::numbered_caption(p, rv)) {
                boxes[usize::from(counter - 0x81)] += 1;
                box_number = crate::native_graphics::caption_number(&caption);
                if box_number.is_empty() {
                    box_number = crate::native_graphics::standard_number(counter, boxes[usize::from(counter - 0x81)]);
                }
                let (page_number, page_method) = page_for_tok[idx];
                data.captions.push(CaptionEntry { counter, text: caption, page_number, page_method, place: place() });
            }
            if let Some((heading, subheading)) = crate::reference_tools::read_concordance_mark(rv) {
                let (page_number, page_method) = page_for_tok[idx];
                data.index_entries.push(IndexMarkEntry {
                    heading,
                    subheading,
                    automatic: true,
                    page_number,
                    page_method,
                    place: place(),
                });
                continue;
            }
            match doc.ref_code(rv) {
                Some(RefCode::TocMark(level)) => {
                    active_toc = Some((level, Vec::new(), place()));
                    continue;
                }
                Some(RefCode::ListMark(name)) => {
                    active_list = Some((name, Vec::new(), place()));
                    continue;
                }
                Some(RefCode::TocMarkEnd) => {
                    if let Some((level, text, place)) = active_toc.take() {
                        let (page_number, page_method) = (place.page, place.method);
                        data.toc_entries.push(TocIndexEntry { level, text, page_number, page_method, place });
                    }
                    continue;
                }
                Some(RefCode::ListMarkEnd) => {
                    if let Some((list, text, place)) = active_list.take() {
                        let (page_number, page_method) = (place.page, place.method);
                        data.list_entries.push(ListIndexEntry { list, text, page_number, page_method, place });
                    }
                    continue;
                }
                Some(RefCode::IndexMark { heading, subheading }) => {
                    let (page_number, page_method) = page_for_tok[idx];
                    data.index_entries.push(IndexMarkEntry {
                        heading,
                        subheading,
                        automatic: false,
                        page_number,
                        page_method,
                        place: place(),
                    });
                    continue;
                }
                Some(RefCode::ToaFull { section, short_form, text_pid }) => {
                    let (page_number, page_method) = page_for_tok[idx];
                    data.toa_entries.push(ToaMarkEntry {
                        section: Some(section),
                        short_form,
                        full_text: doc.subdocument_tokens(text_pid).unwrap_or_default(),
                        page_number,
                        page_method,
                        place: place(),
                    });
                    continue;
                }
                Some(RefCode::ToaShort(short_form)) => {
                    let (page_number, page_method) = page_for_tok[idx];
                    data.toa_entries.push(ToaMarkEntry {
                        section: None,
                        short_form,
                        full_text: Vec::new(),
                        page_number,
                        page_method,
                        place: place(),
                    });
                    continue;
                }
                Some(RefCode::Target(name)) => {
                    let (pg, method) = page_for_tok[idx];
                    let mut fn_num = footnote_seq;
                    let mut en_num = endnote_seq;
                    if let Some(Token::RawVariable(nxt)) = tokens.get(idx + 1) {
                        if let Some((k, _)) = nxt.note_on() {
                            if k == crate::codes::NoteKind::Footnote && fn_num == 0 {
                                fn_num = 1;
                            } else if k == crate::codes::NoteKind::Endnote && en_num == 0 {
                                en_num = 1;
                            }
                        }
                    }
                    let mut counter_values = BTreeMap::new();
                    for (cname, cval) in &counters.entries {
                        counter_values.insert(cname.clone(), cval.format_level(1));
                    }
                    for (n, count) in boxes.iter().enumerate() {
                        // WP's counter holds the number of the next box.
                        counter_values.insert(format!("System Counter {}", n + 1), (count + 1).to_string());
                    }
                    data.targets.insert(
                        name,
                        CrossRefTargetValue {
                            page: pg,
                            page_method: method,
                            part_numbers: PartNumber::ALL.map(|p| part_numbers.text(p)),
                            footnote_number: fn_num,
                            endnote_number: en_num,
                            paragraph_number: last_outline_marker.clone(),
                            counter_values,
                            box_number: box_number.clone(),
                            at: idx,
                            link: None,
                        },
                    );
                    continue;
                }
                _ => {}
            }
            // Attributes and other codes in the text go into the entry.
        }
        if gen_depth > 0 {
            continue;
        }
        for text in [active_toc.as_mut().map(|a| &mut a.1), active_list.as_mut().map(|a| &mut a.1)] {
            text.into_iter().for_each(|t| t.push(tok.clone()));
        }
    }

    data
}

/// Lay out the document's first page in WPU coordinates (1200 units/inch).
pub fn layout_document(
    doc: &Document,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> PageLayout {
    layout_document_pages(doc, metrics, options)
        .pages
        .into_iter()
        .next()
        .map(Arc::unwrap_or_clone)
        .expect("document layout always has at least one page")
}

/// Helper converting WPU value to pixels at `dpi`.
pub fn wpu_to_px(wpu: i32, dpi: u32) -> i32 {
    Wpu(wpu).to_pixels(dpi)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BoxExclusion {
    x0_wpu: i32,
    y0_wpu: i32,
    x1_wpu: i32,
    y1_wpu: i32,
    wrap: crate::codes::BoxWrapType,
}

impl BoxExclusion {
    /// Left and right end of what the box takes from a line between `sides`. A box with text on
    /// one side only takes the other side too.
    fn taken(&self, sides: (i32, i32)) -> (i32, i32) {
        use crate::codes::BoxWrapType;
        match self.wrap {
            BoxWrapType::NeitherSide => sides,
            BoxWrapType::SquareLeft => (self.x0_wpu, sides.1.max(self.x1_wpu)),
            BoxWrapType::SquareRight => (sides.0.min(self.x0_wpu), self.x1_wpu),
            _ => (self.x0_wpu, self.x1_wpu),
        }
    }
}

/// The row of text beside boxes that is being filled. WP 8.1 fills every room of a row from the
/// left, each with a line of its own, and then goes down (`docs/re/23-native-graphics.md`).
#[derive(Debug, Clone, Copy)]
struct BoxRow {
    /// Number of finished lines when the room was given out.
    lines: usize,
    y_wpu: i32,
    /// Rooms of the row that start left of this are used up.
    after_wpu: i32,
    /// Right end of the room given out last.
    right_wpu: i32,
    /// Foot of the highest line of the row so far.
    bottom_wpu: i32,
}

impl Default for BoxRow {
    fn default() -> Self {
        Self { lines: 0, y_wpu: i32::MIN, after_wpu: i32::MIN, right_wpu: i32::MIN, bottom_wpu: i32::MIN }
    }
}

/// Narrowest room beside a box that WP 8.1 puts text in: two average letters of the font
/// (166 WPU in 12 point Times, 240 in 12 point Courier). A narrower room stays empty.
fn min_room_wpu(state: &LayoutState, metrics: &dyn FontMetricsProvider) -> i32 {
    let (_, style, _) = state.effective_style_and_offset('M');
    2 * measure::average_advance_wpu(metrics, &style)
}

/// How many of `items` fit in a room: at least one.
fn items_that_fit(items: &[PendingItem], room_sub: i64) -> usize {
    let mut sub = 0i64;
    let over = items.iter().position(|it| {
        sub += it.sub_wpu_width;
        sub > room_sub
    });
    over.unwrap_or(items.len()).max(1)
}

/// The rooms that boxes leave in a line from `y0` to `y1` between `left` and `right`, from the
/// left, and the foot to go below when a box allows no text beside it.
fn rooms_beside_boxes(exclusions: &[BoxExclusion], y0: i32, y1: i32, left: i32, right: i32) -> (Vec<(i32, i32)>, Option<i32>) {
    use crate::codes::BoxWrapType;
    let mut jumped_to: Option<i32> = None;
    let mut taken: Vec<(i32, i32)> = Vec::new();
    for ex in exclusions {
        if ex.y1_wpu <= y0 || ex.y0_wpu >= y1 {
            continue;
        }
        match ex.wrap {
            BoxWrapType::NoWrapBehind | BoxWrapType::NoWrapInFront => {}
            BoxWrapType::NeitherSide => {
                jumped_to = Some(jumped_to.unwrap_or(ex.y1_wpu).max(ex.y1_wpu));
            }
            // Text on the larger side only, on the left one if they are equal.
            BoxWrapType::SquareLargest if ex.x0_wpu - left >= right - ex.x1_wpu => {
                taken.push((ex.x0_wpu, right.max(ex.x1_wpu)));
            }
            BoxWrapType::SquareLargest => taken.push((left.min(ex.x0_wpu), ex.x1_wpu)),
            _ => taken.push(ex.taken((left, right))),
        }
    }
    taken.sort_unstable();
    let mut rooms = Vec::with_capacity(taken.len() + 1);
    let mut start = left;
    for (x0, x1) in taken.into_iter().chain([(right, right)]) {
        if x0.min(right) > start {
            rooms.push((start, x0.min(right)));
        }
        start = start.max(x1);
    }
    (rooms, jumped_to)
}

/// Margins of the line that begins at `y_top_wpu` beside the boxes of `exclusions`. `lines` are
/// the lines finished so far and `row` the state kept from one call to the next: a line that
/// follows a soft line end goes into the next room of the same row, if there is one.
/// `line_h_wpu` is the height with the line spacing: WP 8.1 steps down by it and keeps all of it clear
/// of the boxes, although the letters need only the plain height.
#[allow(clippy::too_many_arguments)]
fn constrain_margins_for_exclusions(
    exclusions: &[BoxExclusion],
    y_top_wpu: &mut i32,
    line_h_wpu: i32,
    page_w_wpu: i32,
    base_ml: i32,
    base_mr: i32,
    lines: &[LayoutLine],
    row: &mut BoxRow,
    min_room_wpu: i32,
) -> (i32, i32) {
    use crate::codes::BoxWrapType;
    if exclusions.is_empty() {
        return (base_ml, base_mr);
    }
    let lh = line_h_wpu.max(120);
    let (left, right) = (base_ml, page_w_wpu - base_mr);
    let min_room = min_room_wpu.max(1);
    let mut after = i32::MIN;
    if row.y_wpu != i32::MIN {
        let follows = lines.len() == row.lines + 1 && lines.last().is_some_and(|l| l.y_top_wpu == row.y_wpu);
        if row.lines == lines.len() && *y_top_wpu == row.y_wpu {
            // The same line again, after a code at its start.
            after = row.after_wpu;
        } else if follows {
            row.bottom_wpu = row.bottom_wpu.max(*y_top_wpu);
            if lines.last().is_some_and(|l| l.ended_by == LineBreakKind::SoftReturn) {
                let (rooms, jump) = rooms_beside_boxes(exclusions, row.y_wpu, row.y_wpu + lh, left, right);
                let next = rooms.into_iter().find(|r| r.0 >= row.right_wpu && r.1 - r.0 >= min_room);
                if let (Some((x0, x1)), None) = (next, jump) {
                    *y_top_wpu = row.y_wpu;
                    *row = BoxRow { lines: lines.len(), after_wpu: row.right_wpu, right_wpu: x1, ..*row };
                    return (x0, page_w_wpu - x1);
                }
            }
            *y_top_wpu = row.bottom_wpu;
        }
    }
    for _ in 0..8 {
        let y0 = *y_top_wpu;
        let y1 = y0 + lh;
        // WP 8.1 goes down line by line until there is room.
        let below = |foot: i32| y0 + (foot - y0 + lh - 1) / lh * lh;
        let (rooms, jumped_to) = rooms_beside_boxes(exclusions, y0, y1, left, right);
        if let Some(ny) = jumped_to {
            if ny > *y_top_wpu {
                *y_top_wpu = below(ny);
                after = i32::MIN;
                continue;
            }
        }
        if let Some(&(x0, x1)) = rooms.iter().find(|r| r.0 >= after && r.1 - r.0 >= min_room) {
            let bottom = if row.y_wpu == y0 { row.bottom_wpu } else { y0 };
            *row = BoxRow { lines: lines.len(), y_wpu: y0, after_wpu: after, right_wpu: x1, bottom_wpu: bottom };
            return (x0, page_w_wpu - x1);
        }
        let next_y = exclusions
            .iter()
            .filter(|ex| {
                ex.y1_wpu > y0
                    && ex.y0_wpu < y1
                    && !matches!(ex.wrap, BoxWrapType::NoWrapBehind | BoxWrapType::NoWrapInFront)
            })
            .map(|ex| ex.y1_wpu)
            .min();
        match next_y {
            Some(ny) if ny > *y_top_wpu => {
                *y_top_wpu = below(ny);
                after = i32::MIN;
            }
            // Nothing stands beside the line: the margins themselves leave no room.
            _ => return (base_ml, base_mr),
        }
    }
    (base_ml, base_mr)
}

/// `constrain_margins_for_exclusions` for a new line, or `None` if there is no room below the boxes
/// and only empty lines follow on the page, from token `next.1` on. WP 8.1 leaves those lines where
/// they are. `next.2` grows to the last token read, so that an edit there lays this page out again.
#[allow(clippy::too_many_arguments)]
fn line_start_beside_boxes(
    exclusions: &[BoxExclusion],
    y_top_wpu: &mut i32,
    (line_h_wpu, spacing_fp16): (i32, u32),
    page_w_wpu: i32,
    base_ml: i32,
    base_mr: i32,
    bottom_wpu: i32,
    next: (&TokenBuffer, usize, &mut usize),
    lines: &[LayoutLine],
    row: &mut BoxRow,
    min_room_wpu: i32,
) -> Option<(i32, i32)> {
    let top = *y_top_wpu;
    let before = *row;
    let margins = constrain_margins_for_exclusions(
        exclusions,
        y_top_wpu,
        spaced(line_h_wpu, spacing_fp16),
        page_w_wpu,
        base_ml,
        base_mr,
        lines,
        row,
        min_room_wpu,
    );
    if *y_top_wpu > top && *y_top_wpu + line_h_wpu > bottom_wpu {
        let (empty, read) = only_empty_lines_follow(next.0, next.1);
        *next.2 = (*next.2).max(read);
        if empty {
            *y_top_wpu = top;
            *row = before;
            return None;
        }
    }
    Some(margins)
}

/// Whether nothing is shown between token `from` and the next hard page or the end, and the last
/// token that tells.
fn only_empty_lines_follow(tokens: &TokenBuffer, from: usize) -> (bool, usize) {
    let mut deleted = 0usize;
    for (at, t) in (from..).zip(tokens.iter_range(from..tokens.len())) {
        match t {
            Token::RawFixed { code: 0xF1, payload } => match payload.first() {
                Some(0) => deleted += 1,
                Some(1) => deleted = deleted.saturating_sub(1),
                _ => {}
            },
            _ if deleted > 0 => {}
            Token::HardPage => return (true, at),
            Token::RawVariable(rv) if rv.is_hard_page() => return (true, at),
            Token::RawVariable(rv) if rv.is_table_def_on() => return (false, at),
            t if t.is_line_break() => {}
            t if t.is_tab() || t.to_plain_text().is_some() => return (false, at),
            _ => {}
        }
    }
    (true, tokens.len())
}

/// Shared pure-integer origin `(x_wpu, y_wpu)` for an equation inside its `LayoutGraphicsBox` content rect.
pub fn equation_origin_wpu(
    bx: &LayoutGraphicsBox,
    eq: &crate::equation::LaidOutEquation,
) -> (i32, i32) {
    (
        bx.content_x_wpu + (bx.content_w_wpu - eq.width_wpu).max(0) / 2,
        bx.content_y_wpu + (bx.content_h_wpu - eq.height_wpu).max(0) / 2,
    )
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
