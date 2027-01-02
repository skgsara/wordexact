//! Small documents, damaged or not, must not need unbounded time or memory and must not panic.

use std::collections::BTreeSet;
use wp_core::{
    export_pdf_document, export_postscript_document, layout_document_pages, DecodedGraphic,
    Document, DocumentLayout, FallbackMetrics, GraphicsBoxDef, LayoutBoxContent, LayoutOptions,
    RawVariableFunction, TabAction, Token, Wpu,
};

fn layout(doc: &Document) -> DocumentLayout {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default())
}

/// `copies` requests, in the packet itself, to apply that same packet one page later.
fn self_delaying(copies: usize, pages: usize) -> Document {
    let pid = Document::new().insert_delay_codes(1, &[]);
    let again = Token::RawVariable(RawVariableFunction::delay_codes_code(pid, 1));
    let mut packet = vec![again; copies];
    packet.push(Token::MarginLeft(Wpu(2400)));
    let mut doc = Document::new();
    assert_eq!(doc.insert_delay_codes(1, &packet), pid);
    for _ in 1..pages {
        doc.insert_str("x");
        doc.insert_token(Token::HardPage);
    }
    doc.insert_str("x");
    doc
}

/// 4 copies used to take 4^page steps.
#[test]
fn delay_codes_that_delay_themselves_do_not_multiply() {
    let out = layout(&self_delaying(4, 40));
    assert_eq!(out.pages.len(), 40);
    let x = |page: usize| out.pages[page].lines[0].glyphs[0].x_wpu;
    assert_eq!((x(0), x(1), x(39)), (1200, 2400, 2400));
}

#[test]
fn indent_with_a_margin_wider_than_the_page_does_not_panic() {
    for action in [TabAction::LeftIndent, TabAction::DoubleIndent] {
        let mut doc = Document::new();
        doc.insert_token(Token::MarginLeft(Wpu(10_800)));
        doc.insert_tab_action(action);
        doc.insert_str("hello");
        let glyphs: usize =
            layout(&doc).pages.iter().flat_map(|p| &p.lines).map(|l| l.glyphs.len()).sum();
        assert!(glyphs >= 5, "{action:?}");
    }
}

fn png(shade: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, 2, 2);
    enc.set_color(png::ColorType::Grayscale);
    let mut w = enc.write_header().unwrap();
    w.write_image_data(&[shade; 4]).unwrap();
    drop(w);
    out
}

/// One picture in many boxes is decoded and exported once.
#[test]
fn a_repeated_picture_is_shared() {
    let mut doc = Document::new();
    let shown = doc.add_graphics_data_packet_public(&png(10));
    let other = doc.add_graphics_data_packet_public(&png(200));
    for pid in [shown, other, shown, shown] {
        doc.insert_token(Token::RawVariable(RawVariableFunction::graphics_box_code(
            &GraphicsBoxDef::default(),
            pid,
            0,
        )));
    }
    let out = layout(&doc);
    let decoded: Vec<_> = out
        .pages
        .iter()
        .flat_map(|p| &p.graphics_boxes)
        .map(|b| b.content.graphic().expect("picture"))
        .collect();
    assert_eq!(decoded.len(), 4);
    let distinct: BTreeSet<*const DecodedGraphic> = decoded.iter().map(|d| &**d as *const _).collect();
    assert_eq!(distinct.len(), 2);

    let pdf = String::from_utf8_lossy(&export_pdf_document(&out)).into_owned();
    assert_eq!(pdf.matches("/Subtype /Image").count(), 2);
    assert_eq!((pdf.matches("/Im1 Do").count(), pdf.matches("/Im2 Do").count()), (3, 1));
    let ps = String::from_utf8(export_postscript_document(&out)).unwrap();
    assert_eq!(ps.matches("/ASCIIHexDecode filter").count(), 2);
    assert_eq!(ps.matches("WE_Im1 false 3 colorimage").count(), 3);

    // The JSON form is the picture itself.
    let content = &out.pages[0].graphics_boxes[0].content;
    let json = serde_json::to_value(content).unwrap();
    assert_eq!(json["Raster"]["width"], 2);
    assert_eq!(&serde_json::from_value::<LayoutBoxContent>(json).unwrap(), content);
}

/// Every glyph used to hold a copy of the font name, and long text was imported by placing the
/// cursor anew for each letter.
#[test]
fn glyphs_share_the_name_of_their_font() {
    let doc = wp_core::import_plain_text(&[b'x'; 5_000]);
    let out = layout(&doc);
    let mut glyphs = out.pages.iter().flat_map(|p| &p.lines).flat_map(|l| &l.glyphs);
    let first = glyphs.next().unwrap().style.family.as_str();
    assert!(glyphs.all(|g| std::ptr::eq(g.style.family.as_str(), first)));
    assert_eq!(doc.plain_text().len(), 5_000);
}

/// A merge code is one token but is shown as a long text. In large type it can need more lines than
/// a column or page has; layout still has to go on behind it.
#[test]
fn a_merge_code_taller_than_the_page_does_not_repeat_forever() {
    use wp_core::codes::ColumnType;
    use wp_core::merge_codes::cmd;
    for columns in [None, Some(ColumnType::Newspaper), Some(ColumnType::BalancedNewspaper), Some(ColumnType::Parallel)] {
        let mut doc = Document::new();
        doc.insert_margin(Token::MarginLeft(Wpu(4200)));
        doc.insert_margin(Token::MarginRight(Wpu(4200)));
        doc.insert_margin(Token::MarginTop(Wpu(6000)));
        doc.insert_margin(Token::MarginBottom(Wpu(6000)));
        if let Some(kind) = columns {
            doc.insert_columns_define(kind, 2, 600, None, 65_536);
        }
        doc.insert_font_size(3600);
        doc.insert_merge_command(cmd::GETSTRING, "a long prompt for the user;Title");
        doc.insert_str("END");
        let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        assert!(layout.pages.len() < 100, "{columns:?}: {} pages", layout.pages.len());
        let text: String = layout.pages.iter().flat_map(|p| &p.lines).map(|l| l.text()).collect();
        assert!(text.ends_with("END"), "{columns:?}: {text:?}");
    }
}

/// Back Tab takes the tabs before it off the line. The place of the last possible line break was
/// kept, and the next long word was divided there, behind the end of the line.
#[test]
fn back_tab_in_a_column_or_cell_forgets_the_tabs_it_removes() {
    let typed = |doc: &mut Document| {
        for _ in 0..4 {
            doc.insert_token(Token::Tab);
        }
        doc.insert_tab_action(TabAction::BackTab);
        doc.insert_str("WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW more words");
    };
    let mut columns = Document::new();
    columns.insert_columns_define(wp_core::codes::ColumnType::Newspaper, 3, 600, None, 65536);
    typed(&mut columns);
    let mut table = Document::new();
    table.insert_table(3, 1, None, &[], None);
    table.set_cursor(table.tokens().iter().position(|t| matches!(t, Token::RawVariable(v) if v.group == 0xD0)).unwrap() + 1);
    typed(&mut table);
    let mut header = Document::new();
    let mut text = vec![Token::Tab; 4];
    text.push(Token::RawVariable(RawVariableFunction::tab_action_code(TabAction::BackTab)));
    text.extend("W".repeat(150).chars().map(Token::Char));
    header.insert_header_footer(wp_core::codes::HeaderFooterKind::HeaderA, wp_core::codes::HeaderFooterOccurrence::Every, &text);
    header.insert_str("body");
    for doc in [columns, table, header] {
        let glyphs = |c| layout(&doc).pages.iter().flat_map(|p| &p.lines).flat_map(|l| &l.glyphs).filter(|g| g.ch == c).count();
        assert!(glyphs('W') + glyphs('b') > 0);
    }
}

mod not_documents {
    use wp_core::{detect_format, import_document, DocumentFormat};

    /// A small generator, so that the "random" file is the same everywhere.
    fn noise(len: usize) -> Vec<u8> {
        let mut x = 0x2545_F491_4F6C_DD1Du64;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }

    fn with_body(magic: &[u8], len: usize) -> Vec<u8> {
        let mut out = magic.to_vec();
        out.extend(noise(len));
        // The two bytes that made the old check take any file for WP 4.2 text.
        out.extend([0x9D, 0x41, 0x9C, 0x94, 0x42, 0x95]);
        out
    }

    /// The audit of 2026-12-31: a 366-byte TIFF, a PNG, a ZIP, random bytes and `/bin/ls` were
    /// all opened as WP 4.2 text.
    #[test]
    fn pictures_archives_and_programs_are_refused() {
        let mut bmp = b"BM".to_vec();
        bmp.extend(406u32.to_le_bytes());
        bmp.extend(noise(400));
        let mut mz = b"MZ\x90\x00\x03\x00\x00\x00\x04\x00\x00\x00\xFF\xFF\x00\x00".to_vec();
        mz.extend(noise(400));
        let mut wpg = vec![0xFF, b'W', b'P', b'C', 16, 0, 0, 0, 1, 22, 1, 0, 0, 0, 0, 0];
        wpg.extend(noise(200));
        let files: Vec<(&str, Vec<u8>)> = vec![
            ("tiff-le", with_body(b"II*\0\x08\0\0\0", 350)),
            ("tiff-be", with_body(b"MM\0*\0\0\0\x08", 350)),
            ("png", with_body(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", 4000)),
            ("jpeg", with_body(b"\xFF\xD8\xFF\xE0\0\x10JFIF\0", 4000)),
            ("gif", with_body(b"GIF89a\x10\0\x10\0", 500)),
            ("bmp", bmp),
            ("pdf", with_body(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n", 3000)),
            ("zip", with_body(b"PK\x03\x04\x14\0\0\0\x08\0", 4000)),
            ("elf", with_body(b"\x7FELF\x02\x01\x01\0\0\0\0\0\0\0\0\0", 4000)),
            ("mz", mz),
            ("wpg", wpg),
            ("random", with_body(b"", 4096)),
            // Valid UTF-8, and no text: zero bytes, and bytes below 0x20.
            ("zeros", vec![0u8; 5000]),
            ("controls", (0..4000u32).map(|i| (i % 0x20) as u8).collect()),
        ];
        for (name, bytes) in &files {
            let result = import_document(bytes, None, None, None);
            let error = result.err().map(|e| e.to_string());
            assert!(error.as_ref().is_some_and(|e| e.starts_with("not a document")), "{name}: {error:?}");
            // A WordPerfect file of another kind keeps its old format name; importing refuses it.
            if *name != "wpg" {
                assert_ne!(detect_format(bytes, None), DocumentFormat::Wp42, "{name}");
            }
        }
    }

    #[test]
    fn real_wp42_structure_is_still_recognised() {
        // Margins, a tab set of 104 bytes with NUL bytes inside, bold, text, a centred line.
        let mut file = vec![0xC0, 10, 74, 10, 74, 0xC0, 0xF1];
        file.extend([0u8; 104]);
        file.push(0xF1);
        file.extend(b"Dear Sir,\x0AThis is \x9Dbold\x9C text.\x0D\x83centred\x0A");
        assert_eq!(detect_format(&file, None), DocumentFormat::Wp42);
        let (doc, format) = import_document(&file, None, None, None).unwrap();
        assert_eq!(format, DocumentFormat::Wp42);
        assert!(doc.plain_text().contains("This is bold text."), "{:?}", doc.plain_text());
    }

    #[test]
    fn text_in_an_old_code_page_is_text_not_wp42() {
        // "Très bien, déjà vu." in Latin-1 starts no WP 4.2 function that ends.
        let text = b"Tr\xE8s bien, d\xE9j\xE0 vu. \x9Dx\x9C\r\n";
        assert_eq!(detect_format(text, None), DocumentFormat::PlainText);
        assert!(import_document(text, None, None, None).is_ok());
        // An explicit format is still obeyed.
        assert!(import_document(text, Some(DocumentFormat::Wp42), None, None).is_ok());
    }
}
