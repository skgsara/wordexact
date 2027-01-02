//! Pure-Rust software rendering and FreeType Type 1 font loading for `wordexact`.

mod baseline;
pub mod buffer;
mod bundled_fonts;
mod metrics_table;
pub mod fallback_glyphs;
pub mod font;
mod ft_ffi;
pub mod local_time;
pub mod renderer;
mod rules;
mod reveal;
mod sheet;
mod link_icons;
mod guides;
mod select;
pub mod show_symbols;
mod symbols;
pub mod t1;

pub use guides::Guides;
pub use buffer::PixelBuffer;
pub use fallback_glyphs::is_box_drawing_char;
pub use font::{
    FontCatalog, FontEngine, GlyphCacheStats, RasterMode, RasterizedGlyph,
    DEFAULT_GLYPH_CACHE_MAX_BYTES, DEFAULT_GLYPH_CACHE_MAX_ENTRIES, DETERMINISTIC_LOAD_FLAGS,
    GRAY_LOAD_FLAGS, MONO_LOAD_FLAGS,
};
pub use ft_ffi::FtError;
pub use sheet::page_tops_px;
pub use renderer::{
    reveal_codes_split_y, CanvasHit, DirtyRect, PageRenderer, PageScreenRect, RenderConfig,
    RenderedView, RevealHitBox, RowsMoved, ScaleRatio, ViewMode, INTER_PAGE_GAP_PX,
};

use thiserror::Error;

/// Errors produced by font loading or image export in `wp-render`.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("FreeType error: {0}")]
    FreeType(#[from] FtError),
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
                family: "bitstream charter".into(),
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

        // As in WP's window: the page is reversed where it is selected, and the pane shows [Select] in the
        // colors of the other codes, without a ground behind the letters.
        let split = (sel.split_y_px * 850 * 4) as usize;
        let dark = |r: &RenderedView, pane: bool| {
            let (page, rest) = r.buffer.as_bytes().split_at(split);
            let part = if pane { rest } else { page };
            part.chunks_exact(4).filter(|p| p[..3] == [0; 3]).count()
        };
        assert!(dark(&sel, false) > dark(&unsel, false) + 300);
        assert!(dark(&sel, true) > dark(&unsel, true));
        let colors = |r: &RenderedView| {
            let pane = r.buffer.as_bytes()[split..].chunks_exact(4).map(|p| p.to_vec());
            pane.collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(colors(&sel), colors(&unsel));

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

        // At viewport y = 50 (content y = 1100), verify the 9 px gap (5 black + 4 #C1C1C1) and the black first row of page 2.
        let sample_x = (view_gap.page_rects[0].x + 20) as u32;
        for row in 0..5 {
            assert_eq!(view_gap.buffer.get_pixel(sample_x, 50 + row), [0, 0, 0, 255]);
        }
        for row in 5..9 {
            assert_eq!(
                view_gap.buffer.get_pixel(sample_x, 50 + row),
                [193, 193, 193, 255]
            );
        }
        assert_eq!(view_gap.buffer.get_pixel(sample_x, 59), [0, 0, 0, 255]);
        assert_eq!(view_gap.buffer.get_pixel(sample_x, 60), [255, 255, 255, 255]);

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
        // In the last row of the header's room, from margin to margin.
        let sep_px = wp_core::Wpu(sep_wpu).to_pixels(100) as u32 - 1;
        assert_eq!(
            view_p2.buffer.get_pixel(120, sep_px),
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
                height_px: 1100,
                dpi: 100,
                show_reveal_codes: true,
                show_cursor: false,
                ..RenderConfig::default()
            },
        );
        // Black vertical table borders; the outer right one lies inside the last cell, as in WP.
        let top_y = view
            .layout
            .table_rules
            .iter()
            .map(|r| r.y0_wpu.min(r.y1_wpu))
            .min()
            .unwrap();
        let top_py = wp_core::Wpu(top_y).to_pixels(100) as u32;
        for wpu_x in [1200, 3800, 6400, 9000 - 16] {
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
        assert_eq!(view.buffer.get_pixel(749, top_py), [0, 0, 0, 255]);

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
            booklet: None,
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
        let mut plain = wp_core::Preferences::default();
        // A rendering on its own has no marks of the proofreader; the window has them, as in WP.
        plain.proofing.spell_as_you_go = false;
        plain.proofing.grammar_as_you_go = false;
        applied_default.apply_preferences(&plain);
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

    #[test]
    fn lazy_afm_loading_and_bounded_glyph_lru_evict_properly() {
        let sys_type1 = PathBuf::from("/usr/share/fonts/X11/Type1");
        if !sys_type1.is_dir() {
            return;
        }
        let catalog = FontCatalog::from_dirs(&[sys_type1]);
        assert!(catalog.face_count() > 0);
        // Header-only startup scan must leave zero full AFMs parsed.
        assert_eq!(catalog.loaded_afm_count(), 0);
        assert_eq!(catalog.face_cache_len(), 0);

        let style = FontStyle {
            family: "bitstream charter".into(),
            bold: false,
            italic: false,
            size_50pt: 600,
        };
        let _ = wp_core::layout::FontMetricsProvider::char_advance_wpu(&catalog, &style, 'A');
        assert_eq!(catalog.loaded_afm_count(), 1);

        // Enforce tiny LRU bounds and rasterize 26 glyphs + repeat hits.
        catalog.set_glyph_cache_limits(8, 256);
        for ch in 'A'..='Z' {
            let _ = catalog.rasterize_glyph(&style, 100, RasterMode::Monochrome, ch);
        }
        // Repeat last glyph to register a guaranteed cache hit.
        let _ = catalog.rasterize_glyph(&style, 100, RasterMode::Monochrome, 'Z');
        let stats = catalog.glyph_cache_stats();
        assert!(stats.entries <= 8, "entries {} > 8", stats.entries);
        assert!(stats.bytes <= 256, "bytes {} > 256", stats.bytes);
        assert!(stats.evictions > 0, "expected LRU evictions: {stats:?}");
        assert!(stats.hits > 0, "expected LRU hit: {stats:?}");
        assert!(stats.misses >= 26, "expected >= 26 misses: {stats:?}");
        assert!(catalog.face_cache_len() <= 8);
    }

    #[test]
    fn caret_blink_and_incremental_render_match_cold_render_byte_for_byte() {
        let mut doc = Document::new();
        for p in 0..45 {
            doc.insert_str(&format!("Paragraph {p:02} sample text for reveal windowing.\n"));
        }
        doc.set_cursor(doc.min_cursor() + 10);

        let renderer = PageRenderer::new();
        let mut cache = wp_core::PagedLayout::new();
        let mut view: Option<RenderedView> = None;

        let mut cfg = RenderConfig {
            width_px: 850,
            height_px: 568,
            show_reveal_codes: true,
            show_cursor: true,
            ..RenderConfig::default()
        };

        let assert_matches_cold = |doc: &Document,
                                   cfg: &RenderConfig,
                                   cache: &mut wp_core::PagedLayout,
                                   view: &mut Option<RenderedView>,
                                   step: &str|
         -> DirtyRect {
            let dirty = renderer.render_with_cache_into(doc, cfg, cache, view);
            let cold = renderer.render(doc, cfg);
            assert_eq!(
                view.as_ref().unwrap().buffer.as_bytes(),
                cold.as_bytes(),
                "pixel mismatch at {step}"
            );
            dirty
        };

        // Initial cold paint.
        assert_matches_cold(&doc, &cfg, &mut cache, &mut view, "initial");

        // Caret-only blink hide/show matches cold render byte-for-byte with w == 1.
        let hide_dirty = view.as_mut().unwrap().set_caret_visible(false).expect("hide");
        assert_eq!(hide_dirty.w, 1);
        let cold_hidden = renderer.render(
            &doc,
            &RenderConfig {
                show_cursor: false,
                ..cfg
            },
        );
        assert_eq!(
            view.as_ref().unwrap().buffer.as_bytes(),
            cold_hidden.as_bytes(),
            "hidden caret mismatch"
        );
        let show_dirty = view.as_mut().unwrap().set_caret_visible(true).expect("show");
        assert_eq!(show_dirty.w, 1);
        let cold_shown = renderer.render(&doc, &cfg);
        assert_eq!(
            view.as_ref().unwrap().buffer.as_bytes(),
            cold_shown.as_bytes(),
            "shown caret mismatch"
        );
        assert_eq!(view.as_mut().unwrap().set_caret_visible(true), None);

        // Typing (Fast Path B dirty band) matches cold render.
        for ch in "INSERTED ".chars() {
            doc.insert_char(ch);
            let d = assert_matches_cold(&doc, &cfg, &mut cache, &mut view, "typing");
            assert!(!d.is_empty());
        }

        // Backspace matches cold render.
        for _ in 0..4 {
            doc.delete_backward();
            let _ = assert_matches_cold(&doc, &cfg, &mut cache, &mut view, "backspace");
        }

        // Cursor move to EOF (> 40 paragraphs exercises Reveal Codes win_start > 0!).
        doc.move_cursor_doc_end();
        let _ = assert_matches_cold(&doc, &cfg, &mut cache, &mut view, "cursor EOF");

        // Selection toggle matches cold render.
        let cur = doc.cursor();
        cfg.selection = Some((cur - 12, cur));
        let _ = assert_matches_cold(&doc, &cfg, &mut cache, &mut view, "selection");

        // Clear selection and move back with document pane only.
        cfg.selection = None;
        cfg.show_reveal_codes = false;
        doc.move_cursor_doc_start();
        let _ = assert_matches_cold(&doc, &cfg, &mut cache, &mut view, "no reveal start");

        // Scroll change matches cold render.
        cfg.scroll_y_px = 320;
        let _ = assert_matches_cold(&doc, &cfg, &mut cache, &mut view, "scrolled");
        cfg.scroll_y_px = 0;
        let _ = assert_matches_cold(&doc, &cfg, &mut cache, &mut view, "scroll reset");

        // Verify local typing dirty band without Reveal Codes is strictly smaller than full height.
        doc.insert_char('!');
        let d_local = assert_matches_cold(&doc, &cfg, &mut cache, &mut view, "local dirty band");
        assert!(
            d_local.h < cfg.height_px as i32,
            "expected strict vertical dirty band, got {d_local:?}"
        );
    }

    /// In Draft view a box that reached below the last line stayed on the screen when deleted.
    #[test]
    fn draft_view_shows_and_clears_boxes_below_the_text() {
        let renderer = PageRenderer::new();
        let cfg = RenderConfig { view_mode: ViewMode::Draft, show_reveal_codes: false, ..RenderConfig::default() };
        let line = |doc: &mut Document| doc.insert_str("a line\n");
        for page_break in [false, true] {
            let mut doc = Document::new();
            line(&mut doc);
            let def = wp_core::GraphicsBoxDef { width_wpu: 2400, height_wpu: 3000, ..Default::default() };
            doc.insert_text_box(&"text in the box".chars().map(Token::Char).collect::<Vec<_>>(), def, None);
            line(&mut doc);
            if page_break {
                doc.insert_token(Token::HardPage);
                line(&mut doc);
            }
            let mut cache = wp_core::PagedLayout::new();
            let mut view = None;
            let mut check = |doc: &Document, step: &str| {
                renderer.render_with_cache_into(doc, &cfg, &mut cache, &mut view);
                let cold = renderer.render(doc, &cfg);
                assert_eq!(view.as_ref().unwrap().buffer.as_bytes(), cold.as_bytes(), "{step}");
                view.as_ref().unwrap().page_rects.clone()
            };
            let with_box = check(&doc, "with the box");
            // The strip of the page holds the whole box.
            assert!(with_box[0].h >= wp_core::Wpu(3000).to_pixels(cfg.dpi));
            let is_box = |t: &Token| matches!(t, Token::RawVariable(v) if v.group == 0xDF);
            doc.set_cursor(doc.tokens().iter().position(is_box).unwrap());
            doc.delete_forward();
            let without = check(&doc, "without the box");
            assert!(without[0].h < with_box[0].h);
        }
    }

    #[test]
    fn phase8_bundled_freetype_version_integer_scaling_and_overflow_guards() {
        let engine = FontEngine::new().expect("FreeType initializes");
        if cfg!(feature = "bundled-freetype") {
            assert_eq!(engine.freetype_version(), (2, 13, 2));
        }
        let renderer = PageRenderer::new();
        if cfg!(feature = "bundled-freetype") {
            assert_eq!(renderer.freetype_version(), Some((2, 13, 2)));
        }

        // PixelBuffer::try_new rejects overflow dimensions cleanly on both 32- and 64-bit targets.
        assert!(PixelBuffer::try_new(u32::MAX, 4).is_none());
        assert!(PixelBuffer::try_new(i32::MAX as u32, i32::MAX as u32).is_none());
        assert!(PixelBuffer::try_new(i32::MAX as u32 + 1, 1).is_none());
        #[cfg(target_pointer_width = "32")]
        assert!(PixelBuffer::try_new(65_536, 65_536).is_none());
        assert!(PixelBuffer::try_new(4, 4).is_some());

        // ScaleRatio exact rational arithmetic and half-away-from-zero rounding.
        assert_eq!(ScaleRatio::new(150, 100), ScaleRatio { num: 3, den: 2 });
        assert_eq!(ScaleRatio::from_percent(25), ScaleRatio { num: 1, den: 4 });
        assert_eq!(ScaleRatio::from_percent(400), ScaleRatio { num: 4, den: 1 });
        // WP 8.1's zoom steps (note 29, section 6.1): a whole number of WPU per pixel.
        for (pct, q, r) in [(100u16, 12u32, 100u32), (75, 16, 75), (150, 8, 150), (110, 11, 109), (130, 9, 133), (180, 7, 171), (70, 17, 70), (50, 24, 50), (200, 6, 200), (250, 5, 240)] {
            assert_eq!(ScaleRatio::wpu_per_pixel(pct), q, "{pct} %");
            assert_eq!(ScaleRatio::from_percent(pct), ScaleRatio::new(12, q), "{pct} %");
            assert_eq!(ScaleRatio::from_percent(pct).text_dpi(100), r, "{pct} %");
        }
        // 115, 120 and 125 % look the same.
        assert_eq!(ScaleRatio::from_percent(115), ScaleRatio::from_percent(125));
        assert_eq!(ScaleRatio::from_percent(115), ScaleRatio::from_percent(120));
        assert_eq!(ScaleRatio::ONE.text_dpi(100), 100);
        assert_eq!(ScaleRatio::new(1, 2).scale_i32(1), 1);
        assert_eq!(ScaleRatio::new(1, 2).scale_i32(-1), -1);
        assert_eq!(ScaleRatio::new(3, 2).scale_i32(3), 5);
        assert_eq!(ScaleRatio::new(3, 2).scale_i32(-3), -5);
        assert_eq!(ScaleRatio::new(1, 2).scale_u32(3), 2);
        assert_eq!(ScaleRatio::ONE.unscale_px_to_wpu(100, 100), 1200);
        assert_eq!(ScaleRatio::from_percent(200).unscale_px_to_wpu(200, 100), 1200);

        let fit = ScaleRatio::fit(826, 576, 850, 1100);
        assert_eq!(fit.scale_u32(850), 445);
        assert_eq!(fit.scale_u32(1100), 576);
        assert_eq!(fit.scale_u32(100), 52);

        // Reveal codes split divider integer basis points.
        assert_eq!(reveal_codes_split_y(600, 2800), 432);
        assert_eq!(reveal_codes_split_y(568, 2800), 409);

        // The slopes of a pointed code, from WP 8.1's window: one column a row, 6 at the corners.
        let inset: Vec<i32> = (0..18).map(|row| buffer::reveal_chip_tip_inset(row, 18)).collect();
        assert_eq!(inset, [6, 5, 4, 3, 2, 1, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6]);
    }

    /// WP shows each line of the text as one row, with `SRt` in place of the space at its end, and does not
    /// wrap rows at the window.
    #[test]
    fn rows_of_reveal_codes_are_the_lines_of_the_text() {
        let renderer = PageRenderer::new();
        let mut doc = Document::new();
        doc.insert_str(&"several words that fill some lines ".repeat(8));
        doc.insert_str("\nlast");
        doc.set_cursor(doc.min_cursor());
        let cfg = RenderConfig {
            width_px: 400,
            height_px: 900,
            show_reveal_codes: true,
            reveal_codes_ratio_bps: 5000,
            ..RenderConfig::default()
        };
        let view = renderer.render_with_metrics(&doc, &cfg);
        let lines = &view.document_layout.pages[0].lines;
        assert!(lines.len() > 3);
        for (k, pair) in lines.windows(2).enumerate() {
            let row_of = |tok: usize| {
                let hit = view.reveal_hits.iter().find(|h| h.token_index == tok).expect("shown");
                (hit.y, hit.x)
            };
            let (y, x) = row_of(pair[1].start_token);
            assert_eq!((y - row_of(pair[0].start_token).0, x), (19, 0), "line {k}");
            // The return at the end of the line stands in its row.
            assert!(row_of(pair[0].end_token - 1).0 < y, "line {k}");
        }
    }

    #[test]
    fn phase9_m1_draft_twopage_and_procedural_box_glyphs() {
        // Box Drawing procedural fallback must produce crisp 1-bit ink pixels with zero fonts.
        let empty_cat = FontCatalog::empty();
        let style = FontStyle {
            family: "Courier-WP".into(),
            bold: false,
            italic: false,
            size_50pt: 600,
        };
        assert!(empty_cat
            .rasterize_glyph(&style, 100, RasterMode::Monochrome, 'A')
            .is_none());
        let corner = empty_cat
            .rasterize_glyph(&style, 100, RasterMode::Monochrome, '┌')
            .expect("procedural Box Drawing glyph");
        assert!(corner.coverage.iter().any(|&v| v == 255));
        assert!(corner.coverage.iter().all(|&v| v == 0 || v == 255));

        let mut doc = Document::new();
        let hdr: Vec<Token> = "HEADER-OMIT-DRAFT".chars().map(Token::Char).collect();
        doc.insert_header_footer(
            HeaderFooterKind::HeaderA,
            HeaderFooterOccurrence::Every,
            &hdr,
        );
        doc.insert_str("Page one text ┌─┐");
        doc.insert_token(Token::HardPage);
        doc.insert_str("Page two text π∑≤∞");

        let renderer = PageRenderer::new();
        let draft_cfg = RenderConfig {
            width_px: 850,
            height_px: 600,
            view_mode: ViewMode::Draft,
            show_reveal_codes: false,
            ..RenderConfig::default()
        };
        let draft_view = renderer.render_with_metrics(&doc, &draft_cfg);
        assert_eq!(draft_view.page_rects.len(), 2);
        assert!(draft_view.document_layout.pages[0].ended_by_hard_page);
        assert!(draft_view.page_rects[0].content_y_offset_wpu > 0);
        // Hard-page break in Draft View draws double horizontal rules in [64, 64, 64, 255].
        let gy = draft_view.page_rects[0].y + draft_view.page_rects[0].h;
        assert!(draft_view
            .buffer
            .as_bytes()
            .chunks_exact(4)
            .any(|px| px == [64, 64, 64, 255]));
        let row2 = ((gy + 2) as usize * 850 + (draft_view.page_rects[0].x + 20) as usize) * 4;
        let row5 = ((gy + 5) as usize * 850 + (draft_view.page_rects[0].x + 20) as usize) * 4;
        assert_eq!(&draft_view.buffer.as_bytes()[row2..row2 + 4], &[64, 64, 64, 255]);
        assert_eq!(&draft_view.buffer.as_bytes()[row5..row5 + 4], &[64, 64, 64, 255]);

        let two_cfg = RenderConfig {
            width_px: 900,
            height_px: 600,
            view_mode: ViewMode::TwoPage,
            show_reveal_codes: false,
            page_index: Some(0),
            ..RenderConfig::default()
        };
        let two_view = renderer.render_with_metrics(&doc, &two_cfg);
        assert_eq!(two_view.page_rects.len(), 2);
        assert!(two_view.page_rects[1].x > two_view.page_rects[0].x + two_view.page_rects[0].w);
        assert_eq!(
            two_view
                .page_rect_for_point(two_view.page_rects[0].x + 5, two_view.page_rects[0].y + 5)
                .map(|r| r.page_index),
            Some(0)
        );
        assert_eq!(
            two_view
                .page_rect_for_point(two_view.page_rects[1].x + 5, two_view.page_rects[1].y + 5)
                .map(|r| r.page_index),
            Some(1)
        );
    }

    #[test]
    fn phase9_m2_render_watermark_footnote_comment_hyperlink_and_chips() {
        let mut doc = Document::new();
        doc.insert_watermark(
            wp_core::WatermarkKind::WatermarkA,
            HeaderFooterOccurrence::Every,
            &[Token::Char('W'), Token::Char('M'), Token::Char('K')],
            Some(25),
        );
        doc.insert_comment(&[Token::Char('H'), Token::Char('i')]);
        doc.insert_str("Lead ");
        doc.insert_footnote(&[Token::Char('F'), Token::Char('N')]);
        doc.insert_str(" ");
        doc.insert_hyperlink(
            &wp_core::HyperlinkDef {
                target: "https://example.org".to_string(),
                bookmark: String::new(),
            },
            "Link",
        );
        let b_start = doc.min_cursor();
        doc.insert_selected_bookmark("bm", b_start, b_start + 4);

        let renderer = PageRenderer::new();
        let cfg = RenderConfig {
            width_px: 850,
            height_px: 1120,
            show_reveal_codes: false,
            show_comments: true,
            ..RenderConfig::default()
        };
        let view = renderer.render_with_metrics(&doc, &cfg);
        assert_eq!(view.layout.watermark_lines.len(), 1);
        assert_eq!(view.layout.footnote_rules.len(), 1);
        assert_eq!(view.layout.comments.len(), 1);
        assert_eq!(view.layout.hyperlinks.len(), 1);

        // The icon of the comment stands at the left edge of the paper, in the middle of the line, where it can
        // be clicked.
        let cm = &view.layout.comments[0];
        let rect = &view.page_rects[0];
        let (bx, by) = (rect.x + 6, rect.y + wp_core::Wpu(cm.y_top_wpu).to_pixels(100) + 7);
        let blue = |v: &RenderedView| (0..20).any(|dx| v.buffer.get_pixel((rect.x + dx) as u32, by as u32) == [0, 0, 200, 255]);
        assert!(blue(&view));
        let hit_cm = view.comment_at_px(bx, by).expect("expected comment bubble hit");
        assert_eq!(hit_cm.comment_pid, cm.comment_pid);

        // Hiding comments omits the bubble and disables hit-testing.
        let cfg_nocm = RenderConfig {
            show_comments: false,
            ..cfg
        };
        let view_nocm = renderer.render_with_metrics(&doc, &cfg_nocm);
        assert!(!blue(&view_nocm));
        assert!(view_nocm.comment_at_px(bx, by).is_none());

        // Verify hyperlink button hit-testing and raised bevel presence.
        let hl = &view.layout.hyperlinks[0];
        let hx = rect.x + wp_core::Wpu((hl.x0_wpu + hl.x1_wpu) / 2).to_pixels(100);
        let hy = rect.y + wp_core::Wpu((hl.y0_wpu + hl.y1_wpu) / 2).to_pixels(100);
        let hit_hl = view.hyperlink_at_px(hx, hy).expect("expected hyperlink hit");
        assert_eq!(hit_hl.target, "https://example.org");

        // Verify Reveal Codes renders paired chips without crashing on M2 off/end tokens.
        let rv = renderer.render_with_metrics(
            &doc,
            &RenderConfig {
                show_reveal_codes: true,
                height_px: 600,
                ..cfg
            },
        );
        assert!(rv.show_reveal_codes);
        assert!(!rv.reveal_hits.is_empty());
    }

    #[test]
    fn phase9_m3_render_graphics_vector_chart_eq_and_floating_cell() {
        let mut doc = Document::new();
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 4, 4);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&vec![42u8, 98, 168, 255].into_iter().cycle().take(64).collect::<Vec<_>>())
                .unwrap();
        }
        doc.insert_image_box(
            &png_bytes,
            wp_core::GraphicsBoxDef {
                kind: wp_core::GraphicsBoxKind::Image,
                wrap: wp_core::BoxWrapType::NeitherSide,
                width_wpu: 1200,
                height_wpu: 900,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        let scene = wp_core::VectorScene {
            width_wpu: 1800,
            height_wpu: 1200,
            bg_rgb: Some([250, 250, 250]),
            shapes: vec![wp_core::VectorShape::Ellipse {
                cx: 900,
                cy: 600,
                rx: 400,
                ry: 300,
                fill_rgb: Some([196, 74, 54]),
                stroke_rgb: Some([0, 0, 0]),
                stroke_wpu: 18,
                dash: 0,
            }],
        };
        doc.insert_vector_box(
            &scene,
            wp_core::GraphicsBoxDef {
                kind: wp_core::GraphicsBoxKind::VectorDrawing,
                wrap: wp_core::BoxWrapType::NeitherSide,
                width_wpu: 1800,
                height_wpu: 1200,
                ..Default::default()
            },
            None,
        );
        doc.insert_equation_box(
            "x = {-b +- SQRT {b^2 - 4ac}} OVER {2a}",
            wp_core::GraphicsBoxDef {
                kind: wp_core::GraphicsBoxKind::Equation,
                wrap: wp_core::BoxWrapType::NeitherSide,
                width_wpu: 2400,
                height_wpu: 900,
                ..Default::default()
            },
            false,
            None,
        );
        doc.insert_floating_cell("FC1", "42*2", wp_core::CellNumberFormat::Currency(2));

        let renderer = PageRenderer::new();
        let cfg = RenderConfig {
            width_px: 850,
            height_px: 700,
            dpi: 100,
            show_reveal_codes: true,
            ..RenderConfig::default()
        };
        let rv = renderer.render_with_metrics(&doc, &cfg);
        assert_eq!(rv.layout.graphics_boxes.len(), 3);
        let has_blue = rv
            .buffer
            .as_bytes()
            .chunks_exact(4)
            .any(|px| px[0] == 42 && px[1] == 98 && px[2] == 168);
        let has_red = rv
            .buffer
            .as_bytes()
            .chunks_exact(4)
            .any(|px| px[0] == 196 && px[1] == 74 && px[2] == 54);
        assert!(has_blue, "raster PNG box should render blue pixels");
        assert!(has_red, "WPG 2.0 ellipse should render red pixels");
        assert!(rv.reveal_hits.len() >= 3);
    }

    #[test]
    fn phase9_m4_spell_as_you_go_squiggle_and_invalidation() {
        let mut doc = Document::new();
        doc.insert_str("Teh recieve ");
        doc.insert_merge_field("Name");

        let mut renderer = PageRenderer::new();
        let mut cfg = RenderConfig {
            width_px: 850,
            height_px: 400,
            dpi: 100,
            show_reveal_codes: true,
            show_spell_as_you_go: false,
            show_symbols: false,
            ..RenderConfig::default()
        };
        let count_spell_red = |view: &RenderedView| -> usize {
            view.buffer
                .as_bytes()
                .chunks_exact(4)
                .filter(|px| px[0] == 220 && px[1] == 20 && px[2] == 20)
                .count()
        };

        let mut cache = wp_core::PagedLayout::new();
        let mut view = None;
        renderer.render_with_cache_into(&doc, &cfg, &mut cache, &mut view);
        assert_eq!(
            count_spell_red(view.as_ref().unwrap()),
            0,
            "default show_spell_as_you_go=false must draw zero red squiggle pixels"
        );
        assert!(doc.reveal_codes_string().contains("[MRG: FIELD]Name[MRG: FIELD]"));

        cfg.show_spell_as_you_go = true;
        renderer.render_with_cache_into(&doc, &cfg, &mut cache, &mut view);
        let before = count_spell_red(view.as_ref().unwrap());
        assert!(before > 0, "expected red squiggle pixels when enabled");

        // Adding a flagged word must bump spell_dict_rev and repaint the cached buffer.
        renderer.spell_dictionary_mut().add_user_word("recieve");
        renderer.render_with_cache_into(&doc, &cfg, &mut cache, &mut view);
        let after = count_spell_red(view.as_ref().unwrap());
        assert!(
            after < before,
            "expected fewer red squiggle pixels after add_user_word (before={before}, after={after})"
        );
    }
}
