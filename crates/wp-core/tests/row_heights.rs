//! Heights of rows with a graphics line or an advance code, as in WP 8.1's print (docs/re/09, section 1.6).

use wp_core::codes::AdvanceKind;
use wp_core::native_graphics::LineSpec;
use wp_core::*;

fn tops(doc: &Document) -> Vec<(String, i32)> {
    let out = layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default());
    out.pages[0].lines.iter().filter(|l| !l.text().trim().is_empty()).map(|l| (l.text(), l.y_top_wpu)).collect()
}

/// A row with nothing but a graphics line is one unit lower than the line is thick, so a hairline takes no
/// room. The gaps between the texts are WP's for lines of 1, 2, 3, 5, 12, 24 and 60.
#[test]
fn a_row_with_a_graphics_line_is_one_lower_than_the_line() {
    for thickness in [1u16, 2, 3, 5, 12, 24, 60] {
        let mut doc = Document::new();
        doc.insert_str("above\n");
        let line = LineSpec::new(false, (None, None), None, Some(thickness), [0; 3]);
        doc.insert_graphics_line(&line);
        doc.insert_str("\nbelow");
        let seen = tops(&doc);
        assert_eq!(seen[1].1 - seen[0].1, 224 + i32::from(thickness) - 1, "{thickness}");
    }
}

/// `resume3.wpt`: a heading of 324, an advance down of 84 behind it on its row, a return. The next text is 408
/// lower, without an empty row.
#[test]
fn a_row_goes_on_behind_an_advance() {
    let mut doc = Document::new();
    doc.insert_str("heading");
    doc.insert_advance(AdvanceKind::Down, 84);
    doc.insert_str("\nbelow");
    let seen = tops(&doc);
    assert_eq!(seen[1].1 - seen[0].1, 224 + 84);
    // With text behind it that text has a row, as before.
    let mut doc = Document::new();
    doc.insert_str("heading");
    doc.insert_advance(AdvanceKind::Down, 84);
    doc.insert_str("more\nbelow");
    let seen = tops(&doc);
    assert_eq!(seen[2].1 - seen[1].1, 224);
}
