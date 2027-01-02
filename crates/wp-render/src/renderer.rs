//! Software page and Reveal Codes split-pane renderer driven by `wp-core` WPU layout.

use crate::rules::{box_rule_pixels, rule_pixels, Screen};
use crate::buffer::PixelBuffer;
use crate::font::{FontCatalog, RasterMode};
use crate::sheet::{
    page_offset_px, paint_sheets, same_sheet, sheet_size_wpu, SheetColors, LABEL_SHEET,
};
use wp_core::merge_codes::MergeCode;
use std::path::PathBuf;
use wp_core::layout::{
    equation_origin_wpu, layout_document_pages, DocumentLayout, FontMetricsProvider, FontStyle,
    LayoutBoxContent, LayoutGraphicsBox, LayoutLine, LayoutOptions, OutputDevice, PageLayout, RunStart,
    PagedLayout,
};
use wp_core::{
    arc_polygon_points, rounded_rect_polygon_points, Attribute,
    BoxWrapType, DecodedGraphic, Document, StyleMarkerKind, Token, VectorPrimitive, Wpu,
};

/// Exact WP 8.1 Page View vertical gap between stacked pages at 100 DPI:
/// `5 px #000000` + `3 px #C1C1C1` + `1 px #000000` (`9 px` total).
pub const INTER_PAGE_GAP_PX: i32 = 9;

/// Vertical gap in pixels between consecutive pages in Draft View (hosts soft/hard break rule).
pub const DRAFT_BREAK_GAP_PX: i32 = 8;

/// How a frame came out of the one before: the rows `0..rows` moved down by `dy` pixels (up
/// if negative), then the rectangles of `then` were painted. A window that still shows the frame
/// before can copy the rows on its side and needs only the rectangles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowsMoved {
    pub rows: u32,
    pub dy: i32,
    /// The strip that came into the window first; empty rectangles are unused.
    pub then: [DirtyRect; 5],
}

/// Axis-aligned pixel rectangle (`x, y, w, h`) used for incremental dirty-rect blitting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DirtyRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl DirtyRect {
    pub const EMPTY: Self = Self {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    };

    pub fn full(width_px: u32, height_px: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            w: width_px as i32,
            h: height_px as i32,
        }
    }

    pub fn is_empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    /// The part of `self` inside `other`; `EMPTY` if there is none.
    pub fn intersect(self, other: Self) -> Self {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.x.saturating_add(self.w).min(other.x.saturating_add(other.w));
        let y1 = self.y.saturating_add(self.h).min(other.y.saturating_add(other.h));
        if self.is_empty() || other.is_empty() || x1 <= x0 || y1 <= y0 {
            return Self::EMPTY;
        }
        Self { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }

    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let x0 = self.x.min(other.x);
        let y0 = self.y.min(other.y);
        let x1 = self.x.saturating_add(self.w).max(other.x.saturating_add(other.w));
        let y1 = self.y.saturating_add(self.h).max(other.y.saturating_add(other.h));
        Self {
            x: x0,
            y: y0,
            w: (x1 - x0).max(0),
            h: (y1 - y0).max(0),
        }
    }

    pub fn clamp_to(self, width_px: u32, height_px: u32) -> Self {
        if self.is_empty() {
            return Self::EMPTY;
        }
        let x0 = self.x.max(0).min(width_px as i32);
        let y0 = self.y.max(0).min(height_px as i32);
        let x1 = self.x.saturating_add(self.w).max(0).min(width_px as i32);
        let y1 = self.y.saturating_add(self.h).max(0).min(height_px as i32);
        if x1 <= x0 || y1 <= y0 {
            Self::EMPTY
        } else {
            Self {
                x: x0,
                y: y0,
                w: x1 - x0,
                h: y1 - y0,
            }
        }
    }
}

/// Saved pixels underneath the document insertion caret so blinking never repaints the document.
#[derive(Debug, Clone)]
pub(crate) struct CaretOverlay {
    rect: DirtyRect,
    saved_rgba: Vec<u8>,
    visible: bool,
    color: [u8; 4],
}

/// Scaling/viewport projection mode for the document pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// 1:1 exact DPI layout matching live WP 8.1 Page View.
    #[default]
    PageDirect,
    /// Scale the full paper sheet to fit inside the viewport.
    FitPage,
    /// Continuous body-only Draft View omitting margin voids, headers, footers, and page numbers.
    Draft,
    /// Side-by-side 2-up spread scaled to fit inside the viewport.
    TwoPage,
    /// As wide as the window, without page ends, on a gray ground: View > Web Page.
    WebPage,
}

impl ViewMode {
    /// Only the text, one page right behind the other.
    pub fn is_continuous(self) -> bool {
        matches!(self, Self::Draft | Self::WebPage)
    }

    /// Room for the line between two pages.
    fn break_gap_px(self) -> i32 {
        if self == Self::Draft { DRAFT_BREAK_GAP_PX } else { 0 }
    }
}

fn workspace_color(config: &RenderConfig) -> [u8; 4] {
    match config.view_mode {
        ViewMode::WebPage => config.web_ground,
        // Draft has no paper: the window is white, as in WP.
        ViewMode::Draft => [255, 255, 255, 255],
        ViewMode::PageDirect => [193, 193, 193, 255],
        _ => [211, 211, 211, 255],
    }
}

/// Guide lines of tables are a little darker than those of the margins.
const TABLE_GUIDE: [u8; 4] = [200, 200, 200, 255];

/// The ground of a page of the Web.
const WEB_GROUND: [u8; 4] = [0xC0, 0xC0, 0xC0, 255];

/// Exact rational scaling factor (`num / den`) eliminating floating-point drift across CPUs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScaleRatio {
    pub num: u32,
    pub den: u32,
}

impl ScaleRatio {
    /// Exact 1:1 identity scale.
    pub const ONE: Self = Self { num: 1, den: 1 };

    /// Construct a reduced positive rational scale ratio (`den` clamped to `>= 1`).
    pub fn new(num: u32, den: u32) -> Self {
        let den = den.max(1);
        if num == 0 {
            return Self { num: 0, den: 1 };
        }
        let g = gcd_u64(u64::from(num), u64::from(den));
        Self {
            num: (u64::from(num) / g) as u32,
            den: (u64::from(den) / g) as u32,
        }
    }

    /// The scale of a zoom percentage (clamped to `25..=400`) as WP 8.1 steps it (note 29,
    /// section 6.1): a whole number of WPU per pixel, `q = floor(1200 / percent + 1/2)`, so the
    /// scale is `12 / q`. 100 % is 12, 75 % is 16, 150 % is 8; 130 % gives 9 (133 %), 180 %
    /// gives 7 (171 %), and 115, 120 and 125 % all give 10.
    pub fn from_percent(pct: u16) -> Self {
        Self::new(12, Self::wpu_per_pixel(pct))
    }

    /// `q` of `from_percent`.
    pub fn wpu_per_pixel(pct: u16) -> u32 {
        let pct = u32::from(pct.clamp(25, 400));
        (2400 + pct) / (2 * pct)
    }

    /// Pixels per inch for text at this scale: whole, rounded down (`r = floor(1200 / q)` at a
    /// zoom step). Glyph sizes and the columns of letters use it; bitmaps are never scaled.
    pub fn text_dpi(self, dpi: u32) -> u32 {
        let r = u64::from(dpi) * u64::from(self.num) / u64::from(self.den.max(1));
        (r.min(u64::from(u32::MAX)) as u32).max(24)
    }

    /// Exact fit-page scale ratio `min(avail_w / page_w, avail_h / page_h, 1 / 1)`.
    pub fn fit(avail_w: u32, avail_h: u32, page_w: u32, page_h: u32) -> Self {
        let pw = u64::from(page_w.max(1));
        let ph = u64::from(page_h.max(1));
        let aw = u64::from(avail_w);
        let ah = u64::from(avail_h);
        let mut num = 1u64;
        let mut den = 1u64;
        if aw.saturating_mul(den) < num.saturating_mul(pw) {
            num = aw;
            den = pw;
        }
        if ah.saturating_mul(den) < num.saturating_mul(ph) {
            num = ah;
            den = ph;
        }
        let g = gcd_u64(num, den);
        Self {
            num: (num / g).min(u64::from(u32::MAX)) as u32,
            den: (den / g).max(1).min(u64::from(u32::MAX)) as u32,
        }
    }

    #[inline]
    pub fn is_one(self) -> bool {
        self.num == self.den
    }

    #[inline]
    pub fn scale_i32(self, value: i32) -> i32 {
        let den = i128::from(self.den.max(1));
        let rounded = div_round_half_away(i128::from(value) * i128::from(self.num), den);
        rounded.clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32
    }

    /// A length or position in WPU in pixels, rounded once. WP 8.1 does not go by way of the pixels
    /// of 100 %, which would put lines a row off at other zooms.
    #[inline]
    pub fn wpu_to_px(self, wpu: i32, dpi: u32) -> i32 {
        let num = i128::from(wpu) * i128::from(self.num) * i128::from(dpi);
        let rounded = div_round_half_away(num, 1200 * i128::from(self.den.max(1)));
        rounded.clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32
    }

    #[inline]
    pub fn scale_u32(self, value: u32) -> u32 {
        let den = u128::from(self.den.max(1));
        let rounded = div_round_half_away_u128(u128::from(value) * u128::from(self.num), den);
        rounded.min(u128::from(u32::MAX)) as u32
    }

    /// Invert screen pixel offset back to integer WPU (`px * den * 1200 / (num * dpi)`).
    #[inline]
    pub fn unscale_px_to_wpu(self, px_delta: i32, dpi: u32) -> i32 {
        let num = i128::from(px_delta) * i128::from(self.den.max(1)) * 1200;
        let den = i128::from(self.num.max(1)) * i128::from(dpi.max(1));
        let rounded = div_round_half_away(num, den);
        rounded.clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32
    }
}

impl Default for ScaleRatio {
    fn default() -> Self {
        Self::ONE
    }
}

#[inline]
fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

#[inline]
fn div_round_half_away(num: i128, den: i128) -> i128 {
    debug_assert!(den > 0);
    if num >= 0 {
        (num * 2 + den) / (den * 2)
    } else {
        (num * 2 - den) / (den * 2)
    }
}

#[inline]
fn div_round_half_away_u128(num: u128, den: u128) -> u128 {
    debug_assert!(den > 0);
    (num * 2 + den) / (den * 2)
}

/// Compute the pixel Y coordinate of the Reveal Codes split divider using exact integer basis points.
#[inline]
pub fn reveal_codes_split_y(height_px: u32, ratio_bps: u16) -> u32 {
    let clamped_bps = u32::from(ratio_bps.clamp(1000, 7000));
    let top_bps = u128::from(10_000u32 - clamped_bps);
    div_round_half_away_u128(u128::from(height_px) * top_bps, 10_000) as u32
}

/// Configuration controlling pure-Rust software rendering of a document view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderConfig {
    pub dpi: u32,
    pub width_px: u32,
    pub height_px: u32,
    pub show_reveal_codes: bool,
    /// Height share of the Reveal Codes pane in basis points (`2800` = `28.00%`).
    pub reveal_codes_ratio_bps: u16,
    pub view_mode: ViewMode,
    /// Background of a page of the Web.
    pub web_ground: [u8; 4],
    /// Its color for text without one of its own.
    pub web_ink: [u8; 3],
    pub raster_mode: RasterMode,
    pub show_margin_guides: bool,
    pub show_cursor: bool,
    pub scroll_x_px: i32,
    pub scroll_y_px: i32,
    /// Optional explicit paper top-left X coordinate in viewport pixels (`PageDirect` mode).
    pub page_origin_x_px: Option<i32>,
    /// Optional explicit paper top-left Y coordinate in viewport pixels (`PageDirect` mode).
    pub page_origin_y_px: Option<i32>,
    /// Optional 0-based target page index (`PageDirect` shifts stack origin to this page; `FitPage` renders it).
    pub page_index: Option<usize>,
    pub enable_kerning: bool,
    /// Optional active token selection `(anchor_token, active_cursor_token)`.
    pub selection: Option<(usize, usize)>,
    /// Whole cells, a rectangle or tabular columns instead of a run of text.
    pub selection_shape: wp_core::SelectShape,
    pub show_table_gridlines: bool,
    /// Gray lines for tables and columns, and below headers and above footers.
    pub guides: crate::Guides,
    pub reveal_wrap_lines: bool,
    pub reveal_show_spaces_as_diamonds: bool,
    pub doc_bg_rgb: [u8; 3],
    pub doc_fg_rgb: [u8; 3],
    pub reveal_bg_rgb: [u8; 3],
    pub reveal_fg_rgb: [u8; 3],
    pub margin_guide_rgb: [u8; 3],
    pub size_ratios: wp_core::SizeAttributeRatios,
    pub zoom_percent: u16,
    pub show_comments: bool,
    /// Icons beside linked spreadsheets (Spreadsheet Link Options).
    pub show_link_icons: bool,
    /// Draw wavy red Spell-As-You-Go underlines under flagged words (defaults `false` to preserve pre-M4 pixel parity).
    pub show_spell_as_you_go: bool,
    /// Draw wavy blue lines under what the grammar checker finds.
    pub show_grammar_as_you_go: bool,
    /// View > Show ¶: draw WP's marks for spaces, hard returns, tabs and indents.
    pub show_symbols: bool,
    /// View > Graphics. Without it a graphics box is an empty frame.
    pub show_graphics: bool,
    /// View > Table Gridlines: thin grey lines in place of the lines and fills of tables.
    pub table_gridlines: bool,
    /// Tools > Highlight > Print/Show.
    pub show_highlight: bool,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            dpi: 100,
            width_px: 850,
            height_px: 600,
            show_reveal_codes: false,
            reveal_codes_ratio_bps: 2800,
            view_mode: ViewMode::PageDirect,
            web_ground: WEB_GROUND,
            web_ink: [0; 3],
            raster_mode: RasterMode::Monochrome,
            show_margin_guides: true,
            show_cursor: false,
            scroll_x_px: 0,
            scroll_y_px: 0,
            page_origin_x_px: None,
            page_origin_y_px: None,
            page_index: None,
            enable_kerning: false,
            selection: None,
            selection_shape: wp_core::SelectShape::Text,
            show_table_gridlines: true,
            guides: crate::Guides::default(),
            reveal_wrap_lines: false,
            reveal_show_spaces_as_diamonds: true,
            doc_bg_rgb: [255, 255, 255],
            doc_fg_rgb: [0, 0, 0],
            reveal_bg_rgb: [255, 255, 255],
            reveal_fg_rgb: [0, 0, 0],
            margin_guide_rgb: [204, 204, 204],
            size_ratios: wp_core::SizeAttributeRatios::default(),
            zoom_percent: 100,
            show_comments: true,
            show_link_icons: true,
            show_spell_as_you_go: false,
            show_grammar_as_you_go: false,
            show_symbols: false,
            show_graphics: true,
            table_gridlines: false,
            show_highlight: true,
        }
    }
}

impl RenderConfig {
    /// Apply user preferences from `wp_core::Preferences` to this render config.
    pub fn apply_preferences(&mut self, prefs: &wp_core::Preferences) {
        self.show_margin_guides = prefs.display.show_margin_guides;
        self.show_link_icons = prefs.file_menu.link_icons;
        self.show_table_gridlines = prefs.display.show_table_gridlines;
        self.guides = crate::Guides {
            table: prefs.display.table_guides,
            columns: prefs.display.column_guides,
            header_footer: prefs.display.header_footer_guides,
        };
        self.reveal_codes_ratio_bps = u16::from(prefs.display.reveal_codes_ratio_pct.clamp(12, 70)) * 100;
        self.reveal_wrap_lines = prefs.display.reveal_wrap_lines;
        self.reveal_show_spaces_as_diamonds = prefs.display.reveal_show_spaces_as_diamonds;
        self.doc_bg_rgb = prefs.colors.doc_bg_rgb;
        self.doc_fg_rgb = prefs.colors.doc_fg_rgb;
        self.reveal_bg_rgb = prefs.colors.reveal_bg_rgb;
        self.reveal_fg_rgb = prefs.colors.reveal_fg_rgb;
        self.margin_guide_rgb = prefs.colors.margin_guide_rgb;
        self.size_ratios = prefs.font.size_ratios;
        self.zoom_percent = prefs.display.default_zoom.percent();
        self.show_spell_as_you_go = prefs.proofing.spell_as_you_go;
        self.show_grammar_as_you_go = prefs.proofing.grammar_as_you_go;
        self.view_mode = match prefs.display.default_view {
            wp_core::DefaultViewPref::FitPage => ViewMode::FitPage,
            wp_core::DefaultViewPref::Page => ViewMode::PageDirect,
            wp_core::DefaultViewPref::Draft => ViewMode::Draft,
            wp_core::DefaultViewPref::TwoPage => ViewMode::TwoPage,
        };
    }
}

/// Viewport-relative screen rectangle for a single rendered page sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageScreenRect {
    pub page_index: usize,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Top body WPU offset mapped to `y` (`0` in Page/Fit/TwoPage; body start in Draft View).
    pub content_y_offset_wpu: i32,
}

/// Screen-space bounding box of a single rendered Reveal Codes token item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevealHitBox {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub token_index: usize,
}

/// Hit-test target returned when clicking inside the rendered canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasHit {
    Document { token_index: usize },
    SplitDivider,
    RevealCodes { token_index: usize },
}

/// Rendered RGBA framebuffer bundled with layout and exact coordinate-mapping metadata.
pub struct RenderedView {
    pub buffer: PixelBuffer,
    pub layout: std::sync::Arc<PageLayout>,
    pub document_layout: DocumentLayout,
    pub page_rects: Vec<PageScreenRect>,
    pub total_content_w_px: i32,
    pub total_content_h_px: i32,
    pub split_y_px: u32,
    pub divider_height_px: u32,
    pub sheet_x_px: i32,
    pub sheet_y_px: i32,
    pub sheet_w_px: i32,
    pub sheet_h_px: i32,
    pub scale: ScaleRatio,
    pub dpi: u32,
    pub show_reveal_codes: bool,
    pub reveal_hits: Vec<RevealHitBox>,
    pub(crate) caret_overlay: Option<CaretOverlay>,
    pub(crate) last_config: Option<RenderConfig>,
    pub(crate) last_doc_id: u64,
    pub(crate) last_doc_revision: u64,
    pub(crate) last_spell_dict_rev: u64,
    /// The misspelled text that is underlined.
    spell_spans: Vec<(usize, usize)>,
    grammar_spans: Vec<(usize, usize)>,
    /// Set when the last frame was made by moving the rows of the one before.
    pub moved: Option<RowsMoved>,
    /// The codes that View > Show ¶ marked in this picture.
    symbol_marks: Vec<(usize, crate::show_symbols::Symbol)>,
    /// Icons of linked spreadsheets as drawn.
    link_icons: Vec<crate::link_icons::LinkIcon>,
}

impl RenderedView {
    /// Whether the picture was made from `doc` as it is now.
    pub fn shows(&self, doc: &Document) -> bool {
        self.last_doc_id == doc.doc_id() && self.last_doc_revision == doc.revision()
    }

    /// Drop cached identity metadata so the next `render_with_cache_into` repaints fully
    /// while still reusing this view's `PixelBuffer` allocation.
    pub fn invalidate_pixel_cache(&mut self) {
        self.last_config = None;
        self.last_doc_id = 0;
        self.last_doc_revision = 0;
        self.last_spell_dict_rev = 0;
        self.caret_overlay = None;
    }

    /// Toggle the document insertion caret using its saved underlay pixels, without re-rendering.
    ///
    /// Returns `Some(dirty_rect)` when visibility actually changed.
    pub fn set_caret_visible(&mut self, visible: bool) -> Option<DirtyRect> {
        let ov = self.caret_overlay.as_mut()?;
        if ov.visible == visible || ov.rect.is_empty() {
            return None;
        }
        if visible {
            self.buffer.fill_rect_clipped(
                ov.rect.x,
                ov.rect.y,
                ov.rect.w,
                ov.rect.h,
                ov.color,
                [0, 0, self.buffer.width() as i32, self.buffer.height() as i32],
            );
            ov.visible = true;
        } else {
            self.buffer.restore_rect_rgba(
                ov.rect.x,
                ov.rect.y,
                ov.rect.w,
                ov.rect.h,
                &ov.saved_rgba,
            );
            ov.visible = false;
        }
        Some(ov.rect)
    }

    /// Map canvas-local pixel coordinates to a document token, split divider, or Reveal Codes token.
    pub fn hit_test_point(&self, px_x: i32, px_y: i32, min_cursor: usize) -> CanvasHit {
        if self.show_reveal_codes {
            let split_y = self.split_y_px as i32;
            let div_end = split_y + self.divider_height_px as i32;
            if px_y >= split_y && px_y < div_end {
                return CanvasHit::SplitDivider;
            }
            if px_y >= div_end {
                return CanvasHit::RevealCodes {
                    token_index: self.hit_test_reveal_codes(px_x, px_y, min_cursor),
                };
            }
        }
        CanvasHit::Document {
            token_index: self.hit_test_document_only(px_x, px_y, min_cursor),
        }
    }

    /// Always map canvas-local pixel coordinates into the document pane's multi-page WPU layout.
    pub fn hit_test_document_only(&self, px_x: i32, px_y: i32, min_cursor: usize) -> usize {
        let dpi = self.dpi.max(1);
        if let Some(rect) = self.page_rect_for_point(px_x, px_y) {
            let wpu_x = self.scale.unscale_px_to_wpu(px_x - rect.x, dpi);
            let wpu_y = rect.content_y_offset_wpu + self.scale.unscale_px_to_wpu(px_y - rect.y, dpi);
            let page = self.document_layout.pages.get(rect.page_index).filter(|p| !p.lines.is_empty());
            let in_letters = page.and_then(|p| self.hit_test_line(p.line_at_pos_wpu(wpu_x, wpu_y), px_x - rect.x, min_cursor));
            return in_letters.unwrap_or_else(|| {
                self.document_layout.hit_test_page_wpu(rect.page_index, wpu_x, wpu_y, min_cursor)
            });
        }
        let wpu_x = self.scale.unscale_px_to_wpu(px_x - self.sheet_x_px, dpi);
        let wpu_y = self.scale.unscale_px_to_wpu(px_y - self.sheet_y_px, dpi);
        self.layout.hit_test_wpu(wpu_x, wpu_y, min_cursor)
    }

    /// The place between two letters of `line` nearest to a pixel column of the page, by the columns
    /// in which the letters are drawn. `None` in front of the first letter.
    fn hit_test_line(&self, line: &LayoutLine, x: i32, min_cursor: usize) -> Option<usize> {
        let text_dpi = i128::from(self.scale.text_dpi(self.dpi.max(1)));
        let px = |wpu: i64| -> i32 { wpu_to_px_half_up(wpu, text_dpi, 1200) };
        let mut columns = Vec::new();
        line_columns(line, 0, &px, &|v| self.scale.wpu_to_px(v, self.dpi), &mut columns);
        if x <= *columns.first()? {
            return None;
        }
        let end = |i: usize| {
            let g = &line.glyphs[i];
            let behind = g.x_wpu.saturating_add(g.advance_wpu);
            column_at(&line.glyphs, &columns, &px, behind).unwrap_or_else(|| px(i64::from(behind)))
        };
        let hit = (0..line.glyphs.len()).find(|&i| 2 * x < columns[i] + end(i));
        let at = match hit {
            Some(i) => line.glyphs[i].token_index,
            None => (line.glyphs.last()?.token_index + 1).min(line.end_token),
        };
        Some(at.max(min_cursor))
    }

    pub fn page_rect_for_point(&self, px_x: i32, px_y: i32) -> Option<PageScreenRect> {
        if self.page_rects.is_empty() {
            return None;
        }
        for r in &self.page_rects {
            if px_x >= r.x && px_x < r.x + r.w && px_y >= r.y && px_y < r.y + r.h {
                return Some(*r);
            }
        }
        self.page_rects.iter().copied().min_by_key(|r| {
            let dx = if px_x < r.x {
                r.x - px_x
            } else if px_x >= r.x + r.w {
                px_x - (r.x + r.w - 1)
            } else {
                0
            };
            let dy = if px_y < r.y {
                r.y - px_y
            } else if px_y >= r.y + r.h {
                px_y - (r.y + r.h - 1)
            } else {
                0
            };
            dx.saturating_add(dy)
        })
    }

    /// Return `(x, y_top, width, height)` in canvas pixels for the active document cursor.
    pub fn cursor_screen_rect(&self) -> Option<(i32, i32, i32, i32)> {
        if let Some(dc) = self.document_layout.cursor {
            let (ox, oy, y_off_wpu) = self
                .page_rects
                .iter()
                .find(|r| r.page_index == dc.page_index)
                .map(|r| (r.x, r.y, r.content_y_offset_wpu))
                .unwrap_or((self.sheet_x_px, self.sheet_y_px, 0));
            let cur = dc.cursor;
            let x = ox + self.scale.wpu_to_px(cur.x_wpu, self.dpi);
            let y = oy + self.scale.wpu_to_px(cur.y_top_wpu - y_off_wpu, self.dpi);
            let h = self
                .scale
                .wpu_to_px(cur.line_height_wpu, self.dpi)
                .max(8);
            return Some((x, y, 1, h));
        }
        let cur = self.layout.cursor?;
        let x = self.sheet_x_px + self.scale.wpu_to_px(cur.x_wpu, self.dpi);
        let y = self.sheet_y_px + self.scale.wpu_to_px(cur.y_top_wpu, self.dpi);
        let h = self
            .scale
            .wpu_to_px(cur.line_height_wpu, self.dpi)
            .max(8);
        Some((x, y, 1, h))
    }

    fn hit_test_reveal_codes(&self, px_x: i32, px_y: i32, min_cursor: usize) -> usize {
        if self.reveal_hits.is_empty() {
            return min_cursor;
        }
        // Group candidate items by row band (identical `y`).
        let mut row_y = None;
        for hb in &self.reveal_hits {
            if px_y >= hb.y && px_y < hb.y + hb.h {
                row_y = Some(hb.y);
                break;
            }
        }
        let target_y = row_y.unwrap_or_else(|| {
            self.reveal_hits
                .iter()
                .min_by_key(|hb| {
                    let center = hb.y + hb.h / 2;
                    (px_y - center).abs()
                })
                .map(|hb| hb.y)
                .unwrap_or(0)
        });

        let row_boxes: Vec<&RevealHitBox> = self
            .reveal_hits
            .iter()
            .filter(|hb| hb.y == target_y)
            .collect();
        if row_boxes.is_empty() {
            return min_cursor;
        }
        if px_x < row_boxes[0].x {
            return row_boxes[0].token_index.max(min_cursor);
        }
        for hb in &row_boxes {
            if px_x < hb.x + hb.w / 2 {
                return hb.token_index.max(min_cursor);
            }
        }
        (row_boxes.last().unwrap().token_index + 1).max(min_cursor)
    }

    /// Return the `LayoutHyperlink` under canvas-local pixel coordinates `(px_x, px_y)`, if any.
    pub fn hyperlink_at_px(&self, px_x: i32, px_y: i32) -> Option<wp_core::LayoutHyperlink> {
        if self.show_reveal_codes && px_y >= self.split_y_px as i32 {
            return None;
        }
        let rect = self.page_rect_for_point(px_x, px_y)?;
        let page = self.document_layout.pages.get(rect.page_index)?;
        for hl in &page.hyperlinks {
            let x0 = rect.x + self.scale.wpu_to_px(hl.x0_wpu, self.dpi);
            let x1 = rect.x + self.scale.wpu_to_px(hl.x1_wpu, self.dpi);
            let y0 = rect.y
                + self
                    .scale
                    .wpu_to_px(hl.y0_wpu - rect.content_y_offset_wpu, self.dpi);
            let y1 = rect.y
                + self
                    .scale
                    .wpu_to_px(hl.y1_wpu - rect.content_y_offset_wpu, self.dpi);
            if px_x >= x0 && px_x <= x1 && px_y >= y0 && px_y <= y1 {
                return Some(hl.clone());
            }
        }
        None
    }

    /// Every graphics box of the text on the screen: its token and its place in canvas pixels, the
    /// topmost box last.
    pub fn boxes_px(&self) -> Vec<(usize, DirtyRect)> {
        self.box_rects_px().map(|(at, r, _)| (at, r)).collect()
    }

    /// What the handles of a selected box stand around: the box with its caption, one pixel more at the left and
    /// above, two at the right and below. Measured in WP's window (note 29, section 9.19).
    pub fn box_outline_px(&self, at: usize) -> Option<DirtyRect> {
        let (_, r, [above, below]) = self.box_rects_px().filter(|b| b.0 == at).last()?;
        Some(DirtyRect { x: r.x - 1, y: r.y - above - 1, w: r.w + 3, h: above + below + 3 })
    }

    /// The box of each code with what it takes above and below its upper edge, the caption with it.
    fn box_rects_px(&self) -> impl Iterator<Item = (usize, DirtyRect, [i32; 2])> + '_ {
        let px = |wpu: i32| self.scale.wpu_to_px(wpu, self.dpi);
        let on_page = move |r: &PageScreenRect| {
            let page = self.document_layout.pages.get(r.page_index);
            let (x, y, top) = (r.x, r.y, r.content_y_offset_wpu);
            page.into_iter().flat_map(|p| &p.graphics_boxes).filter(|b| b.token_index > 0).map(move |b| {
                let rect = DirtyRect {
                    x: x + px(b.x_wpu),
                    y: y + px(b.y_wpu - top),
                    w: px(b.width_wpu),
                    h: px(b.height_wpu),
                };
                let caption = || b.caption_lines.iter();
                let above = caption().map(|l| b.y_wpu - l.y_top_wpu).max().unwrap_or(0).max(0);
                let below = caption().map(|l| l.y_top_wpu + l.line_height_wpu - b.y_wpu).max().unwrap_or(0);
                (b.token_index, rect, [px(above), px(below.max(b.height_wpu))])
            })
        };
        self.page_rects.iter().flat_map(on_page)
    }

    /// Return the `LayoutComment` whose left-margin Motif bubble contains `(px_x, px_y)`, if any.
    pub fn comment_at_px(&self, px_x: i32, px_y: i32) -> Option<wp_core::LayoutComment> {
        if self.show_reveal_codes && px_y >= self.split_y_px as i32 {
            return None;
        }
        let cfg = self.last_config.as_ref()?;
        if !cfg.show_comments || cfg.view_mode.is_continuous() {
            return None;
        }
        let rect = self.page_rect_for_point(px_x, px_y)?;
        let page = self.document_layout.pages.get(rect.page_index)?;
        for cm in &page.comments {
            let (bx, by, bw, bh) =
                comment_bubble_rect(&rect, cm, page, self.dpi, self.scale);
            if px_x >= bx && px_x < bx + bw && px_y >= by && px_y < by + bh {
                return Some(cm.clone());
            }
        }
        None
    }
}

fn comment_bubble_rect(
    rect: &PageScreenRect,
    cm: &wp_core::LayoutComment,
    page: &PageLayout,
    dpi: u32,
    scale: ScaleRatio,
) -> (i32, i32, i32, i32) {
    let line = page.lines.iter().find(|l| l.y_top_wpu == cm.y_top_wpu);
    let height = line.map_or(0, |l| l.line_height_wpu);
    (rect.x + 2, crate::link_icons::row(rect, (cm.y_top_wpu, height), 12, scale, dpi), 21, 12)
}

/// Where the points of the four curves of an ellipse lie along one axis; WP's handles are 0.55 of the radius.
fn ellipse_stops(center: i32, radius: i32) -> [i32; 5] {
    let handle = ((i64::from(radius) * 55 + 50) / 100) as i32;
    [-radius, -handle, 0, handle, radius].map(|d| center.saturating_add(d))
}

/// Renders a `Document` into an RGBA8 `PixelBuffer` without OS GUI dependencies.
pub struct PageRenderer {
    catalog: FontCatalog,
    spell_dict: wp_core::SpellDictionary,
    spell_dict_rev: u64,
    spell_cache: std::cell::RefCell<SpellCache>,
    grammar_cache: std::cell::RefCell<SpellCache>,
    /// Frames drawn by moving rows of the picture before, for a scroll.
    frames_moved: std::cell::Cell<usize>,
    /// The codes View > Show ¶ marks on the pages of the frame being drawn.
    symbol_marks: std::cell::RefCell<Vec<(usize, crate::show_symbols::Symbol)>>,
    /// The icons of linked spreadsheets in the frame being drawn.
    link_icons: std::cell::RefCell<Vec<crate::link_icons::LinkIcon>>,
}

/// The misspelled text of the pages drawn last, so that a frame without an edit checks nothing.
#[derive(Default)]
struct SpellCache {
    /// Document, its revision and the revision of the dictionary that the spans belong to.
    of: (u64, u64, u64),
    /// Tokens of a page and the spans found for them.
    pages: Vec<(std::ops::Range<usize>, Vec<(usize, usize)>)>,
    /// How often text was checked.
    checks: usize,
}

/// More pages than a window shows.
const SPELL_CACHE_PAGES: usize = 8;

impl Default for PageRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl PageRenderer {
    /// Initialize renderer discovering Corel WP 8.1 fonts (when present) or system X11 Type 1 fonts.
    pub fn new() -> Self {
        Self {
            catalog: FontCatalog::discover_default(),
            spell_dict: wp_core::SpellDictionary::new(),
            spell_dict_rev: 0,
            spell_cache: Default::default(),
            grammar_cache: Default::default(),
            frames_moved: Default::default(),
            symbol_marks: Default::default(),
            link_icons: Default::default(),
        }
    }

    /// Initialize renderer scanning only the specified font directories.
    pub fn with_font_dirs(dirs: &[PathBuf]) -> Self {
        Self {
            catalog: FontCatalog::from_dirs(dirs),
            spell_dict: wp_core::SpellDictionary::new(),
            spell_dict_rev: 0,
            spell_cache: Default::default(),
            grammar_cache: Default::default(),
            frames_moved: Default::default(),
            symbol_marks: Default::default(),
            link_icons: Default::default(),
        }
    }

    /// Borrow the loaded font catalog.
    pub fn catalog(&self) -> &FontCatalog {
        &self.catalog
    }

    /// The misspelled text among the tokens `range` of a page, checked once for each state of
    /// the document and the dictionary.
    fn spell_spans_in(&self, doc: &Document, range: std::ops::Range<usize>) -> Vec<(usize, usize)> {
        let mut cache = self.spell_cache.borrow_mut();
        let of = (doc.doc_id(), doc.revision(), self.spell_dict_rev);
        if cache.of != of {
            cache.of = of;
            cache.pages.clear();
        }
        if let Some((_, spans)) = cache.pages.iter().find(|(r, _)| *r == range) {
            return spans.clone();
        }
        let spans = self.spell_dict.issue_spans_in(doc, range.clone());
        cache.checks += 1;
        if cache.pages.len() >= SPELL_CACHE_PAGES {
            cache.pages.remove(0);
        }
        cache.pages.push((range, spans.clone()));
        spans
    }

    /// The same for the grammar checker: whole paragraphs around the tokens of a page.
    fn grammar_spans_in(&self, doc: &Document, range: std::ops::Range<usize>) -> Vec<(usize, usize)> {
        let mut cache = self.grammar_cache.borrow_mut();
        let of = (doc.doc_id(), doc.revision(), 0);
        if cache.of != of {
            cache.of = of;
            cache.pages.clear();
        }
        if let Some((_, spans)) = cache.pages.iter().find(|(r, _)| *r == range) {
            return spans.clone();
        }
        let around = wp_core::grammar::paragraphs_around(doc, range.clone());
        let found = wp_core::grammar::check_grammar(doc, around, &wp_core::grammar::GrammarOptions::as_you_go());
        let spans: Vec<(usize, usize)> = found.iter().map(|i| (i.start_tok, i.end_tok)).collect();
        cache.checks += 1;
        if cache.pages.len() >= SPELL_CACHE_PAGES {
            cache.pages.remove(0);
        }
        cache.pages.push((range, spans.clone()));
        spans
    }

    /// Borrow the active spell-check dictionary.
    pub fn spell_dictionary(&self) -> &wp_core::SpellDictionary {
        &self.spell_dict
    }

    /// Mutably borrow the active spell-check dictionary and invalidate cached Spell-As-You-Go pixels.
    pub fn spell_dictionary_mut(&mut self) -> &mut wp_core::SpellDictionary {
        self.spell_dict_rev = self.spell_dict_rev.wrapping_add(1);
        &mut self.spell_dict
    }

    /// Replace the active spell-check dictionary and invalidate cached Spell-As-You-Go pixels.
    pub fn set_spell_dictionary(&mut self, dict: wp_core::SpellDictionary) {
        self.spell_dict = dict;
        self.spell_dict_rev = self.spell_dict_rev.wrapping_add(1);
    }

    /// Compute headless multi-page WPU layout using explicit `LayoutOptions`.
    pub fn layout_document_with_options(
        &self,
        doc: &Document,
        options: &LayoutOptions,
    ) -> DocumentLayout {
        layout_document_pages(doc, &self.catalog, options)
    }

    /// Compute headless multi-page WPU layout using this renderer's active font catalog.
    pub fn layout_document(&self, doc: &Document, enable_kerning: bool) -> DocumentLayout {
        self.layout_document_with_options(
            doc,
            &LayoutOptions {
                enable_kerning,
                ..LayoutOptions::default()
            },
        )
    }

    /// The document as WP prints it on a PostScript printer: text in fonts of a printer has the widths of
    /// Times, Helvetica and Courier in every size, so its lines and pages can end elsewhere than in the
    /// window, and letters advance by whole dots of 1/300 inch. For export and printing.
    pub fn layout_for_print(&self, doc: &Document, enable_kerning: bool) -> DocumentLayout {
        let options =
            LayoutOptions { enable_kerning, device: OutputDevice::PostScriptPrinter, ..LayoutOptions::default() };
        self.layout_document_with_options(doc, &options)
    }

    /// Return the linked FreeType `(major, minor, patch)` version, if initialized.
    pub fn freetype_version(&self) -> Option<(i32, i32, i32)> {
        self.catalog.freetype_version()
    }

    /// Compute headless WPU layout for page 1 using this renderer's active font catalog.
    pub fn layout(&self, doc: &Document, enable_kerning: bool) -> PageLayout {
        self.layout_document(doc, enable_kerning)
            .pages
            .into_iter()
            .next()
            .map(|p| (*p).clone())
            .expect("document layout always has at least one page")
    }

    /// Export `doc` to deterministic PostScript (DSC 3.0), using this renderer's catalog for
    /// metrics and optional Type 1 font embedding.
    pub fn export_postscript_with_options(
        &self,
        doc: &Document,
        enable_kerning: bool,
        options: &wp_core::ExportOptions,
    ) -> Result<Vec<u8>, wp_core::ExportError> {
        let layout = self.layout_for_print(doc, enable_kerning);
        let fonts: Option<&dyn wp_core::FontEmbedProvider> =
            if options.font_embed_mode == wp_core::FontEmbedMode::EmbedType1 {
                Some(&self.catalog)
            } else {
                None
            };
        wp_core::export_postscript_with_options(&layout, options, fonts)
    }

    /// Export `doc` to deterministic PDF 1.4, using this renderer's catalog for
    /// metrics and optional Type 1 font embedding.
    pub fn export_pdf_with_options(
        &self,
        doc: &Document,
        enable_kerning: bool,
        options: &wp_core::ExportOptions,
    ) -> Result<Vec<u8>, wp_core::ExportError> {
        let layout = self.layout_for_print(doc, enable_kerning);
        let fonts: Option<&dyn wp_core::FontEmbedProvider> =
            if options.font_embed_mode == wp_core::FontEmbedMode::EmbedType1 {
                Some(&self.catalog)
            } else {
                None
            };
        wp_core::export_pdf_with_options(&layout, options, fonts)
    }

    /// Render the workspace backdrop, WPU-laid-out page sheet(s) with FreeType Type 1 glyphs,
    /// margin guides, header/footer separators, and (optionally) the Reveal Codes split pane.
    pub fn render(&self, doc: &Document, config: &RenderConfig) -> PixelBuffer {
        self.render_with_metrics(doc, config).buffer
    }

    /// Render the document and return both the RGBA pixel buffer and exact hit-test metadata.
    pub fn render_with_metrics(&self, doc: &Document, config: &RenderConfig) -> RenderedView {
        let layout = self.layout_document_for(doc, config);
        let mut view = None;
        self.render_layout_into(doc, config, &layout, &mut view);
        view.expect("render_layout_into always populates view")
    }

    fn layout_document_for(&self, doc: &Document, config: &RenderConfig) -> DocumentLayout {
        layout_document_pages(doc, &self.catalog, &Self::layout_options(config))
    }

    /// Render `doc` into a persistent `RenderedView`, laying out only what the window shows and
    /// painting only what changed. Returns the part of the picture that changed.
    pub fn render_with_cache_into(
        &self,
        doc: &Document,
        config: &RenderConfig,
        paged: &mut PagedLayout,
        view: &mut Option<RenderedView>,
    ) -> DirtyRect {
        let layout = self.visible_layout(doc, config, paged).0;
        self.render_layout_into(doc, config, &layout, view)
    }

    pub fn layout_options(config: &RenderConfig) -> LayoutOptions {
        LayoutOptions {
            enable_kerning: config.enable_kerning,
            size_ratios: config.size_ratios,
            hide_highlight: !config.show_highlight,
            web_width_wpu: match config.view_mode {
                ViewMode::WebPage => ScaleRatio::from_percent(config.zoom_percent)
                    .unscale_px_to_wpu(config.width_px as i32, config.dpi.max(1)),
                _ => 0,
            },
            ..LayoutOptions::default()
        }
    }

    /// Layout with lines for the pages in the window, and the caret's `(top, bottom)` in pixels.
    pub fn visible_layout(
        &self,
        doc: &Document,
        config: &RenderConfig,
        paged: &mut PagedLayout,
    ) -> (DocumentLayout, Option<(i32, i32)>) {
        let opts = Self::layout_options(config);
        let split_y = if config.show_reveal_codes {
            reveal_codes_split_y(config.height_px, config.reveal_codes_ratio_bps)
        } else {
            config.height_px
        };
        // Which pages the window shows depends on the sizes of those above, so look again until
        // the pages shown are among those laid out.
        let mut want = 0..0;
        loop {
            let layout = paged.view(doc, &self.catalog, &opts, want.clone());
            let (rects, _, scale, ..) = compute_page_geometry(&layout, config, split_y);
            let shown = |r: &&PageScreenRect| r.y + r.h > -16 && r.y < split_y as i32 + 16;
            let first = rects.iter().find(shown).map_or(0, |r| r.page_index);
            let last = rects
                .iter()
                .rev()
                .find(shown)
                .map_or(first, |r| r.page_index);
            // Text that is left for later can be longer than thought, and reach into the window.
            let short = !paged.is_complete()
                && (config.view_mode == ViewMode::PageDirect || config.view_mode.is_continuous())
                && rects.last().is_none_or(|r| r.y + r.h < split_y as i32 + 16);
            let last = if short { layout.pages.len() } else { last };
            let exact = paged.is_complete() || paged.exact_pages() > last;
            if want.start <= first && last < want.end && exact {
                let caret = layout.cursor.and_then(|c| {
                    let r = rects.iter().find(|r| r.page_index == c.page_index)?;
                    let px = |wpu: i32| scale.wpu_to_px(wpu, config.dpi);
                    let top = r.y + px(c.cursor.y_top_wpu - r.content_y_offset_wpu);
                    Some((top, top + px(c.cursor.line_height_wpu).max(8)))
                });
                paged.keep_window(want);
                return (layout, caret);
            }
            // Only ever more pages, so that this ends.
            want = if want.is_empty() {
                first..last + 1
            } else {
                want.start.min(first)..want.end.max(last + 1)
            };
        }
    }

    /// Render `doc` as `doc_layout` has it. [`Self::render_with_cache_into`] lays it out first.
    pub fn render_layout_into(
        &self,
        doc: &Document,
        config: &RenderConfig,
        doc_layout: &DocumentLayout,
        view: &mut Option<RenderedView>,
    ) -> DirtyRect {
        let w = config.width_px as i32;
        let h = config.height_px as i32;
        let split_y = if config.show_reveal_codes {
            reveal_codes_split_y(config.height_px, config.reveal_codes_ratio_bps)
        } else {
            config.height_px
        };
        let reveal_active = config.show_reveal_codes && split_y < config.height_px;
        let selected = crate::select::Selected::of(doc, doc_layout, config);
        let sel = selected.as_ref();
        // What decides whether the same places are selected as before.
        let same_selection = |before: &RenderConfig| {
            let pair = |c: &RenderConfig| {
                let pair = c.selection.map(|(a, b)| (a.min(b), a.max(b)));
                pair.filter(|(a, b)| a != b || c.selection_shape == wp_core::SelectShape::Cells)
            };
            pair(before) == pair(config) && before.selection_shape == config.selection_shape
        };
        let ink = [
            config.doc_fg_rgb[0],
            config.doc_fg_rgb[1],
            config.doc_fg_rgb[2],
            255,
        ];
        let workspace_bg = workspace_color(config);

        // Always restore any previously drawn caret overlay first so underlay stays pristine.
        let mut old_caret_dirty = DirtyRect::EMPTY;
        if let Some(ref mut rv) = view {
            if let Some(d) = rv.set_caret_visible(false) {
                old_caret_dirty = d;
            }
        }

        let (page_rects, primary_rect, scale, primary_idx, total_content_w_px, total_content_h_px) =
            compute_page_geometry(doc_layout, config, split_y);

        let doc_id = doc.doc_id();
        let rev = doc.revision();
        let mut spell_spans: Vec<(usize, usize)> = Vec::new();
        let mut grammar_spans: Vec<(usize, usize)> = Vec::new();
        if config.show_spell_as_you_go || config.show_grammar_as_you_go {
            // One page at a time: the caret can be far from the pages in the window.
            for r in page_rects.iter().filter(|r| r.y + r.h > -2 && r.y < split_y as i32 + 2) {
                let glyphs = || doc_layout.pages[r.page_index].lines.iter().flat_map(|l| &l.glyphs);
                let tokens = || glyphs().map(|g| g.token_index);
                if let (Some(a), Some(b)) = (tokens().min(), tokens().max()) {
                    if config.show_spell_as_you_go {
                        spell_spans.extend(self.spell_spans_in(doc, a..b + 1));
                    }
                    if config.show_grammar_as_you_go {
                        grammar_spans.extend(self.grammar_spans_in(doc, a..b + 1));
                    }
                }
            }
            for spans in [&mut spell_spans, &mut grammar_spans] {
                spans.sort_unstable();
                spans.dedup();
            }
        }
        {
            // The codes View > Show ¶ marks, on the pages in the window.
            let mut marks = self.symbol_marks.borrow_mut();
            marks.clear();
            if config.show_symbols {
                for r in page_rects.iter().filter(|r| r.y + r.h > -2 && r.y < split_y as i32 + 2) {
                    let lines = &doc_layout.pages[r.page_index].lines;
                    if let (Some(a), Some(b)) =
                        (lines.iter().map(|l| l.start_token).min(), lines.iter().map(|l| l.end_token).max())
                    {
                        marks.extend(crate::show_symbols::marks_in(doc, a, b));
                    }
                }
                marks.sort_unstable_by_key(|m| m.0);
                marks.dedup_by_key(|m| m.0);
            }
        }
        let symbol_marks = self.symbol_marks.borrow().clone();
        let link_icons = if config.view_mode != ViewMode::Draft {
            let shown = page_rects.iter().filter(|r| r.y + r.h > -2 && r.y < split_y as i32 + 2);
            crate::link_icons::places(doc, doc_layout, shown, config.show_link_icons, scale, config.dpi)
        } else {
            Vec::new()
        };
        self.link_icons.borrow_mut().clone_from(&link_icons);
        let spell_opt: Option<[&[(usize, usize)]; 2]> = if config.show_spell_as_you_go || config.show_grammar_as_you_go {
            Some([&spell_spans, &grammar_spans])
        } else {
            None
        };
        // A vertical scroll and nothing else: every page stands `dy` pixels lower than before.
        let scrolled_by = view.as_ref().and_then(|rv| {
            let before = rv.last_config?;
            let dy = before.scroll_y_px.checked_sub(config.scroll_y_px)?;
            let moved = |(old, new): (&PageScreenRect, &PageScreenRect)| {
                PageScreenRect { y: old.y.saturating_add(dy), ..*old } == *new
            };
            let same = static_config_eq(&RenderConfig { scroll_y_px: config.scroll_y_px, ..before }, config)
                && rv.page_rects.len() == page_rects.len()
                && rv.page_rects.iter().zip(&page_rects).all(moved)
                && rv.document_layout.pages.len() == doc_layout.pages.len();
            (same && dy != 0 && dy.unsigned_abs() < split_y).then_some(dy)
        });
        let can_reuse_buf = view.as_ref().is_some_and(|rv| {
            rv.last_doc_id == doc_id
                && rv.last_spell_dict_rev == self.spell_dict_rev
                && rv.buffer.width() == config.width_px
                && rv.buffer.height() == config.height_px
                && rv.split_y_px == split_y
                && rv.show_reveal_codes == reveal_active
                && (scrolled_by.is_some()
                    || rv.page_rects == page_rects
                        && rv
                            .last_config
                            .is_some_and(|pc| static_config_eq(&pc, config)))
        });

        let mut dirty = old_caret_dirty;
        let mut reveal_hits = Vec::new();
        let mut divider_height_px = 0u32;

        if can_reuse_buf {
            let rv = view.as_mut().expect("checked is_some");
            let prev_cfg = rv.last_config.expect("checked is_some");
            let selection_changed = !same_selection(&prev_cfg);
            let is_cursor_only =
                rv.last_doc_revision == rev && !selection_changed && scrolled_by.is_none();
            // What a window must paint after it has moved the rows on its side.
            let mut then = [DirtyRect::EMPTY; 5];
            if let Some(dy) = scrolled_by {
                // Move the rows that stay in the window and paint the strip that comes into it.
                // What else has changed on the pages is found below, as without a scroll.
                rv.buffer.scroll_rows(0, split_y, dy);
                self.frames_moved.set(self.frames_moved.get() + 1);
                let strip = if dy > 0 {
                    [0, 0, w, dy]
                } else {
                    [0, split_y as i32 + dy, w, split_y as i32]
                };
                then[0] = DirtyRect { x: strip[0], y: strip[1], w: strip[2] - strip[0], h: strip[3] - strip[1] };
                // The caret that the window still shows has moved with its rows.
                let pane = DirtyRect { x: 0, y: 0, w, h: split_y as i32 };
                then[1] = DirtyRect { y: old_caret_dirty.y.saturating_add(dy), ..old_caret_dirty }.intersect(pane);
                self.paint_document_pane_region(
                    &mut rv.buffer,
                    doc_layout,
                    &page_rects,
                    config,
                    sel,
                    spell_opt,
                    split_y,
                    scale,
                    strip,
                );
                dirty = dirty.union(DirtyRect {
                    x: 0,
                    y: 0,
                    w,
                    h: split_y as i32,
                });
            }

            if is_cursor_only {
                // Fast Path A: cursor-only move on the same document revision; skip document pane.
            } else if rv.document_layout.pages.len() == doc_layout.pages.len() {
                // Fast Path B: diff visible pages and repaint only changed vertical bands.
                let mut doc_dirty = DirtyRect::EMPTY;
                let page_count = doc_layout.pages.len();
                let is_multipage_direct =
                    config.view_mode == ViewMode::PageDirect && page_count > 1;
                let is_multipage_draft = config.view_mode.is_continuous() && page_count > 1;
                let marks_then = [&rv.spell_spans[..], &rv.grammar_spans].concat();
                let marks_now = [&spell_spans[..], &grammar_spans].concat();
                for rect in &page_rects {
                    let gap_after = if is_multipage_direct && rect.page_index + 1 < page_count {
                        crate::sheet::page_gap_px(config.dpi, scale)
                    } else if is_multipage_draft && rect.page_index + 1 < page_count {
                        config.view_mode.break_gap_px()
                    } else {
                        0
                    };
                    if rect.y + rect.h + gap_after < -2 || rect.y > split_y as i32 + 2 {
                        continue;
                    }
                    let old_p = &rv.document_layout.pages[rect.page_index];
                    let new_p = &doc_layout.pages[rect.page_index];
                    let band = page_diff_vertical_band(
                        old_p,
                        new_p,
                        rect,
                        gap_after,
                        selection_changed,
                        [&marks_then, &marks_now],
                        [&rv.symbol_marks, &symbol_marks],
                        config.dpi,
                        scale,
                        split_y as i32,
                    );
                    if let Some((y0, y1)) = band {
                        doc_dirty = doc_dirty.union(DirtyRect {
                            x: 0,
                            y: y0,
                            w,
                            h: (y1 - y0).max(0),
                        });
                    }
                }
                if rv.link_icons != link_icons {
                    for &(_, y, _) in rv.link_icons.iter().chain(&link_icons) {
                        let strip = DirtyRect { x: 0, y, w, h: crate::link_icons::HEIGHT };
                        doc_dirty = doc_dirty.union(strip.intersect(DirtyRect { x: 0, y: 0, w, h: split_y as i32 }));
                    }
                }
                // The first row of a page is black only while the page does not stand at the top of the window.
                if let Some(dy) = scrolled_by.filter(|_| is_multipage_direct) {
                    for rect in page_rects.iter().filter(|r| r.page_index > 0 && (r.y == 0 || r.y == dy)) {
                        let row = DirtyRect { x: 0, y: rect.y, w, h: 1 };
                        doc_dirty = doc_dirty.union(row.intersect(DirtyRect { x: 0, y: 0, w, h: split_y as i32 }));
                    }
                }
                then[2] = doc_dirty;
                if !doc_dirty.is_empty() {
                    let clip = [0, doc_dirty.y, w, doc_dirty.y + doc_dirty.h];
                    self.paint_document_pane_region(
                        &mut rv.buffer,
                        doc_layout,
                        &page_rects,
                        config,
                        sel,
                        spell_opt,
                        split_y,
                        scale,
                        clip,
                    );
                    dirty = dirty.union(doc_dirty);
                }
            } else {
                let clip = [0, 0, w, split_y as i32];
                rv.buffer.fill_rect_clipped(0, 0, w, split_y as i32, workspace_bg, clip);
                self.paint_document_pane_region(
                    &mut rv.buffer,
                    doc_layout,
                    &page_rects,
                    config,
                    sel,
                    spell_opt,
                    split_y,
                    scale,
                    clip,
                );
                dirty = dirty.union(DirtyRect {
                    x: 0,
                    y: 0,
                    w,
                    h: split_y as i32,
                });
            }

            if reveal_active {
                let (dh, hits) = self.render_reveal_codes_pane(&mut rv.buffer, doc, doc_layout, split_y, config);
                divider_height_px = dh;
                reveal_hits = hits;
                then[3] = DirtyRect { x: 0, y: split_y as i32, w, h: (h - split_y as i32).max(0) };
                dirty = dirty.union(then[3]);
            }

            let new_overlay = if sel.is_none() {
                build_caret_overlay(
                    &mut rv.buffer,
                    doc_layout,
                    &page_rects,
                    config,
                    split_y,
                    scale,
                    ink,
                    config.show_cursor,
                )
            } else {
                None
            };
            if let Some(ref ov) = new_overlay {
                if ov.visible {
                    dirty = dirty.union(ov.rect);
                    then[4] = ov.rect;
                }
            }
            rv.moved = scrolled_by.map(|dy| RowsMoved { rows: split_y, dy, then });

            // Update metadata on the reused view.
            rv.layout = doc_layout.pages[primary_idx].clone();
            rv.document_layout = doc_layout.clone();
            rv.page_rects = page_rects;
            rv.total_content_w_px = total_content_w_px;
            rv.total_content_h_px = total_content_h_px;
            rv.split_y_px = split_y;
            rv.divider_height_px = divider_height_px;
            rv.sheet_x_px = primary_rect.x;
            rv.sheet_y_px = primary_rect.y;
            rv.sheet_w_px = primary_rect.w;
            rv.sheet_h_px = primary_rect.h;
            rv.scale = scale;
            rv.dpi = config.dpi;
            rv.show_reveal_codes = reveal_active;
            rv.reveal_hits = reveal_hits;
            rv.caret_overlay = new_overlay;
            rv.last_config = Some(*config);
            rv.last_doc_id = doc_id;
            rv.last_doc_revision = rev;
            rv.last_spell_dict_rev = self.spell_dict_rev;
            rv.spell_spans = spell_spans;
            rv.grammar_spans = grammar_spans;
            rv.symbol_marks = symbol_marks;
            rv.link_icons = link_icons;
            return dirty.clamp_to(config.width_px, config.height_px);
        }

        // Cold / resize / scroll / view-mode fallback: reuse existing PixelBuffer allocation if present.
        let mut buf = if let Some(mut old_view) = view.take() {
            old_view
                .buffer
                .resize_clear(config.width_px, config.height_px, workspace_bg);
            old_view.buffer
        } else {
            let mut b = PixelBuffer::new(config.width_px, config.height_px);
            b.clear(workspace_bg);
            b
        };

        let doc_clip = [0, 0, w, split_y as i32];
        self.paint_document_pane_region(
            &mut buf,
            doc_layout,
            &page_rects,
            config,
            sel,
            spell_opt,
            split_y,
            scale,
            doc_clip,
        );

        if reveal_active {
            let (dh, hits) = self.render_reveal_codes_pane(&mut buf, doc, doc_layout, split_y, config);
            divider_height_px = dh;
            reveal_hits = hits;
        }

        let new_overlay = if sel.is_none() {
            build_caret_overlay(
                &mut buf,
                doc_layout,
                &page_rects,
                config,
                split_y,
                scale,
                ink,
                config.show_cursor,
            )
        } else {
            None
        };

        *view = Some(RenderedView {
            buffer: buf,
            layout: doc_layout.pages[primary_idx].clone(),
            document_layout: doc_layout.clone(),
            page_rects,
            total_content_w_px,
            total_content_h_px,
            split_y_px: split_y,
            divider_height_px,
            sheet_x_px: primary_rect.x,
            sheet_y_px: primary_rect.y,
            sheet_w_px: primary_rect.w,
            sheet_h_px: primary_rect.h,
            scale,
            dpi: config.dpi,
            show_reveal_codes: reveal_active,
            reveal_hits,
            caret_overlay: new_overlay,
            last_config: Some(*config),
            last_doc_id: doc_id,
            last_doc_revision: rev,
            last_spell_dict_rev: self.spell_dict_rev,
            spell_spans,
            grammar_spans,
            moved: None,
            symbol_marks,
            link_icons,
        });
        DirtyRect::full(config.width_px, config.height_px)
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_document_pane_region(
        &self,
        buf: &mut PixelBuffer,
        doc_layout: &DocumentLayout,
        page_rects: &[PageScreenRect],
        config: &RenderConfig,
        sel: Option<&crate::select::Selected>,
        spell_spans: Option<[&[(usize, usize)]; 2]>,
        split_y: u32,
        scale: ScaleRatio,
        doc_clip: [i32; 4],
    ) {
        if doc_clip[2] <= doc_clip[0] || doc_clip[3] <= doc_clip[1] {
            return;
        }
        // Exact Motif palette sampled from live WordPerfect 8.1 (`xwp` under Xvfb).
        let workspace_bg = workspace_color(config);
        let paper = [
            config.doc_bg_rgb[0],
            config.doc_bg_rgb[1],
            config.doc_bg_rgb[2],
            255,
        ];
        let paper_border = [116, 116, 116, 255];
        let margin_guide = [
            config.margin_guide_rgb[0],
            config.margin_guide_rgb[1],
            config.margin_guide_rgb[2],
            255,
        ];
        let gap_mid = [193, 193, 193, 255];
        let ink = [
            config.doc_fg_rgb[0],
            config.doc_fg_rgb[1],
            config.doc_fg_rgb[2],
            255,
        ];
        let redline_ink = [255, 0, 0, 255];

        // Clear only the clipped dirty region before repainting intersecting page layers.
        buf.fill_rect_clipped(
            doc_clip[0],
            doc_clip[1],
            doc_clip[2] - doc_clip[0],
            doc_clip[3] - doc_clip[1],
            workspace_bg,
            doc_clip,
        );

        let page_count = doc_layout.pages.len();
        let render_dpi = scale.text_dpi(config.dpi);
        let is_draft = config.view_mode.is_continuous();
        let is_web = config.view_mode == ViewMode::WebPage;
        let ink = if is_web { [config.web_ink[0], config.web_ink[1], config.web_ink[2], 255] } else { ink };
        let (paper, paper_border) = if is_web { (config.web_ground, config.web_ground) } else { (paper, paper_border) };
        let is_multipage_direct = config.view_mode == ViewMode::PageDirect && page_count > 1;
        let is_multipage_draft = is_draft && page_count > 1;

        if config.view_mode == ViewMode::PageDirect {
            let colors = SheetColors { paper, border: paper_border, ink, gap: gap_mid };
            paint_sheets(buf, doc_layout, page_rects, config.dpi, scale, &colors, doc_clip);
        }

        for rect in page_rects {
            let page = &doc_layout.pages[rect.page_index];
            let shares_sheet = config.view_mode == ViewMode::PageDirect && page.sheet.is_some();
            let sheet_x = rect.x;
            let sheet_y = rect.y;
            let sheet_w = rect.w;
            let sheet_h = rect.h;
            let y_off_wpu = rect.content_y_offset_wpu;

            let has_shadow = config.view_mode == ViewMode::PageDirect && !shares_sheet;
            let draw_draft_break = is_multipage_draft && rect.page_index + 1 < page_count;
            let gap_after_px = if has_shadow {
                crate::sheet::page_gap_px(config.dpi, scale)
            } else if draw_draft_break {
                config.view_mode.break_gap_px()
            } else {
                0
            };
            let gap_end = sheet_y + sheet_h + gap_after_px;
            if gap_end < doc_clip[1] - 2 || sheet_y > doc_clip[3] + 2 || sheet_y > split_y as i32 + 2
            {
                continue;
            }

            // White paper sheet + crisp Motif outline (clipped cleanly when scrolled/dirty).
            let paper_h = if draw_draft_break {
                sheet_h + gap_after_px
            } else {
                sheet_h
            };
            buf.fill_rect_clipped(sheet_x, sheet_y, sheet_w, paper_h, paper, doc_clip);
            if has_shadow {
                crate::sheet::paint_shadow(buf, page, [sheet_x, sheet_y, sheet_w, sheet_h], config.dpi, scale, ink, doc_clip);
            } else if sheet_w > 0 && paper_h > 0 && !shares_sheet {
                buf.fill_rect_clipped(sheet_x - 1, sheet_y, 1, paper_h, paper_border, doc_clip);
                buf.fill_rect_clipped(
                    sheet_x + sheet_w,
                    sheet_y,
                    1,
                    paper_h,
                    paper_border,
                    doc_clip,
                );
                if !((is_multipage_direct || is_multipage_draft) && rect.page_index > 0) {
                    buf.fill_rect_clipped(
                        sheet_x - 1,
                        sheet_y - 1,
                        sheet_w + 2,
                        1,
                        paper_border,
                        doc_clip,
                    );
                }
                if !draw_draft_break && !is_draft {
                    buf.fill_rect_clipped(
                        sheet_x - 1,
                        sheet_y + sheet_h,
                        sheet_w + 2,
                        1,
                        paper_border,
                        doc_clip,
                    );
                }
            }

            if draw_draft_break && !is_web {
                // Draft View page break indicator: single rule (soft break) vs double rule (hard break).
                let gy = sheet_y + sheet_h;
                if page.ended_by_hard_page {
                    let hard_rule = [64, 64, 64, 255];
                    buf.fill_rect_clipped(sheet_x, gy + 2, sheet_w, 1, hard_rule, doc_clip);
                    buf.fill_rect_clipped(sheet_x, gy + 5, sheet_w, 1, hard_rule, doc_clip);
                } else {
                    buf.fill_rect_clipped(sheet_x, gy + 3, sheet_w, 1, paper_border, doc_clip);
                }
            }

            let wpu_to_screen_x = |wpu: i32| -> i32 {
                sheet_x + scale.wpu_to_px(wpu, config.dpi)
            };
            let wpu_to_screen_y = |wpu: i32| -> i32 {
                sheet_y + scale.wpu_to_px(wpu - y_off_wpu, config.dpi)
            };

            // Subtle #CCCCCC margin guidelines (left/right only in Draft View).
            let mut guide_cols = [i32::MIN; 2];
            let mut over: Vec<[i32; 4]> = Vec::new();
            let is_label = shares_sheet && page.sheet.is_some_and(|s| s.labels);
            if is_label {
                // Labels that touch are told apart by a line.
                buf.fill_rect_clipped(sheet_x, sheet_y, sheet_w, 1, LABEL_SHEET, doc_clip);
                buf.fill_rect_clipped(sheet_x, sheet_y + sheet_h - 1, sheet_w, 1, LABEL_SHEET, doc_clip);
            } else if config.show_margin_guides && !is_web {
                // The right guide is the last column of the text area.
                let places = |left: i32, right: i32| [wpu_to_screen_x(left), wpu_to_screen_x(page.page_width_wpu - right) - 1];
                guide_cols = places(page.margin_left_wpu, page.margin_right_wpu);
                let (mut from, mut cols) = (sheet_y, guide_cols);
                for &(y, left, right) in &page.margin_steps {
                    let (y, next) = (wpu_to_screen_y(y), places(left, right));
                    for (i, (x, to)) in cols.into_iter().zip(next).enumerate() {
                        buf.fill_rect_clipped(x, from, 1, y - from, margin_guide, doc_clip);
                        // Where the margin changes, a line goes over to its new place. Its inner end stays free.
                        buf.fill_rect_clipped(x.min(to) + i as i32, y, (x - to).abs(), 1, margin_guide, doc_clip);
                    }
                    over.push([cols[1], from, 1, y - from]);
                    (from, cols) = (y, next);
                }
                for x in cols {
                    buf.fill_rect_clipped(x, from, 1, sheet_y + paper_h - from, margin_guide, doc_clip);
                }
                over.push([cols[1], from, 1, sheet_y + paper_h - from]);
                if !is_draft {
                    let mt_y = wpu_to_screen_y(page.margin_top_wpu);
                    let mb_y = wpu_to_screen_y(page.page_height_wpu - page.margin_bottom_wpu) - 1;
                    buf.fill_rect_clipped(sheet_x, mt_y, sheet_w, 1, margin_guide, doc_clip);
                    buf.fill_rect_clipped(sheet_x, mb_y, sheet_w, 1, margin_guide, doc_clip);
                    over.extend([[sheet_x, mt_y, sheet_w, 1], [sheet_x, mb_y, sheet_w, 1]]);
                }
            }
            if !is_label && !is_draft && config.guides.header_footer {
                // From margin to margin.
                let left = wpu_to_screen_x(page.margin_left_wpu);
                let right = wpu_to_screen_x(page.page_width_wpu - page.margin_right_wpu);
                // The one under the header is the last row of the header's room.
                for (sep_y_wpu, up) in [(page.header_separator_y_wpu, 1), (page.footer_separator_y_wpu, 0)] {
                    if let Some(y) = sep_y_wpu {
                        buf.fill_rect_clipped(left, wpu_to_screen_y(y) - up, right - left, 1, margin_guide, doc_clip);
                    }
                }
            }
            if config.view_mode == ViewMode::PageDirect && page.binding_wpu != [0; 4] {
                // What the binding takes is not shown as paper. (Seen for the left and right side.)
                let [left, right, top, bottom] = page.binding_wpu.map(|v| scale.wpu_to_px(v, config.dpi));
                for (x, y, w, h) in [
                    (sheet_x, sheet_y, left, sheet_h),
                    (sheet_x + sheet_w - right, sheet_y, right, sheet_h),
                    (sheet_x, sheet_y, sheet_w, top),
                    (sheet_x, sheet_y + sheet_h - bottom, sheet_w, bottom),
                ] {
                    buf.fill_rect_clipped(x, y, w, h, crate::sheet::LABEL_SHEET, doc_clip);
                }
            }
            if is_multipage_direct && !shares_sheet && rect.page_index > 0 && sheet_y > 0 {
                buf.fill_rect_clipped(sheet_x - 1, sheet_y, sheet_w + 2, 1, ink, doc_clip);
            }

            if shares_sheet && !is_label && config.show_margin_guides {
                buf.fill_rect_clipped(sheet_x + sheet_w, sheet_y, 1, sheet_h, margin_guide, doc_clip);
                buf.fill_rect_clipped(sheet_x, sheet_y + sheet_h, sheet_w, 1, margin_guide, doc_clip);
            }

            let mut guides = vec![page.margin_left_wpu];
            guides.extend(page.column_frames.iter().map(|f| f[0]));
            guides.extend(page.margin_steps.iter().map(|s| s.1));

            // Watermark underlay (centered, shaded; omitted in Draft View and before table/body layers).
            if !is_draft && !page.watermark_lines.is_empty() {
                self.draw_layout_lines(
                    buf,
                    &page.watermark_lines,
                    Ground { left_wpu: 0, guides: &guides, in_box: false, over: (&over, margin_guide) },
                    sheet_x,
                    sheet_y,
                    y_off_wpu,
                    scale,
                    config.dpi,
                    render_dpi,
                    config.raster_mode,
                    doc_clip,
                    ink,
                    redline_ink,
                );
            }

            // Graphics boxes behind text/tables (NoWrapBehind).
            for gbox in &page.graphics_boxes {
                if gbox.wrap == BoxWrapType::NoWrapBehind && !(is_draft && gbox.is_page_frame()) {
                    self.draw_graphics_box(
                        buf,
                        gbox,
                        sheet_x,
                        sheet_y,
                        y_off_wpu,
                        scale,
                        config.dpi,
                        render_dpi,
                        config.raster_mode,
                        doc_clip,
                        ink,
                        paper,
                        redline_ink,
                        config.show_graphics,
                    );
                }
            }

            // Table cell fills and rules (Phase 5 M2), clipped to the dirty region.
            for fill in page.table_fills.iter().filter(|_| !config.table_gridlines) {
                let fx = wpu_to_screen_x(fill.x_wpu);
                let fy = wpu_to_screen_y(fill.y_wpu);
                let fw = scale
                    .wpu_to_px(fill.width_wpu, config.dpi)
                    .max(1);
                let fh = scale
                    .wpu_to_px(fill.height_wpu, config.dpi)
                    .max(1);
                buf.fill_rect_clipped(
                    fx,
                    fy,
                    fw,
                    fh,
                    [fill.rgb[0], fill.rgb[1], fill.rgb[2], 255],
                    doc_clip,
                );
            }
            for &[x0, y0, x1, y1] in crate::guides::columns(page, config.guides) {
                let (x0, y0, x1, y1) = (wpu_to_screen_x(x0), wpu_to_screen_y(y0), wpu_to_screen_x(x1) - 1, wpu_to_screen_y(y1));
                for (x, y, w, h) in [(x0, y0, x1 - x0, 1), (x0, y1, x1 - x0 + 1, 1), (x0, y0, 1, y1 - y0), (x1, y0, 1, y1 - y0)] {
                    buf.fill_rect_clipped(x, y, w, h, margin_guide, doc_clip);
                }
            }
            for (a, b, is_far) in crate::guides::lines(page, config.guides, config.table_gridlines) {
                // At the right and below the table they are the last pixels of its cells.
                let (x0, y0) = (wpu_to_screen_x(a[0]), wpu_to_screen_y(a[1]));
                let (x1, y1) = (wpu_to_screen_x(b[0]), wpu_to_screen_y(b[1]));
                let (dx, dy) = (i32::from(is_far && x0 == x1), i32::from(is_far && y0 == y1));
                let (x0, x1, y0, y1) = (x0 - dx, x1 - dx, y0 - dy, y1 - dy);
                // An upright one ends above the row of the next cell.
                let high = if x0 == x1 { y1 - y0 } else { 1 };
                buf.fill_rect_clipped(x0, y0, (x1 - x0).max(1), high, TABLE_GUIDE, doc_clip);
            }
            if config.show_table_gridlines {
                for rule in &page.table_rules {
                    let (thick, rgba) = if config.table_gridlines {
                        continue;
                    } else {
                        let [r, g, b] = rule.rgb;
                        (table_rule_px(rule.thickness_wpu, scale, config.dpi), [r, g, b, 255])
                    };
                    let screen = Screen { x: &wpu_to_screen_x, y: &wpu_to_screen_y, len: &|v| scale.wpu_to_px(v, config.dpi) };
                    for [x, y, w, h] in rule_pixels(rule, &screen, thick) {
                        buf.fill_rect_clipped(x, y, w, h, rgba, doc_clip);
                    }
                }
            }
            // Footnote separator rules (always drawn when present).
            for rule in &page.footnote_rules {
                let thick = scale
                    .wpu_to_px(rule.thickness_wpu.max(12), config.dpi)
                    .max(1);
                let rgba = [rule.rgb[0], rule.rgb[1], rule.rgb[2], 255];
                if rule.y0_wpu == rule.y1_wpu {
                    let x0 = wpu_to_screen_x(rule.x0_wpu.min(rule.x1_wpu));
                    let x1 = wpu_to_screen_x(rule.x0_wpu.max(rule.x1_wpu));
                    let y0 = wpu_to_screen_y(rule.y0_wpu);
                    buf.fill_rect_clipped(x0, y0, (x1 - x0) + thick, thick, rgba, doc_clip);
                } else {
                    let x0 = wpu_to_screen_x(rule.x0_wpu.min(rule.x1_wpu));
                    let y0 = wpu_to_screen_y(rule.y0_wpu.min(rule.y1_wpu));
                    let y1 = wpu_to_screen_y(rule.y0_wpu.max(rule.y1_wpu));
                    buf.fill_rect_clipped(x0, y0, thick, (y1 - y0) + thick, rgba, doc_clip);
                }
            }

            // Normal/wrapped graphics boxes (above table rules, below body text).
            for gbox in &page.graphics_boxes {
                if gbox.wrap != BoxWrapType::NoWrapBehind
                    && gbox.wrap != BoxWrapType::NoWrapInFront
                {
                    self.draw_graphics_box(
                        buf,
                        gbox,
                        sheet_x,
                        sheet_y,
                        y_off_wpu,
                        scale,
                        config.dpi,
                        render_dpi,
                        config.raster_mode,
                        doc_clip,
                        ink,
                        paper,
                        redline_ink,
                        config.show_graphics,
                    );
                }
            }

            // The text of the document while a part on the page is edited.
            self.draw_layout_lines(
                buf,
                &page.other_lines,
                Ground { left_wpu: 0, guides: &guides, in_box: false, over: (&over, margin_guide) },
                sheet_x,
                sheet_y,
                y_off_wpu,
                scale,
                config.dpi,
                render_dpi,
                config.raster_mode,
                doc_clip,
                ink,
                redline_ink,
            );

            // Draw body lines, footnotes/endnotes, then non-editable header/footer/page-number lines (omitted in Draft View).
            self.draw_layout_lines(
                buf,
                &page.lines,
                Ground { left_wpu: 0, guides: &guides, in_box: false, over: (&over, margin_guide) },
                sheet_x,
                sheet_y,
                y_off_wpu,
                scale,
                config.dpi,
                render_dpi,
                config.raster_mode,
                doc_clip,
                ink,
                redline_ink,
            );
            if config.show_symbols {
                // Lines that are no body text have marks for their spaces.
                let parts: [(&[LayoutLine], &[_]); 5] = [
                    (&page.lines, &self.symbol_marks.borrow()),
                    (&page.footnote_lines, &[]),
                    (&page.endnote_lines, &[]),
                    (if is_draft { &[] } else { &page.header_lines }, &[]),
                    (if is_draft { &[] } else { &page.footer_lines }, &[]),
                ];
                for (lines, marks) in parts {
                    draw_show_symbols(
                        buf, &self.catalog, lines, marks, sheet_x, sheet_y, y_off_wpu, scale, config.dpi, ink, doc_clip,
                        &guide_cols,
                    );
                }
            }
            const MARKS: [[u8; 4]; 2] = [[220, 20, 20, 255], [30, 60, 220, 255]];
            for (spans, color) in spell_spans.into_iter().flatten().zip(MARKS) {
                if !spans.is_empty() {
                    draw_spell_squiggles(
                        buf,
                        &self.catalog,
                        &page.lines,
                        spans,
                        sheet_x,
                        sheet_y,
                        y_off_wpu,
                        scale,
                        config.dpi,
                        doc_clip,
                        color,
                    );
                }
            }
            if !page.line_numbers.is_empty() {
                self.draw_layout_lines(
                    buf,
                    &page.line_numbers,
                    Ground { left_wpu: 0, guides: &guides, in_box: false, over: (&over, margin_guide) },
                    sheet_x,
                    sheet_y,
                    y_off_wpu,
                    scale,
                    config.dpi,
                    render_dpi,
                    config.raster_mode,
                    doc_clip,
                    ink,
                    redline_ink,
                );
            }
            if !page.footnote_lines.is_empty() {
                self.draw_layout_lines(
                    buf,
                    &page.footnote_lines,
                    Ground { left_wpu: 0, guides: &guides, in_box: false, over: (&over, margin_guide) },
                    sheet_x,
                    sheet_y,
                    y_off_wpu,
                    scale,
                    config.dpi,
                    render_dpi,
                    config.raster_mode,
                    doc_clip,
                    ink,
                    redline_ink,
                );
            }
            if !page.endnote_lines.is_empty() {
                self.draw_layout_lines(
                    buf,
                    &page.endnote_lines,
                    Ground { left_wpu: 0, guides: &guides, in_box: false, over: (&over, margin_guide) },
                    sheet_x,
                    sheet_y,
                    y_off_wpu,
                    scale,
                    config.dpi,
                    render_dpi,
                    config.raster_mode,
                    doc_clip,
                    ink,
                    redline_ink,
                );
            }
            if !is_draft {
                if !page.header_lines.is_empty() {
                    self.draw_layout_lines(
                        buf,
                        &page.header_lines,
                        Ground { left_wpu: 0, guides: &guides, in_box: false, over: (&over, margin_guide) },
                        sheet_x,
                        sheet_y,
                        y_off_wpu,
                        scale,
                        config.dpi,
                        render_dpi,
                        config.raster_mode,
                        doc_clip,
                        ink,
                        redline_ink,
                    );
                }
                if !page.footer_lines.is_empty() {
                    self.draw_layout_lines(
                        buf,
                        &page.footer_lines,
                        Ground { left_wpu: 0, guides: &guides, in_box: false, over: (&over, margin_guide) },
                        sheet_x,
                        sheet_y,
                        y_off_wpu,
                        scale,
                        config.dpi,
                        render_dpi,
                        config.raster_mode,
                        doc_clip,
                        ink,
                        redline_ink,
                    );
                }
                if let Some(ref pn_line) = page.page_number_line {
                    self.draw_layout_lines(
                        buf,
                        std::slice::from_ref(pn_line),
                        Ground { left_wpu: 0, guides: &guides, in_box: false, over: (&over, margin_guide) },
                        sheet_x,
                        sheet_y,
                        y_off_wpu,
                        scale,
                        config.dpi,
                        render_dpi,
                        config.raster_mode,
                        doc_clip,
                        ink,
                        redline_ink,
                    );
                }
            }

            // Graphics boxes floating in front of body text (NoWrapInFront).
            for gbox in &page.graphics_boxes {
                if gbox.wrap == BoxWrapType::NoWrapInFront {
                    self.draw_graphics_box(
                        buf,
                        gbox,
                        sheet_x,
                        sheet_y,
                        y_off_wpu,
                        scale,
                        config.dpi,
                        render_dpi,
                        config.raster_mode,
                        doc_clip,
                        ink,
                        paper,
                        redline_ink,
                        config.show_graphics,
                    );
                }
            }

            // What is selected is reversed: every color of the page, the lines around cells too (note 29, section 9.19).
            let reversed = sel.map(|s| s.places(page)).unwrap_or_default().into_iter().map(|place| {
                let [x0, y0, x1, y1] = place.rect;
                if place.is_cell {
                    return [wpu_to_screen_x(x0), wpu_to_screen_y(y0), wpu_to_screen_x(x1) + 1, wpu_to_screen_y(y1) + 1];
                }
                // The edges stand where the letters beside them are drawn.
                let text_px = |wpu: i64| -> i32 { wpu_to_px_half_up(wpu, i128::from(render_dpi), 1200) };
                let columns = place.line.and_then(|i| page.lines.get(i)).map(|line| {
                    let mut columns = Vec::new();
                    line_columns(line, 0, &text_px, &|v| scale.wpu_to_px(v, config.dpi), &mut columns);
                    (line, columns)
                });
                let edge = |wpu: i32| {
                    let at = columns.as_ref().and_then(|(line, c)| column_at(&line.glyphs, c, &text_px, wpu));
                    at.map_or_else(|| wpu_to_screen_x(wpu), |c| sheet_x + c)
                };
                let (left, top) = (edge(x0), wpu_to_screen_y(y0));
                // A line of text keeps its height in pixels wherever it stands.
                [left, top, edge(x1).max(left + 1), top + scale.wpu_to_px(y1 - y0, config.dpi).max(1)]
            });
            buf.reverse_rects(&reversed.collect::<Vec<_>>(), doc_clip);

            // The icons of comments, which are not printed: one for each line.
            if !is_draft && config.show_comments {
                for (i, cm) in page.comments.iter().enumerate() {
                    let in_line = |c: &&wp_core::LayoutComment| c.y_top_wpu == cm.y_top_wpu;
                    if page.comments[..i].iter().any(|c| in_line(&c)) {
                        continue;
                    }
                    let (x, y, ..) = comment_bubble_rect(rect, cm, page, config.dpi, scale);
                    let more = page.comments.iter().filter(in_line).count() > 1;
                    crate::link_icons::draw_comment(buf, (x, y), more, doc_clip);
                }
            }
        }
        crate::link_icons::draw(buf, &self.link_icons.borrow(), doc_clip);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_graphics_box(
        &self,
        buf: &mut PixelBuffer,
        gbox: &LayoutGraphicsBox,
        sheet_x: i32,
        sheet_y: i32,
        content_y_offset_wpu: i32,
        scale: ScaleRatio,
        dpi: u32,
        render_dpi: u32,
        raster_mode: RasterMode,
        doc_clip: [i32; 4],
        ink: [u8; 4],
        paper: [u8; 4],
        redline_ink: [u8; 4],
        show_graphics: bool,
    ) {
        let wpu_to_screen_x = |wpu: i32| -> i32 {
            sheet_x + scale.wpu_to_px(wpu, dpi)
        };
        let wpu_to_screen_y = |wpu: i32| -> i32 {
            sheet_y + scale.wpu_to_px(wpu - content_y_offset_wpu, dpi)
        };

        // Quick vertical cull against dirty clip rect.
        let by0 = wpu_to_screen_y(gbox.y_wpu);
        let by1 = wpu_to_screen_y(gbox.y_wpu + gbox.height_wpu);
        let cap_pad = if gbox.caption_lines.is_empty() {
            16
        } else {
            scale.wpu_to_px(900, dpi).max(64)
        };
        if by1 + cap_pad < doc_clip[1] || by0 - cap_pad > doc_clip[3] {
            return;
        }

        if !show_graphics && !gbox.is_frame() {
            // WP's empty frame, with the room of the caption.
            let (x0, x1) = (wpu_to_screen_x(gbox.x_wpu), wpu_to_screen_x(gbox.x_wpu + gbox.width_wpu));
            let lines = gbox.caption_lines.iter();
            let (top, foot) = lines.fold((gbox.y_wpu, gbox.y_wpu + gbox.height_wpu), |(top, foot), l| {
                (top.min(l.y_top_wpu), foot.max(l.y_top_wpu + l.line_height_wpu))
            });
            let (y0, y1) = (wpu_to_screen_y(top), wpu_to_screen_y(foot));
            let (w, h) = ((x1 - x0).max(1), (y1 - y0).max(1));
            for (x, y, w, h) in [(x0, y0, w, 1), (x0, y1, w + 1, 1), (x0, y0, 1, h), (x1, y0, 1, h)] {
                buf.fill_rect_clipped(x, y, w, h, ink, doc_clip);
            }
            return;
        }

        // What is inside keeps its distance from the corner in whole pixels, wherever the box stands.
        let corner = [wpu_to_screen_x(gbox.x_wpu), wpu_to_screen_y(gbox.y_wpu)];

        // 1. Box background fill.
        if let Some(fill) = &gbox.fill_rect {
            let fx = wpu_to_screen_x(fill.x_wpu);
            let fy = wpu_to_screen_y(fill.y_wpu);
            let fw = (wpu_to_screen_x(fill.x_wpu + fill.width_wpu) - fx).max(1);
            let fh = (wpu_to_screen_y(fill.y_wpu + fill.height_wpu) - fy).max(1);
            if let Some(pattern) = gbox.fill_pattern {
                let painter = pattern.painter(fw, fh);
                for y in fy.max(doc_clip[1])..(fy + fh).min(doc_clip[3]) {
                    for x in fx.max(doc_clip[0])..(fx + fw).min(doc_clip[2]) {
                        let [r, g, b] = painter.color(x - fx, y - fy);
                        buf.fill_rect_clipped(x, y, 1, 1, [r, g, b, 255], doc_clip);
                    }
                }
            } else {
                buf.fill_rect_clipped(
                    fx,
                    fy,
                    fw,
                    fh,
                    [fill.rgb[0], fill.rgb[1], fill.rgb[2], 255],
                    doc_clip,
                );
            }
        }

        // 2. Content rectangle & clip.
        let len = |v: i32| scale.wpu_to_px(v, dpi);
        let cx = corner[0] + len(gbox.content_x_wpu - gbox.x_wpu);
        let cy = corner[1] + len(gbox.content_y_wpu - gbox.y_wpu);
        // A picture fills its room with both ends: the last pixel is as far from the first as the room is
        // wide, an exact half rounded down (note 29, section 9.15).
        let reach = |v: i32| (crate::rules::round_half_down(&len, v)).max(0);
        let (cw, ch) = (reach(gbox.content_w_wpu) + 1, reach(gbox.content_h_wpu) + 1);
        let content_clip = [
            doc_clip[0].max(cx),
            doc_clip[1].max(cy),
            // Nothing stands right of the width of the box.
            doc_clip[2].min(cx.saturating_add(cw)).min(corner[0].saturating_add(len(gbox.width_wpu))),
            doc_clip[3].min(cy.saturating_add(ch)),
        ];

        // Text may hang over the edge of its room, as far as the edge of the box.
        let box_clip = [
            doc_clip[0].max(corner[0]),
            doc_clip[1].max(corner[1]),
            doc_clip[2].min(corner[0].saturating_add(scale.wpu_to_px(gbox.width_wpu, dpi))),
            doc_clip[3].min(corner[1].saturating_add(scale.wpu_to_px(gbox.height_wpu, dpi))),
        ];

        // 3. Content payload.
        let graphic = gbox.content.graphic();
        match (&gbox.content, graphic.as_deref()) {
            (LayoutBoxContent::Graphic(_), None) => {}
            (_, Some(DecodedGraphic::Raster(r))) => {
                buf.blit_rgba_scaled_clipped(cx, cy, cw, ch, r.width, r.height, &r.rgba, content_clip);
            }
            (_, Some(DecodedGraphic::Vector(vg))) => {
                if let Some(bg) = vg.bg_rgb {
                    buf.fill_rect_clipped(cx, cy, cw, ch, [bg[0], bg[1], bg[2], 255], content_clip);
                }
                let vw = i64::from(vg.width_wpu.max(1));
                let vh = i64::from(vg.height_wpu.max(1));
                // A place in the picture: in WPU first, then once rounded to pixels, an exact half down.
                let pixels = (i128::from(dpi) * i128::from(scale.num), 1200 * i128::from(scale.den));
                let place = |v: i32, room: i32, of: i64| -> i32 {
                    let (n, d) = (i128::from(v) * i128::from(room) * pixels.0, i128::from(of) * pixels.1);
                    let px = (2 * n + d - 1).div_euclid(2 * d);
                    px.clamp(i128::from(i32::MIN / 4), i128::from(i32::MAX / 4)) as i32
                };
                let mx = |lx: i32| cx.saturating_add(place(lx, gbox.content_w_wpu.max(1), vw));
                let my = |ly: i32| cy.saturating_add(place(ly, gbox.content_h_wpu.max(1), vh));
                let mw = |lw: i32| place(lw, gbox.content_w_wpu.max(1), vw);
                let ms = |sw: i32| mw(sw.max(12)).max(1);
                let stroke_rect = |buf: &mut PixelBuffer,
                                   rx: i32,
                                   ry: i32,
                                   rw: i32,
                                   rh: i32,
                                   th: i32,
                                   rgba: [u8; 4]| {
                    // The line lies on the edge, half of it outside.
                    let (rx, ry, rw, rh) = (rx - th / 2, ry - th / 2, rw + th, rh + th);
                    buf.fill_rect_clipped(rx, ry, rw, th, rgba, content_clip);
                    buf.fill_rect_clipped(rx, ry + rh - th, rw, th, rgba, content_clip);
                    buf.fill_rect_clipped(rx, ry, th, rh, rgba, content_clip);
                    buf.fill_rect_clipped(rx + rw - th, ry, th, rh, rgba, content_clip);
                };

                for prim in &vg.primitives {
                    match prim {
                        VectorPrimitive::Line {
                            x0,
                            y0,
                            x1,
                            y1,
                            stroke_rgb,
                            stroke_wpu,
                            dashed,
                        } => {
                            let rgba = [stroke_rgb[0], stroke_rgb[1], stroke_rgb[2], 255];
                            if ms(*stroke_wpu) > 1 {
                                let (a, b) = ([mx(*x0), my(*y0)], [mx(*x1), my(*y1)]);
                                buf.draw_flat_line_clipped(a, b, ms(*stroke_wpu), rgba, content_clip);
                                continue;
                            }
                            buf.draw_line_thick_clipped(
                                mx(*x0),
                                my(*y0),
                                mx(*x1),
                                my(*y1),
                                ms(*stroke_wpu),
                                [stroke_rgb[0], stroke_rgb[1], stroke_rgb[2], 255],
                                *dashed,
                                content_clip,
                            );
                        }
                        VectorPrimitive::Rect {
                            x,
                            y,
                            w,
                            h,
                            radius_wpu,
                            fill_rgb,
                            stroke_rgb,
                            stroke_wpu,
                        } => {
                            if *radius_wpu > 0 {
                                let pts: Vec<[i32; 2]> =
                                    rounded_rect_polygon_points(*x, *y, *w, *h, *radius_wpu)
                                        .into_iter()
                                        .map(|p| [mx(p[0]), my(p[1])])
                                        .collect();
                                if let Some(rgb) = fill_rgb {
                                    buf.fill_polygon_clipped(
                                        &pts,
                                        [rgb[0], rgb[1], rgb[2], 255],
                                        content_clip,
                                    );
                                }
                                if let Some(rgb) = stroke_rgb {
                                    buf.stroke_polyline_clipped(
                                        &pts,
                                        true,
                                        ms(*stroke_wpu),
                                        [rgb[0], rgb[1], rgb[2], 255],
                                        false,
                                        content_clip,
                                    );
                                }
                            } else {
                                let rx = mx(*x);
                                let ry = my(*y);
                                let rw = (mx(x.saturating_add(*w)) - rx).max(1);
                                let rh = (my(y.saturating_add(*h)) - ry).max(1);
                                if let Some(rgb) = fill_rgb {
                                    // Both edges belong to it.
                                    buf.fill_rect_clipped(
                                        rx,
                                        ry,
                                        rw + 1,
                                        rh + 1,
                                        [rgb[0], rgb[1], rgb[2], 255],
                                        content_clip,
                                    );
                                }
                                if let Some(rgb) = stroke_rgb {
                                    stroke_rect(
                                        buf,
                                        rx,
                                        ry,
                                        rw,
                                        rh,
                                        ms(*stroke_wpu),
                                        [rgb[0], rgb[1], rgb[2], 255],
                                    );
                                }
                            }
                        }
                        VectorPrimitive::Ellipse {
                            cx: ex,
                            cy: ey,
                            rx,
                            ry,
                            fill_rgb,
                            stroke_rgb,
                            stroke_wpu,
                        } => {
                            let [x0, xk, xm, xl, x1] = ellipse_stops(*ex, *rx).map(mx);
                            let [y0, yk, ym, yl, y1] = ellipse_stops(*ey, *ry).map(my);
                            let mut pts = vec![[xm, y1]];
                            for arc in [
                                [[xm, y1], [xl, y1], [x1, yl], [x1, ym]],
                                [[x1, ym], [x1, yk], [xl, y0], [xm, y0]],
                                [[xm, y0], [xk, y0], [x0, yk], [x0, ym]],
                                [[x0, ym], [x0, yl], [xk, y1], [xm, y1]],
                            ] {
                                crate::t1::contour::pieces(arc, |p| pts.push(p));
                            }
                            if let Some(rgb) = fill_rgb {
                                buf.fill_polygon_clipped(&pts, [rgb[0], rgb[1], rgb[2], 255], content_clip);
                            }
                            if let Some(rgb) = stroke_rgb {
                                let rgba = [rgb[0], rgb[1], rgb[2], 255];
                                buf.stroke_polyline_clipped(&pts, true, ms(*stroke_wpu), rgba, false, content_clip);
                            }
                        }
                        VectorPrimitive::Polygon {
                            points,
                            closed,
                            fill_rgb,
                            stroke_rgb,
                            stroke_wpu,
                        } => {
                            let pts: Vec<[i32; 2]> =
                                points.iter().map(|p| [mx(p[0]), my(p[1])]).collect();
                            if *closed {
                                if let Some(rgb) = fill_rgb {
                                    buf.fill_polygon_clipped(
                                        &pts,
                                        [rgb[0], rgb[1], rgb[2], 255],
                                        content_clip,
                                    );
                                }
                            }
                            if let Some(rgb) = stroke_rgb {
                                buf.stroke_polyline_clipped(
                                    &pts,
                                    *closed,
                                    ms(*stroke_wpu),
                                    [rgb[0], rgb[1], rgb[2], 255],
                                    false,
                                    content_clip,
                                );
                            }
                        }
                        VectorPrimitive::PolyCurve {
                            start,
                            segments,
                            closed,
                            fill_rgb,
                            stroke_rgb,
                            stroke_wpu,
                        } => {
                            let mut pts: Vec<[i32; 2]> = vec![[mx(start[0]), my(start[1])]];
                            for seg in segments {
                                let from = pts[pts.len() - 1];
                                let to = [0, 2, 4].map(|i| [mx(seg[i]), my(seg[i + 1])]);
                                crate::t1::contour::pieces([from, to[0], to[1], to[2]], |p| pts.push(p));
                            }
                            if *closed {
                                if let Some(rgb) = fill_rgb {
                                    buf.fill_polygon_clipped(
                                        &pts,
                                        [rgb[0], rgb[1], rgb[2], 255],
                                        content_clip,
                                    );
                                }
                            }
                            if let Some(rgb) = stroke_rgb {
                                buf.stroke_polyline_clipped(
                                    &pts,
                                    *closed,
                                    ms(*stroke_wpu),
                                    [rgb[0], rgb[1], rgb[2], 255],
                                    false,
                                    content_clip,
                                );
                            }
                        }
                        VectorPrimitive::Arc {
                            cx: ax,
                            cy: ay,
                            rx,
                            ry,
                            start_deg10,
                            end_deg10,
                            pie,
                            fill_rgb,
                            stroke_rgb,
                            stroke_wpu,
                        } => {
                            let pts: Vec<[i32; 2]> = arc_polygon_points(
                                *ax,
                                *ay,
                                *rx,
                                *ry,
                                *start_deg10,
                                *end_deg10,
                                *pie,
                            )
                            .into_iter()
                            .map(|p| [mx(p[0]), my(p[1])])
                            .collect();
                            if let Some(rgb) = fill_rgb {
                                buf.fill_polygon_clipped(
                                    &pts,
                                    [rgb[0], rgb[1], rgb[2], 255],
                                    content_clip,
                                );
                            }
                            if let Some(rgb) = stroke_rgb {
                                buf.stroke_polyline_clipped(
                                    &pts,
                                    *pie,
                                    ms(*stroke_wpu),
                                    [rgb[0], rgb[1], rgb[2], 255],
                                    false,
                                    content_clip,
                                );
                            }
                        }
                        VectorPrimitive::Text {
                            x,
                            y,
                            text,
                            size_50pt,
                            rgb,
                            bold,
                            outline_rgb,
                        } => {
                            let scaled_50pt = ((i64::from(*size_50pt)
                                .saturating_mul(i64::from(gbox.content_h_wpu.max(1))))
                                / vh)
                                .clamp(20, 12_000) as u32;
                            let style = FontStyle {
                                family: wp_core::graphics::TEXT_FAMILY.into(),
                                size_50pt: scaled_50pt,
                                bold: *bold,
                                italic: false,
                                ..FontStyle::default()
                            };
                            let fg = [rgb[0], rgb[1], rgb[2], 255];
                            let pen = outline_rgb.map(|c| [c[0], c[1], c[2], 255]);
                            let (left, base_y) = (mx(*x), my(*y));
                            // Pixels per em, in thousandths, across and up.
                            let em = [(gbox.content_w_wpu, vw), (gbox.content_h_wpu, vh)].map(|(have, of)| {
                                let em = i128::from(*size_50pt) * i128::from(render_dpi) * i128::from(have.max(1)) * 1000;
                                u32::try_from((em + i128::from(of) * 1800) / (i128::from(of) * 3600)).unwrap_or(u32::MAX)
                            });
                            // Unlike in text, each letter moves the next one by whole pixels.
                            let mut way = 0i32;
                            for ch_t in text.chars() {
                                let gx = left.saturating_add(way);
                                let advance = i64::from(self.catalog.char_width_em(&style, ch_t)) * i64::from(em[0]);
                                let advance = i32::try_from((advance + 499_999) / 1_000_000).unwrap_or(0);
                                way = way.saturating_add(advance);
                                if ch_t == ' ' {
                                    continue;
                                }
                                let mut put = |bmp: &crate::font::CachedGlyph, rgba: [u8; 4]| {
                                    let (x, y) = (gx + i32::from(bmp.bitmap_left), base_y - i32::from(bmp.bitmap_top));
                                    buf.blit_cached_glyph(x, y, bmp, rgba, Some(content_clip));
                                };
                                let drawn = raster_mode == RasterMode::Monochrome
                                    && self.catalog.with_picture_glyph(&style, em, ch_t, |bmp| put(bmp, fg)).is_some()
                                    || self.catalog.with_cached_glyph(&style, render_dpi, raster_mode, ch_t, |bmp| put(bmp, fg)).is_some();
                                if let Some((pen, bmp)) = pen.zip(self.catalog.picture_contour(&style, em, ch_t)) {
                                    put(&bmp, pen);
                                }
                                if !drawn {
                                    draw_missing_glyph_box(buf, gx, base_y, advance - 1, 7, fg, content_clip);
                                }
                            }
                        }
                        VectorPrimitive::Shaded { points, x, y, w, h, pattern, .. } => {
                            let pts: Vec<[i32; 2]> = points.iter().map(|p| [mx(p[0]), my(p[1])]).collect();
                            let (left, top) = (mx(*x), my(*y));
                            let painter = pattern.painter(mx(x.saturating_add(*w)) - left, my(y.saturating_add(*h)) - top);
                            buf.paint_polygon_clipped(&pts, content_clip, |x, y| {
                                let [r, g, b] = painter.color(x - left, y - top);
                                [r, g, b, 255]
                            });
                        }
                        VectorPrimitive::Raster {
                            x,
                            y,
                            w,
                            h,
                            raster,
                        } => {
                            let rx = mx(*x);
                            let ry = my(*y);
                            let rw = (mx(x.saturating_add(*w)) - rx).max(0) + 1;
                            let rh = (my(y.saturating_add(*h)) - ry).max(0) + 1;
                            buf.blit_rgba_scaled_clipped(
                                rx,
                                ry,
                                rw,
                                rh,
                                raster.width,
                                raster.height,
                                &raster.rgba,
                                content_clip,
                            );
                        }
                    }
                }
            }
            (LayoutBoxContent::TextBox { lines }, None) if gbox.text_turns & 3 != 0 => {
                // Draw the text upright and copy it turned.
                let sideways = gbox.text_turns & 1 == 1;
                let (tw, th) = if sideways { (ch, cw) } else { (cw, ch) };
                let size = |v: i32| u32::try_from(v).unwrap_or(0).min(16_384);
                if u64::from(size(tw)) * u64::from(size(th)) > 1 << 25 {
                    return;
                }
                let Some(mut upright) = PixelBuffer::try_new(size(tw), size(th)) else {
                    return;
                };
                let bg = gbox.fill_rect.map_or(paper, |f| [f.rgb[0], f.rgb[1], f.rgb[2], 255]);
                upright.clear(bg);
                self.draw_layout_lines(
                    &mut upright,
                    lines,
                    Ground { left_wpu: gbox.content_x_wpu, guides: &[], in_box: true, over: (&[], [0; 4]) },
                    0,
                    0,
                    gbox.content_y_wpu,
                    scale,
                    dpi,
                    render_dpi,
                    raster_mode,
                    [0, 0, tw, th],
                    ink,
                    redline_ink,
                );
                for (v, row) in (0..th).zip(upright.as_bytes().chunks_exact(size(tw).max(1) as usize * 4)) {
                    for (u, px) in (0..tw).zip(row.as_chunks::<4>().0) {
                        if *px == bg {
                            continue;
                        }
                        let (x, y) = match gbox.text_turns & 3 {
                            1 => (cx + v, cy + ch - 1 - u),
                            2 => (cx + cw - 1 - u, cy + ch - 1 - v),
                            _ => (cx + cw - 1 - v, cy + u),
                        };
                        buf.fill_rect_clipped(x, y, 1, 1, *px, content_clip);
                    }
                }
            }
            (LayoutBoxContent::TextBox { lines }, None) => {
                self.draw_layout_lines(
                    buf,
                    lines,
                    // Columns count from the room for the text, which shows in centered and right-aligned lines.
                    Ground { left_wpu: gbox.content_x_wpu, guides: &[], in_box: true, over: (&[], [0; 4]) },
                    cx,
                    corner[1],
                    gbox.y_wpu,
                    scale,
                    dpi,
                    render_dpi,
                    raster_mode,
                    box_clip,
                    ink,
                    redline_ink,
                );
            }
            (LayoutBoxContent::Equation(eq), None) => {
                let (ox, oy) = equation_origin_wpu(gbox, eq);
                // Every place is rounded down from the corner of the box (note 29, section 9.16).
                // In a line of text WP has 3 more on both sides.
                let more = if gbox.anchor == wp_core::BoxAnchor::Character { 3 } else { 0 };
                let eq_x = |v: i32| corner[0] + crate::rules::round_down(&len, v - gbox.x_wpu + more);
                let eq_y = |v: i32| corner[1] + crate::rules::round_down(&len, v - gbox.y_wpu + more);
                for rule in &eq.rules {
                    let t = rule.thickness_wpu.max(4);
                    let rgba = [rule.rgb[0], rule.rgb[1], rule.rgb[2], 255];
                    let (x0, x1) = (rule.x0_wpu.min(rule.x1_wpu), rule.x0_wpu.max(rule.x1_wpu) + t);
                    let (y0, y1) = (rule.y0_wpu.min(rule.y1_wpu), rule.y0_wpu.max(rule.y1_wpu) + t);
                    // All pixels the edges of a bar or bracket touch belong to it. The lines of a sign are as
                    // thick as they are rounded, like those of a letter.
                    let [mut left, mut top] = [eq_x(ox + x0), eq_y(oy + y0)];
                    let [mut wide, mut high] = [eq_x(ox + x1) - left + 1, eq_y(oy + y1) - top + 1];
                    if t > 7 {
                        let n = len(t).max(1);
                        if rule.is_level() {
                            (top, high) = (eq_y(oy + y0 + t / 2) - (n - 1) / 2, n);
                            wide = crate::rules::round_up(&len, x1 - x0);
                        } else {
                            (left, wide) = (eq_x(ox + x0 + t / 2) - (n - 1) / 2, n);
                        }
                    }
                    buf.fill_rect_clipped(left, top, wide, high, rgba, doc_clip);
                }
                for seg in &eq.segments {
                    let thick = scale
                        .wpu_to_px(seg.thickness_wpu.max(4), dpi)
                        .max(1);
                    buf.draw_line_thick_clipped(
                        eq_x(ox + seg.x0_wpu),
                        eq_y(oy + seg.y0_wpu),
                        eq_x(ox + seg.x1_wpu),
                        eq_y(oy + seg.y1_wpu),
                        thick,
                        [seg.rgb[0], seg.rgb[1], seg.rgb[2], 255],
                        false,
                        doc_clip,
                    );
                }
                for g in &eq.glyphs {
                    let gx = eq_x(ox + g.x_wpu);
                    let gy = eq_y(oy + g.baseline_y_wpu);
                    let adv_px = scale.wpu_to_px(g.advance_wpu, dpi).max(1);
                    let fg = if g.color_rgb != [0, 0, 0] {
                        [g.color_rgb[0], g.color_rgb[1], g.color_rgb[2], 255]
                    } else {
                        ink
                    };
                    if !g.is_space {
                        // WP sets a formula at its exact size, not at whole pixels per em (note 29, section 9.16).
                        let em = (i64::from(g.style.size_50pt) * i64::from(render_dpi) * 1000 + 1800) / 3600;
                        let em = u32::try_from(em).unwrap_or(u32::MAX);
                        let mut put = |bmp: &crate::font::CachedGlyph| {
                            let (x, y) = (gx + i32::from(bmp.bitmap_left), gy - i32::from(bmp.bitmap_top));
                            buf.blit_cached_glyph(x, y, bmp, fg, Some(doc_clip));
                        };
                        let drawn = raster_mode == RasterMode::Monochrome
                            && self.catalog.with_picture_glyph(&g.style, [em; 2], g.ch, &mut put).is_some()
                            || self.catalog.with_cached_glyph(&g.style, render_dpi, raster_mode, g.ch, put).is_some();
                        if !drawn {
                            draw_missing_glyph_box(buf, gx, gy, adv_px - 1, 8, fg, doc_clip);
                        }
                    }
                    if g.underline || g.double_underline {
                        let ul_y = gy
                            + scale
                                .wpu_to_px(g.underline_offset_wpu, dpi)
                                .max(1);
                        let thick = scale
                            .wpu_to_px(g.underline_thickness_wpu, dpi)
                            .max(1);
                        buf.fill_rect_clipped(gx, ul_y, adv_px, thick, fg, doc_clip);
                        if g.double_underline {
                            buf.fill_rect_clipped(gx, ul_y + thick + 1, adv_px, thick, fg, doc_clip);
                        }
                    }
                    if g.strikeout {
                        let st_y = gy
                            - scale
                                .wpu_to_px(g.strikeout_offset_wpu, dpi)
                                .max(2);
                        buf.fill_rect_clipped(gx, st_y, adv_px, 1, fg, doc_clip);
                    }
                }
            }
        }

        // 4. Box border rules.
        for rule in &gbox.border_rules {
            let rgba = [rule.rgb[0], rule.rgb[1], rule.rgb[2], 255];
            let len = |v: i32| scale.wpu_to_px(v, dpi);
            for [x, y, w, h] in box_rule_pixels(rule, [gbox.x_wpu, gbox.y_wpu, gbox.width_wpu, gbox.height_wpu], corner, &len) {
                buf.fill_rect_clipped(x, y, w, h, rgba, doc_clip);
            }
        }

        // 5. Optional caption lines.
        if !gbox.caption_lines.is_empty() {
            self.draw_layout_lines(
                buf,
                &gbox.caption_lines,
                Ground { left_wpu: gbox.x_wpu, guides: &[], in_box: true, over: (&[], [0; 4]) },
                corner[0],
                corner[1],
                gbox.y_wpu,
                scale,
                dpi,
                render_dpi,
                raster_mode,
                doc_clip,
                ink,
                redline_ink,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_layout_lines(
        &self,
        buf: &mut PixelBuffer,
        lines: &[LayoutLine],
        ground: Ground,
        sheet_x: i32,
        sheet_y: i32,
        content_y_offset_wpu: i32,
        scale: ScaleRatio,
        dpi: u32,
        render_dpi: u32,
        raster_mode: RasterMode,
        doc_clip: [i32; 4],
        ink: [u8; 4],
        redline_ink: [u8; 4],
    ) {
        let wpu_to_screen_y = |wpu: i32| -> i32 {
            sheet_y + scale.wpu_to_px(wpu - content_y_offset_wpu, dpi)
        };
        // Screen placement as WP 8.1 does it (note 29, section 6.3): whole pixels by run, at
        // the whole pixels per inch the glyphs are made for (section 6.1).
        let px = |wpu: i64| -> i32 { wpu_to_px_half_up(wpu, i128::from(render_dpi), 1200) };
        let mut columns: Vec<i32> = Vec::new();
        let len_px = |wpu: i32| -> i32 { scale.wpu_to_px(wpu, dpi) };
        for (line, standing) in with_standing(lines, ground.in_box) {
            let line_h_px = len_px(line.line_height_wpu);
            let (pad, near) = (25.max(line_h_px + 1), wpu_to_screen_y(line.y_top_wpu));
            if near + line_h_px + pad < doc_clip[1] || near - pad > doc_clip[3] {
                continue;
            }
            let rows = line_rows(&self.catalog, line, standing, &wpu_to_screen_y, &len_px);
            let line_top_px = rows.top;
            let line_bot_px = line_top_px + line_h_px;
            // Rows below the line are not drawn: descenders and rules under the text end there.
            // Nor is the pixel column of a guide line at the left margin.
            let left = match line.glyphs.first() {
                Some(g) if ground.guides.contains(&line.margin_left_wpu) && !standing.in_cell && g.x_wpu >= line.margin_left_wpu => {
                    sheet_x.saturating_add(len_px(line.margin_left_wpu)).saturating_add(1)
                }
                _ => i32::MIN,
            };
            // So do rows above it (accents of large letters, the root sign).
            let text_clip = [doc_clip[0].max(left), doc_clip[1].max(line_top_px), doc_clip[2], doc_clip[3].min(rows.cut)];
            line_columns(line, ground.left_wpu, &px, &len_px, &mut columns);
            // Raised and lowered letters stand a whole number of rows from the baseline of the line.
            let base = line.baseline_y_wpu;
            let row_of = |y: i32| {
                let off = len_px(y.abs_diff(base) as i32);
                wpu_to_screen_y(base) + rows.shift + if y < base { -off } else { off }
            };
            let ink_of = |g: &wp_core::layout::PositionedGlyph| {
                if g.redline {
                    redline_ink
                } else if g.color_rgb != [0, 0, 0] {
                    [g.color_rgb[0], g.color_rgb[1], g.color_rgb[2], 255]
                } else {
                    ink
                }
            };
            // Shadow: two grey copies up and to the left, under the letters of the whole line.
            for (share, grey) in [(2, 192u8), (1, 128u8)] {
                for (gi, g) in line.glyphs.iter().enumerate().filter(|(_, g)| g.shadow && !g.is_space) {
                    let pixels_per_em = (u64::from(g.style.size_50pt) * u64::from(render_dpi) + 600) / 3600;
                    let off = if pixels_per_em < 18 { share } else { 2 * share };
                    let gx = sheet_x.saturating_add(columns[gi]) - off;
                    let gy = row_of(g.baseline_y_wpu) - off;
                    self.catalog.with_cached_glyph(&drawn_style(&g.style, g.ch), render_dpi, raster_mode, g.ch, |bmp| {
                        let (x, y) = (gx + i32::from(bmp.bitmap_left), gy - i32::from(bmp.bitmap_top));
                        buf.blit_cached_glyph(x, y, bmp, [grey, grey, grey, 255], Some(text_clip));
                    });
                }
            }
            for (gi, g) in line.glyphs.iter().enumerate() {
                let gx = sheet_x.saturating_add(columns[gi]);
                let gy = row_of(g.baseline_y_wpu);
                let adv_px = scale.wpu_to_px(g.advance_wpu, dpi).max(1);

                if let Some([r, g_, b]) = g.highlight_rgb {
                    let height = (line_bot_px - line_top_px).max(1);
                    buf.fill_rect_clipped(gx, line_top_px, adv_px, height, [r, g_, b, 255], doc_clip);
                }
                // WP 8.1 shows reverse video text, which its menus do not offer, like other text.
                let fg = ink_of(g);
                let contour = (g.outline && !g.is_space && raster_mode == RasterMode::Monochrome)
                    .then(|| self.catalog.contour_glyph(&drawn_style(&g.style, g.ch), render_dpi, g.ch))
                    .flatten();
                if let Some(bmp) = contour {
                    let (x, y) = (gx + i32::from(bmp.bitmap_left), gy - i32::from(bmp.bitmap_top));
                    buf.blit_cached_glyph(x, y, &bmp, fg, Some(text_clip));
                } else if !g.is_space {
                    let style = drawn_style(&g.style, g.ch);
                    // Italic letters lean over each other, and thickened ones grow into each other: WP leaves the one
                    // before as it is.
                    let is_open = style.italic || style.family.contains("Italic") || self.catalog.is_smeared(&style, g.ch);
                    let drawn = self
                        .catalog
                        .with_cached_glyph(&style, render_dpi, raster_mode, g.ch, |bmp| {
                            // The characters of an Overstrike code are all to be seen.
                            let over = gi.checked_sub(1).map(|i| &line.glyphs[i]).is_some_and(|before| {
                                before.token_index == g.token_index && g.x_wpu < before.x_wpu.saturating_add(before.advance_wpu / 2)
                            });
                            let (x, y) = (gx + i32::from(bmp.bitmap_left), gy - i32::from(bmp.bitmap_top));
                            if is_open || over {
                                buf.blit_cached_glyph(x, y, bmp, fg, Some(text_clip));
                            } else {
                                buf.blit_glyph_over_neighbor(x, y, bmp, fg, text_clip);
                            }
                        })
                        .is_some();
                    if !drawn {
                        draw_missing_glyph_box(buf, gx, gy, adv_px - 1, 8, fg, doc_clip);
                    }
                }
            }
            // Underline, double underline and strikeout.
            for (gi, g) in line.glyphs.iter().enumerate() {
                if !(g.underline || g.double_underline || g.strikeout) {
                    continue;
                }
                let gx = sheet_x.saturating_add(columns[gi]);
                // The start of the next glyph, for lines under the text.
                let next_gx = match line.glyphs.get(gi + 1) {
                    Some(n) if n.x_wpu == g.x_wpu.saturating_add(g.advance_wpu) => sheet_x.saturating_add(columns[gi + 1]),
                    // Or the end of its run.
                    _ => match column_at(&line.glyphs, &columns, &px, g.x_wpu.saturating_add(g.advance_wpu)) {
                        Some(end) => sheet_x.saturating_add(end),
                        None => gx.saturating_add(px(i64::from(g.advance_wpu))),
                    },
                };
                let gy = row_of(g.baseline_y_wpu);
                let fg = ink_of(g);
                if g.underline || g.double_underline {
                    // Raised and lowered letters have it under the line, not under themselves.
                    let gy = row_of(base);
                    // One pixel thick in the second row below the baseline, from the start of
                    // the glyph to the start of the next one inclusive; double: also the fourth
                    // (note 29, section 6.4).
                    let width = (next_gx - gx + 1).max(1);
                    buf.fill_rect_clipped(gx, gy + 1, width, 1, fg, text_clip);
                    if g.double_underline {
                        buf.fill_rect_clipped(gx, gy + 3, width, 1, fg, text_clip);
                    }
                }
                if g.strikeout {
                    // One row through the letters, as long as the underline would be.
                    let st_y = gy - strikeout_rows(&g.style, render_dpi, self.catalog.is_fixed_pitch(&g.style));
                    buf.fill_rect_clipped(gx, st_y, (next_gx - gx + 1).max(1), 1, fg, text_clip);
                }
            }
            for &[x, y, w, h] in ground.over.0.iter().filter(|_| !standing.in_cell && !line.glyphs.is_empty()) {
                // Only under the text: a box may stand beside it.
                let ends = [columns.first(), columns.last()].map(|c| sheet_x.saturating_add(c.copied().unwrap_or(0)));
                let wide = line.glyphs.last().map_or(0, |g| px(i64::from(g.advance_wpu)).saturating_add(2));
                let under = [text_clip[0].max(ends[0]), doc_clip[1].max(line_top_px), doc_clip[2].min(ends[1].saturating_add(wide)), text_clip[3]];
                buf.fill_rect_clipped(x, y, w, h, ground.over.1, under);
            }
        }
    }

    fn render_reveal_codes_pane(
        &self,
        buf: &mut PixelBuffer,
        doc: &Document,
        doc_layout: &DocumentLayout,
        split_y: u32,
        config: &RenderConfig,
    ) -> (u32, Vec<RevealHitBox>) {
        let w = config.width_px as i32;
        let h = config.height_px as i32;
        let sy = split_y as i32;

        // Exact 12px Motif split divider sampled from live WP 8.1.
        let div_dark = [116, 116, 116, 255];
        let div_mid = [169, 169, 169, 255];
        let div_light = [211, 211, 211, 255];
        let divider_rows: [([u8; 4], i32); 6] = [
            (div_mid, 2),
            (div_light, 3),
            (div_dark, 1),
            (div_mid, 1),
            (div_light, 3),
            (div_dark, 2),
        ];
        let mut dy = sy;
        for (color, count) in divider_rows {
            buf.fill_rect_clipped(0, dy, w, count, color, [0, sy, w, h]);
            dy += count;
        }
        let divider_h = (dy.min(h) - sy).max(0) as u32;

        let pane_top = dy;
        let pane_clip = [0, pane_top, w, h];
        let reveal_bg = [
            config.reveal_bg_rgb[0],
            config.reveal_bg_rgb[1],
            config.reveal_bg_rgb[2],
            255,
        ];
        buf.fill_rect_clipped(0, pane_top, w, h - pane_top, reveal_bg, pane_clip);

        let text_style = self.catalog.reveal_codes_style();
        let chip_style = text_style.clone();
        let dpi = config.dpi.max(72);
        // Measured in WP's window: rows of 19, codes 18 high. A code has a free column on both sides; its
        // name begins 2 behind its border, 5 at a pointed side.
        let row_h = 19i32;
        let chip_h = 18i32;
        let pad_x = 0i32;
        let ink = [
            config.reveal_fg_rgb[0],
            config.reveal_fg_rgb[1],
            config.reveal_fg_rgb[2],
            255,
        ];
        let chip_ink = [0, 0, 0, 255];
        let cursor_red = [255, 0, 0, 255];

        let sel_pair = config.selection.and_then(|(anchor, active)| {
            if anchor != active {
                Some((anchor, active))
            } else {
                None
            }
        });

        // Build linear Reveal Codes items so we can auto-scroll to keep cursor row visible.
        #[derive(Clone)]
        enum RevealItem {
            Char(char),
            SpaceDiamond,
            Chip {
                label: String,
                left_pointed: bool,
                right_pointed: bool,
            },
            Cursor,
        }

        let measure_text_px = |st: &FontStyle, s: &str| -> i32 {
            let mut acc = 0i32;
            for c in s.chars() {
                acc += Wpu(self.catalog.char_advance_wpu(st, c))
                    .to_pixels(dpi)
                    .max(1);
            }
            acc
        };

        struct PlacedRevealItem {
            x: i32,
            w: i32,
            token_index: Option<usize>,
            item: RevealItem,
        }

        let mut rows: Vec<Vec<PlacedRevealItem>> = Vec::new();
        let visible_rows = ((h - pane_top - 1) / row_h).max(1) as usize;
        let mut cur_row: Vec<PlacedRevealItem> = Vec::new();
        let mut cx = pad_x;
        let mut cursor_row_idx = 0usize;
        let cursor_tok = doc.cursor();
        let tokens = doc.tokens();

        // Scan backward to at most `visible_rows + 1` hard-breaking tokens before `cursor_tok`
        // so Reveal Codes layout runs in O(visible_rows) even on large documents.
        let mut win_start = 0usize;
        let mut hard_breaks_seen = 0usize;
        let mut scan = cursor_tok.min(tokens.len());
        while scan > 0 {
            scan -= 1;
            if is_reveal_hard_break(&tokens[scan]) {
                hard_breaks_seen += 1;
                if hard_breaks_seen >= visible_rows.saturating_add(1) {
                    win_start = scan + 1;
                    break;
                }
            }
        }

        let push_row = |rows: &mut Vec<Vec<PlacedRevealItem>>,
                        cur_row: &mut Vec<PlacedRevealItem>,
                        cx: &mut i32| {
            rows.push(std::mem::take(cur_row));
            *cx = pad_x;
        };

        // Where the lines of the pages laid out around the caret end: WP shows each line of the text as one
        // row, with the soft return at its end.
        let mut soft_ends: Vec<(usize, &'static str)> = Vec::new();
        let mut laid_out = usize::MAX..0;
        for page in &doc_layout.pages {
            for (i, line) in page.lines.iter().enumerate() {
                laid_out = laid_out.start.min(line.start_token)..laid_out.end.max(line.end_token);
                if line.ended_by == wp_core::LineBreakKind::SoftReturn && line.end_token > line.start_token {
                    soft_ends.push((line.end_token, if i + 1 == page.lines.len() { "SRt-SPg" } else { "SRt" }));
                }
            }
        }
        soft_ends.sort_unstable();
        soft_ends.dedup_by_key(|e| e.0);

        let mut after_date = 0;
        let mut hidden = wp_core::refs::HiddenCodes::default();
        let mut style_codes = crate::reveal::StyleCodes::default();
        let mut after_chip = false;
        for idx in win_start..=tokens.len() {
            if let Some((anchor, _)) = sel_pair {
                if idx == anchor {
                    let iw = measure_text_px(&chip_style, "Select") + 9;
                    if config.reveal_wrap_lines && cx + iw + pad_x >= w && !cur_row.is_empty() {
                        push_row(&mut rows, &mut cur_row, &mut cx);
                    }
                    let x = cx + i32::from(!cur_row.is_empty() && !after_chip);
                    let item = RevealItem::Chip { label: "Select".into(), left_pointed: false, right_pointed: true };
                    cur_row.push(PlacedRevealItem { x, w: iw, token_index: None, item });
                    cx = x + iw + 1;
                    after_chip = true;
                }
            }
            if idx == cursor_tok {
                // A black frame around red. What follows, code or letter, stands right behind it.
                let cw = 7i32;
                if config.reveal_wrap_lines && cx + cw + 2 >= w && !cur_row.is_empty() {
                    push_row(&mut rows, &mut cur_row, &mut cx);
                }
                cursor_row_idx = rows.len();
                let x = cx + i32::from(!cur_row.is_empty() && !after_chip);
                cur_row.push(PlacedRevealItem { x, w: cw, token_index: None, item: RevealItem::Cursor });
                cx = x + cw;
                after_chip = true;
            }
            if idx >= tokens.len() {
                break;
            }
            let tok = &tokens[idx];
            // An automatic date is one code in WP, without its text.
            if idx < after_date {
                continue;
            }
            if let Some(end) = wp_core::dates::date_code_end(tokens, idx) {
                after_date = end + 1;
            }
            if hidden.hides(tok) {
                continue;
            }
            let shown = style_codes.next(tok);
            if matches!(shown, crate::reveal::Shown::Nothing) {
                continue;
            }
            if matches!(
                tok,
                Token::RawVariable(v)
                    if v.is_open_style_off()
                        || v.inline_number_off().is_some()
                        || v.is_table_col_def()
                        || v.is_table_def_off()
                        || v.note_off().is_some()
                        || v.is_endnote_placement_off()
                        || v.is_outline_item_off()
                        || v.is_counter_display_off()
                        || v.is_para_number_display_off()
                        // WP 8.1 shows a note reference as one code.
                        || matches!(v.open_style_system_number(), Some(0x10 | 0x11))
                        || matches!(
                            v.style_marker(),
                            Some((
                                StyleMarkerKind::CharBeginOff
                                    | StyleMarkerKind::CharEndOff
                                    | StyleMarkerKind::ParaBeginOn2
                                    | StyleMarkerKind::ParaBeginOff2
                                    | StyleMarkerKind::ParaEndOff
                                    | StyleMarkerKind::OpenOff,
                                _
                            ))
                        )
            ) {
                continue;
            }

            let style_chip = match tok {
                _ if matches!(shown, crate::reveal::Shown::StyleCodes) => Some(("Style".to_string(), false, false)),
                Token::RawVariable(v) => {
                    if let Some((StyleMarkerKind::CharBeginOn | StyleMarkerKind::ParaBeginOn1, _)) =
                        v.style_marker()
                    {
                        let lbl = doc
                            .reveal_label_for_token(tok)
                            .unwrap_or_else(|| "[Style]".to_string())
                            .trim_matches(|c| c == '[' || c == ']')
                            .to_string();
                        Some((lbl, false, true))
                    } else if let Some((StyleMarkerKind::CharEndOn | StyleMarkerKind::ParaEndOn, _)) =
                        v.style_marker()
                    {
                        let lbl = doc
                            .reveal_label_for_token(tok)
                            .unwrap_or_else(|| "[Style]".to_string())
                            .trim_matches(|c| c == '[' || c == ']')
                            .to_string();
                        Some((lbl, true, false))
                    } else if let Some((name, starts @ true, _) | (name, starts, true)) =
                        v.ref_reveal_name()
                    {
                        Some((name.to_string(), !starts, starts))
                    } else if v.sheet_link_begin().is_some() || v.is_sheet_link_end() {
                        Some(("Link".to_string(), v.is_sheet_link_end(), !v.is_sheet_link_end()))
                    } else if v.group == 0xD4 && matches!(v.subgroup, 0x44 | 0x45) {
                        Some(("Flt Cell".to_string(), v.subgroup == 0x45, v.subgroup == 0x44))
                    } else if let Some(MergeCode::On(_) | MergeCode::Off(_)) = v.merge_code() {
                        let label = v.merge_reveal_label().unwrap_or_default();
                        let off = matches!(v.merge_code(), Some(MergeCode::Off(_)));
                        Some((label, off, !off))
                    } else if v.bookmark_pid().is_some() {
                        doc.wpd_prefix()
                            .and_then(|p| p.bookmark_of(v))
                            .and_then(|bm| {
                                if bm.is_selected {
                                    Some((
                                        format!("Bookmark:{}", bm.name),
                                        bm.is_selected_end,
                                        !bm.is_selected_end,
                                    ))
                                } else {
                                    None
                                }
                            })
                    } else {
                        None
                    }
                }
                Token::RawFixed { code: code @ (0xFB | 0xFC), .. } => {
                    Some(("Highlight".to_string(), *code == 0xFC, *code == 0xFB))
                }
                _ => None,
            };

            let named = |label: String| {
                if idx == cursor_tok { label } else { crate::reveal::short_label(doc, tok, &label) }
            };
            let item = if let Some((label, left_pointed, right_pointed)) = style_chip {
                let label = named(label);
                let iw = measure_text_px(&chip_style, &label) + if left_pointed || right_pointed { 9 } else { 6 };
                (
                    iw,
                    RevealItem::Chip {
                        label,
                        left_pointed,
                        right_pointed,
                    },
                    false,
                )
            } else {
                match tok {
                    Token::Char(' ') => {
                        if config.reveal_show_spaces_as_diamonds {
                            let iw = 13;
                            (iw, RevealItem::SpaceDiamond, false)
                        } else {
                            let iw = Wpu(self.catalog.char_advance_wpu(&text_style, ' '))
                                .to_pixels(dpi)
                                .max(4);
                            (iw, RevealItem::Char(' '), false)
                        }
                    }
                    Token::HardSpace => {
                        let label = "HSpace".to_string();
                        let iw = measure_text_px(&chip_style, &label) + 6;
                        (
                            iw,
                            RevealItem::Chip {
                                label,
                                left_pointed: false,
                                right_pointed: false,
                            },
                            false,
                        )
                    }
                    Token::Char(ch) => {
                        let iw = Wpu(self.catalog.char_advance_wpu(&text_style, *ch))
                            .to_pixels(dpi)
                            .max(4);
                        (iw, RevealItem::Char(*ch), false)
                    }
                    Token::ExtendedChar { set, char_num } => {
                        if let Some(ch) = wp_core::wp_extended_char_to_unicode(*set, *char_num) {
                            let iw = Wpu(self.catalog.char_advance_wpu(&text_style, ch))
                                .to_pixels(dpi)
                                .max(4);
                            (iw, RevealItem::Char(ch), false)
                        } else {
                            let label = format!("WP:{set},{char_num}");
                            let iw = measure_text_px(&chip_style, &label) + 6;
                            (
                                iw,
                                RevealItem::Chip {
                                    label,
                                    left_pointed: false,
                                    right_pointed: false,
                                },
                                false,
                            )
                        }
                    }
                    Token::AttrOn(attr) => {
                        let label = short_reveal_attr_name(*attr).to_string();
                        let iw = measure_text_px(&chip_style, &label) + 9;
                        (
                            iw,
                            RevealItem::Chip {
                                label,
                                left_pointed: false,
                                right_pointed: true,
                            },
                            false,
                        )
                    }
                    Token::AttrOff(attr) => {
                        let label = short_reveal_attr_name(*attr).to_string();
                        let iw = measure_text_px(&chip_style, &label) + 9;
                        (
                            iw,
                            RevealItem::Chip {
                                label,
                                left_pointed: true,
                                right_pointed: false,
                            },
                            false,
                        )
                    }
                    other => {
                        let (label, breaks) = unpaired_reveal_label(doc, other);
                        let label = named(label);
                        let iw = measure_text_px(&chip_style, &label) + 6;
                        (
                            iw,
                            RevealItem::Chip {
                                label,
                                left_pointed: false,
                                right_pointed: false,
                            },
                            breaks,
                        )
                    }
                }
            };

            let (iw, rev_item, breaks_after) = item;
            if config.reveal_wrap_lines && cx + iw + pad_x >= w && !cur_row.is_empty() {
                push_row(&mut rows, &mut cur_row, &mut cx);
            }
            // Not a code of the document to go to.
            let token_index = (!matches!(shown, crate::reveal::Shown::StyleCodes)).then_some(idx);
            let mut place = |item: RevealItem, iw: i32, cx: &mut i32, cur_row: &mut Vec<PlacedRevealItem>| {
                let gap = i32::from(matches!(item, RevealItem::Chip { .. }));
                // Two codes share the free column between them.
                let x = if cur_row.is_empty() || after_chip { *cx } else { *cx + gap };
                after_chip = gap > 0;
                cur_row.push(PlacedRevealItem { x, w: iw, token_index, item });
                *cx = x + iw + gap;
            };
            let ends = soft_ends.binary_search_by_key(&(idx + 1), |e| e.0).ok().map(|i| soft_ends[i].1);
            // The space at the end of a line is the soft return.
            let space = matches!(tok, Token::Char(' ')) || is_soft_return(tok);
            if ends.is_none() || !space {
                let (rev_item, iw) = if is_soft_return(tok) && laid_out.contains(&idx) {
                    // A return stored where no line ends now.
                    (RevealItem::SpaceDiamond, 13)
                } else {
                    (rev_item, iw)
                };
                place(rev_item, iw, &mut cx, &mut cur_row);
            }
            if let Some(label) = ends {
                let iw = measure_text_px(&chip_style, label) + 6;
                let chip = RevealItem::Chip { label: label.to_string(), left_pointed: false, right_pointed: false };
                place(chip, iw, &mut cx, &mut cur_row);
            }
            let breaks_after = ends.is_some() || crate::reveal::ends_row(tok) || breaks_after && !(is_soft_return(tok) && laid_out.contains(&idx));
            if breaks_after {
                push_row(&mut rows, &mut cur_row, &mut cx);
            }
            if idx > cursor_tok && rows.len() > cursor_row_idx.max(visible_rows.saturating_sub(1)) {
                break;
            }
        }
        if !cur_row.is_empty() {
            rows.push(cur_row);
        }

        let first_row = if cursor_row_idx >= visible_rows {
            cursor_row_idx + 1 - visible_rows
        } else {
            0
        };

        // Without wrapping the rows go on beyond the window and the pane follows the caret.
        let caret_x = rows.get(cursor_row_idx).and_then(|r| r.iter().find(|p| matches!(p.item, RevealItem::Cursor)));
        let side = caret_x.map_or(0, |p| if p.x + p.w > w { p.x - w / 2 } else { 0 });
        if side > 0 {
            rows.iter_mut().flatten().for_each(|p| p.x -= side);
        }

        let mut hit_boxes = Vec::new();
        for (vrow, row_items) in rows.iter().skip(first_row).take(visible_rows).enumerate() {
            let ry = pane_top + 1 + (vrow as i32) * row_h;
            let text_baseline = ry + 14;
            let chip_baseline = ry + 14;

            for placed in row_items {
                if let Some(tok_idx) = placed.token_index {
                    hit_boxes.push(RevealHitBox {
                        x: placed.x,
                        y: ry,
                        w: placed.w,
                        h: row_h,
                        token_index: tok_idx,
                    });
                }
                match &placed.item {
                    RevealItem::Char(' ') => {}
                    RevealItem::Char(ch) => {
                        let drawn = self
                            .catalog
                            .with_cached_glyph(&text_style, dpi, RasterMode::Monochrome, *ch, |bmp| {
                                buf.blit_cached_glyph(
                                    placed.x + bmp.bitmap_left as i32,
                                    text_baseline - bmp.bitmap_top as i32,
                                    bmp,
                                    ink,
                                    Some(pane_clip),
                                );
                            })
                            .is_some();
                        if !drawn {
                            draw_missing_glyph_box(
                                buf,
                                placed.x,
                                ry + 14,
                                placed.w - 1,
                                9,
                                ink,
                                pane_clip,
                            );
                        }
                    }
                    RevealItem::SpaceDiamond => {
                        draw_space_diamond(buf, placed.x + 6, ry + 10, ink, pane_clip);
                    }
                    RevealItem::Chip {
                        label,
                        left_pointed,
                        right_pointed,
                    } => {
                        buf.draw_reveal_chip(
                            placed.x,
                            ry,
                            placed.w,
                            chip_h,
                            *left_pointed,
                            *right_pointed,
                            pane_clip,
                        );
                        let mut lx = placed.x + if *left_pointed { 5 } else { 2 };
                        for ch in label.chars() {
                            let adv_px = Wpu(self.catalog.char_advance_wpu(&chip_style, ch))
                                .to_pixels(dpi)
                                .max(1);
                            let drawn = self.catalog.with_cached_glyph(
                                &chip_style,
                                dpi,
                                RasterMode::Monochrome,
                                ch,
                                |bmp| {
                                    buf.blit_cached_glyph(
                                        lx + bmp.bitmap_left as i32,
                                        chip_baseline - bmp.bitmap_top as i32,
                                        bmp,
                                        chip_ink,
                                        Some(pane_clip),
                                    );
                                },
                            );
                            if drawn.is_none() && ch != ' ' {
                                draw_missing_glyph_box(
                                    buf,
                                    lx,
                                    chip_baseline,
                                    adv_px - 1,
                                    7,
                                    chip_ink,
                                    pane_clip,
                                );
                            }
                            lx += adv_px;
                        }
                    }
                    RevealItem::Cursor => {
                        buf.fill_rect_clipped(placed.x, ry + 3, 7, 15, chip_ink, pane_clip);
                        buf.fill_rect_clipped(placed.x + 1, ry + 4, 5, 13, cursor_red, pane_clip);
                    }
                }
            }
        }
        (divider_h, hit_boxes)
    }
}

/// `floor(wpu * num / den + 1/2)`: WPU to whole pixels, exact halves upwards.
fn wpu_to_px_half_up(wpu: i64, num: i128, den: i128) -> i32 {
    let den = den.max(1);
    let v = (2 * i128::from(wpu) * num + den).div_euclid(2 * den);
    v.clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32
}

/// Thickness of a table rule in pixels. The single rule of 12 WPU is 1 pixel down to 9 WPU per
/// pixel, 2 at 8, 7 and 6, then 3, 4 and 5 at 5, 4 and 3 WPU per pixel, as measured on WP 8.1
/// (note 29, section 6.5); other rules and scales are rounded.
fn table_rule_px(thickness_wpu: i32, scale: ScaleRatio, dpi: u32) -> i32 {
    let rounded = scale.wpu_to_px(thickness_wpu.max(12), dpi).max(1);
    // WPU per pixel, when it is a whole number.
    let (num, den) = (u64::from(dpi) * u64::from(scale.num), 1200 * u64::from(scale.den.max(1)));
    if thickness_wpu > 12 || num == 0 || den % num != 0 {
        return rounded;
    }
    match den / num {
        5 => 3,
        4 => 4,
        3 => 5,
        _ => rounded,
    }
}

/// The pixel rows of a line as WP 8.1 places them on the screen (note 29, section 6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LineRows {
    /// First row of the line.
    top: i32,
    /// Added to the rounded position of a baseline of the line to get its row.
    shift: i32,
    /// First row below the line; nothing of the line's text is drawn from here on.
    cut: i32,
}

/// The baseline stands below round(Y), with Y the top of the line, as `baseline.rs` says, and rows from
/// round(Y + H) on are cut, with H its height. In a cell everything counts from the row of the rule over the cell.
fn line_rows(
    catalog: &FontCatalog,
    line: &LayoutLine,
    standing: Standing,
    y_px: &impl Fn(i32) -> i32,
    len_px: &impl Fn(i32) -> i32,
) -> LineRows {
    let (ascents, spaced) = ascents(catalog, line).unzip();
    rows_of(&LineBox { ascents, spaced: spaced.flatten(), ..LineBox::of(line) }, standing, y_px, len_px)
}

/// Where a line stands among its neighbours, as far as the screen treats it otherwise for that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Standing {
    in_cell: bool,
    /// For the first line of a cell: the top of the cell.
    cell_top: Option<i32>,
    /// Nothing of this line shows below its last row: another line begins there, or it is neither in a cell nor in a box.
    covered: bool,
}

/// What the lines of a text stand on.
#[derive(Debug, Clone, Copy)]
struct Ground<'a> {
    /// Where the columns are counted from: the edge of the page, or that of a box.
    left_wpu: i32,
    /// Places of upright guide lines. Text that begins there leaves their pixel column free.
    guides: &'a [i32],
    /// The text of a graphics box.
    in_box: bool,
    /// Guide lines the text runs over at the right and below, in pixels (x, y, width, height), and their color:
    /// WP draws them again over the letters.
    over: (&'a [[i32; 4]], [u8; 4]),
}

/// Each line with its standing. `lines` are in their order in the document.
fn with_standing(lines: &[LayoutLine], in_box: bool) -> impl Iterator<Item = (&LayoutLine, Standing)> {
    let mut cell: Option<[i32; 4]> = None;
    lines.iter().enumerate().map(move |(i, line)| {
        let bottom = line.y_top_wpu.saturating_add(line.line_height_wpu);
        cell = match &line.cell {
            Some(place) => Some(place.rect(line)),
            None => cell.filter(|c| c[0] <= line.margin_left_wpu && line.margin_left_wpu < c[2] && bottom <= c[3]),
        };
        // Text outside of tables and boxes always ends with its line. In a cell, the lines of the cells after it cut it too.
        let covered = cell.is_none() && !in_box
            || lines[i + 1..]
                .iter()
                .take_while(|next| next.y_top_wpu < bottom + 12)
                .any(|next| next.y_top_wpu > line.y_top_wpu && (next.y_top_wpu - bottom).abs() < 12);
        (line, Standing { in_cell: cell.is_some(), cell_top: line.cell.as_ref().map(|c| c.rect(line)[1]), covered })
    })
}

/// What decides on the row of the baseline of `line` (`baseline.rs`): the ascents of its largest text, and whether
/// the line is higher or lower than single spacing makes it.
fn ascents(catalog: &FontCatalog, line: &LayoutLine) -> Option<([i32; 2], Option<bool>)> {
    let style = &line.glyphs.iter().max_by_key(|g| g.style.size_50pt)?.style;
    let [own, letters] = catalog.ascents(style);
    let ascent = line.baseline_y_wpu - line.y_top_wpu;
    // Bold and italic text of a printer's font moves the ascent a little, and so do several faces in a line, which
    // also make it a little higher. Then, and with several sizes, the line has an ascent of its own.
    let single = catalog.line_metrics_wpu(style);
    let more = line.line_height_wpu - single.line_height_wpu;
    // The layout has another ascent than the window for faces of one width.
    let is_near = [own, single.ascender_wpu].iter().any(|a| (ascent - a).abs() <= 2 + own / 50);
    let spaced = (is_near && !(-3..=own / 20).contains(&more)).then_some(more > 0);
    let is_simple = is_near && (more == 0 || spaced.is_some());
    Some(([if is_simple { own } else { ascent }, letters], spaced))
}

/// What `rows_of` needs of a line, in WPU.
#[derive(Debug, Clone, Copy)]
struct LineBox {
    y_top_wpu: i32,
    line_height_wpu: i32,
    baseline_y_wpu: i32,
    /// Ascents of the face of the layout and of the letters, if they differ from that of the line.
    ascents: Option<[i32; 2]>,
    /// For another spacing than single: whether it is wider.
    spaced: Option<bool>,
}

impl LineBox {
    fn of(line: &LayoutLine) -> LineBox {
        LineBox {
            y_top_wpu: line.y_top_wpu,
            line_height_wpu: line.line_height_wpu,
            baseline_y_wpu: line.baseline_y_wpu,
            ascents: None,
            spaced: None,
        }
    }
}

fn rows_of(line: &LineBox, standing: Standing, y_px: &impl Fn(i32) -> i32, len_px: &impl Fn(i32) -> i32) -> LineRows {
    let top = y_px(line.y_top_wpu);
    // Everything in a cell counts from the row of the line above the cell, other lines from their own first row.
    let (from, below) = match standing.cell_top {
        Some(cell) => (y_px(cell), line.y_top_wpu.saturating_sub(cell)),
        None => (top, 0),
    };
    let ascent = line.baseline_y_wpu.saturating_sub(line.y_top_wpu);
    let [own, letters] = line.ascents.unwrap_or([ascent; 2]);
    let row = match line.spaced {
        Some(is_wide) => top + crate::baseline::rows_spaced(own, is_wide, len_px),
        None => from + crate::baseline::rows(own, below.saturating_add(letters), len_px),
    };
    LineRows {
        top,
        shift: row - y_px(line.baseline_y_wpu),
        cut: y_px(line.y_top_wpu.saturating_add(line.line_height_wpu))
            + if standing.covered { 0 } else { len_px(wp_core::native_table::DEFAULT_ROW_MARGIN_BOTTOM) },
    }
}

/// Pixel column of every glyph of a line, relative to the left edge of the page (note 29,
/// section 6.3). In a run that starts at p0, a glyph at p stands at start + round(p - p0). A run
/// ends where the style changes; the next one starts at start + round(length of the run). After
/// a jump (a tab, an indent) and at the point of a decimal tab the position is rounded from the page edge again. `from_wpu`: where the
/// columns are counted from. `px` rounds lengths in the text, by whole pixels per inch; `edge` rounds places on the page, by whole WPU
/// per pixel. They differ where 1200 is no multiple of the latter, as at 130 %: 133 pixels per inch, but 9 WPU per pixel.
fn run_columns(glyphs: &[wp_core::layout::PositionedGlyph], from_wpu: i32, px: &impl Fn(i64) -> i32, edge: &impl Fn(i32) -> i32, out: &mut Vec<i32>) {
    moved_columns(glyphs, &[], from_wpu, px, edge, out);
}

/// [`run_columns`] of a line. The spaces of justified text are as wide as WP makes them at this zoom.
fn line_columns(line: &LayoutLine, from_wpu: i32, px: &impl Fn(i64) -> i32, edge: &impl Fn(i32) -> i32, out: &mut Vec<i32>) {
    let dpi = px(1200).max(1);
    let Some(spread) = line.spread.filter(|_| dpi != 100) else {
        return run_columns(&line.glyphs, from_wpu, px, edge, out);
    };
    let (here, laid_out) = (spread.before((2400 + dpi) / (2 * dpi)), spread.before(12));
    // The widened spaces are the last ones of the line.
    let skip = line.glyphs.iter().filter(|g| g.is_space).count().saturating_sub(spread.spaces());
    let mut seen = 0usize;
    let moved: Vec<i32> = line
        .glyphs
        .iter()
        .map(|g| {
            let before = seen.saturating_sub(skip);
            seen += usize::from(g.is_space);
            here(before) - laid_out(before)
        })
        .collect();
    moved_columns(&line.glyphs, &moved, from_wpu, px, edge, out);
}

fn moved_columns(glyphs: &[wp_core::layout::PositionedGlyph], moved: &[i32], from_wpu: i32, px: &impl Fn(i64) -> i32, edge: &impl Fn(i32) -> i32, out: &mut Vec<i32>) {
    out.clear();
    let mut start_px = 0i32;
    let mut start_wpu = 0i64;
    for (i, g) in glyphs.iter().enumerate() {
        let at = i64::from(g.x_wpu);
        let x = at + i64::from(moved.get(i).copied().unwrap_or(0));
        match i.checked_sub(1).map(|j| &glyphs[j]) {
            Some(prev) if g.run != RunStart::Point && i64::from(prev.x_wpu) + i64::from(prev.advance_wpu) == at => {
                // The letters of a code, like those of a merge command, are a run of their own.
                let of_a_code = |j: usize| glyphs[j].token_index == glyphs[j + 1].token_index;
                let code_ends = prev.token_index != g.token_index
                    && (i >= 2 && of_a_code(i - 2) || i + 1 < glyphs.len() && of_a_code(i));
                if code_ends || g.run == RunStart::Font || !same_run(prev, g) {
                    start_px = start_px.saturating_add(px(x - start_wpu));
                    start_wpu = x;
                }
            }
            _ => {
                start_px = edge(i32::try_from(x - i64::from(from_wpu)).unwrap_or(i32::MAX));
                start_wpu = x;
            }
        }
        out.push(start_px.saturating_add(px(x - start_wpu)));
    }
}

/// Pixel column of the position `x_wpu` in a line whose glyphs stand at `columns`: the column
/// of the glyph that starts there, or the end of the run that ends there. `None` when the
/// position is not at a glyph (an empty line, a place behind a tab).
fn column_at(glyphs: &[wp_core::layout::PositionedGlyph], columns: &[i32], px: &impl Fn(i64) -> i32, x_wpu: i32) -> Option<i32> {
    if let Some(i) = glyphs.iter().position(|g| g.x_wpu == x_wpu) {
        return columns.get(i).copied();
    }
    let i = glyphs.iter().rposition(|g| g.x_wpu.saturating_add(g.advance_wpu) == x_wpu)?;
    // The run the glyph stands in: back to where it starts.
    let mut first = i;
    while first > 0
        && glyphs[first].run == RunStart::GoesOn
        && same_run(&glyphs[first - 1], &glyphs[first])
        && glyphs[first - 1].x_wpu.saturating_add(glyphs[first - 1].advance_wpu) == glyphs[first].x_wpu
    {
        first -= 1;
    }
    Some(columns.get(first)?.saturating_add(px(i64::from(x_wpu) - i64::from(glyphs[first].x_wpu))))
}

/// The size at which WP 8.1's window draws a character that is not in its character set 0: 85 % of that of the
/// text, for the bitmap only, not for the space it takes (note 29, section 9.12).
fn drawn_style(style: &FontStyle, ch: char) -> std::borrow::Cow<'_, FontStyle> {
    use std::borrow::Cow;
    let style = crate::font::screen_style(style).map_or(Cow::Borrowed(style), Cow::Owned);
    // Those of WP's own symbol fonts keep the size (note 29, section 9.17).
    if ch.is_ascii() || crate::symbols::symbol(ch).is_some_and(|s| s.is_full) {
        return style;
    }
    Cow::Owned(FontStyle { size_50pt: style.size_50pt * 85 / 100, ..*style })
}

/// Whether two neighbouring glyphs are drawn in one run: same font and same attributes, and neither a
/// character of WP's sets 1 to 14 (`é`, the em dash) nor a box in the line, which stand in runs of their own.
fn same_run(a: &wp_core::layout::PositionedGlyph, b: &wp_core::layout::PositionedGlyph) -> bool {
    a.ch.is_ascii() && b.ch.is_ascii()
        && a.style == b.style
        && a.underline == b.underline
        && a.double_underline == b.double_underline
        && a.strikeout == b.strikeout
        && a.redline == b.redline
        && a.outline == b.outline
        && a.shadow == b.shadow
        && a.color_rgb == b.color_rgb
        && a.highlight_rgb == b.highlight_rgb
}

/// Rows from the baseline up to the strikeout, by pixels per em, whatever the text and wherever the line stands. Read
/// from WP 8.1's window in 85 sizes from 6 to 48 point for each of four faces (note 29, section 6.4); other faces with
/// serifs count as Roman-WP, others as Helve-WP, those of one width as Courier-WP.
fn strikeout_rows(style: &FontStyle, dpi: u32, fixed: bool) -> i32 {
    const SERIF: [(i32, i32); 17] = [
        (8, 3), (11, 4), (17, 5), (20, 6), (23, 7), (26, 8), (31, 9), (34, 10), (37, 11), (39, 12), (45, 13),
        (48, 14), (51, 15), (53, 16), (59, 17), (62, 18), (65, 19),
    ];
    const ARRUS: [(i32, i32); 18] = [
        (8, 3), (10, 4), (16, 5), (18, 6), (21, 7), (24, 8), (29, 9), (32, 10), (34, 11), (37, 12), (42, 13),
        (45, 14), (48, 15), (50, 16), (56, 17), (58, 18), (61, 19), (64, 20),
    ];
    const SANS: [(i32, i32); 17] = [
        (8, 3), (11, 4), (16, 5), (19, 6), (22, 7), (24, 8), (30, 9), (32, 10), (35, 11), (38, 12), (43, 13),
        (46, 14), (50, 15), (53, 16), (58, 17), (61, 18), (64, 19),
    ];
    const FIXED: [(i32, i32); 19] = [
        (8, 2), (9, 3), (12, 4), (19, 5), (22, 6), (25, 7), (28, 8), (34, 9), (37, 10), (41, 11), (44, 12),
        (50, 13), (54, 14), (57, 15), (60, 16), (66, 17), (72, 18), (77, 20), (83, 21),
    ];
    let em = i32::try_from((u64::from(style.size_50pt) * u64::from(dpi) + 600) / 3600).unwrap_or(i32::MAX);
    let sans = wp_core::base14_font_name(style).starts_with("Helvetica");
    let arrus = style.family.starts_with("Bitstream Arrus");
    // Beyond the sizes measured: the difference of two rounded parts of the size, which gives all but 2 to 9 of the 85.
    let (table, [upper, more, lower]): (&[(i32, i32)], [i64; 3]) = if fixed {
        (&FIXED, [3435, 5000, 885])
    } else if sans {
        (&SANS, [3590, 3000, 740])
    } else if arrus {
        (&ARRUS, [3760, 3000, 765])
    } else {
        (&SERIF, [3590, 0, 720])
    };
    match table.iter().rev().find(|&&(from, _)| from <= em) {
        Some(&(from, rows)) if em - from < 6 => rows,
        _ => {
            let em = i64::from(em);
            i32::try_from((upper * em + more) / 10_000 - lower * em / 10_000).unwrap_or(i32::MAX / 4).max(2)
        }
    }
}

/// Outline a hollow box standing on `baseline` for a character no available font can draw.
fn draw_missing_glyph_box(
    buf: &mut PixelBuffer,
    x: i32,
    baseline: i32,
    w: i32,
    h: i32,
    rgba: [u8; 4],
    clip: [i32; 4],
) {
    // Below 3 px a 1 px outline would have no hole left.
    let (w, h) = (w.max(3), h.max(3));
    let y = baseline - h;
    buf.fill_rect_clipped(x, y, w, 1, rgba, clip);
    buf.fill_rect_clipped(x, baseline - 1, w, 1, rgba, clip);
    buf.fill_rect_clipped(x, y, 1, h, rgba, clip);
    buf.fill_rect_clipped(x + w - 1, y, 1, h, rgba, clip);
}

fn static_config_eq(a: &RenderConfig, b: &RenderConfig) -> bool {
    a.dpi == b.dpi
        && a.width_px == b.width_px
        && a.height_px == b.height_px
        && a.show_reveal_codes == b.show_reveal_codes
        && a.reveal_codes_ratio_bps == b.reveal_codes_ratio_bps
        && a.view_mode == b.view_mode
        && a.raster_mode == b.raster_mode
        && a.show_margin_guides == b.show_margin_guides
        && a.scroll_x_px == b.scroll_x_px
        && a.scroll_y_px == b.scroll_y_px
        && a.page_origin_x_px == b.page_origin_x_px
        && a.page_origin_y_px == b.page_origin_y_px
        && a.page_index == b.page_index
        && a.enable_kerning == b.enable_kerning
        && a.show_table_gridlines == b.show_table_gridlines
        && a.guides == b.guides
        && a.reveal_wrap_lines == b.reveal_wrap_lines
        && a.reveal_show_spaces_as_diamonds == b.reveal_show_spaces_as_diamonds
        && a.doc_bg_rgb == b.doc_bg_rgb
        && a.doc_fg_rgb == b.doc_fg_rgb
        && a.reveal_bg_rgb == b.reveal_bg_rgb
        && a.reveal_fg_rgb == b.reveal_fg_rgb
        && a.margin_guide_rgb == b.margin_guide_rgb
        && a.size_ratios == b.size_ratios
        && a.zoom_percent == b.zoom_percent
        && a.show_comments == b.show_comments
        && a.show_link_icons == b.show_link_icons
        && a.show_spell_as_you_go == b.show_spell_as_you_go
        && a.show_grammar_as_you_go == b.show_grammar_as_you_go
        && a.show_symbols == b.show_symbols
        && a.show_graphics == b.show_graphics
        && a.table_gridlines == b.table_gridlines
        && a.show_highlight == b.show_highlight
}

/// The marks of View > Show ¶ for the body lines of one page (`crate::show_symbols`).
#[allow(clippy::too_many_arguments)]
fn draw_show_symbols(
    buf: &mut PixelBuffer,
    catalog: &FontCatalog,
    lines: &[LayoutLine],
    marks: &[(usize, crate::show_symbols::Symbol)],
    sheet_x: i32,
    sheet_y: i32,
    content_y_offset_wpu: i32,
    scale: ScaleRatio,
    dpi: u32,
    ink: [u8; 4],
    doc_clip: [i32; 4],
    guide_cols: &[i32],
) {
    use crate::show_symbols::{draw_symbol, place_marks, Symbol};
    let text_dpi = i128::from(scale.text_dpi(dpi));
    let px = |wpu: i64| -> i32 { wpu_to_px_half_up(wpu, text_dpi, 1200) };
    let mut columns: Vec<i32> = Vec::new();
    let mut columns_of = usize::MAX;
    let y_px = |wpu: i32| -> i32 { sheet_y + scale.wpu_to_px(wpu - content_y_offset_wpu, dpi) };
    let len_px = |wpu: i32| -> i32 { scale.wpu_to_px(wpu, dpi) };
    // The marks move with the letters of their line.
    let shifts: Vec<i32> = with_standing(lines, false)
        .map(|(line, standing)| {
            let near = y_px(line.y_top_wpu) < doc_clip[3] && y_px(line.y_top_wpu + line.line_height_wpu) > doc_clip[1] - 40;
            if near { line_rows(catalog, line, standing, &y_px, &len_px).shift } else { 0 }
        })
        .collect();
    for m in place_marks(lines, marks) {
        // The lowest row of letters on the baseline is the one above the baseline row.
        let base_row = y_px(m.baseline_wpu) + shifts[m.line] - 1;
        if base_row + 2 < doc_clip[1] || base_row - 10 > doc_clip[3] {
            continue;
        }
        let x = match m.glyph {
            Some(gi) => {
                if columns_of != m.line {
                    line_columns(&lines[m.line], 0, &px, &len_px, &mut columns);
                    columns_of = m.line;
                }
                // A space: the square stands in the middle of the space's width.
                let g = &lines[m.line].glyphs[gi];
                let next = match lines[m.line].glyphs.get(gi + 1) {
                    Some(n) if n.x_wpu == g.x_wpu.saturating_add(g.advance_wpu) => columns[gi + 1],
                    _ => columns[gi].saturating_add(px(i64::from(g.advance_wpu))),
                };
                columns[gi] + (next - columns[gi] - 3).div_euclid(2)
            }
            None => px(i64::from(m.x_wpu)),
        };
        debug_assert!(m.glyph.is_some() == (m.symbol == Symbol::Space));
        draw_symbol(buf, m.symbol, sheet_x.saturating_add(x).saturating_add(m.symbol.dx()), base_row, ink, doc_clip, guide_cols);
    }
}

/// Pure-integer 2-px amplitude wavy red underline (`#DC1414`) for Spell-As-You-Go flagged spans.
#[allow(clippy::too_many_arguments)]
fn draw_spell_squiggles(
    buf: &mut PixelBuffer,
    catalog: &FontCatalog,
    lines: &[LayoutLine],
    spans: &[(usize, usize)],
    sheet_x: i32,
    sheet_y: i32,
    content_y_offset_wpu: i32,
    scale: ScaleRatio,
    dpi: u32,
    doc_clip: [i32; 4],
    color: [u8; 4],
) {
    let wpu_to_screen_y = |wpu: i32| -> i32 {
        sheet_y + scale.wpu_to_px(wpu - content_y_offset_wpu, dpi)
    };
    let len_px = |wpu: i32| -> i32 { scale.wpu_to_px(wpu, dpi) };
    // The marks stand under the letters: same columns and same rows (note 29, section 6).
    let text_dpi = i128::from(scale.text_dpi(dpi));
    let px = |wpu: i64| -> i32 { wpu_to_px_half_up(wpu, text_dpi, 1200) };
    let mut columns: Vec<i32> = Vec::new();
    for (line, standing) in with_standing(lines, false) {
        let line_h_px = len_px(line.line_height_wpu);
        let (pad, near) = (25.max(line_h_px + 1), wpu_to_screen_y(line.y_top_wpu));
        if near + line_h_px + pad < doc_clip[1] || near - pad > doc_clip[3] {
            continue;
        }
        let rows = line_rows(catalog, line, standing, &wpu_to_screen_y, &len_px);
        line_columns(line, 0, &px, &len_px, &mut columns);
        for (gi, g) in line.glyphs.iter().enumerate() {
            if g.is_space {
                continue;
            }
            if !spans.iter().any(|&(lo, hi)| g.token_index >= lo && g.token_index < hi) {
                continue;
            }
            let gx = sheet_x.saturating_add(columns[gi]);
            let next_gx = match line.glyphs.get(gi + 1) {
                Some(n) if n.x_wpu == g.x_wpu.saturating_add(g.advance_wpu) => sheet_x.saturating_add(columns[gi + 1]),
                _ => gx.saturating_add(px(i64::from(g.advance_wpu))),
            };
            let base_y = wpu_to_screen_y(g.baseline_y_wpu) + rows.shift + 2;
            for px in gx..next_gx.max(gx + 1) {
                let dy = match px.rem_euclid(4) {
                    0 => 0,
                    1 | 3 => 1,
                    _ => 2,
                };
                buf.fill_rect_clipped(px, base_y + dy, 1, 1, color, doc_clip);
            }
        }
    }
}

fn compute_page_geometry(
    doc_layout: &DocumentLayout,
    config: &RenderConfig,
    split_y: u32,
) -> (Vec<PageScreenRect>, PageScreenRect, ScaleRatio, usize, i32, i32) {
    let page_count = doc_layout.pages.len();
    let target_idx = config
        .page_index
        .or_else(|| {
            if matches!(config.view_mode, ViewMode::FitPage | ViewMode::TwoPage) {
                doc_layout.cursor.map(|c| c.page_index)
            } else {
                None
            }
        })
        .unwrap_or(0)
        .min(page_count.saturating_sub(1));

    let zoom_scale = if (config.view_mode == ViewMode::PageDirect || config.view_mode.is_continuous())
        && config.zoom_percent != 100
    {
        ScaleRatio::from_percent(config.zoom_percent)
    } else {
        ScaleRatio::ONE
    };

    let mut total_content_w_px = 0i32;
    let mut total_content_h_px = 0i32;
    let tops = crate::sheet::page_tops_px(&doc_layout.pages, config.dpi, zoom_scale);
    let mut stack_y: Vec<i32> = Vec::with_capacity(page_count);
    for (i, p) in doc_layout.pages.iter().enumerate() {
        if i > 0 {
            if same_sheet(&doc_layout.pages[i - 1], p) {
                stack_y.push(stack_y[i - 1]);
                continue;
            }
        }
        total_content_h_px = tops[i];
        stack_y.push(total_content_h_px);
        let (sheet_w_wpu, sheet_h_wpu) = sheet_size_wpu(p);
        let pw_raw = Wpu(sheet_w_wpu).to_pixels(config.dpi).max(1);
        let ph_raw = Wpu(sheet_h_wpu).to_pixels(config.dpi).max(1);
        let (pw, ph) = if zoom_scale.is_one() {
            (pw_raw, ph_raw)
        } else {
            (
                zoom_scale.scale_i32(pw_raw).max(1),
                zoom_scale.scale_i32(ph_raw).max(1),
            )
        };
        total_content_w_px = total_content_w_px.max(pw);
        total_content_h_px += ph;
    }

    let (page_rects, primary_rect, scale, primary_idx) = match config.view_mode {
        ViewMode::PageDirect => {
            let target_origin_offset = config
                .page_index
                .map(|idx| stack_y[idx.min(page_count.saturating_sub(1))])
                .unwrap_or(0);
            let mut rects = Vec::with_capacity(page_count);
            for (i, p) in doc_layout.pages.iter().enumerate() {
                let pw_raw = Wpu(p.page_width_wpu).to_pixels(config.dpi).max(1);
                let ph_raw = Wpu(p.page_height_wpu).to_pixels(config.dpi).max(1);
                let (pw, ph) = if zoom_scale.is_one() {
                    (pw_raw, ph_raw)
                } else {
                    (
                        zoom_scale.scale_i32(pw_raw).max(1),
                        zoom_scale.scale_i32(ph_raw).max(1),
                    )
                };
                let paper_w = zoom_scale
                    .scale_i32(Wpu(sheet_size_wpu(p).0).to_pixels(config.dpi).max(1))
                    .max(1);
                let (dx, dy) = page_offset_px(p, config.dpi, zoom_scale);
                // A page that is narrower than the window stands at its left edge, as in WP's (75 %).
                let default_x = (((config.width_px as i32) - paper_w) / 2).min(0);
                let sx = config.page_origin_x_px.unwrap_or(default_x) - config.scroll_x_px + dx;
                let sy = config.page_origin_y_px.unwrap_or(0) - config.scroll_y_px
                    + stack_y[i]
                    + dy
                    - target_origin_offset;
                rects.push(PageScreenRect {
                    page_index: i,
                    x: sx,
                    y: sy,
                    w: pw,
                    h: ph,
                    content_y_offset_wpu: 0,
                });
            }
            let p_idx = config.page_index.unwrap_or(0).min(page_count - 1);
            let primary = rects[p_idx];
            (rects, primary, zoom_scale, p_idx)
        }
        ViewMode::Draft | ViewMode::WebPage => {
            let mut draft_w_px = 0i32;
            let mut draft_h_px = 0i32;
            let mut draft_stack_y: Vec<i32> = Vec::with_capacity(page_count);
            let mut draft_strips: Vec<(i32, i32, i32)> = Vec::with_capacity(page_count);
            for (i, p) in doc_layout.pages.iter().enumerate() {
                if i > 0 {
                    draft_h_px += config.view_mode.break_gap_px();
                }
                draft_stack_y.push(draft_h_px);
                let (mut y_start_wpu, y_end_wpu) = p.draft_bounds_wpu();
                if i == 0 && config.view_mode == ViewMode::WebPage {
                    y_start_wpu = 0;
                }
                let pw_raw = Wpu(p.page_width_wpu).to_pixels(config.dpi).max(1);
                let sh_raw = Wpu(y_end_wpu - y_start_wpu).to_pixels(config.dpi).max(24);
                let (pw, sh) = if zoom_scale.is_one() {
                    (pw_raw, sh_raw)
                } else {
                    (
                        zoom_scale.scale_i32(pw_raw).max(1),
                        zoom_scale.scale_i32(sh_raw).max(24),
                    )
                };
                draft_w_px = draft_w_px.max(pw);
                draft_h_px += sh;
                draft_strips.push((y_start_wpu, pw, sh));
            }
            total_content_w_px = draft_w_px;
            total_content_h_px = draft_h_px;
            let target_origin_offset = config
                .page_index
                .map(|idx| draft_stack_y[idx.min(page_count.saturating_sub(1))])
                .unwrap_or(0);
            let mut rects = Vec::with_capacity(page_count);
            for (i, &(y_start_wpu, pw, sh)) in draft_strips.iter().enumerate() {
                let default_x = (((config.width_px as i32) - pw) / 2).min(0);
                let sx = config.page_origin_x_px.unwrap_or(default_x) - config.scroll_x_px;
                let sy = config.page_origin_y_px.unwrap_or(0) - config.scroll_y_px
                    + draft_stack_y[i]
                    - target_origin_offset;
                rects.push(PageScreenRect {
                    page_index: i,
                    x: sx,
                    y: sy,
                    w: pw,
                    h: sh,
                    content_y_offset_wpu: y_start_wpu,
                });
            }
            let p_idx = config.page_index.unwrap_or(0).min(page_count - 1);
            let primary = rects[p_idx];
            (rects, primary, zoom_scale, p_idx)
        }
        ViewMode::FitPage => {
            let p = &doc_layout.pages[target_idx];
            let page_w_raw = Wpu(p.page_width_wpu).to_pixels(config.dpi).max(1) as u32;
            let page_h_raw = Wpu(p.page_height_wpu).to_pixels(config.dpi).max(1) as u32;
            let pad = 12u32;
            let avail_w = config.width_px.saturating_sub(pad * 2).max(1);
            let avail_h = split_y.saturating_sub(pad * 2).max(1);
            let sc = ScaleRatio::fit(avail_w, avail_h, page_w_raw, page_h_raw);
            let sw = sc.scale_u32(page_w_raw).max(1) as i32;
            let sh = sc.scale_u32(page_h_raw).max(1) as i32;
            let sx = ((config.width_px as i32) - sw) / 2;
            let sy = pad as i32;
            let rect = PageScreenRect {
                page_index: target_idx,
                x: sx,
                y: sy,
                w: sw,
                h: sh,
                content_y_offset_wpu: 0,
            };
            (vec![rect], rect, sc, target_idx)
        }
        ViewMode::TwoPage => {
            let left_idx = (target_idx & !1).min(page_count.saturating_sub(1));
            let right_idx = (left_idx + 1 < page_count).then_some(left_idx + 1);
            let pad = 12u32;
            let gutter = 12u32;
            let avail_h = split_y.saturating_sub(pad * 2).max(1);
            let pl = &doc_layout.pages[left_idx];
            let pw_l = Wpu(pl.page_width_wpu).to_pixels(config.dpi).max(1) as u32;
            let ph_l = Wpu(pl.page_height_wpu).to_pixels(config.dpi).max(1) as u32;
            if let Some(r_idx) = right_idx {
                let pr = &doc_layout.pages[r_idx];
                let pw_r = Wpu(pr.page_width_wpu).to_pixels(config.dpi).max(1) as u32;
                let ph_r = Wpu(pr.page_height_wpu).to_pixels(config.dpi).max(1) as u32;
                let avail_w = config.width_px.saturating_sub(pad * 2 + gutter).max(1);
                let sc = ScaleRatio::fit(avail_w, avail_h, pw_l.saturating_add(pw_r), ph_l.max(ph_r));
                let sw_l = sc.scale_u32(pw_l).max(1) as i32;
                let sh_l = sc.scale_u32(ph_l).max(1) as i32;
                let sw_r = sc.scale_u32(pw_r).max(1) as i32;
                let sh_r = sc.scale_u32(ph_r).max(1) as i32;
                let total_w = sw_l + gutter as i32 + sw_r;
                let sx_l = ((config.width_px as i32) - total_w) / 2;
                let sy = pad as i32;
                let rl = PageScreenRect {
                    page_index: left_idx,
                    x: sx_l,
                    y: sy,
                    w: sw_l,
                    h: sh_l,
                    content_y_offset_wpu: 0,
                };
                let rr = PageScreenRect {
                    page_index: r_idx,
                    x: sx_l + sw_l + gutter as i32,
                    y: sy,
                    w: sw_r,
                    h: sh_r,
                    content_y_offset_wpu: 0,
                };
                let primary = if target_idx == r_idx { rr } else { rl };
                (vec![rl, rr], primary, sc, primary.page_index)
            } else {
                let avail_w = if page_count > 1 {
                    config.width_px.saturating_sub(pad * 2 + gutter).max(1)
                } else {
                    config.width_px.saturating_sub(pad * 2).max(1)
                };
                let fit_w = if page_count > 1 {
                    pw_l.saturating_mul(2)
                } else {
                    pw_l
                };
                let sc = ScaleRatio::fit(avail_w, avail_h, fit_w, ph_l);
                let sw = sc.scale_u32(pw_l).max(1) as i32;
                let sh = sc.scale_u32(ph_l).max(1) as i32;
                let sx = if page_count > 1 {
                    let total_w = sw.saturating_mul(2) + gutter as i32;
                    ((config.width_px as i32) - total_w) / 2
                } else {
                    ((config.width_px as i32) - sw) / 2
                };
                let rect = PageScreenRect {
                    page_index: left_idx,
                    x: sx,
                    y: pad as i32,
                    w: sw,
                    h: sh,
                    content_y_offset_wpu: 0,
                };
                (vec![rect], rect, sc, left_idx)
            }
        }
    };
    (
        page_rects,
        primary_rect,
        scale,
        primary_idx,
        total_content_w_px,
        total_content_h_px,
    )
}

/// Compare what is painted: an edit changes the token numbers of everything after it.
fn same_but_for_token<T: Clone + PartialEq>(
    a: &[T],
    b: &[T],
    token: fn(&mut T) -> &mut usize,
) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x == y || {
                let (mut x, mut y) = (x.clone(), y.clone());
                *token(&mut x) = 0;
                *token(&mut y) = 0;
                x == y
            }
        })
}

#[allow(clippy::too_many_arguments)]
fn page_diff_vertical_band(
    old_p: &PageLayout,
    new_p: &PageLayout,
    rect: &PageScreenRect,
    gap_after: i32,
    selection_changed: bool,
    [old_spell, new_spell]: [&[(usize, usize)]; 2],
    [old_marks, new_marks]: [&[(usize, crate::show_symbols::Symbol)]; 2],
    dpi: u32,
    scale: ScaleRatio,
    split_y: i32,
) -> Option<(i32, i32)> {
    let page_span = || {
        let y0 = (rect.y - 2).max(0);
        let y1 = (rect.y + rect.h + gap_after + 2).min(split_y);
        if y1 > y0 {
            Some((y0, y1))
        } else {
            None
        }
    };
    if selection_changed
        || old_p.ended_by_hard_page != new_p.ended_by_hard_page
        || old_p.page_width_wpu != new_p.page_width_wpu
        || old_p.page_height_wpu != new_p.page_height_wpu
        || old_p.margin_left_wpu != new_p.margin_left_wpu
        || old_p.binding_wpu != new_p.binding_wpu
        || old_p.margin_steps != new_p.margin_steps
        || old_p.margin_right_wpu != new_p.margin_right_wpu
        || old_p.margin_top_wpu != new_p.margin_top_wpu
        || old_p.margin_bottom_wpu != new_p.margin_bottom_wpu
        || old_p.body_top_wpu != new_p.body_top_wpu
        || old_p.body_bottom_wpu != new_p.body_bottom_wpu
        || old_p.header_separator_y_wpu != new_p.header_separator_y_wpu
        || old_p.footer_separator_y_wpu != new_p.footer_separator_y_wpu
        || old_p.header_lines != new_p.header_lines
        || old_p.footer_lines != new_p.footer_lines
        || old_p.other_lines != new_p.other_lines
        || old_p.page_number_line != new_p.page_number_line
        || old_p.table_fills != new_p.table_fills
        || old_p.table_rules != new_p.table_rules
        || old_p.watermark_lines != new_p.watermark_lines
        || old_p.footnote_lines != new_p.footnote_lines
        || old_p.line_numbers != new_p.line_numbers
        || old_p.footnote_rules != new_p.footnote_rules
        || old_p.endnote_lines != new_p.endnote_lines
        || !same_but_for_token(&old_p.comments, &new_p.comments, |c| &mut c.token_index)
        || old_p.hyperlinks != new_p.hyperlinks
        || !same_but_for_token(&old_p.graphics_boxes, &new_p.graphics_boxes, |b| {
            &mut b.token_index
        })
    {
        return page_span();
    }
    // Token numbers after an edit change on every line; only what is painted matters here.
    let marked = |spans: &[(usize, usize)], g: &wp_core::PositionedGlyph| {
        spans
            .iter()
            .any(|&(lo, hi)| (lo..hi).contains(&g.token_index))
    };
    // The marks of Show ¶ stand for codes, which a line can gain or lose with its glyphs unchanged.
    let placed = |lines: &[LayoutLine], marks: &[(usize, crate::show_symbols::Symbol)]| {
        if marks.is_empty() {
            Vec::new()
        } else {
            crate::show_symbols::place_marks(lines, marks)
        }
    };
    let (old_placed, new_placed) = (placed(&old_p.lines, old_marks), placed(&new_p.lines, new_marks));
    let marks_of = |all: &[crate::show_symbols::PlacedMark], line: usize| {
        let lo = all.partition_point(|m| m.line < line);
        let hi = all.partition_point(|m| m.line <= line);
        (lo, hi)
    };
    let same_marks = |line: usize| {
        let (a, b) = (marks_of(&old_placed, line), marks_of(&new_placed, line));
        old_placed[a.0..a.1] == new_placed[b.0..b.1]
    };
    let same = |a: &LayoutLine, b: &LayoutLine| {
        a.y_top_wpu == b.y_top_wpu
            && a.line_height_wpu == b.line_height_wpu
            && a.glyphs.len() == b.glyphs.len()
            && a.glyphs.iter().zip(&b.glyphs).all(|(x, y)| {
                wp_core::PositionedGlyph {
                    token_index: y.token_index,
                    ..x.clone()
                } == *y
                    && marked(old_spell, x) == marked(new_spell, y)
            })
    };

    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    let mut max_lh = 0i32;
    let common = old_p.lines.len().min(new_p.lines.len());
    let mut record = |line: &LayoutLine| {
        let ly0 = rect.y
            + scale.wpu_to_px(line.y_top_wpu - rect.content_y_offset_wpu, dpi);
        let lh = scale.wpu_to_px(line.line_height_wpu, dpi);
        min_y = min_y.min(ly0);
        max_y = max_y.max(ly0 + lh);
        max_lh = max_lh.max(lh);
    };
    for i in 0..common {
        if !same(&old_p.lines[i], &new_p.lines[i]) || !same_marks(i) {
            record(&old_p.lines[i]);
            record(&new_p.lines[i]);
        }
    }
    for line in &old_p.lines[common..] {
        record(line);
    }
    for line in &new_p.lines[common..] {
        record(line);
    }
    if min_y > max_y {
        return None;
    }
    let pad = 24.max(max_lh);
    let y0 = (min_y - pad).max(0);
    let y1 = (max_y + pad).min(split_y);
    if y1 > y0 {
        Some((y0, y1))
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn build_caret_overlay(
    buf: &mut PixelBuffer,
    doc_layout: &DocumentLayout,
    page_rects: &[PageScreenRect],
    config: &RenderConfig,
    split_y: u32,
    scale: ScaleRatio,
    color: [u8; 4],
    visible: bool,
) -> Option<CaretOverlay> {
    let dc = doc_layout.cursor?;
    let page_rect = page_rects.iter().find(|r| r.page_index == dc.page_index)?;
    let cur = dc.cursor;
    // The caret stands at the column of the letter behind it (note 29, section 6.3).
    let text_dpi = i128::from(scale.text_dpi(config.dpi));
    let px = |wpu: i64| -> i32 { wpu_to_px_half_up(wpu, text_dpi, 1200) };
    let in_line = doc_layout
        .pages
        .iter()
        .find(|p| p.page_index == dc.page_index)
        .and_then(|p| p.lines.iter().find(|l| l.line_index == cur.line_index && l.y_top_wpu == cur.y_top_wpu))
        .and_then(|line| {
            let mut columns = Vec::new();
            line_columns(line, 0, &px, &|v| scale.wpu_to_px(v, config.dpi), &mut columns);
            column_at(&line.glyphs, &columns, &px, cur.x_wpu)
        });
    let cx = page_rect.x + in_line.unwrap_or_else(|| scale.wpu_to_px(cur.x_wpu, config.dpi));
    let cy = page_rect.y
        + scale.wpu_to_px(cur.y_top_wpu - page_rect.content_y_offset_wpu, config.dpi);
    // The rows of the line and one more: 20 at 12 point, as in WP (14 carets, 8 to 36 point, 100 and 150 %).
    let ch = (scale.wpu_to_px(cur.line_height_wpu, config.dpi) + 1).max(8);
    let rect = DirtyRect {
        x: cx,
        y: cy,
        w: 1,
        h: ch,
    }
    .clamp_to(config.width_px, split_y);
    if rect.is_empty() {
        return None;
    }
    let mut saved_rgba = Vec::new();
    buf.save_rect_rgba(rect.x, rect.y, rect.w, rect.h, &mut saved_rgba);
    if visible {
        buf.fill_rect_clipped(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            color,
            [0, 0, config.width_px as i32, split_y as i32],
        );
    }
    Some(CaretOverlay {
        rect,
        saved_rgba,
        visible,
        color,
    })
}

fn is_reveal_hard_break(tok: &Token) -> bool {
    match tok {
        Token::HardReturn | Token::SoftReturn | Token::HardPage | Token::RawSingleByte(0x86) => {
            true
        }
        Token::RawVariable(v) => {
            v.is_hard_page()
                || v.is_hard_eol_soft_page()
                || v.is_hard_eol()
                || v.is_soft_eol_soft_page()
                || v.is_soft_eol()
        }
        _ => false,
    }
}

fn is_soft_return(tok: &Token) -> bool {
    matches!(tok, Token::SoftReturn) || matches!(tok, Token::RawVariable(v) if v.is_soft_eol() || v.is_soft_eol_soft_page())
}

/// Draw WP 8.1's 11x11 hollow black diamond representing a space (`0x80`).
fn draw_space_diamond(buf: &mut PixelBuffer, cx: i32, cy: i32, rgba: [u8; 4], clip: [i32; 4]) {
    let r = 5i32;
    for d in -r..=r {
        let span = r - d.abs();
        let py = cy + d;
        buf.fill_rect_clipped(cx - span, py, 1, 1, rgba, clip);
        if span > 0 {
            buf.fill_rect_clipped(cx + span, py, 1, 1, rgba, clip);
        }
    }
}

fn short_reveal_attr_name(attr: Attribute) -> &'static str {
    match attr {
        Attribute::ExtraLarge => "Ex Large",
        Attribute::VeryLarge => "V Large",
        Attribute::Large => "Large",
        Attribute::SmallPrint => "Small",
        Attribute::FinePrint => "Fine",
        Attribute::Superscript => "Suprscpt",
        Attribute::Subscript => "Subscpt",
        Attribute::Outline => "Outln",
        Attribute::Italic => "Italc",
        Attribute::Shadow => "Shadw",
        Attribute::Redline => "Redln",
        Attribute::DoubleUnderline => "Dbl Und",
        Attribute::Bold => "Bold",
        Attribute::Strikeout => "StkOut",
        Attribute::Underline => "Und",
        Attribute::SmallCaps => "Sm Cap",
        Attribute::Blink => "Blink",
        Attribute::ReverseVideo => "Rev Vid",
    }
}

fn unpaired_reveal_label(doc: &Document, tok: &Token) -> (String, bool) {
    if let Some(resolved) = doc.reveal_label_for_token(tok) {
        if !resolved.is_empty() {
            return (resolved.trim_matches(|c| c == '[' || c == ']').to_string(), false);
        }
    }
    match &*tok.typed() {
        Token::HardReturn => ("HRt".to_string(), true),
        Token::SoftReturn => ("SRt".to_string(), true),
        Token::HardPage => ("HPg".to_string(), true),
        Token::Tab => ("Left Tab".to_string(), false),
        Token::MarginLeft(w) => (format!("Lft Mar:{w}"), false),
        Token::MarginRight(w) => (format!("Rgt Mar:{w}"), false),
        Token::MarginTop(w) => (format!("Top Mar:{w}"), false),
        Token::MarginBottom(w) => (format!("Bot Mar:{w}"), false),
        Token::ExtendedChar { set, char_num } => {
            if let Some(ch) = wp_core::wp_extended_char_to_unicode(*set, *char_num) {
                (ch.to_string(), false)
            } else {
                (format!("WP:{set},{char_num}"), false)
            }
        }
        Token::RawSingleByte(0x82) => ("- Soft Hyphen".to_string(), false),
        Token::RawSingleByte(0x84) => ("- Hyphen".to_string(), false),
        Token::RawSingleByte(0x86) => ("Hyph SRt".to_string(), true),
        Token::RawSingleByte(0x90) => ("Cancel Hyph".to_string(), false),
        Token::RawVariable(v) => {
            if v.is_open_style_on() {
                ("Open Style: InitialStyle".to_string(), false)
            } else if v.is_hard_page() {
                ("HPg".to_string(), true)
            } else if v.is_hard_eol_soft_page() {
                ("HRt-SPg".to_string(), true)
            } else if v.is_hard_eol() {
                ("HRt".to_string(), true)
            } else if v.is_soft_eol_soft_page() {
                ("SRt-SPg".to_string(), true)
            } else if v.is_soft_eol() {
                ("SRt".to_string(), true)
            } else if v.is_hard_left_indent() {
                ("Hd Left Ind".to_string(), false)
            } else if let Some(label) = v.formatting_reveal_label() {
                (label, false)
            } else {
                (format!("{:02X}{:02X}", v.group, v.subgroup), false)
            }
        }
        other => (other.to_string().trim_matches(|c| c == '[' || c == ']').to_string(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live WP 8.1: bitmaps of `é` and the em dash at 8 to 48 point are those of 85 % of the size, and the
    /// letters behind them stand where the run after them begins.
    #[test]
    fn characters_outside_ascii_are_drawn_smaller_and_in_runs_of_their_own() {
        let style = FontStyle { family: "Roman-WP".into(), bold: false, italic: false, size_50pt: 600 };
        assert_eq!(drawn_style(&style, 'e').size_50pt, 600);
        assert_eq!(drawn_style(&style, 'é').size_50pt, 510);
        assert_eq!(drawn_style(&style, '—').size_50pt, 510);
        let mut doc = Document::new();
        doc.insert_str("ab é—cd");
        let layout = wp_core::layout_document(&doc, &wp_core::FallbackMetrics, &wp_core::LayoutOptions::default());
        let g = &layout.lines[0].glyphs;
        let runs: Vec<bool> = g.windows(2).map(|p| same_run(&p[0], &p[1])).collect();
        assert_eq!(runs, [true, true, false, false, false, true]);
    }

    /// Looking for the pages in the window began with a layout of the first page.
    #[test]
    fn a_frame_far_from_the_first_page_does_not_lay_it_out() {
        let renderer = PageRenderer::new();
        let mut doc = Document::new();
        let sentence = "The quick brown fox jumps over the lazy dog while the committee reviews. ";
        for i in 0..150 {
            doc.insert_str(&format!("Paragraph {i}. {}\n\n", sentence.repeat(6)));
        }
        let mut config = RenderConfig::default();
        let mut paged = PagedLayout::new();
        renderer.visible_layout(&doc, &config, &mut paged);
        while paged.advance(50, &doc, renderer.catalog()) {}
        config.scroll_y_px = 6000;
        // The first frame still has the lines of the window before.
        renderer.visible_layout(&doc, &config, &mut paged);
        let (layout, _) = renderer.visible_layout(&doc, &config, &mut paged);
        assert!(layout.pages[0].lines.is_empty() && layout.cursor.unwrap().page_index > 12);
        let before = paged.laid_out();
        for _ in 0..5 {
            let (layout, _) = renderer.visible_layout(&doc, &config, &mut paged);
            assert!(layout.pages.iter().any(|p| !p.lines.is_empty()));
        }
        assert_eq!(paged.laid_out(), before);
    }

    /// A scroll painted the whole window again.
    #[test]
    fn a_scroll_moves_the_rows_and_paints_the_strip_that_comes_in() {
        let renderer = PageRenderer::new();
        let mut doc = Document::new();
        let sentence = "The quick brown fox jumps over the lazy dog while the comittee reviews. ";
        for i in 0..40 {
            doc.insert_str(&format!("Paragraph {i}. {}\n\n", sentence.repeat(6)));
        }
        doc.set_cursor(doc.min_cursor() + 700);
        let mut config = RenderConfig {
            show_spell_as_you_go: true,
            show_reveal_codes: true,
            ..RenderConfig::default()
        };
        let (mut paged, mut view) = (PagedLayout::new(), None);
        renderer.render_with_cache_into(&doc, &config, &mut paged, &mut view);
        let mut moved = 0;
        // Down and up, by a line, by most of the window, across a page break, and with the
        // caret moved or text typed in the same frame.
        for (step, dy) in [24, 24, 3, -40, 200, 150, 400, 300, -17, -500, 90, 250].into_iter().enumerate() {
            config.scroll_y_px += dy;
            match step % 4 {
                1 => {
                    doc.set_cursor(doc.cursor() + 90);
                }
                2 => doc.insert_str("typed wrod "),
                _ => {}
            }
            let before = renderer.frames_moved.get();
            let dirty = renderer.render_with_cache_into(&doc, &config, &mut paged, &mut view);
            moved += renderer.frames_moved.get() - before;
            let shown = &view.as_ref().unwrap().buffer;
            let fresh = renderer.render(&doc, &config);
            assert!(shown.as_bytes() == fresh.as_bytes(), "step {step}, scrolled by {dy}");
            assert!(dirty.y == 0 && dirty.h >= view.as_ref().unwrap().split_y_px as i32);
        }
        assert!(moved >= 6, "{moved} frames moved rows");
    }

    /// A window that copies the rows itself needs to be told everything else that changed: the
    /// strip, the caret that moved with the rows, and what was typed in the same frame.
    #[test]
    fn a_window_that_moves_its_rows_shows_the_frame_after_painting_what_it_is_told() {
        let renderer = PageRenderer::new();
        let mut doc = Document::new();
        let sentence = "The quick brown fox jumps over the lazy dog while the comittee reviews. ";
        for i in 0..40 {
            doc.insert_str(&format!("Paragraph {i}. {}\n\n", sentence.repeat(6)));
        }
        doc.set_cursor(doc.min_cursor() + 700);
        for reveal in [false, true] {
            let mut config = RenderConfig {
                show_spell_as_you_go: true,
                show_reveal_codes: reveal,
                show_cursor: true,
                ..RenderConfig::default()
            };
            let (mut paged, mut view) = (PagedLayout::new(), None);
            renderer.render_with_cache_into(&doc, &config, &mut paged, &mut view);
            let (w, h) = (config.width_px as usize, config.height_px as usize);
            let mut window = view.as_ref().unwrap().buffer.as_bytes().to_vec();
            let mut moved = 0;
            let steps = [24, 24, 3, -40, 200, 150, -17, 90, 5, -5, 250, 24, -24, -24, 1, 400];
            for (step, dy) in steps.into_iter().enumerate() {
                config.scroll_y_px += dy;
                match step % 5 {
                    1 => {
                        doc.set_cursor(doc.cursor() + 90);
                    }
                    2 => {
                        doc.insert_str("typed wrod ");
                    }
                    // The caret blinks between two frames.
                    3 => config.show_cursor = !config.show_cursor,
                    _ => {}
                }
                let dirty = renderer.render_with_cache_into(&doc, &config, &mut paged, &mut view);
                let rv = view.as_ref().unwrap();
                let frame = rv.buffer.as_bytes();
                let paint = |window: &mut [u8], r: DirtyRect| {
                    let r = r.clamp_to(config.width_px, config.height_px);
                    for y in r.y..r.y + r.h {
                        let row = (y as usize * w + r.x as usize) * 4;
                        window[row..row + r.w as usize * 4].copy_from_slice(&frame[row..row + r.w as usize * 4]);
                    }
                };
                match rv.moved {
                    Some(m) => {
                        moved += 1;
                        let (rows, by) = (m.rows as usize, m.dy.unsigned_abs() as usize * w * 4);
                        assert!(rows <= h && m.dy != 0 && (m.dy.unsigned_abs() as usize) < rows);
                        if m.dy > 0 {
                            window.copy_within(..rows * w * 4 - by, by);
                        } else {
                            window.copy_within(by..rows * w * 4, 0);
                        }
                        for r in m.then {
                            paint(&mut window, r);
                        }
                    }
                    None => paint(&mut window, dirty),
                }
                assert!(window == frame, "reveal codes {reveal}, step {step}, scrolled by {dy}");
            }
            assert!(moved >= 10, "{moved} frames moved rows");
        }
    }

    /// A code that View > Show ¶ marks can come and go without a change to the glyphs of its
    /// line: the line is painted again all the same.
    #[test]
    fn show_symbols_repaints_a_line_whose_codes_change_under_the_same_glyphs() {
        let renderer = PageRenderer::new();
        let mut doc = Document::new();
        doc.insert_str("one\ntwo\n\n\n\n\n\nlast");
        let config = RenderConfig { show_symbols: true, show_cursor: false, ..RenderConfig::default() };
        let (mut paged, mut view) = (PagedLayout::new(), None);
        renderer.render_with_cache_into(&doc, &config, &mut paged, &mut view);
        let end_of_two = doc.tokens().iter().position(|t| *t == Token::Char('w')).unwrap() + 2;
        doc.set_cursor(end_of_two);
        doc.insert_tab_action(wp_core::TabAction::FlushRight { dot_leader: false });
        renderer.render_with_cache_into(&doc, &config, &mut paged, &mut view);
        let scratch = renderer.render(&doc, &config);
        assert!(view.as_ref().unwrap().buffer.as_bytes() == scratch.as_bytes(), "the mark of the new code");
        doc.delete_backward();
        renderer.render_with_cache_into(&doc, &config, &mut paged, &mut view);
        let scratch = renderer.render(&doc, &config);
        assert!(view.as_ref().unwrap().buffer.as_bytes() == scratch.as_bytes(), "the mark is gone with its code");
    }

    /// Every frame checked the spelling of the pages in the window again.
    #[test]
    fn a_frame_without_an_edit_checks_no_spelling() {
        let renderer = PageRenderer::new();
        let mut doc = Document::new();
        doc.insert_str("Some text with a mispeled word in it.\n");
        let config = RenderConfig {
            show_spell_as_you_go: true,
            ..RenderConfig::default()
        };
        let (mut paged, mut view) = (PagedLayout::new(), None);
        let checks = || renderer.spell_cache.borrow().checks;
        renderer.render_with_cache_into(&doc, &config, &mut paged, &mut view);
        let spans = view.as_ref().unwrap().spell_spans.clone();
        assert_eq!((checks(), spans.len()), (1, 1));
        // A move of the caret and a scroll are frames of the same text.
        doc.set_cursor(doc.min_cursor() + 3);
        renderer.render_with_cache_into(&doc, &config, &mut paged, &mut view);
        let scrolled = RenderConfig { scroll_y_px: 30, ..config };
        renderer.render_with_cache_into(&doc, &scrolled, &mut paged, &mut view);
        assert_eq!(checks(), 1);
        assert_eq!(view.as_ref().unwrap().spell_spans, spans);
        doc.insert_str("x");
        renderer.render_with_cache_into(&doc, &config, &mut paged, &mut view);
        assert_eq!(checks(), 2);
        let from_scratch = renderer.spell_dictionary().issue_spans_in(&doc, 0..doc.tokens().len());
        assert_eq!(view.as_ref().unwrap().spell_spans, from_scratch);
    }

    /// With the caret far away, every frame of a scroll laid the pages in the window out again.
    #[test]
    fn scrolling_away_from_the_caret_keeps_the_lines_of_the_pages_shown() {
        let renderer = PageRenderer::new();
        let mut doc = Document::new();
        let sentence = "The quick brown fox jumps over the lazy dog while the committee reviews. ";
        for i in 0..150 {
            doc.insert_str(&format!("Paragraph {i}. {}\n\n", sentence.repeat(6)));
        }
        let mut config = RenderConfig::default();
        let mut paged = PagedLayout::new();
        renderer.visible_layout(&doc, &config, &mut paged);
        while paged.advance(50, &doc, renderer.catalog()) {}
        assert!(paged.exact_pages() > 12, "{} pages", paged.exact_pages());
        let before = paged.laid_out();
        let mut shown = std::collections::BTreeSet::new();
        for step in 0..60 {
            config.scroll_y_px = step * 24;
            let (layout, _) = renderer.visible_layout(&doc, &config, &mut paged);
            let with_lines = |p: &std::sync::Arc<wp_core::PageLayout>| !p.lines.is_empty();
            shown.extend((0..layout.pages.len()).filter(|&i| with_lines(&layout.pages[i])));
            let whole = layout_document_pages(&doc, renderer.catalog(), &PageRenderer::layout_options(&config));
            for (i, page) in layout.pages.iter().enumerate().filter(|(_, p)| with_lines(p)) {
                assert!(**page == *whole.pages[i], "step {step}, page {i}");
            }
        }
        // The caret's page and its neighbours are laid out once; so is each page that comes
        // into the window.
        let work = paged.laid_out() - before;
        assert!(shown.len() < 12, "{shown:?}");
        assert!(work <= shown.len() + 2, "{work} pages laid out for {shown:?}");
    }

    fn glyph_at(x: i32, advance: i32, bold: bool) -> wp_core::layout::PositionedGlyph {
        let style = FontStyle { family: "roman-wp".into(), bold, italic: false, size_50pt: 600 };
        wp_core::layout::PositionedGlyph {
            token_index: 0,
            ch: 'n',
            style,
            x_wpu: x,
            baseline_y_wpu: 1400,
            advance_wpu: advance,
            is_space: false,
            underline: false,
            double_underline: false,
            strikeout: false,
            redline: false,
            reverse_video: false,
            outline: false,
            shadow: false,
            underline_offset_wpu: 0,
            underline_thickness_wpu: 0,
            strikeout_offset_wpu: 0,
            color_rgb: [0, 0, 0],
            highlight_rgb: None,
            run: RunStart::GoesOn,
        }
    }

    #[test]
    fn glyph_columns_are_rounded_within_runs_and_run_lengths_add_up() {
        // 100 pixels per inch: 12 WPU per pixel, exact halves upwards.
        let px = |wpu: i64| wpu_to_px_half_up(wpu, 100, 1200);
        assert_eq!((px(5), px(6), px(-6), px(-7), px(18)), (0, 1, 0, -1, 2));
        let mut cols = Vec::new();
        // One run starting at 1207 WPU (100.58 px -> 101): offsets 0, 55, 110, 165 WPU.
        let run: Vec<_> = (0..4).map(|i| glyph_at(1207 + 55 * i, 55, false)).collect();
        run_columns(&run, 0, &px, &|v| px(i64::from(v)), &mut cols);
        // From the page edge each would be 101, 105, 110, 114; within the run 101 + round(d / 12).
        assert_eq!(cols, vec![101, 106, 110, 115]);
        // A style change ends the run: the next starts at start + round(length), not at round(x).
        let mut mixed = run.clone();
        mixed.push(glyph_at(1207 + 220, 55, true));
        mixed.push(glyph_at(1207 + 275, 55, true));
        run_columns(&mixed, 0, &px, &|v| px(i64::from(v)), &mut cols);
        assert_eq!(&cols[4..], &[101 + 18, 101 + 18 + 5]);
        // Two runs of 1.5 pixels each: the rounded lengths add up to 4, not 3.
        let halves = vec![glyph_at(0, 18, false), glyph_at(18, 18, true), glyph_at(36, 18, false)];
        run_columns(&halves, 0, &px, &|v| px(i64::from(v)), &mut cols);
        assert_eq!(cols, vec![0, 2, 4]);
        // After a jump (a tab) the column comes from the page edge again.
        let jump = vec![glyph_at(1207, 55, false), glyph_at(2400, 55, false)];
        run_columns(&jump, 0, &px, &|v| px(i64::from(v)), &mut cols);
        assert_eq!(cols, vec![101, 200]);
        // At 130 % places count by 9 WPU to a pixel, lengths by 133 pixels to an inch: a line that begins at 1500 stands
        // in column 167 and not 166 (`margins_and_attrs` in WP's window).
        let (px, edge) = (|wpu: i64| wpu_to_px_half_up(wpu, 133, 1200), |v: i32| (2 * v + 9).div_euclid(18));
        let line = vec![glyph_at(1500, 1000, false), glyph_at(2500, 50, false)];
        run_columns(&line, 0, &px, &edge, &mut cols);
        assert_eq!(cols, vec![167, 167 + 111]);
    }

    fn rows(y_top: i32, height: i32, ascent: i32, cell_top: Option<i32>) -> LineRows {
        // 100 % at 100 pixels per inch: 12 WPU per pixel.
        let px = |v: i32| Wpu(v).to_pixels(100);
        let line = LineBox { y_top_wpu: y_top, line_height_wpu: height, baseline_y_wpu: y_top + ascent, ascents: None, spaced: None };
        let standing = Standing { in_cell: cell_top.is_some(), cell_top, covered: true };
        rows_of(&line, standing, &px, &px)
    }

    /// The row of the baseline and the cut below a line, as measured on WP 8.1's window
    /// (note 29, section 6.2).
    #[test]
    fn the_baseline_row_comes_from_twice_the_ascent_of_the_line() {
        let px = |v: i32| Wpu(v).to_pixels(100);
        let row = |r: LineRows, y_top: i32, ascent: i32| px(y_top + ascent) + r.shift;
        // Roman 12 pt (height 224, ascent 181): 19 rows high, 4 below the baseline.
        let first = rows(1200, 224, 181, None);
        assert_eq!((first.top, row(first, 1200, 181), first.cut), (100, 115, 119));
        // The second line starts at 118.67: the same 15 rows down, but only 3 rows are left
        // under the baseline, so the fourth (where a double underline has its second line) is cut.
        let second = rows(1424, 224, 181, None);
        assert_eq!((second.top, row(second, 1424, 181), second.cut), (119, 134, 137));
        // 14.4 pt (264, 210): round(2 * 210) - round(210) = 17 rows; rounding the baseline itself gives 118.
        let larger = rows(1200, 264, 210, None);
        assert_eq!(row(larger, 1200, 210), 117);
        assert_eq!(px(1200 + 210), 118);
        // A fixed-pitch 10 pt line (166, 114) at 2172, whose face has the ascent 117: 181 + 20 - 10 = 191.
        let fixed = LineBox { y_top_wpu: 2172, line_height_wpu: 166, baseline_y_wpu: 2286, ascents: Some([117; 2]), spaced: None };
        let fixed = rows_of(&fixed, Standing { in_cell: false, cell_top: None, covered: true }, &px, &px);
        assert_eq!(row(fixed, 2172, 114), 191);
        // Two columns further down the page: 425 + 15, where the rounded baseline is 441.
        let column = rows(5105, 224, 181, None);
        assert_eq!((row(column, 5105, 181), px(5105 + 181)), (440, 441));
    }

    /// The first line of a table cell counts from the row of the line above the cell, and the way from there to
    /// the baseline is rounded as a whole. Cells of WP 8.1's window at 100 %: Roman-WP of 10, 12, 14 and 18 point,
    /// tops of rules and rows to the baseline (note 29, section 6.5).
    #[test]
    fn the_first_line_of_a_table_cell_is_counted_from_the_rule_above_it() {
        let px = |v: i32| Wpu(v).to_pixels(100);
        for (rule, height, ascent, want) in [
            (1424, 224, 181, 24), (2197, 224, 181, 24), (2227, 224, 181, 24), (3389, 224, 181, 24),
            (3609, 190, 156, 21), (4137, 190, 156, 21), (5450, 257, 205, 26), (6774, 257, 205, 26), (8144, 324, 254, 30),
        ] {
            let y = rule + 100;
            let row = px(y + ascent) + rows(y, height, ascent, Some(rule)).shift;
            assert_eq!(row - px(rule), want, "{rule} {height}");
        }
    }

    /// Rows read from WP's window (100 pixels per inch): sizes in 1/50 point, and above the sizes of the table.
    #[test]
    fn strikeouts_stand_in_the_rows_of_wp() {
        let rows = |family: &str, size_50pt| {
            let style = FontStyle { family: family.into(), bold: false, italic: false, size_50pt };
            strikeout_rows(&style, 100, family.starts_with("Courier"))
        };
        assert_eq!([600, 625, 825, 850, 950, 1400, 2400].map(|s| rows("Roman-WP", s)), [4, 5, 7, 7, 8, 12, 19]);
        assert_eq!([600, 675, 800, 1375].map(|s| rows("Helve-WP", s)), [5, 5, 7, 12]);
        assert_eq!([600, 750, 1200].map(|s| rows("Bitstream Arrus", s)), [5, 7, 10]);
        assert_eq!([600, 700, 1800].map(|s| rows("Courier-WP", s)), [4, 5, 13]);
        assert_eq!([2592, 3600].map(|s| rows("Helve-WP", s)), [21, 29]);
    }

    /// A line that no other follows keeps what hangs below it.
    #[test]
    fn the_last_line_of_a_cell_is_not_cut() {
        let px = |v: i32| Wpu(v).to_pixels(100);
        let line = LineBox { y_top_wpu: 3117, line_height_wpu: 224, baseline_y_wpu: 3298, ascents: None, spaced: None };
        let cut = |covered| rows_of(&line, Standing { in_cell: true, cell_top: None, covered }, &px, &px).cut;
        assert_eq!((cut(true), cut(false) > 279), (278, true));
    }

    #[test]
    fn table_rules_are_as_thick_as_wordperfect_draws_them_at_each_zoom_step() {
        // WPU per pixel -> pixels (note 29, section 6.5).
        for (pct, q, px) in [(50u16, 24u32, 1), (75, 16, 1), (100, 12, 1), (130, 9, 1), (150, 8, 2), (180, 7, 2), (200, 6, 2), (250, 5, 3), (300, 4, 4), (400, 3, 5)] {
            assert_eq!(ScaleRatio::wpu_per_pixel(pct), q);
            assert_eq!(table_rule_px(12, ScaleRatio::from_percent(pct), 100), px, "{pct} %");
        }
        // A thicker rule, or a scale that is no zoom step, is rounded.
        assert_eq!(table_rule_px(36, ScaleRatio::from_percent(300), 100), 9);
        assert_eq!(table_rule_px(12, ScaleRatio::new(7, 3), 100), 2);
    }

    #[test]
    fn strikeout_is_one_row_from_the_first_letter_to_the_end_of_the_last() {
        let renderer = PageRenderer::with_font_dirs(&[]);
        let rows_of = |attr: Option<Attribute>| -> Vec<(usize, usize, usize, usize)> {
            let mut doc = Document::new();
            if let Some(a) = attr {
                doc.insert_token(Token::AttrOn(a));
            }
            doc.insert_str("o o");
            let config = RenderConfig { width_px: 600, height_px: 300, page_origin_x_px: Some(0), page_origin_y_px: Some(0), show_cursor: false, ..RenderConfig::default() };
            let buffer = renderer.render(&doc, &config);
            let w = buffer.width() as usize;
            let px = buffer.as_bytes();
            // Rows with black ink: (row, first column, last column, pixels).
            (0..buffer.height() as usize)
                .filter_map(|y| {
                    let xs: Vec<usize> = (0..w).filter(|&x| px[(y * w + x) * 4..][..4] == [0, 0, 0, 255]).collect();
                    Some((y, *xs.first()?, *xs.last()?, xs.len()))
                })
                .collect()
        };
        let plain = rows_of(None);
        let struck = rows_of(Some(Attribute::Strikeout));
        // Exactly one row differs: the line, unbroken from the first letter across the space.
        let changed: Vec<_> = struck.iter().filter(|r| !plain.contains(r)).collect();
        assert_eq!(changed.len(), 1, "{changed:?} in {struck:?} against {plain:?}");
        let line = changed[0];
        assert_eq!(line.3, line.2 - line.1 + 1, "{line:?}");
        let (left, right) = (plain.iter().map(|r| r.1).min().unwrap(), plain.iter().map(|r| r.2).max().unwrap());
        assert!(line.1 <= left && line.2 >= right, "{line:?} against {left}..{right}");
        // It is as long as the underline: to the start column of what follows, inclusive.
        let under = rows_of(Some(Attribute::Underline));
        let rule = under.iter().find(|r| !plain.contains(r)).unwrap();
        assert_eq!((line.1, line.2), (rule.1, rule.2));
    }

    #[test]
    fn the_caret_stands_at_the_column_of_the_letters() {
        let px = |wpu: i64| wpu_to_px_half_up(wpu, 100, 1200);
        let mut cols = Vec::new();
        // A regular run of four letters from 1207 WPU, then a bold run of two.
        let mut line: Vec<_> = (0..4).map(|i| glyph_at(1207 + 55 * i, 55, false)).collect();
        line.push(glyph_at(1207 + 220, 55, true));
        line.push(glyph_at(1207 + 275, 55, true));
        run_columns(&line, 0, &px, &|v| px(i64::from(v)), &mut cols);
        // Before a letter: that letter's column, also where rounding from the page edge differs.
        assert_eq!(column_at(&line, &cols, &px, 1207 + 55), Some(106));
        assert_eq!(px(1207 + 55), 105);
        assert_eq!(column_at(&line, &cols, &px, 1207 + 220), Some(119));
        // Behind the last letter: the end of its run.
        assert_eq!(column_at(&line, &cols, &px, 1207 + 330), Some(119 + 9));
        assert_eq!(px(1207 + 330), 128 );
        // Not at a letter.
        assert_eq!(column_at(&line, &cols, &px, 5000), None);
        assert_eq!(column_at(&[], &[], &px, 1200), None);
    }

    /// Descenders and rules end at the bottom of the line (note 29, section 6.2).
    #[test]
    fn rows_below_the_line_are_not_drawn() {
        let renderer = PageRenderer::with_font_dirs(&[]);
        let ink_rows = |text: &str, double: bool| -> Vec<usize> {
            let mut doc = Document::new();
            doc.insert_str("x");
            doc.insert_token(Token::HardReturn);
            if double {
                doc.insert_token(Token::AttrOn(Attribute::DoubleUnderline));
            }
            doc.insert_str(text);
            // Only a line that another one follows is cut.
            doc.insert_token(Token::HardReturn);
            let config = RenderConfig { width_px: 600, height_px: 300, page_origin_x_px: Some(0), page_origin_y_px: Some(0), ..RenderConfig::default() };
            let buffer = renderer.render(&doc, &config);
            let w = buffer.width() as usize;
            let px = buffer.as_bytes();
            (0..buffer.height() as usize)
                .filter(|&y| (0..w).any(|x| px[(y * w + x) * 4..][..4] == [0, 0, 0, 255]))
                .collect()
        };
        // The second 12 pt line: top 119, baseline row 134, rows from 137 on are cut.
        let plain = ink_rows("HHH", false);
        assert_eq!(plain.last(), Some(&133));
        // The second line of a double underline would be row 137.
        let double = ink_rows("HHH", true);
        assert_eq!(double.iter().filter(|y| **y > 133).collect::<Vec<_>>(), vec![&135]);
        // Descenders reach row 136 and no further.
        let deep = ink_rows("gjpqy", false);
        assert_eq!(deep.last(), Some(&136));
    }

    #[test]
    fn underlines_are_one_pixel_rows_below_the_baseline() {
        let renderer = PageRenderer::with_font_dirs(&[]);
        let rows_of = |attr: Option<Attribute>| -> Vec<(usize, usize, usize)> {
            let mut doc = Document::new();
            doc.insert_font_size(1800);
            if let Some(a) = attr {
                doc.insert_token(Token::AttrOn(a));
            }
            doc.insert_str("HHH");
            let config = RenderConfig { width_px: 600, height_px: 300, ..RenderConfig::default() };
            let buffer = renderer.render(&doc, &config);
            let w = buffer.width() as usize;
            let px = buffer.as_bytes();
            // Rows with black ink: (row, first column, last column).
            (0..buffer.height() as usize)
                .filter_map(|y| {
                    let xs: Vec<usize> = (0..w).filter(|&x| px[(y * w + x) * 4..][..4] == [0, 0, 0, 255]).collect();
                    Some((y, *xs.first()?, *xs.last()?))
                })
                .collect()
        };
        let plain = rows_of(None);
        let single = rows_of(Some(Attribute::Underline));
        let double = rows_of(Some(Attribute::DoubleUnderline));
        // The capitals stand on the baseline: their last row is the row above it.
        let last_text_row = plain.last().unwrap().0;
        let extra = |rows: &[(usize, usize, usize)]| -> Vec<usize> {
            rows.iter().map(|r| r.0).filter(|y| *y > last_text_row).collect()
        };
        // Row 0 is the first below the baseline: underline in row 1, double in rows 1 and 3,
        // one pixel thick even at 36 pt.
        assert_eq!(extra(&single), vec![last_text_row + 2]);
        assert_eq!(extra(&double), vec![last_text_row + 2, last_text_row + 4]);
        // Under raised and lowered letters it stands where it would without them (WP's window, 12 and 24 point).
        for shift in [Attribute::Superscript, Attribute::Subscript] {
            let mut doc = Document::new();
            doc.insert_font_size(1200);
            doc.insert_str("H");
            doc.insert_token(Token::AttrOn(Attribute::Underline));
            doc.insert_str("HHHHHHHHHHHHHHHHHHHH");
            let config = RenderConfig { width_px: 600, height_px: 300, ..RenderConfig::default() };
            let long_row = |doc: &Document| {
                let buffer = renderer.render(doc, &config);
                let black = |row: &[u8]| row.chunks_exact(4).filter(|p| p[..3] == [0; 3]).count();
                let rows: Vec<usize> = buffer.as_bytes().chunks_exact(2400).map(black).collect();
                (100..300).max_by_key(|&y| rows[y]).unwrap()
            };
            let level = long_row(&doc);
            let mut shifted = Document::new();
            shifted.insert_font_size(1200);
            shifted.insert_str("H");
            shifted.insert_token(Token::AttrOn(Attribute::Underline));
            shifted.insert_token(Token::AttrOn(shift));
            shifted.insert_str("HHHHHHHHHHHHHHHHHHHHHHHHHHHHHH");
            assert_eq!(long_row(&shifted), level, "{shift:?}");
        }
        // It runs from the start of the first letter to the end of the last advance.
        let line = single.last().unwrap();
        let text = plain.last().unwrap();
        assert!(line.1 <= text.1 && line.2 >= text.2, "{line:?} against {text:?}");
        assert!(line.2 - text.2 < 12, "{line:?} against {text:?}");
    }

    #[test]
    fn characters_no_font_can_draw_are_hollow_boxes() {
        let mut renderer = PageRenderer::with_font_dirs(&[]);
        renderer.catalog = FontCatalog::empty();
        let mut doc = Document::new();
        doc.insert_str("HHHH");
        doc.insert_token(Token::AttrOn(Attribute::Bold));
        let config = RenderConfig {
            show_reveal_codes: true,
            ..RenderConfig::default()
        };
        let buffer = renderer.render(&doc, &config);
        let w = buffer.width() as usize;
        let px = buffer.as_bytes();
        let black = |x: usize, y: usize| px[(y * w + x) * 4..][..4] == [0, 0, 0, 255];
        let mut boxes = 0;
        for y in 0..buffer.height() as usize - 5 {
            for x in 0..w - 5 {
                assert!(
                    !(0..9).all(|i| black(x + i % 3, y + i / 3)),
                    "solid black at ({x}, {y})"
                );
                // Top-left corner of an outline whose inside is empty.
                let corner = (0..4).all(|i| black(x + i, y) && black(x, y + i));
                boxes += usize::from(corner && !black(x + 1, y + 1));
            }
        }
        // Four letters on the page and in the pane, plus the Bold chip label.
        assert!(boxes >= 8, "{boxes} hollow boxes");
    }
}
