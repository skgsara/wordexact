//! Rules about pages read from live probes and WP's print on 2027-01-02 (docs/re/23, 24 and 27).

use wp_core::codes::RawVariableFunction;
use wp_core::*;

fn lay(doc: &Document) -> DocumentLayout {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default())
}

fn lines(page: &PageLayout) -> Vec<String> {
    page.lines.iter().map(|l| l.text()).collect()
}

/// A code with `nd` as its data.
fn code(group: u8, sub: u8, nd: &[u8]) -> Token {
    let mut body = vec![0];
    body.extend((nd.len() as u16).to_le_bytes());
    body.extend_from_slice(nd);
    Token::RawVariable(RawVariableFunction::new(group, sub, body))
}

/// How many full lines stand on a page, and the height of one.
fn full_page() -> (usize, i32) {
    let mut doc = Document::new();
    doc.insert_str(&"line\n".repeat(80));
    let page = &lay(&doc).pages[0];
    (page.lines.len(), page.lines[1].y_top_wpu - page.lines[0].y_top_wpu)
}

/// There is room for a line in the smaller font, but not for one in the font in front of its code.
#[test]
fn a_line_must_fit_with_the_font_it_begins_in() {
    let (rows, height) = full_page();
    let free = 10_800 - rows as i32 * height;
    // Leave three quarters of a line.
    let top = 1200 + free - height * 3 / 4;
    let top = if top < 1200 { top + height } else { top };
    let rows = ((12_000 - top) / height) as usize;
    let at_end = |small: bool| {
        let mut doc = Document::new();
        doc.insert_tokens(&[Token::MarginTop(Wpu(top))]);
        doc.insert_str(&"line\n".repeat(rows));
        if small {
            doc.insert_font_size(300);
        }
        doc.insert_str("last\n");
        lines(&lay(&doc).pages[0])
    };
    assert_eq!(at_end(false).len(), rows);
    assert_eq!(at_end(true).len(), rows, "small text behind a font code goes to the next page as well");
}

/// Codes between `D1 16` and `D1 17` repeat delayed ones at a page end of WP's own. They say nothing here.
#[test]
fn repeated_delayed_codes_do_not_count() {
    let plain = |with: &[Token]| {
        let mut doc = Document::new();
        doc.insert_str("one ");
        doc.insert_tokens(with);
        doc.insert_str("two\n");
        let page = &lay(&doc).pages[0];
        (page.margin_bottom_wpu, page.lines[0].y_top_wpu, page.lines[0].text())
    };
    let run = [code(0xD1, 0x16, &[0; 7]), Token::MarginTop(Wpu(2400)), Token::MarginBottom(Wpu(600)), code(0xD1, 0x17, &[])];
    assert_eq!(plain(&run), plain(&[]));
    assert_ne!(plain(&run[1..3]), plain(&[]));
}

/// With double spacing the notes may begin in the second half of the last line of text.
#[test]
fn footnotes_may_begin_in_the_spacing_of_the_last_line() {
    for rows in 1..30 {
        let mut doc = Document::new();
        doc.insert_line_spacing(2.0);
        for n in 0..rows {
            doc.insert_str(&format!("row {n}\n"));
        }
        doc.insert_footnote(&"a note".chars().map(Token::Char).collect::<Vec<_>>());
        doc.insert_str("end");
        let layout = lay(&doc);
        let Some(page) = layout.pages.iter().find(|p| !p.footnote_lines.is_empty()) else { continue };
        let text = page.lines.iter().map(|l| l.baseline_y_wpu).max().unwrap();
        let note = page.footnote_lines.iter().map(|l| l.y_top_wpu).min().unwrap();
        assert!(note > text, "{rows}: {note} {text}");
        assert!(page.footnote_lines.iter().all(|l| l.y_top_wpu + l.line_height_wpu <= page.body_bottom_wpu));
    }
}
