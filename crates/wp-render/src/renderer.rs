//! Software page and Reveal Codes split-pane renderer driven by `wp-core` WPU layout.

use crate::buffer::PixelBuffer;
use crate::font::{FontCatalog, RasterMode};
use std::path::PathBuf;
use wp_core::layout::{
    layout_document, FontMetricsProvider, FontStyle, LayoutOptions, PageLayout,
};
use wp_core::{Attribute, Document, Token, Wpu};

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
    pub enable_kerning: bool,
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
            enable_kerning: true,
        }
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

    /// Compute headless WPU page layout using this renderer's active font catalog.
    pub fn layout(&self, doc: &Document, enable_kerning: bool) -> PageLayout {
        layout_document(
            doc,
            &self.catalog,
            &LayoutOptions {
                enable_kerning,
                ..LayoutOptions::default()
            },
        )
    }

    /// Render the workspace backdrop, WPU-laid-out page sheet with FreeType Type 1 glyphs,
    /// margin guides, and (optionally) the classic WP 8.1 bottom Reveal Codes split pane.
    pub fn render(&self, doc: &Document, config: &RenderConfig) -> PixelBuffer {
        let mut buf = PixelBuffer::new(config.width_px, config.height_px);

        // Exact Motif palette sampled from live WordPerfect 8.1 (`xwp` under Xvfb).
        let workspace_bg = [211, 211, 211, 255];
        let paper = [255, 255, 255, 255];
        let paper_border = [116, 116, 116, 255];
        let margin_guide = [204, 204, 204, 255];
        let ink = [0, 0, 0, 255];
        let redline_ink = [192, 0, 0, 255];

        buf.clear(workspace_bg);

        let split_y = if config.show_reveal_codes {
            let ratio = config.reveal_codes_ratio.clamp(0.1, 0.7);
            ((config.height_px as f32) * (1.0 - ratio)).round() as u32
        } else {
            config.height_px
        };

        let layout = self.layout(doc, config.enable_kerning);
        let page_w_raw = Wpu(layout.page_width_wpu).to_pixels(config.dpi).max(1) as f32;
        let page_h_raw = Wpu(layout.page_height_wpu).to_pixels(config.dpi).max(1) as f32;

        let (sheet_x, sheet_y, scale) = match config.view_mode {
            ViewMode::PageDirect => {
                let default_x = ((config.width_px as i32) - page_w_raw as i32) / 2;
                let sx = config.page_origin_x_px.unwrap_or(default_x) - config.scroll_x_px;
                let sy = config.page_origin_y_px.unwrap_or(0) - config.scroll_y_px;
                (sx, sy, 1.0f32)
            }
            ViewMode::FitPage => {
                let pad = 12u32;
                let avail_w = config.width_px.saturating_sub(pad * 2).max(1) as f32;
                let avail_h = split_y.saturating_sub(pad * 2).max(1) as f32;
                let sc = (avail_w / page_w_raw).min(avail_h / page_h_raw).min(1.0);
                let sw = (page_w_raw * sc).round() as i32;
                let sx = ((config.width_px as i32) - sw) / 2;
                let sy = pad as i32;
                (sx, sy, sc)
            }
        };

        let sheet_w = (page_w_raw * scale).round().max(1.0) as i32;
        let sheet_h = (page_h_raw * scale).round().max(1.0) as i32;
        let doc_clip = [0, 0, config.width_px as i32, split_y as i32];

        // White paper sheet + crisp Motif outline.
        buf.fill_rect_clipped(sheet_x, sheet_y, sheet_w, sheet_h, paper, doc_clip);
        if sheet_x >= 0 && sheet_y >= 0 && sheet_w > 0 && sheet_h > 0 {
            buf.fill_rect_clipped(sheet_x - 1, sheet_y, 1, sheet_h, paper_border, doc_clip);
            buf.fill_rect_clipped(sheet_x + sheet_w, sheet_y, 1, sheet_h, paper_border, doc_clip);
        }

        let wpu_to_screen_x = |wpu: i32| -> i32 {
            sheet_x + ((Wpu(wpu).to_pixels(config.dpi) as f32) * scale).round() as i32
        };
        let wpu_to_screen_y = |wpu: i32| -> i32 {
            sheet_y + ((Wpu(wpu).to_pixels(config.dpi) as f32) * scale).round() as i32
        };

        // Subtle #CCCCCC margin guidelines extending across the sheet (matching WP 8.1 Page View).
        if config.show_margin_guides {
            let ml_x = wpu_to_screen_x(layout.margin_left_wpu);
            let mr_x = wpu_to_screen_x(layout.page_width_wpu - layout.margin_right_wpu);
            let mt_y = wpu_to_screen_y(layout.margin_top_wpu);
            let mb_y = wpu_to_screen_y(layout.page_height_wpu - layout.margin_bottom_wpu);
            buf.fill_rect_clipped(ml_x, sheet_y, 1, sheet_h, margin_guide, doc_clip);
            buf.fill_rect_clipped(mr_x, sheet_y, 1, sheet_h, margin_guide, doc_clip);
            buf.fill_rect_clipped(sheet_x, mt_y, sheet_w, 1, margin_guide, doc_clip);
            buf.fill_rect_clipped(sheet_x, mb_y, sheet_w, 1, margin_guide, doc_clip);
        }

        // Render every positioned glyph from WPU layout.
        let render_dpi = ((config.dpi as f32) * scale).round().max(24.0) as u32;
        for line in &layout.lines {
            let line_top_px = wpu_to_screen_y(line.y_top_wpu);
            let line_bot_px = line_top_px + ((Wpu(line.line_height_wpu).to_pixels(config.dpi) as f32) * scale).round() as i32;
            if line_bot_px < 0 || line_top_px > split_y as i32 {
                continue;
            }
            for g in &line.glyphs {
                let gx = wpu_to_screen_x(g.x_wpu);
                let gy = wpu_to_screen_y(g.baseline_y_wpu);
                let adv_px = ((Wpu(g.advance_wpu).to_pixels(config.dpi) as f32) * scale)
                    .round()
                    .max(1.0) as i32;

                let fg = if g.reverse_video {
                    buf.fill_rect_clipped(gx, line_top_px, adv_px, (line_bot_px - line_top_px).max(1), ink, doc_clip);
                    paper
                } else if g.redline {
                    redline_ink
                } else {
                    ink
                };

                if !g.is_space {
                    if let Some(bmp) =
                        self.catalog
                            .rasterize_glyph(&g.style, render_dpi, config.raster_mode, g.ch)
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
                    let ul_y = gy + ((Wpu(g.underline_offset_wpu).to_pixels(config.dpi) as f32) * scale).round().max(1.0) as i32;
                    let thick = ((Wpu(g.underline_thickness_wpu).to_pixels(config.dpi) as f32) * scale).round().max(1.0) as i32;
                    buf.fill_rect_clipped(gx, ul_y, adv_px, thick, fg, doc_clip);
                    if g.double_underline {
                        buf.fill_rect_clipped(gx, ul_y + thick + 1, adv_px, thick, fg, doc_clip);
                    }
                }
                if g.strikeout {
                    let st_y = gy - ((Wpu(g.strikeout_offset_wpu).to_pixels(config.dpi) as f32) * scale).round().max(2.0) as i32;
                    buf.fill_rect_clipped(gx, st_y, adv_px, 1, fg, doc_clip);
                }
            }
        }

        // Document insertion cursor bar (vertical I-beam matching WP 8.1).
        if config.show_cursor {
            if let Some(cur) = layout.cursor {
                let cx = wpu_to_screen_x(cur.x_wpu);
                let cy = wpu_to_screen_y(cur.y_top_wpu);
                let ch = ((Wpu(cur.line_height_wpu).to_pixels(config.dpi) as f32) * scale)
                    .round()
                    .max(8.0) as i32;
                buf.fill_rect_clipped(cx, cy, 1, ch, ink, doc_clip);
            }
        }

        // Classic WP 8.1 bottom Reveal Codes split pane.
        if config.show_reveal_codes && split_y < config.height_px {
            self.render_reveal_codes_pane(&mut buf, doc, split_y, config);
        }

        buf
    }

    fn render_reveal_codes_pane(
        &self,
        buf: &mut PixelBuffer,
        doc: &Document,
        split_y: u32,
        config: &RenderConfig,
    ) {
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

        let pane_top = dy;
        let pane_clip = [0, pane_top, w, h];
        buf.fill_rect_clipped(0, pane_top, w, h - pane_top, [255, 255, 255, 255], pane_clip);

        let text_style = self.catalog.reveal_codes_style();
        let chip_style = self.catalog.chip_label_style();
        let dpi = config.dpi.max(72);
        let row_h = 20i32;
        let chip_h = 18i32;
        let pad_x = 4i32;
        let ink = [0, 0, 0, 255];
        let cursor_red = [255, 0, 0, 255];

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

        let mut rows: Vec<Vec<(i32, i32, RevealItem)>> = Vec::new();
        let mut cur_row: Vec<(i32, i32, RevealItem)> = Vec::new();
        let mut cx = pad_x;
        let mut cursor_row_idx = 0usize;
        let cursor_tok = doc.cursor();
        let tokens = doc.tokens();

        let push_row = |rows: &mut Vec<Vec<(i32, i32, RevealItem)>>,
                        cur_row: &mut Vec<(i32, i32, RevealItem)>,
                        cx: &mut i32| {
            rows.push(std::mem::take(cur_row));
            *cx = pad_x;
        };

        for idx in 0..=tokens.len() {
            if idx == cursor_tok {
                let cw = 5i32;
                if cx + cw + 2 >= w && !cur_row.is_empty() {
                    push_row(&mut rows, &mut cur_row, &mut cx);
                }
                cursor_row_idx = rows.len();
                cur_row.push((cx, cw, RevealItem::Cursor));
                cx += cw + 1;
            }
            if idx >= tokens.len() {
                break;
            }
            let tok = &tokens[idx];
            if matches!(tok, Token::RawVariable(v) if v.is_open_style_off()) {
                continue;
            }

            let item = match tok {
                Token::Char(' ') => {
                    let iw = 12;
                    (iw, RevealItem::SpaceDiamond, false)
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
                    let (label, breaks) = unpaired_reveal_label(other);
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
            };

            let (iw, rev_item, breaks_after) = item;
            if cx + iw + pad_x >= w && !cur_row.is_empty() {
                push_row(&mut rows, &mut cur_row, &mut cx);
            }
            cur_row.push((cx, iw, rev_item));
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

        for (vrow, row_items) in rows.iter().skip(first_row).take(visible_rows).enumerate() {
            let ry = pane_top + 2 + (vrow as i32) * row_h;
            let text_baseline = ry + 13;
            let chip_baseline = ry + 12;

            for (ix, iw, item) in row_items {
                match item {
                    RevealItem::Char(ch) => {
                        if let Some(bmp) =
                            self.catalog
                                .rasterize_glyph(&text_style, dpi, RasterMode::Monochrome, *ch)
                        {
                            buf.blit_glyph(
                                *ix + bmp.bitmap_left,
                                text_baseline - bmp.bitmap_top,
                                &bmp,
                                ink,
                                Some(pane_clip),
                            );
                        } else {
                            buf.fill_rect_clipped(*ix, ry + 5, (*iw - 1).max(2), 9, ink, pane_clip);
                        }
                    }
                    RevealItem::SpaceDiamond => {
                        draw_space_diamond(buf, *ix + 5, ry + 10, ink, pane_clip);
                    }
                    RevealItem::Chip {
                        label,
                        left_pointed,
                        right_pointed,
                    } => {
                        buf.draw_reveal_chip(*ix, ry, *iw, chip_h, *left_pointed, *right_pointed, pane_clip);
                        let mut lx = *ix + if *left_pointed { 8 } else { 4 };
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
                                    ink,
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
                        buf.fill_rect_clipped(*ix, ry + 2, 5, 13, cursor_red, pane_clip);
                    }
                }
            }
        }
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

fn unpaired_reveal_label(tok: &Token) -> (String, bool) {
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
        Token::RawVariable(v) => {
            if v.is_open_style_on() {
                ("Open Style: InitialStyle".to_string(), false)
            } else if v.is_hard_eol() {
                ("HRt".to_string(), true)
            } else if v.is_soft_eol() {
                ("SRt".to_string(), true)
            } else {
                (format!("{:02X}{:02X}", v.group, v.subgroup), false)
            }
        }
        other => (other.to_string().trim_matches(|c| c == '[' || c == ']').to_string(), false),
    }
}
