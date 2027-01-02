//! Advance in headers, footers, notes, cells and past the foot of the page. The heights are those of
//! live WP 8.1's print of the same texts (docs/re/39-editing-selections.md, section 12).

use wp_core::{
    layout_document_pages, AdvanceKind, Document, FallbackMetrics, LayoutLine, LayoutOptions, RawVariableFunction, Token,
};

fn up_down(kind: AdvanceKind, amount: i32) -> Token {
    Token::RawVariable(RawVariableFunction::advance_code(kind, amount))
}

fn text(parts: &[&str], advance: &[Token]) -> Vec<Token> {
    let mut out = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        out.extend(part.chars().map(|c| if c == '\n' { Token::HardReturn } else { Token::Char(c) }));
        out.extend(advance.get(i).cloned());
    }
    out
}

fn tops(lines: &[LayoutLine]) -> Vec<(String, i32)> {
    lines.iter().filter(|l| !l.glyphs.is_empty()).map(|l| (l.text(), l.y_top_wpu)).collect()
}

fn body(parts: &[&str], advance: &[Token]) -> Vec<Vec<(String, i32)>> {
    let mut doc = Document::new();
    for tok in text(parts, advance) {
        doc.insert_token(tok);
    }
    let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    layout.pages.iter().map(|p| tops(&p.lines)).collect()
}

fn named(rows: &[(&str, i32)]) -> Vec<(String, i32)> {
    rows.iter().map(|(t, y)| (t.to_string(), *y)).collect()
}

#[test]
fn an_advance_down_ends_at_the_foot_of_the_page() {
    use AdvanceKind::{Down, FromTopEdge, Up};
    // A line that begins with it goes to the next page; the rest of a line stays.
    assert_eq!(body(&["one\n", "two\nthree"], &[up_down(Down, 14_400)]), [
        named(&[("one", 1200)]),
        named(&[("two", 12_000)]),
        named(&[("three", 1200)])
    ]);
    assert_eq!(body(&["one", "two\nthree"], &[up_down(Down, 11_040)]), [
        named(&[("one", 1200), ("two", 12_000)]),
        named(&[("three", 1200)])
    ]);
    assert_eq!(body(&["one", "two\nthree"], &[up_down(FromTopEdge, 14_400)]), [
        named(&[("one", 1200), ("two", 12_936)]),
        named(&[("three", 1200)])
    ]);
    assert_eq!(body(&["one\n", "two"], &[up_down(Up, 3600)])[0][1], ("two".to_string(), 300));
}

#[test]
fn cells_count_from_the_page_and_grow() {
    let layout = |advance: Token| {
        let mut doc = Document::new();
        doc.insert_table(2, 1, None, &[text(&["a", "low"], &[advance])], None);
        let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        let bottom = layout.pages[0].table_rules.iter().map(|r| r.y1_wpu).max().unwrap();
        let rows = tops(&layout.pages[0].lines);
        (rows[1].1 - rows[0].1, rows[1].1, bottom - rows[1].1)
    };
    let (by, _, below) = layout(up_down(AdvanceKind::Down, 600));
    assert_eq!(by, 600);
    let (_, top, below_too) = layout(up_down(AdvanceKind::FromTopEdge, 6000));
    assert_eq!((top, below), (6000, below_too));
}

#[test]
fn a_header_grows_by_its_advance_and_a_footer_upwards() {
    use wp_core::{HeaderFooterKind, HeaderFooterOccurrence};
    let make = |kind, advance| {
        let mut doc = Document::new();
        doc.insert_str("body");
        doc.set_cursor(0);
        doc.insert_header_footer(kind, HeaderFooterOccurrence::Every, &text(&["top", "low"], &[advance]));
        layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default()).pages[0].clone()
    };
    let page = make(HeaderFooterKind::HeaderA, up_down(AdvanceKind::Down, 600));
    assert_eq!(tops(&page.header_lines), named(&[("top", 1200), ("low", 1800)]));
    let height = page.header_lines[0].line_height_wpu;
    assert_eq!(page.lines[0].y_top_wpu, 1800 + height + 200);
    let page = make(HeaderFooterKind::FooterA, up_down(AdvanceKind::FromTopEdge, 6000));
    let rows = tops(&page.footer_lines);
    assert_eq!(rows[1].1 + page.footer_lines[1].line_height_wpu, 12_000);
    assert_eq!(rows[1].1 - rows[0].1, 4800, "a footer counts from the top margin");
}

#[test]
fn text_keeps_away_from_the_edge_of_the_paper() {
    use wp_core::{OutputDevice, Wpu};
    let top = |device| {
        let mut doc = Document::new();
        for tok in [Token::MarginTop(Wpu(120)), Token::MarginLeft(Wpu(120)), Token::Char('a')] {
            doc.insert_token(tok);
        }
        let options = LayoutOptions { device, ..LayoutOptions::default() };
        let line = layout_document_pages(&doc, &FallbackMetrics, &options).pages[0].lines[0].clone();
        (line.x_start_wpu, line.y_top_wpu)
    };
    assert_eq!(top(OutputDevice::Screen), (348, 300));
    assert_eq!(top(OutputDevice::PostScriptPrinter), (360, 360));
}
