//! Words that are wider than the room beside a box are cut where the room ends: on a page, in a table
//! cell, a header and a note. Compared with WP 8.1's print on 2027-01-01 (note 23, "Text beside boxes").

use wp_core::codes::GraphicsBoxDef;
use wp_core::*;

const TEXT: &str = "An extraordinarily incomprehensible sentence of international responsibilities stands beside this. ";

fn text(s: &str) -> Vec<Token> {
    s.chars().map(Token::Char).collect()
}

/// The code of a text box, whose packets are then in `doc`, and the text after it.
fn box_and_text(doc: &mut Document, width_wpu: i32) -> Vec<Token> {
    let at = doc.cursor();
    let def = GraphicsBoxDef { width_wpu, height_wpu: 700, outside_space_wpu: 0, ..Default::default() };
    doc.insert_text_box(&text("box"), def, None);
    let mut out: Vec<Token> = doc.tokens().iter().skip(at).take(doc.cursor() - at).cloned().collect();
    for _ in 0..out.len() {
        doc.delete_backward();
    }
    for _ in 0..3 {
        out.extend(text(TEXT));
    }
    out
}

fn shown(lines: &[LayoutLine]) -> Vec<(i32, String)> {
    lines.iter().map(|l| (l.x_start_wpu, l.glyphs.iter().map(|g| g.ch).collect::<String>().trim().to_string())).collect()
}

fn page(doc: &Document) -> PageLayout {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default()).pages[0].as_ref().clone()
}

#[test]
fn headers_and_cells_cut_words_like_a_page() {
    for width in [7200, 6900] {
        let mut doc = Document::new();
        for tok in box_and_text(&mut doc, width) {
            doc.insert_token(tok);
        }
        let body = shown(&page(&doc).lines);
        // The room of 600 holds no more than part of a long word, line after line.
        assert!(body.iter().filter(|l| l.0 == 1200 + width && !l.1.contains(' ')).count() >= 2, "{body:?}");

        let mut doc = Document::new();
        let tokens = box_and_text(&mut doc, width);
        doc.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, &tokens);
        doc.insert_str("body");
        assert_eq!(shown(&page(&doc).header_lines), body, "header, {width}");
    }
    // The number of a note stands beside the box as well.
    let mut doc = Document::new();
    let tokens = box_and_text(&mut doc, 7200);
    doc.insert_str("body");
    doc.insert_footnote(&tokens);
    let note = shown(&page(&doc).footnote_lines);
    assert!(note[0].0 == 8400 && note[0].1.starts_with('1'), "{note:?}");
    assert!(note[..3].iter().all(|l| l.0 == 8400), "{note:?}");

    let mut doc = Document::new();
    let tokens = box_and_text(&mut doc, 3300);
    doc.insert_table(2, 1, None, &[tokens, text("two")], None);
    let cell: Vec<_> = shown(&page(&doc).lines).into_iter().filter(|l| l.1 != "two").collect();
    let beside: Vec<_> = cell.iter().take_while(|l| l.0 == cell[0].0).collect();
    assert!(beside.len() >= 3 && beside.iter().any(|l| !l.1.contains(' ')), "{cell:?}");
}
