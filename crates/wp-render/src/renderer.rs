//! Software page and Reveal Codes split-pane renderer driven by `wp-core` WPU layout.

use crate::buffer::PixelBuffer;
use crate::font::{FontCatalog, RasterMode};
use std::path::PathBuf;
use wp_core::layout::{
    layout_document_pages, DocumentLayout, FontMetricsProvider, FontStyle, LayoutLine,
    LayoutOptions, PageLayout,
};
use wp_core::{Attribute, Document, StyleMarkerKind, Token, Wpu};

/// Exact WP 8.1 Page View vertical gap between stacked pages at 100 DPI:
/// `5 px #000000` + `3 px #C1C1C1` + `1 px #000000` (`9 px` total).
pub const INTER_PAGE_GAP_PX: i32 = 9;

/// Scaling/viewport projection mode for the document pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// 1:1 exact DPI layout matching live WP 8.1 Page View.
    #[default]
    PageDirect,
    /// Scale the full paper sheet to fit inside the viewport.
    FitPage,
}

/// Configuration controlling pure-Rust software rendering of a document view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderConfig {
    pub dpi: u32,
    pub width_px: u32,
    pub height_px: u32,
    pub show_reveal_codes: bool,
    pub reveal_codes_ratio: f32,
    pub view_mode: ViewMode,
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
    pub show_table_gridlines: bool,
    pub reveal_wrap_lines: bool,
    pub reveal_show_spaces_as_diamonds: bool,
    pub doc_bg_rgb: [u8; 3],
    pub doc_fg_rgb: [u8; 3],
    pub reveal_bg_rgb: [u8; 3],
    pub reveal_fg_rgb: [u8; 3],
    pub margin_guide_rgb: [u8; 3],
    pub size_ratios: wp_core::SizeAttributeRatios,
    pub zoom_percent: u16,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            dpi: 100,
            width_px: 850,
            height_px: 600,
            show_reveal_codes: false,
            reveal_codes_ratio: 0.28,
            view_mode: ViewMode::PageDirect,
            raster_mode: RasterMode::Monochrome,
            show_margin_guides: true,
            show_cursor: false,
            scroll_x_px: 0,
            scroll_y_px: 0,
            page_origin_x_px: None,
            page_origin_y_px: None,
            page_index: None,
            enable_kerning: true,
            selection: None,
            show_table_gridlines: true,
            reveal_wrap_lines: true,
            reveal_show_spaces_as_diamonds: true,
            doc_bg_rgb: [255, 255, 255],
            doc_fg_rgb: [0, 0, 0],
            reveal_bg_rgb: [255, 255, 255],
            reveal_fg_rgb: [0, 0, 0],
            margin_guide_rgb: [204, 204, 204],
            size_ratios: wp_core::SizeAttributeRatios::default(),
            zoom_percent: 100,
        }
    }
}

impl RenderConfig {
    /// Apply user preferences from `wp_core::Preferences` to this render config.
    pub fn apply_preferences(&mut self, prefs: &wp_core::Preferences) {
        self.show_margin_guides = prefs.display.show_margin_guides;
        self.show_table_gridlines = prefs.display.show_table_gridlines;
        self.reveal_codes_ratio = (prefs.display.reveal_codes_ratio_pct.clamp(12, 70) as f32) / 100.0;
        self.reveal_wrap_lines = prefs.display.reveal_wrap_lines;
        self.reveal_show_spaces_as_diamonds = prefs.display.reveal_show_spaces_as_diamonds;
        self.doc_bg_rgb = prefs.colors.doc_bg_rgb;
        self.doc_fg_rgb = prefs.colors.doc_fg_rgb;
        self.reveal_bg_rgb = prefs.colors.reveal_bg_rgb;
        self.reveal_fg_rgb = prefs.colors.reveal_fg_rgb;
        self.margin_guide_rgb = prefs.colors.margin_guide_rgb;
        self.size_ratios = prefs.font.size_ratios;
        self.zoom_percent = prefs.display.default_zoom.percent();
        self.view_mode = match prefs.display.default_view {
            wp_core::DefaultViewPref::FitPage => ViewMode::FitPage,
            wp_core::DefaultViewPref::Page | wp_core::DefaultViewPref::Draft => ViewMode::PageDirect,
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
    pub layout: PageLayout,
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
    pub scale: f32,
    pub dpi: u32,
    pub show_reveal_codes: bool,
    pub reveal_hits: Vec<RevealHitBox>,
}

impl RenderedView {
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
        let scale = self.scale.max(0.01);
        let dpi = self.dpi.max(1) as f32;
        if let Some(rect) = self.page_rect_for_y(px_y) {
            let wpu_x = (((px_x - rect.x) as f32 / scale) * (1200.0 / dpi)).round() as i32;
            let wpu_y = (((px_y - rect.y) as f32 / scale) * (1200.0 / dpi)).round() as i32;
            return self
                .document_layout
                .hit_test_page_wpu(rect.page_index, wpu_x, wpu_y, min_cursor);
        }
        let wpu_x = (((px_x - self.sheet_x_px) as f32 / scale) * (1200.0 / dpi)).round() as i32;
        let wpu_y = (((px_y - self.sheet_y_px) as f32 / scale) * (1200.0 / dpi)).round() as i32;
        self.layout.hit_test_wpu(wpu_x, wpu_y, min_cursor)
    }

    fn page_rect_for_y(&self, px_y: i32) -> Option<PageScreenRect> {
        if self.page_rects.is_empty() {
            return None;
        }
        for r in &self.page_rects {
            if px_y >= r.y && px_y < r.y + r.h {
                return Some(*r);
            }
        }
        self.page_rects
            .iter()
            .copied()
            .min_by_key(|r| {
                if px_y < r.y {
                    r.y - px_y
                } else {
                    px_y - (r.y + r.h)
                }
            })
    }

    /// Return `(x, y_top, width, height)` in canvas pixels for the active document cursor.
    pub fn cursor_screen_rect(&self) -> Option<(i32, i32, i32, i32)> {
        if let Some(dc) = self.document_layout.cursor {
            let (ox, oy) = self
                .page_rects
                .iter()
                .find(|r| r.page_index == dc.page_index)
                .map(|r| (r.x, r.y))
                .unwrap_or((self.sheet_x_px, self.sheet_y_px));
            let cur = dc.cursor;
            let x = ox + ((Wpu(cur.x_wpu).to_pixels(self.dpi) as f32) * self.scale).round() as i32;
            let y =
                oy + ((Wpu(cur.y_top_wpu).to_pixels(self.dpi) as f32) * self.scale).round() as i32;
            let h = ((Wpu(cur.line_height_wpu).to_pixels(self.dpi) as f32) * self.scale)
                .round()
                .max(8.0) as i32;
            return Some((x, y, 1, h));
        }
        let cur = self.layout.cursor?;
        let x = self.sheet_x_px
            + ((Wpu(cur.x_wpu).to_pixels(self.dpi) as f32) * self.scale).round() as i32;
        let y = self.sheet_y_px
            + ((Wpu(cur.y_top_wpu).to_pixels(self.dpi) as f32) * self.scale).round() as i32;
        let h = ((Wpu(cur.line_height_wpu).to_pixels(self.dpi) as f32) * self.scale)
            .round()
            .max(8.0) as i32;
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
}

/// Renders a `Document` into an RGBA8 `PixelBuffer` without OS GUI dependencies.
pub struct PageRenderer {
    catalog: FontCatalog,
}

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
        }
    }

    /// Initialize renderer scanning only the specified font directories.
    pub fn with_font_dirs(dirs: &[PathBuf]) -> Self {
        Self {
            catalog: FontCatalog::from_dirs(dirs),
        }
    }

    /// Borrow the loaded font catalog.
    pub fn catalog(&self) -> &FontCatalog {
        &self.catalog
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

    /// Compute headless WPU layout for page 1 using this renderer's active font catalog.
    pub fn layout(&self, doc: &Document, enable_kerning: bool) -> PageLayout {
        self.layout_document(doc, enable_kerning)
            .pages
            .into_iter()
            .next()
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
        let layout = self.layout_document(doc, enable_kerning);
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
        let layout = self.layout_document(doc, enable_kerning);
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
        let mut buf = PixelBuffer::new(config.width_px, config.height_px);

        // Exact Motif palette sampled from live WordPerfect 8.1 (`xwp` under Xvfb).
        let workspace_bg = [211, 211, 211, 255];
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
        let redline_ink = [192, 0, 0, 255];

        buf.clear(workspace_bg);

        let split_y = if config.show_reveal_codes {
            let ratio = config.reveal_codes_ratio.clamp(0.1, 0.7);
            ((config.height_px as f32) * (1.0 - ratio)).round() as u32
        } else {
            config.height_px
        };

        let doc_layout = self.layout_document_with_options(
            doc,
            &LayoutOptions {
                enable_kerning: config.enable_kerning,
                size_ratios: config.size_ratios,
                ..LayoutOptions::default()
            },
        );
        let page_count = doc_layout.pages.len();
        let target_idx = config
            .page_index
            .or_else(|| {
                if config.view_mode == ViewMode::FitPage {
                    doc_layout.cursor.map(|c| c.page_index)
                } else {
                    None
                }
            })
            .unwrap_or(0)
            .min(page_count.saturating_sub(1));

        let doc_clip = [0, 0, config.width_px as i32, split_y as i32];
        let sel = config.selection.and_then(|(a, b)| {
            if a != b {
                Some((a.min(b), a.max(b)))
            } else {
                None
            }
        });

        let zoom_scale = if config.view_mode == ViewMode::PageDirect && config.zoom_percent != 100 {
            (config.zoom_percent.clamp(25, 400) as f32) / 100.0
        } else {
            1.0f32
        };

        let mut total_content_w_px = 0i32;
        let mut total_content_h_px = 0i32;
        let mut stack_y: Vec<i32> = Vec::with_capacity(page_count);
        for (i, p) in doc_layout.pages.iter().enumerate() {
            if i > 0 {
                total_content_h_px += INTER_PAGE_GAP_PX;
            }
            stack_y.push(total_content_h_px);
            let pw_raw = Wpu(p.page_width_wpu).to_pixels(config.dpi).max(1);
            let ph_raw = Wpu(p.page_height_wpu).to_pixels(config.dpi).max(1);
            let (pw, ph) = if zoom_scale == 1.0 {
                (pw_raw, ph_raw)
            } else {
                (
                    ((pw_raw as f32) * zoom_scale).round().max(1.0) as i32,
                    ((ph_raw as f32) * zoom_scale).round().max(1.0) as i32,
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
                    let (pw, ph) = if zoom_scale == 1.0 {
                        (pw_raw, ph_raw)
                    } else {
                        (
                            ((pw_raw as f32) * zoom_scale).round().max(1.0) as i32,
                            ((ph_raw as f32) * zoom_scale).round().max(1.0) as i32,
                        )
                    };
                    let default_x = ((config.width_px as i32) - pw) / 2;
                    let sx = config.page_origin_x_px.unwrap_or(default_x) - config.scroll_x_px;
                    let sy = config.page_origin_y_px.unwrap_or(0) - config.scroll_y_px
                        + stack_y[i]
                        - target_origin_offset;
                    rects.push(PageScreenRect {
                        page_index: i,
                        x: sx,
                        y: sy,
                        w: pw,
                        h: ph,
                    });
                }
                let p_idx = config.page_index.unwrap_or(0).min(page_count - 1);
                let primary = rects[p_idx];
                (rects, primary, zoom_scale, p_idx)
            }
            ViewMode::FitPage => {
                let p = &doc_layout.pages[target_idx];
                let page_w_raw = Wpu(p.page_width_wpu).to_pixels(config.dpi).max(1) as f32;
                let page_h_raw = Wpu(p.page_height_wpu).to_pixels(config.dpi).max(1) as f32;
                let pad = 12u32;
                let avail_w = config.width_px.saturating_sub(pad * 2).max(1) as f32;
                let avail_h = split_y.saturating_sub(pad * 2).max(1) as f32;
                let sc = (avail_w / page_w_raw).min(avail_h / page_h_raw).min(1.0);
                let sw = (page_w_raw * sc).round().max(1.0) as i32;
                let sh = (page_h_raw * sc).round().max(1.0) as i32;
                let sx = ((config.width_px as i32) - sw) / 2;
                let sy = pad as i32;
                let rect = PageScreenRect {
                    page_index: target_idx,
                    x: sx,
                    y: sy,
                    w: sw,
                    h: sh,
                };
                (vec![rect], rect, sc, target_idx)
            }
        };

        let render_dpi = ((config.dpi as f32) * scale).round().max(24.0) as u32;
        let is_multipage_direct = config.view_mode == ViewMode::PageDirect && page_count > 1;

        for rect in &page_rects {
            let page = &doc_layout.pages[rect.page_index];
            let sheet_x = rect.x;
            let sheet_y = rect.y;
            let sheet_w = rect.w;
            let sheet_h = rect.h;

            // Draw inter-page gap directly below this sheet when stacking multiple pages.
            let draw_gap_after = is_multipage_direct && rect.page_index + 1 < page_count;
            let gap_end = if draw_gap_after {
                sheet_y + sheet_h + INTER_PAGE_GAP_PX
            } else {
                sheet_y + sheet_h
            };
            if gap_end < -2 || sheet_y > split_y as i32 + 2 {
                continue;
            }

            // White paper sheet + crisp Motif outline (clipped cleanly when scrolled).
            buf.fill_rect_clipped(sheet_x, sheet_y, sheet_w, sheet_h, paper, doc_clip);
            if sheet_w > 0 && sheet_h > 0 {
                buf.fill_rect_clipped(sheet_x - 1, sheet_y, 1, sheet_h, paper_border, doc_clip);
                buf.fill_rect_clipped(
                    sheet_x + sheet_w,
                    sheet_y,
                    1,
                    sheet_h,
                    paper_border,
                    doc_clip,
                );
                if !(is_multipage_direct && rect.page_index > 0) {
                    buf.fill_rect_clipped(
                        sheet_x - 1,
                        sheet_y - 1,
                        sheet_w + 2,
                        1,
                        paper_border,
                        doc_clip,
                    );
                }
                if !draw_gap_after {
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

            if draw_gap_after {
                // Exact WP 8.1 Page View 9px inter-page divider: 5px #000000, 3px #C1C1C1, 1px #000000.
                let gy = sheet_y + sheet_h;
                buf.fill_rect_clipped(sheet_x - 1, gy, sheet_w + 2, 5, ink, doc_clip);
                buf.fill_rect_clipped(sheet_x - 1, gy + 5, sheet_w + 2, 3, gap_mid, doc_clip);
                buf.fill_rect_clipped(sheet_x - 1, gy + 8, sheet_w + 2, 1, ink, doc_clip);
            }

            let wpu_to_screen_x = |wpu: i32| -> i32 {
                sheet_x + ((Wpu(wpu).to_pixels(config.dpi) as f32) * scale).round() as i32
            };
            let wpu_to_screen_y = |wpu: i32| -> i32 {
                sheet_y + ((Wpu(wpu).to_pixels(config.dpi) as f32) * scale).round() as i32
            };

            // Subtle #CCCCCC margin guidelines extending across the sheet (matching WP 8.1 Page View).
            if config.show_margin_guides {
                let ml_x = wpu_to_screen_x(page.margin_left_wpu);
                let mr_x = wpu_to_screen_x(page.page_width_wpu - page.margin_right_wpu);
                let mt_y = wpu_to_screen_y(page.margin_top_wpu);
                let mb_y = wpu_to_screen_y(page.page_height_wpu - page.margin_bottom_wpu);
                buf.fill_rect_clipped(ml_x, sheet_y, 1, sheet_h, margin_guide, doc_clip);
                buf.fill_rect_clipped(mr_x, sheet_y, 1, sheet_h, margin_guide, doc_clip);
                buf.fill_rect_clipped(sheet_x, mt_y, sheet_w, 1, margin_guide, doc_clip);
                buf.fill_rect_clipped(sheet_x, mb_y, sheet_w, 1, margin_guide, doc_clip);

                if let Some(sep_y_wpu) = page.header_separator_y_wpu {
                    let sy = wpu_to_screen_y(sep_y_wpu);
                    buf.fill_rect_clipped(sheet_x, sy, sheet_w, 1, margin_guide, doc_clip);
                }
                if let Some(sep_y_wpu) = page.footer_separator_y_wpu {
                    let sy = wpu_to_screen_y(sep_y_wpu);
                    buf.fill_rect_clipped(sheet_x, sy, sheet_w, 1, margin_guide, doc_clip);
                }
            }

            // Table cell fills and rules (Phase 5 M2), clipped to the document pane.
            for fill in &page.table_fills {
                let fx = wpu_to_screen_x(fill.x_wpu);
                let fy = wpu_to_screen_y(fill.y_wpu);
                let fw = ((Wpu(fill.width_wpu).to_pixels(config.dpi) as f32) * scale)
                    .round()
                    .max(1.0) as i32;
                let fh = ((Wpu(fill.height_wpu).to_pixels(config.dpi) as f32) * scale)
                    .round()
                    .max(1.0) as i32;
                buf.fill_rect_clipped(
                    fx,
                    fy,
                    fw,
                    fh,
                    [fill.rgb[0], fill.rgb[1], fill.rgb[2], 255],
                    doc_clip,
                );
            }
            if config.show_table_gridlines {
                for rule in &page.table_rules {
                    let thick = ((Wpu(rule.thickness_wpu.max(12)).to_pixels(config.dpi) as f32) * scale)
                        .round()
                        .max(1.0) as i32;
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
            }

            // Crisp WP 8.1 black selection highlight behind selected body tokens.
            if let Some((sel_lo, sel_hi)) = sel {
                for srect in page.selection_rects_wpu(sel_lo, sel_hi) {
                    let rx0 = wpu_to_screen_x(srect.x_start_wpu);
                    let rx1 = wpu_to_screen_x(srect.x_end_wpu);
                    let ry0 = wpu_to_screen_y(srect.y_top_wpu);
                    let rh = ((Wpu(srect.line_height_wpu).to_pixels(config.dpi) as f32) * scale)
                        .round()
                        .max(1.0) as i32;
                    buf.fill_rect_clipped(rx0, ry0, (rx1 - rx0).max(1), rh, ink, doc_clip);
                }
            }

            // Draw body lines (selection-aware), then non-editable header/footer/page-number lines.
            self.draw_layout_lines(
                &mut buf,
                &page.lines,
                sel,
                sheet_x,
                sheet_y,
                scale,
                config.dpi,
                render_dpi,
                config.raster_mode,
                split_y,
                doc_clip,
                ink,
                paper,
                redline_ink,
            );
            if !page.header_lines.is_empty() {
                self.draw_layout_lines(
                    &mut buf,
                    &page.header_lines,
                    None,
                    sheet_x,
                    sheet_y,
                    scale,
                    config.dpi,
                    render_dpi,
                    config.raster_mode,
                    split_y,
                    doc_clip,
                    ink,
                    paper,
                    redline_ink,
                );
            }
            if !page.footer_lines.is_empty() {
                self.draw_layout_lines(
                    &mut buf,
                    &page.footer_lines,
                    None,
                    sheet_x,
                    sheet_y,
                    scale,
                    config.dpi,
                    render_dpi,
                    config.raster_mode,
                    split_y,
                    doc_clip,
                    ink,
                    paper,
                    redline_ink,
                );
            }
            if let Some(ref pn_line) = page.page_number_line {
                self.draw_layout_lines(
                    &mut buf,
                    std::slice::from_ref(pn_line),
                    None,
                    sheet_x,
                    sheet_y,
                    scale,
                    config.dpi,
                    render_dpi,
                    config.raster_mode,
                    split_y,
                    doc_clip,
                    ink,
                    paper,
                    redline_ink,
                );
            }

            // Document insertion cursor bar on the owning page (hidden while selecting).
            if config.show_cursor && sel.is_none() {
                if let Some(cur) = page.cursor {
                    let cx = wpu_to_screen_x(cur.x_wpu);
                    let cy = wpu_to_screen_y(cur.y_top_wpu);
                    let ch = ((Wpu(cur.line_height_wpu).to_pixels(config.dpi) as f32) * scale)
                        .round()
                        .max(8.0) as i32;
                    buf.fill_rect_clipped(cx, cy, 1, ch, ink, doc_clip);
                }
            }
        }

        // Classic WP 8.1 bottom Reveal Codes split pane.
        let (divider_height_px, reveal_hits) =
            if config.show_reveal_codes && split_y < config.height_px {
                self.render_reveal_codes_pane(&mut buf, doc, split_y, config)
            } else {
                (0, Vec::new())
            };

        let layout = doc_layout.pages[primary_idx].clone();
        RenderedView {
            buffer: buf,
            layout,
            document_layout: doc_layout,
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
            show_reveal_codes: config.show_reveal_codes && split_y < config.height_px,
            reveal_hits,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_layout_lines(
        &self,
        buf: &mut PixelBuffer,
        lines: &[LayoutLine],
        sel: Option<(usize, usize)>,
        sheet_x: i32,
        sheet_y: i32,
        scale: f32,
        dpi: u32,
        render_dpi: u32,
        raster_mode: RasterMode,
        split_y: u32,
        doc_clip: [i32; 4],
        ink: [u8; 4],
        paper: [u8; 4],
        redline_ink: [u8; 4],
    ) {
        let wpu_to_screen_x = |wpu: i32| -> i32 {
            sheet_x + ((Wpu(wpu).to_pixels(dpi) as f32) * scale).round() as i32
        };
        let wpu_to_screen_y = |wpu: i32| -> i32 {
            sheet_y + ((Wpu(wpu).to_pixels(dpi) as f32) * scale).round() as i32
        };
        for line in lines {
            let line_top_px = wpu_to_screen_y(line.y_top_wpu);
            let line_bot_px = line_top_px
                + ((Wpu(line.line_height_wpu).to_pixels(dpi) as f32) * scale).round() as i32;
            if line_bot_px < 0 || line_top_px > split_y as i32 {
                continue;
            }
            for g in &line.glyphs {
                let gx = wpu_to_screen_x(g.x_wpu);
                let gy = wpu_to_screen_y(g.baseline_y_wpu);
                let adv_px = ((Wpu(g.advance_wpu).to_pixels(dpi) as f32) * scale)
                    .round()
                    .max(1.0) as i32;

                let in_sel = sel.is_some_and(|(lo, hi)| g.token_index >= lo && g.token_index < hi);
                let fg = if in_sel {
                    if g.reverse_video {
                        buf.fill_rect_clipped(
                            gx,
                            line_top_px,
                            adv_px,
                            (line_bot_px - line_top_px).max(1),
                            paper,
                            doc_clip,
                        );
                        ink
                    } else {
                        paper
                    }
                } else if g.reverse_video {
                    buf.fill_rect_clipped(
                        gx,
                        line_top_px,
                        adv_px,
                        (line_bot_px - line_top_px).max(1),
                        ink,
                        doc_clip,
                    );
                    paper
                } else if g.redline {
                    redline_ink
                } else if g.color_rgb != [0, 0, 0] {
                    [g.color_rgb[0], g.color_rgb[1], g.color_rgb[2], 255]
                } else {
                    ink
                };

                if !g.is_space {
                    if let Some(bmp) =
                        self.catalog
                            .rasterize_glyph(&g.style, render_dpi, raster_mode, g.ch)
                    {
                        buf.blit_glyph(
                            gx + bmp.bitmap_left,
                            gy - bmp.bitmap_top,
                            &bmp,
                            fg,
                            Some(doc_clip),
                        );
                    } else {
                        // Minimal ink fallback when no Type 1 font exists on the machine.
                        buf.fill_rect_clipped(gx, gy - 8, (adv_px - 1).max(2), 8, fg, doc_clip);
                    }
                }

                // Underline, Double Underline, and Strikeout decorations.
                if g.underline || g.double_underline {
                    let ul_y = gy
                        + ((Wpu(g.underline_offset_wpu).to_pixels(dpi) as f32) * scale)
                            .round()
                            .max(1.0) as i32;
                    let thick = ((Wpu(g.underline_thickness_wpu).to_pixels(dpi) as f32) * scale)
                        .round()
                        .max(1.0) as i32;
                    buf.fill_rect_clipped(gx, ul_y, adv_px, thick, fg, doc_clip);
                    if g.double_underline {
                        buf.fill_rect_clipped(gx, ul_y + thick + 1, adv_px, thick, fg, doc_clip);
                    }
                }
                if g.strikeout {
                    let st_y = gy
                        - ((Wpu(g.strikeout_offset_wpu).to_pixels(dpi) as f32) * scale)
                            .round()
                            .max(2.0) as i32;
                    buf.fill_rect_clipped(gx, st_y, adv_px, 1, fg, doc_clip);
                }
            }
        }
    }

    fn render_reveal_codes_pane(
        &self,
        buf: &mut PixelBuffer,
        doc: &Document,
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
        let chip_style = self.catalog.chip_label_style();
        let dpi = config.dpi.max(72);
        let row_h = 20i32;
        let chip_h = 18i32;
        let pad_x = 4i32;
        let ink = [
            config.reveal_fg_rgb[0],
            config.reveal_fg_rgb[1],
            config.reveal_fg_rgb[2],
            255,
        ];
        let chip_ink = [0, 0, 0, 255];
        let cursor_red = [255, 0, 0, 255];
        let select_red = [176, 0, 0, 255];
        let reveal_sel_bg = [184, 204, 228, 255];

        let sel_pair = config.selection.and_then(|(anchor, active)| {
            if anchor != active {
                Some((anchor, active))
            } else {
                None
            }
        });
        let sel_range = sel_pair.map(|(a, b)| (a.min(b), a.max(b)));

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
            SelectChip,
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
            selected: bool,
            item: RevealItem,
        }

        let mut rows: Vec<Vec<PlacedRevealItem>> = Vec::new();
        let mut cur_row: Vec<PlacedRevealItem> = Vec::new();
        let mut cx = pad_x;
        let mut cursor_row_idx = 0usize;
        let cursor_tok = doc.cursor();
        let tokens = doc.tokens();

        let push_row = |rows: &mut Vec<Vec<PlacedRevealItem>>,
                        cur_row: &mut Vec<PlacedRevealItem>,
                        cx: &mut i32| {
            rows.push(std::mem::take(cur_row));
            *cx = pad_x;
        };

        for idx in 0..=tokens.len() {
            if let Some((anchor, _)) = sel_pair {
                if idx == anchor {
                    let iw = measure_text_px(&chip_style, "Select") + 8;
                    if config.reveal_wrap_lines && cx + iw + pad_x >= w && !cur_row.is_empty() {
                        push_row(&mut rows, &mut cur_row, &mut cx);
                    }
                    cur_row.push(PlacedRevealItem {
                        x: cx,
                        w: iw,
                        token_index: None,
                        selected: false,
                        item: RevealItem::SelectChip,
                    });
                    cx += iw + 1;
                }
            }
            if idx == cursor_tok {
                let cw = 5i32;
                if config.reveal_wrap_lines && cx + cw + 2 >= w && !cur_row.is_empty() {
                    push_row(&mut rows, &mut cur_row, &mut cx);
                }
                cursor_row_idx = rows.len();
                cur_row.push(PlacedRevealItem {
                    x: cx,
                    w: cw,
                    token_index: None,
                    selected: false,
                    item: RevealItem::Cursor,
                });
                cx += cw + 1;
            }
            if idx >= tokens.len() {
                break;
            }
            let tok = &tokens[idx];
            if matches!(
                tok,
                Token::RawVariable(v)
                    if v.is_open_style_off()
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
            ) {
                continue;
            }

            let style_chip = match tok {
                Token::RawVariable(v) => match v.style_marker() {
                    Some((StyleMarkerKind::CharBeginOn | StyleMarkerKind::ParaBeginOn1, _)) => {
                        let lbl = doc
                            .reveal_label_for_token(tok)
                            .unwrap_or_else(|| "[Style]".to_string())
                            .trim_matches(|c| c == '[' || c == ']')
                            .to_string();
                        Some((lbl, false, true))
                    }
                    Some((StyleMarkerKind::CharEndOn | StyleMarkerKind::ParaEndOn, _)) => {
                        let lbl = doc
                            .reveal_label_for_token(tok)
                            .unwrap_or_else(|| "[Style]".to_string())
                            .trim_matches(|c| c == '[' || c == ']')
                            .to_string();
                        Some((lbl, true, false))
                    }
                    _ => None,
                },
                _ => None,
            };

            let item = if let Some((label, left_pointed, right_pointed)) = style_chip {
                let iw = measure_text_px(&chip_style, &label) + 12;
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
                            let iw = 12;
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
                        let iw = measure_text_px(&chip_style, &label) + 8;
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
                            let iw = measure_text_px(&chip_style, &label) + 8;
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
                        let iw = measure_text_px(&chip_style, &label) + 12;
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
                        let iw = measure_text_px(&chip_style, &label) + 12;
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
                        let iw = measure_text_px(&chip_style, &label) + 8;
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
            let selected = sel_range.is_some_and(|(lo, hi)| idx >= lo && idx < hi);
            cur_row.push(PlacedRevealItem {
                x: cx,
                w: iw,
                token_index: Some(idx),
                selected,
                item: rev_item,
            });
            cx += iw + 1;
            if breaks_after {
                push_row(&mut rows, &mut cur_row, &mut cx);
            }
        }
        if !cur_row.is_empty() {
            rows.push(cur_row);
        }

        let visible_rows = ((h - pane_top - 4) / row_h).max(1) as usize;
        let first_row = if cursor_row_idx >= visible_rows {
            cursor_row_idx + 1 - visible_rows
        } else {
            0
        };

        let mut hit_boxes = Vec::new();
        for (vrow, row_items) in rows.iter().skip(first_row).take(visible_rows).enumerate() {
            let ry = pane_top + 2 + (vrow as i32) * row_h;
            let text_baseline = ry + 13;
            let chip_baseline = ry + 12;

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
                if placed.selected {
                    buf.fill_rect_clipped(
                        placed.x,
                        ry,
                        placed.w + 1,
                        chip_h,
                        reveal_sel_bg,
                        pane_clip,
                    );
                }

                match &placed.item {
                    RevealItem::Char(' ') => {}
                    RevealItem::Char(ch) => {
                        if let Some(bmp) =
                            self.catalog
                                .rasterize_glyph(&text_style, dpi, RasterMode::Monochrome, *ch)
                        {
                            buf.blit_glyph(
                                placed.x + bmp.bitmap_left,
                                text_baseline - bmp.bitmap_top,
                                &bmp,
                                ink,
                                Some(pane_clip),
                            );
                        } else {
                            buf.fill_rect_clipped(
                                placed.x,
                                ry + 5,
                                (placed.w - 1).max(2),
                                9,
                                ink,
                                pane_clip,
                            );
                        }
                    }
                    RevealItem::SpaceDiamond => {
                        draw_space_diamond(buf, placed.x + 5, ry + 10, ink, pane_clip);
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
                        let mut lx = placed.x + if *left_pointed { 8 } else { 4 };
                        for ch in label.chars() {
                            if let Some(bmp) = self.catalog.rasterize_glyph(
                                &chip_style,
                                dpi,
                                RasterMode::Monochrome,
                                ch,
                            ) {
                                buf.blit_glyph(
                                    lx + bmp.bitmap_left,
                                    chip_baseline - bmp.bitmap_top,
                                    &bmp,
                                    chip_ink,
                                    Some(pane_clip),
                                );
                            }
                            lx += Wpu(self.catalog.char_advance_wpu(&chip_style, ch))
                                .to_pixels(dpi)
                                .max(1);
                        }
                    }
                    RevealItem::SelectChip => {
                        buf.draw_reveal_chip(
                            placed.x,
                            ry,
                            placed.w,
                            chip_h,
                            false,
                            false,
                            pane_clip,
                        );
                        // Highlighted crimson inner border matching WP 8.1 active [Select] anchor.
                        buf.fill_rect_clipped(placed.x, ry, placed.w, 1, select_red, pane_clip);
                        buf.fill_rect_clipped(
                            placed.x,
                            ry + chip_h - 1,
                            placed.w,
                            1,
                            select_red,
                            pane_clip,
                        );
                        buf.fill_rect_clipped(placed.x, ry, 1, chip_h, select_red, pane_clip);
                        buf.fill_rect_clipped(
                            placed.x + placed.w - 1,
                            ry,
                            1,
                            chip_h,
                            select_red,
                            pane_clip,
                        );
                        let mut lx = placed.x + 4;
                        for ch in "Select".chars() {
                            if let Some(bmp) = self.catalog.rasterize_glyph(
                                &chip_style,
                                dpi,
                                RasterMode::Monochrome,
                                ch,
                            ) {
                                buf.blit_glyph(
                                    lx + bmp.bitmap_left,
                                    chip_baseline - bmp.bitmap_top,
                                    &bmp,
                                    select_red,
                                    Some(pane_clip),
                                );
                            }
                            lx += Wpu(self.catalog.char_advance_wpu(&chip_style, ch))
                                .to_pixels(dpi)
                                .max(1);
                        }
                    }
                    RevealItem::Cursor => {
                        // Solid 5x13 red block cursor sampled from live WP 8.1 Reveal Codes.
                        buf.fill_rect_clipped(placed.x, ry + 2, 5, 13, cursor_red, pane_clip);
                    }
                }
            }
        }
        (divider_h, hit_boxes)
    }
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
        Attribute::Outline => "Outline",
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
    match tok {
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
        Token::RawSingleByte(0x84) => ("- Hyphen".to_string(), false),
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
