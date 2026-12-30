//! Pure-Rust software rendering and FreeType Type 1 font loading for `wordexact`.

pub mod buffer;
pub mod font;
pub mod renderer;

pub use buffer::PixelBuffer;
pub use font::{
    FontCatalog, FontEngine, RasterMode, RasterizedGlyph, DETERMINISTIC_LOAD_FLAGS,
    GRAY_LOAD_FLAGS, MONO_LOAD_FLAGS,
};
pub use renderer::{
    CanvasHit, PageRenderer, PageScreenRect, RenderConfig, RenderedView, RevealHitBox, ViewMode,
    INTER_PAGE_GAP_PX,
};

use thiserror::Error;

/// Errors produced by font loading or image export in `wp-render`.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("FreeType error: {0}")]
    FreeType(#[from] freetype::Error),
    #[error("PNG encoding error: {0}")]
    Png(#[from] png::EncodingError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use wp_core::layout::FontStyle;
    use wp_core::{
        Attribute, Document, HeaderFooterKind, HeaderFooterOccurrence, PageNumberPosition,
        RawVariableFunction, Token,
    };

    #[test]
    fn pixel_buffer_draws_and_encodes_valid_png() {
        let mut buf = PixelBuffer::new(16, 12);
        buf.clear([10, 20, 30, 255]);
        buf.set_pixel(2, 3, [200, 100, 50, 255]);
        let idx = (3 * 16 + 2) * 4;
        assert_eq!(&buf.as_bytes()[idx..idx + 4], &[200, 100, 50, 255]);

        buf.fill_rect(4, 4, 3, 2, [255, 0, 0, 255]);
        let png_bytes = buf.encode_png().expect("PNG encode should succeed");
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn freetype_font_engine_initializes_and_loads_type1() {
        let _engine = FontEngine::new().expect("FreeType should initialize");
        let sys_type1 = PathBuf::from("/usr/share/fonts/X11/Type1");
        if sys_type1.is_dir() {
            let catalog = FontCatalog::from_dirs(&[sys_type1]);
            assert!(catalog.face_count() > 0, "expected system Type 1 fonts to load");
            let style = FontStyle {
                family: "bitstream charter".to_string(),
                bold: false,
                italic: false,
                size_50pt: 600,
            };
            let g1 = catalog
                .rasterize_glyph(&style, 100, RasterMode::Monochrome, 'A')
                .expect("rasterize A");
            let g2 = catalog
                .rasterize_glyph(&style, 100, RasterMode::Monochrome, 'A')
                .expect("rasterize A again");
            assert_eq!(g1, g2);
            assert!(g1.coverage.iter().any(|&v| v == 255));
            assert!(g1.coverage.iter().all(|&v| v == 0 || v == 255));
        }
    }

    #[test]
    fn page_renderer_is_deterministic_and_draws_text_and_reveal_codes() {
        let mut doc = Document::new();
        doc.insert_token(Token::AttrOn(Attribute::Bold));
        doc.insert_str("Hello");
        doc.insert_token(Token::AttrOff(Attribute::Bold));
        doc.insert_str(" world");

        let renderer = PageRenderer::new();
        let cfg_plain = RenderConfig {
            width_px: 400,
            height_px: 260,
            show_reveal_codes: false,
            view_mode: ViewMode::FitPage,
            ..RenderConfig::default()
        };
        let cfg_split = RenderConfig {
            width_px: 400,
            height_px: 260,
            show_reveal_codes: true,
            view_mode: ViewMode::FitPage,
            ..RenderConfig::default()
        };

        let plain1 = renderer.render(&doc, &cfg_plain);
        let plain2 = renderer.render(&doc, &cfg_plain);
        let split = renderer.render(&doc, &cfg_split);

        assert_eq!(plain1.as_bytes(), plain2.as_bytes());
        assert_eq!(plain1.as_bytes().len(), 400 * 260 * 4);
        assert_ne!(plain1.as_bytes(), split.as_bytes());

        // Reveal codes pane should contain the solid red cursor block (255, 0, 0, 255).
        let has_red_cursor = split
            .as_bytes()
            .chunks_exact(4)
            .any(|px| px == [255, 0, 0, 255]);
        assert!(has_red_cursor, "expected red block cursor in Reveal Codes pane");
    }

    #[test]
    fn render_with_metrics_draws_selection_select_chip_and_hit_tests() {
        let mut doc = Document::new();
        doc.insert_token(Token::AttrOn(Attribute::Bold));
        doc.insert_str("Hello");
        doc.insert_token(Token::AttrOff(Attribute::Bold));
        doc.insert_str(" world");
        doc.set_cursor(6); // after [Bold Off]

        let renderer = PageRenderer::new();
        let cfg_unsel = RenderConfig {
            width_px: 850,
            height_px: 568,
            show_reveal_codes: true,
            show_cursor: true,
            ..RenderConfig::default()
        };
        let cfg_sel = RenderConfig {
            selection: Some((1, 6)), // "Hello" inside bold span
            ..cfg_unsel
        };

        let unsel = renderer.render_with_metrics(&doc, &cfg_unsel);
        let sel = renderer.render_with_metrics(&doc, &cfg_sel);
        assert_ne!(unsel.buffer.as_bytes(), sel.buffer.as_bytes());
        assert!(sel.show_reveal_codes);
        assert_eq!(sel.divider_height_px, 12);

        // Reveal Codes pane must contain the crimson [Select] marker border (176, 0, 0, 255)
        // and slate-blue selection backdrop (184, 204, 228, 255).
        assert!(sel
            .buffer
            .as_bytes()
            .chunks_exact(4)
            .any(|px| px == [176, 0, 0, 255]));
        assert!(sel
            .buffer
            .as_bytes()
            .chunks_exact(4)
            .any(|px| px == [184, 204, 228, 255]));

        // Hit-testing divider returns SplitDivider.
        assert_eq!(
            sel.hit_test_point(100, sel.split_y_px as i32 + 4, 0),
            CanvasHit::SplitDivider
        );

        // Hit-testing first Reveal Codes chip hits token 0 ([Bold On]).
        let hb0 = sel.reveal_hits.first().expect("expected RevealHitBox entries");
        assert_eq!(hb0.token_index, 0);
        assert_eq!(
            sel.hit_test_point(hb0.x + 2, hb0.y + 4, 0),
            CanvasHit::RevealCodes { token_index: 0 }
        );

        // Hit-testing the document pane around glyph 0 returns Document hit on token 1 ('H').
        let g0 = &sel.layout.lines[0].glyphs[0];
        let gx = sel.sheet_x_px + wp_core::Wpu(g0.x_wpu).to_pixels(sel.dpi);
        let gy = sel.sheet_y_px + wp_core::Wpu(sel.layout.lines[0].y_top_wpu).to_pixels(sel.dpi);
        assert_eq!(
            sel.hit_test_point(gx + 1, gy + 5, 0),
            CanvasHit::Document { token_index: 1 }
        );
        assert!(sel.cursor_screen_rect().is_some());
    }

    #[test]
    fn multipage_render_draws_gap_separators_page_targeting_and_hits() {
        let mut doc = Document::new();
        let hdr: Vec<Token> = "Hdr Line".chars().map(Token::Char).collect();
        doc.insert_header_footer(
            HeaderFooterKind::HeaderA,
            HeaderFooterOccurrence::Every,
            &hdr,
        );
        doc.insert_page_number_position(PageNumberPosition::BottomCenter);
        doc.insert_str("First");
        doc.insert_token(Token::HardPage);
        doc.insert_str("Second");

        let renderer = PageRenderer::new();
        let dl = renderer.layout_document(&doc, true);
        assert_eq!(dl.page_count(), 2);

        // Scroll right across the Page 1 -> Page 2 boundary (1100 px tall at 100 DPI).
        let cfg_gap = RenderConfig {
            width_px: 850,
            height_px: 200,
            scroll_y_px: 1050,
            show_cursor: true,
            ..RenderConfig::default()
        };
        let view_gap = renderer.render_with_metrics(&doc, &cfg_gap);
        assert_eq!(view_gap.page_rects.len(), 2);
        assert_eq!(view_gap.total_content_h_px, 1100 * 2 + INTER_PAGE_GAP_PX);

        // At viewport y = 50 (content y = 1100), verify the 9 px gap (5 black + 3 #C1C1C1 + 1 black).
        let sample_x = (view_gap.page_rects[0].x + 20) as u32;
        for row in 0..5 {
            assert_eq!(view_gap.buffer.get_pixel(sample_x, 50 + row), [0, 0, 0, 255]);
        }
        for row in 5..8 {
            assert_eq!(
                view_gap.buffer.get_pixel(sample_x, 50 + row),
                [193, 193, 193, 255]
            );
        }
        assert_eq!(view_gap.buffer.get_pixel(sample_x, 58), [0, 0, 0, 255]);
        // First pixel of Page 2 at y = 59 is white paper.
        assert_eq!(view_gap.buffer.get_pixel(sample_x, 59), [255, 255, 255, 255]);

        // Page 2 targeting in PageDirect puts Page 2 top at viewport y=0.
        let cfg_p2 = RenderConfig {
            width_px: 850,
            height_px: 400,
            page_index: Some(1),
            show_margin_guides: true,
            ..RenderConfig::default()
        };
        let view_p2 = renderer.render_with_metrics(&doc, &cfg_p2);
        assert_eq!(view_p2.layout.page_index, 1);
        assert_eq!(view_p2.page_rects[1].y, 0);
        // Header separator line (#CCCCCC) present below Page 2 header.
        let sep_wpu = view_p2.layout.header_separator_y_wpu.unwrap();
        let sep_px = wp_core::Wpu(sep_wpu).to_pixels(100) as u32;
        assert_eq!(
            view_p2.buffer.get_pixel(20, sep_px),
            [204, 204, 204, 255]
        );
        // Hit-testing Page 2 line 0 glyph 0 hits token index of 'S' in "Second".
        let s_tok = doc
            .tokens()
            .iter()
            .position(|t| *t == Token::Char('S'))
            .unwrap();
        let g = &view_p2.layout.lines[0].glyphs[0];
        let gx = view_p2.page_rects[1].x + wp_core::Wpu(g.x_wpu).to_pixels(100);
        let gy = view_p2.page_rects[1].y + wp_core::Wpu(view_p2.layout.lines[0].y_top_wpu).to_pixels(100);
        assert_eq!(view_p2.hit_test_document_only(gx + 1, gy + 5, 0), s_tok);
        assert!(view_p2.cursor_screen_rect().is_some());

        // FitPage renders the requested page_index.
        let cfg_fit_p2 = RenderConfig {
            width_px: 400,
            height_px: 400,
            view_mode: ViewMode::FitPage,
            page_index: Some(1),
            ..RenderConfig::default()
        };
        let fit_p2 = renderer.render_with_metrics(&doc, &cfg_fit_p2);
        assert_eq!(fit_p2.layout.page_index, 1);
        assert_eq!(fit_p2.page_rects.len(), 1);
        assert_eq!(fit_p2.page_rects[0].page_index, 1);

        // Reveal Codes skips 0xDA 0x05 off-marker without crashing.
        doc.insert_token(Token::RawVariable(RawVariableFunction::inline_number_off_code(
            wp_core::InlineNumberKind::PageNumber,
        )));
        let rv = renderer.render_with_metrics(
            &doc,
            &RenderConfig {
                show_reveal_codes: true,
                ..cfg_p2
            },
        );
        assert!(rv.show_reveal_codes);
    }

    #[test]
    fn phase5_m2_render_draws_table_gridlines_and_style_reveal_chips() {
        let mut doc = Document::new();
        doc.insert_str("Title");
        let h1_start = doc.min_cursor();
        let h1_end = doc.cursor();
        let h1_pid = doc.ensure_builtin_heading_style(1);
        assert!(doc.apply_style_to_range(h1_pid, h1_start, h1_end));
        doc.insert_token(Token::HardReturn);
        doc.insert_table(
            3,
            2,
            None,
            &[
                "A1".chars().map(Token::Char).collect(),
                "B1".chars().map(Token::Char).collect(),
                "C1".chars().map(Token::Char).collect(),
                "A2".chars().map(Token::Char).collect(),
                "B2".chars().map(Token::Char).collect(),
                "C2".chars().map(Token::Char).collect(),
            ],
            None,
        );
        doc.insert_columns_define(wp_core::ColumnType::Newspaper, 2, 600, None, 0x0001_0000);
        doc.insert_str("Left col");
        doc.insert_column_break();
        doc.insert_str("Right col");
        doc.insert_columns_off();

        let renderer = PageRenderer::new();
        let view = renderer.render_with_metrics(
            &doc,
            &RenderConfig {
                width_px: 850,
                height_px: 568,
                dpi: 100,
                show_reveal_codes: true,
                show_cursor: false,
                ..RenderConfig::default()
            },
        );
        // Check black vertical table borders at x = 100, 317, 533, 750 px (1200, 3800, 6400, 9000 WPU).
        let top_y = view
            .layout
            .table_rules
            .iter()
            .map(|r| r.y0_wpu.min(r.y1_wpu))
            .min()
            .unwrap();
        let top_py = wp_core::Wpu(top_y).to_pixels(100) as u32;
        for wpu_x in [1200, 3800, 6400, 9000] {
            let px_x = wp_core::Wpu(wpu_x).to_pixels(100) as u32;
            assert_eq!(
                view.buffer.get_pixel(px_x, top_py + 10),
                [0, 0, 0, 255],
                "expected vertical table border at x={px_x} y={}",
                top_py + 10
            );
        }
        // Horizontal top border spans continuously across table width (including corners).
        assert_eq!(view.buffer.get_pixel(100, top_py), [0, 0, 0, 255]);
        assert_eq!(view.buffer.get_pixel(400, top_py), [0, 0, 0, 255]);
        assert_eq!(view.buffer.get_pixel(750, top_py), [0, 0, 0, 255]);

        // Reveal Codes must NOT emit hitboxes for internal 0xD4 0x2C/2B or 0xDD off/sub tokens.
        for hb in &view.reveal_hits {
            if let Some(Token::RawVariable(v)) = doc.tokens().get(hb.token_index) {
                assert!(!v.is_table_col_def(), "leaked D42C at {}", hb.token_index);
                assert!(!v.is_table_def_off(), "leaked D42B at {}", hb.token_index);
                assert!(
                    !matches!(
                        v.style_marker(),
                        Some((
                            wp_core::StyleMarkerKind::CharBeginOff
                                | wp_core::StyleMarkerKind::CharEndOff
                                | wp_core::StyleMarkerKind::ParaBeginOff1
                                | wp_core::StyleMarkerKind::ParaBeginOn2
                                | wp_core::StyleMarkerKind::ParaBeginOff2
                                | wp_core::StyleMarkerKind::ParaEndOff
                                | wp_core::StyleMarkerKind::OpenOff,
                            _
                        ))
                    ),
                    "leaked internal style marker {:02X}{:02X}",
                    v.group,
                    v.subgroup
                );
            }
        }
        // Confirm Heading 1, Tbl Def, and Col Def tokens ARE present in reveal_hits.
        let hit_labels: Vec<String> = view
            .reveal_hits
            .iter()
            .filter_map(|hb| doc.tokens().get(hb.token_index))
            .map(|t| {
                doc.reveal_label_for_token(t)
                    .unwrap_or_else(|| t.to_string())
            })
            .collect();
        assert!(hit_labels.iter().any(|s| s == "[Para Style: Heading 1]"), "{hit_labels:?}");
        assert!(hit_labels.iter().any(|s| s == "[Tbl Def]"), "{hit_labels:?}");
        assert!(hit_labels.iter().any(|s| s == "[Col Def]"), "{hit_labels:?}");
    }

    #[test]
    fn phase5_m3_type1_embedding_ps_and_pdf_export() {
        let renderer = PageRenderer::new();
        if renderer.catalog().face_count() == 0 {
            return;
        }
        let mut doc = Document::new();
        doc.insert_str("Embedded Type 1 test — € ™ © œ é ß");
        doc.insert_token(Token::HardPage);
        doc.insert_text_color(0x00, 0x66, 0x33);
        doc.insert_str("Page two color text");

        let opts = wp_core::ExportOptions {
            font_embed_mode: wp_core::FontEmbedMode::EmbedType1,
            page_subset: wp_core::PageSubset::All,
            reverse_order: false,
            emit_page_labels: true,
            metadata: wp_core::ExportMetadata {
                title: Some("Embed Test".to_string()),
                author: Some("wordexact".to_string()),
                ..wp_core::ExportMetadata::default()
            },
        };
        let ps1 = renderer
            .export_postscript_with_options(&doc, true, &opts)
            .expect("embedded PS");
        let ps2 = renderer
            .export_postscript_with_options(&doc, true, &opts)
            .expect("embedded PS repeat");
        assert_eq!(ps1, ps2);
        let ps_text = String::from_utf8(ps1).expect("PS is ASCII");
        assert!(ps_text.contains("%%DocumentSuppliedResources: font "));
        assert!(ps_text.contains("%%BeginResource: font "));
        assert!(ps_text.contains("%%EndResource\n"));
        assert!(ps_text.contains("0 0.40 0.20 setrgbcolor\n"));

        let pdf1 = renderer
            .export_pdf_with_options(&doc, true, &opts)
            .expect("embedded PDF");
        let pdf2 = renderer
            .export_pdf_with_options(&doc, true, &opts)
            .expect("embedded PDF repeat");
        assert_eq!(pdf1, pdf2);
        let pdf_text = String::from_utf8_lossy(&pdf1);
        assert!(pdf_text.contains("/FontDescriptor "));
        assert!(pdf_text.contains("/FontFile "));
        assert!(pdf_text.contains("/Length1 "));
        assert!(pdf_text.contains("/Length2 "));
        assert!(pdf_text.contains("/Length3 "));
        assert!(pdf_text.contains("/ToUnicode "));
        assert!(pdf_text.contains("/PageLabels "));
        assert!(pdf_text.contains("/Title (Embed Test)"));
        assert!(pdf_text.contains("0 0.40 0.20 rg 0 0.40 0.20 RG\n"));

        // Verify strict xref table byte offsets.
        let sx = pdf1
            .windows(b"startxref\n".len())
            .rposition(|w| w == b"startxref\n")
            .expect("startxref");
        let xref_off: usize = std::str::from_utf8(&pdf1[sx + 10..])
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let xref_lines: Vec<&str> = std::str::from_utf8(&pdf1[xref_off..sx])
            .unwrap()
            .lines()
            .collect();
        let count: usize = xref_lines[1].split_whitespace().nth(1).unwrap().parse().unwrap();
        for obj_id in 1..count {
            let off: usize = xref_lines[2 + obj_id][..10].parse().unwrap();
            let prefix = format!("{obj_id} 0 obj\n");
            assert!(pdf1[off..].starts_with(prefix.as_bytes()));
        }
    }

    #[test]
    fn phase5_m4_preferences_control_render_output_and_defaults_match() {
        let mut doc = Document::new();
        doc.toggle_attribute(wp_core::Attribute::Large);
        doc.insert_str("Hello world");
        doc.toggle_attribute(wp_core::Attribute::Large);
        doc.insert_table(
            2,
            1,
            None,
            &[
                "A".chars().map(Token::Char).collect(),
                "B".chars().map(Token::Char).collect(),
            ],
            None,
        );

        let renderer = PageRenderer::new();
        let def_cfg = RenderConfig {
            width_px: 850,
            height_px: 568,
            show_reveal_codes: true,
            ..RenderConfig::default()
        };
        let mut applied_default = RenderConfig {
            width_px: 850,
            height_px: 568,
            show_reveal_codes: true,
            ..RenderConfig::default()
        };
        applied_default.apply_preferences(&wp_core::Preferences::default());
        assert_eq!(def_cfg, applied_default);
        let base_buf = renderer.render(&doc, &def_cfg);

        // Custom preferences alter background, reveal pane, gridlines, diamonds, and size ratio.
        let mut prefs = wp_core::Preferences::default();
        wp_core::ColorScheme::WpBlue.apply_to(&mut prefs.colors);
        prefs.display.show_table_gridlines = false;
        prefs.display.reveal_show_spaces_as_diamonds = false;
        prefs.display.reveal_wrap_lines = false;
        prefs.font.size_ratios.large_pct = 150;
        let mut custom_cfg = def_cfg;
        custom_cfg.apply_preferences(&prefs);
        let custom_view = renderer.render_with_metrics(&doc, &custom_cfg);
        assert_ne!(custom_view.buffer.as_bytes(), base_buf.as_bytes());
        assert_eq!(custom_view.buffer.get_pixel(200, 10), [0, 0, 128, 255]);
        assert_eq!(
            custom_view.layout.lines[0].glyphs[0].style.size_50pt,
            900
        );
        // Bottom Reveal Codes pane uses WpBlue reveal_bg_rgb.
        assert_eq!(custom_view.buffer.get_pixel(10, 560), [0, 0, 102, 255]);
    }
}
