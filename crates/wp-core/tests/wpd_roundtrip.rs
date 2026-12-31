use std::path::PathBuf;
use wp_core::{
    parse_header, parse_wpd, Attribute, Document, Token, Wpu, WPD_DEFAULT_INDEX_AREA_PTR,
    WPD_FILE_SIZE_OFFSET,
};

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

#[test]
fn minimal_hello_fixture_loads_edits_and_round_trips() {
    let bytes = std::fs::read(fixture_path("minimal_hello.wpd")).expect("read fixture");
    let header = parse_header(&bytes).expect("parse header");
    assert_eq!(header.product_type, 1);
    assert_eq!(header.file_type, 10);
    assert_eq!(header.major_version, 2);
    assert_eq!(header.minor_version, 1);
    assert_eq!(header.index_area_ptr, WPD_DEFAULT_INDEX_AREA_PTR);

    let file_size = u32::from_le_bytes(
        bytes[WPD_FILE_SIZE_OFFSET..WPD_FILE_SIZE_OFFSET + 4]
            .try_into()
            .unwrap(),
    ) as usize;
    assert_eq!(file_size, bytes.len());

    let mut doc = Document::from_wpd_bytes(&bytes).expect("load fixture");
    assert_eq!(doc.open_style_prefix_len(), 2);
    assert_eq!(doc.cursor(), 2);
    assert!(!doc.move_cursor_left()); // locked right of Open Style
    assert_eq!(doc.plain_text(), "Hello from wordexact!\n\tSecond line.\n");
    assert!(doc.reveal_codes_string().contains("[Bold On]Hello[Bold Off]"));
    assert!(doc.reveal_codes_string().contains("[Italic On]wordexact[Italic Off]"));
    assert!(doc.reveal_codes_string().contains("[Tab]"));

    let out = doc.to_wpd_bytes();
    assert_eq!(out, bytes);

    // Edit at the end and verify round-trip stability.
    doc.move_cursor_doc_end();
    doc.insert_str("Done.");
    let edited_bytes = doc.to_wpd_bytes();
    let edited_reload = Document::from_wpd_bytes(&edited_bytes).expect("reload edited");
    assert_eq!(
        edited_reload.plain_text(),
        "Hello from wordexact!\n\tSecond line.\nDone."
    );
    assert_eq!(edited_reload.tokens(), doc.tokens());
}

#[test]
fn margins_and_attrs_fixture_preserves_geometry_attrs_and_intl_chars() {
    let bytes = std::fs::read(fixture_path("margins_and_attrs.wpd")).expect("read fixture");
    let doc = Document::from_wpd_bytes(&bytes).expect("load fixture");

    assert_eq!(doc.page().margin_left, Wpu(1500));
    assert_eq!(doc.page().margin_right, Wpu(1500));
    assert_eq!(doc.page().margin_top, Wpu(900));
    assert_eq!(doc.page().margin_bottom, Wpu(1200));

    let text = doc.plain_text();
    assert!(text.contains("Margins & Attributes"));
    assert!(text.contains("Double Strike SmallCaps"));
    assert!(text.contains("café résumé über Straße piñata — ©"));

    let tokens = doc.tokens();
    assert!(tokens.contains(&Token::AttrOn(Attribute::Underline)));
    assert!(tokens.contains(&Token::AttrOn(Attribute::DoubleUnderline)));
    assert!(tokens.contains(&Token::AttrOn(Attribute::Strikeout)));
    assert!(tokens.contains(&Token::AttrOn(Attribute::SmallCaps)));
    assert!(tokens.contains(&Token::ExtendedChar { set: 4, char_num: 34 })); // '—'
    assert!(tokens.contains(&Token::ExtendedChar { set: 4, char_num: 23 })); // '©'

    let reserialized = doc.to_wpd_bytes();
    assert_eq!(reserialized, bytes);

    let reparsed = parse_wpd(&reserialized).expect("reparse");
    assert_eq!(reparsed.prefix.packets.len(), 4);
    assert_eq!(reparsed.tokens, doc.tokens());
}

#[test]
fn scratch_document_round_trips_through_wpd_bytes() {
    let mut doc = Document::new();
    doc.insert_token(Token::MarginLeft(Wpu(1800)));
    doc.insert_token(Token::AttrOn(Attribute::Bold));
    doc.insert_str("Clean room");
    doc.insert_token(Token::AttrOff(Attribute::Bold));
    doc.insert_char('\t');
    doc.insert_str("test\n");

    let bytes = doc.to_wpd_bytes();
    let loaded = Document::from_wpd_bytes(&bytes).expect("load scratch");
    assert_eq!(loaded.plain_text(), "Clean room\ttest\n");
    assert_eq!(loaded.page().margin_left, Wpu(1800));
    assert_eq!(loaded.open_style_prefix_len(), 2);
    assert_eq!(loaded.wpd_prefix().unwrap().packets.len(), 9);

    // Second save must be byte-for-byte identical.
    assert_eq!(loaded.to_wpd_bytes(), bytes);
}

#[test]
fn phase2_gate_fixture_round_trips_and_layouts_cleanly() {
    let bytes = std::fs::read(fixture_path("phase2_gate.wpd")).expect("read phase2_gate.wpd");
    let doc = Document::from_wpd_bytes(&bytes).expect("parse phase2_gate.wpd");

    assert_eq!(doc.to_wpd_bytes(), bytes);
    assert_eq!(doc.page().margin_left, Wpu(1200));
    assert_eq!(doc.page().margin_right, Wpu(1200));
    assert_eq!(doc.page().margin_top, Wpu(1200));
    assert_eq!(doc.page().margin_bottom, Wpu(1200));

    let text = doc.plain_text();
    assert!(text.contains("wordexact Phase 2 Layout Gate"));
    assert!(text.contains("WP 8.1 Parity"));
    assert!(text.contains("clean-room"));
    assert!(text.contains("café résumé über Straße piñata — ©"));
    assert!(doc.tokens().contains(&Token::HardSpace));
    assert!(doc.tokens().contains(&Token::Tab));
    assert!(doc.tokens().contains(&Token::AttrOn(Attribute::Large)));
    assert!(doc.tokens().contains(&Token::AttrOn(Attribute::Bold)));
    assert!(doc.tokens().contains(&Token::AttrOn(Attribute::Italic)));
    assert!(doc.tokens().contains(&Token::AttrOn(Attribute::Underline)));
    assert!(doc.tokens().contains(&Token::AttrOn(Attribute::DoubleUnderline)));
    assert!(doc.tokens().contains(&Token::AttrOn(Attribute::Strikeout)));
    assert!(doc.tokens().contains(&Token::AttrOn(Attribute::SmallCaps)));

    let layout = wp_core::layout_document(
        &doc,
        &wp_core::FallbackMetrics,
        &wp_core::LayoutOptions::default(),
    );
    assert!(layout.lines.len() >= 10, "expected multi-line wrapped layout");
    assert_eq!(layout.lines[0].line_height_wpu, 264); // Large (14.4pt) = 240 + 24 WPU
}

#[test]
fn phase5_multipage_fixture_round_trips_and_paginates() {
    let bytes = std::fs::read(fixture_path("phase5_multipage.wpd")).expect("read phase5_multipage.wpd");
    let doc = Document::from_wpd_bytes(&bytes).expect("parse phase5_multipage.wpd");
    assert_eq!(doc.to_wpd_bytes(), bytes);
    assert_eq!(doc.wpd_prefix().unwrap().packets.len(), 6);

    let dl = wp_core::layout_document_pages(
        &doc,
        &wp_core::FallbackMetrics,
        &wp_core::LayoutOptions::default(),
    );
    assert_eq!(dl.page_count(), 3);
    assert_eq!(dl.pages[0].lines.len(), 44);
    assert_eq!(dl.pages[1].lines.len(), 2);
    assert_eq!(dl.pages[2].lines.len(), 1);
    assert_eq!(dl.pages[0].header_lines[0].text(), "wordexact Phase 5 — Page 1 of 3");
    assert_eq!(dl.pages[1].header_lines[0].text(), "wordexact Phase 5 — Page 2 of 3");
    assert!(dl.pages[2].header_lines.is_empty());
    assert_eq!(dl.pages[0].footer_lines[0].text(), "Confidential — Multi-Page Layout Gate");
    assert_eq!(dl.pages[1].footer_lines[0].text(), "Confidential — Multi-Page Layout Gate");
    assert_eq!(dl.pages[2].footer_lines[0].text(), "Confidential — Multi-Page Layout Gate");
    assert!(dl.pages[0].page_number_line.is_none());
    assert_eq!(dl.pages[1].page_number_line.as_ref().unwrap().text(), "2");
    assert_eq!(dl.pages[2].page_number_line.as_ref().unwrap().text(), "3");
    for page_idx in [1, 2] {
        assert_eq!(dl.pages[page_idx].body_bottom_wpu, 11576);
        assert_eq!(dl.pages[page_idx].footer_lines[0].y_top_wpu, 11776);
        assert_eq!(
            dl.pages[page_idx].page_number_line.as_ref().unwrap().y_top_wpu,
            11776
        );
    }

    let pdf = wp_core::export_pdf_document(&dl);
    assert!(pdf.starts_with(b"%PDF-1.4\n"));
    assert!(pdf.ends_with(b"%%EOF\n"));
}

#[test]
fn phase5_m2_fixture_round_trips_and_layouts() {
    let bytes = std::fs::read(fixture_path("phase5_m2_tables_cols_styles.wpd"))
        .expect("read phase5_m2_tables_cols_styles.wpd");
    let doc = Document::from_wpd_bytes(&bytes).expect("parse phase5_m2_tables_cols_styles.wpd");
    assert_eq!(doc.to_wpd_bytes(), bytes);
    let style_names: Vec<String> = doc.styles().into_iter().map(|s| s.name).collect();
    assert!(style_names.contains(&"Heading 1".to_string()), "{style_names:?}");
    assert!(style_names.contains(&"EmphChar".to_string()), "{style_names:?}");
    assert!(style_names.contains(&"CalloutPara".to_string()), "{style_names:?}");

    let dl = wp_core::layout_document_pages(
        &doc,
        &wp_core::FallbackMetrics,
        &wp_core::LayoutOptions::default(),
    );
    assert_eq!(dl.page_count(), 2);
    assert!(!dl.pages[0].table_rules.is_empty());
    assert!(!dl.pages[1].table_rules.is_empty());
    assert_eq!(dl.pages[0].lines[0].text(), "WordExact Phase 5 Milestone 2");
    assert_eq!(dl.pages[0].lines[0].justification, wp_core::Justification::Center);
    assert!(dl.pages[0]
        .lines
        .iter()
        .any(|l| l.text() == "Newspaper col 2 line" && l.x_start_wpu == 5400));
    assert!(dl.pages[0]
        .lines
        .iter()
        .any(|l| l.text() == "Balanced three" && l.x_start_wpu == 5400));
    assert!(dl.pages[0]
        .lines
        .iter()
        .any(|l| l.text() == "P-R1C2" && l.x_start_wpu == 5400));
    assert!(dl.pages[1].lines.iter().any(|l| l.text() == "S5C1"));
    assert!(dl.pages[1].lines.iter().any(|l| l.text() == "S6C3"));

    let ps = wp_core::export_postscript_document(&dl);
    assert!(ps.starts_with(b"%!PS-Adobe-3.0\n"));
    let pdf = wp_core::export_pdf_document(&dl);
    assert!(pdf.starts_with(b"%PDF-1.4\n"));
    assert!(pdf.ends_with(b"%%EOF\n"));
}

#[test]
fn phase5_m3_fixture_round_trips_layouts_and_exports() {
    let bytes = std::fs::read(fixture_path("phase5_m3_export_layout.wpd"))
        .expect("read phase5_m3_export_layout.wpd");
    let doc = Document::from_wpd_bytes(&bytes).expect("parse phase5_m3_export_layout.wpd");
    assert_eq!(doc.to_wpd_bytes(), bytes);
    let rc = doc.reveal_codes_string();
    assert!(rc.contains("[Font Size:18pt]"), "missing 18pt font size code: {rc}");
    assert!(rc.contains("[Font Size:10pt]"), "missing 10pt font size code: {rc}");
    assert!(rc.contains("[Font Size:14pt]"), "missing 14pt font size code: {rc}");

    let dl = wp_core::layout_document_pages(
        &doc,
        &wp_core::FallbackMetrics,
        &wp_core::LayoutOptions::default(),
    );
    assert_eq!(dl.page_count(), 3);
    assert_eq!((dl.pages[0].page_width_wpu, dl.pages[0].page_height_wpu), (10_200, 13_200));
    assert_eq!((dl.pages[1].page_width_wpu, dl.pages[1].page_height_wpu), (13_200, 10_200));
    assert_eq!((dl.pages[2].page_width_wpu, dl.pages[2].page_height_wpu), (10_200, 13_200));
    assert!(!dl.pages[0].table_rules.is_empty());
    assert!(dl.pages[0].page_number_line.is_none());
    assert_eq!(dl.pages[1].page_number_line.as_ref().unwrap().text(), "2");
    assert_eq!(dl.pages[2].page_number_line.as_ref().unwrap().text(), "3");
    assert!(dl.pages[0]
        .lines
        .iter()
        .flat_map(|l| &l.glyphs)
        .any(|g| g.color_rgb == [0x00, 0x33, 0x99]));
    assert!(dl.pages[0]
        .lines
        .iter()
        .flat_map(|l| &l.glyphs)
        .any(|g| g.underline && g.is_space && g.advance_wpu > 50));

    let ps = String::from_utf8(wp_core::export_postscript_document(&dl)).expect("PS UTF-8");
    assert!(ps.starts_with("%!PS-Adobe-3.0\n"));
    assert!(ps.contains("%%PageOrientation: Landscape\n"));
    assert!(ps.contains("<< /PageSize [792.00 612.00] >> setpagedevice\n"));
    let pdf = wp_core::export_pdf_document(&dl);
    assert!(pdf.starts_with(b"%PDF-1.4\n"));
    assert!(pdf.ends_with(b"%%EOF\n"));
    let pdf_txt = String::from_utf8_lossy(&pdf);
    assert!(pdf_txt.contains("/MediaBox [0 0 792.00 612.00]"));
    assert!(pdf_txt.contains("/PageLabels "));
}
