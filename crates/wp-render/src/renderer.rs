//! Software page and Reveal Codes split-pane renderer.

use crate::buffer::PixelBuffer;
use wp_core::Document;

/// Configuration controlling pure-Rust software rendering of a document view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderConfig {
    pub dpi: u32,
    pub width_px: u32,
    pub height_px: u32,
    pub show_reveal_codes: bool,
    pub reveal_codes_ratio: f32,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            dpi: 96,
            width_px: 800,
            height_px: 600,
            show_reveal_codes: false,
            reveal_codes_ratio: 0.28,
        }
    }
}

/// Renders a `Document` into an RGBA8 `PixelBuffer` without OS GUI dependencies.
#[derive(Debug, Default)]
pub struct PageRenderer;

impl PageRenderer {
    pub fn new() -> Self {
        Self
    }

    /// Render the workspace backdrop, scaled WPU page sheet, margin guides,
    /// and (optionally) the bottom Reveal Codes split pane.
    pub fn render(&self, doc: &Document, config: &RenderConfig) -> PixelBuffer {
        let mut buf = PixelBuffer::new(config.width_px, config.height_px);

        // Classic Motif-inspired workspace gray backdrop.
        let workspace_bg = [192, 192, 192, 255];
        let shadow = [112, 112, 112, 255];
        let paper = [255, 255, 255, 255];
        let border = [64, 64, 64, 255];
        let margin_guide = [208, 220, 236, 255];
        let separator_dark = [96, 96, 96, 255];
        let separator_light = [232, 232, 232, 255];
        let reveal_bg = [224, 224, 224, 255];
        let reveal_chip_bg = [240, 240, 240, 255];
        let reveal_chip_border = [128, 128, 128, 255];
        let text_ink = [32, 32, 40, 255];

        buf.clear(workspace_bg);

        let split_y = if config.show_reveal_codes {
            let ratio = config.reveal_codes_ratio.clamp(0.1, 0.7);
            ((config.height_px as f32) * (1.0 - ratio)).round() as u32
        } else {
            config.height_px
        };

        // Scale the document sheet from WPU geometry to fit comfortably inside the document pane.
        let page = doc.page();
        let page_w_raw = page.width.to_pixels(config.dpi).max(1) as f32;
        let page_h_raw = page.height.to_pixels(config.dpi).max(1) as f32;
        let pad = 16u32;
        let avail_w = config.width_px.saturating_sub(pad * 2).max(1) as f32;
        let avail_h = split_y.saturating_sub(pad * 2).max(1) as f32;
        let scale = (avail_w / page_w_raw).min(avail_h / page_h_raw).min(1.0);

        let sheet_w = (page_w_raw * scale).round().max(1.0) as u32;
        let sheet_h = (page_h_raw * scale).round().max(1.0) as u32;
        let sheet_x = config.width_px.saturating_sub(sheet_w) / 2;
        let sheet_y = pad.min(split_y.saturating_sub(sheet_h) / 2);

        // Drop shadow and white paper sheet.
        buf.fill_rect(sheet_x + 4, sheet_y + 4, sheet_w, sheet_h, shadow);
        buf.fill_rect(sheet_x, sheet_y, sheet_w, sheet_h, paper);
        buf.draw_rect_outline(sheet_x, sheet_y, sheet_w, sheet_h, border);

        // Subtle WPU-scaled margin box guide.
        let ml = ((page.margin_left.to_pixels(config.dpi) as f32) * scale).round() as u32;
        let mr = ((page.margin_right.to_pixels(config.dpi) as f32) * scale).round() as u32;
        let mt = ((page.margin_top.to_pixels(config.dpi) as f32) * scale).round() as u32;
        let mb = ((page.margin_bottom.to_pixels(config.dpi) as f32) * scale).round() as u32;
        let content_x = sheet_x.saturating_add(ml);
        let content_y = sheet_y.saturating_add(mt);
        let content_w = sheet_w.saturating_sub(ml.saturating_add(mr));
        let content_h = sheet_h.saturating_sub(mt.saturating_add(mb));
        if content_w > 2 && content_h > 2 {
            buf.draw_rect_outline(content_x, content_y, content_w, content_h, margin_guide);
        }

        // Placeholder ink bars representing text lines until Phase 2 glyph rasterization lands.
        let text = doc.plain_text();
        if !text.is_empty() && content_w > 8 && content_h > 8 {
            let line_h = 10u32;
            let gap_h = 5u32;
            for (line_idx, line) in text.split('\n').enumerate() {
                let ly = content_y + 6 + (line_idx as u32) * (line_h + gap_h);
                if ly + line_h >= content_y + content_h {
                    break;
                }
                let char_count = line.chars().count() as u32;
                let bar_w = (char_count.saturating_mul(6)).min(content_w.saturating_sub(12));
                if bar_w > 0 {
                    buf.fill_rect(content_x + 6, ly, bar_w, 4, text_ink);
                }
            }
        }

        // Optional bottom Reveal Codes split pane.
        if config.show_reveal_codes && split_y < config.height_px {
            let pane_h = config.height_px.saturating_sub(split_y);
            buf.fill_rect(0, split_y, config.width_px, pane_h, reveal_bg);

            // Classic Motif beveled separator bar.
            buf.fill_rect(0, split_y, config.width_px, 2, separator_dark);
            if split_y + 2 < config.height_px {
                buf.fill_rect(0, split_y + 2, config.width_px, 1, separator_light);
            }
            if split_y + 3 < config.height_px {
                buf.fill_rect(0, split_y + 3, config.width_px, 2, separator_dark);
            }

            // Placeholder token blocks illustrating the Reveal Codes stream.
            let mut cx = 10u32;
            let mut cy = split_y + 14;
            for token in doc.tokens() {
                let is_code = !matches!(token, wp_core::Token::Char(_));
                let chip_w = if is_code { 34 } else { 8 };
                if cx + chip_w + 8 >= config.width_px {
                    cx = 10;
                    cy += 22;
                }
                if cy + 16 >= config.height_px {
                    break;
                }
                if is_code {
                    buf.fill_rect(cx, cy, chip_w, 16, reveal_chip_bg);
                    buf.draw_rect_outline(cx, cy, chip_w, 16, reveal_chip_border);
                    buf.fill_rect(cx + 4, cy + 6, chip_w - 8, 3, text_ink);
                } else {
                    buf.fill_rect(cx + 1, cy + 4, 6, 8, text_ink);
                }
                cx += chip_w + 4;
            }
        }

        buf
    }
}
