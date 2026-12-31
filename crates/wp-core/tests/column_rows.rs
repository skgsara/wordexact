//! Rows of columns. The expected positions were read from pages printed by WP 8.1.

use wp_core::*;

/// First lines of each run of text with the same letter: `(page, column, line, "c0")`.
fn places(doc: &Document) -> Vec<(usize, usize, i32, String)> {
    let layout = layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default());
    let height = f64::from(FallbackMetrics.line_metrics_wpu(&FontStyle::default()).line_height_wpu);
    let mut out = Vec::new();
    for (p, page) in layout.pages.iter().enumerate() {
        for l in page.lines.iter().filter(|l| !l.glyphs.is_empty()) {
            let line = (f64::from(l.y_top_wpu - 1200) / height).round() as i32;
            let x = l.glyphs[0].x_wpu;
            out.push((p + 1, usize::from(x > 3000) + usize::from(x > 5800), line, l.text()));
        }
    }
    out
}

fn at(doc: &Document, wanted: &[(&str, usize, usize, i32)]) {
    let places = places(doc);
    for &(text, page, column, line) in wanted {
        let found = places.iter().find(|p| p.3 == text).unwrap_or_else(|| panic!("no {text}: {places:?}"));
        assert_eq!((found.0, found.1, found.2), (page, column, line), "{text}: {places:?}");
    }
}

fn lines(name: &str, n: usize) -> String {
    (0..n).map(|i| format!("{name}{i}")).collect::<Vec<_>>().join("\n")
}

fn columns(kind: ColumnType, count: u8, spacing: u32, before: usize, parts: &[(&str, usize)]) -> Document {
    let mut doc = Document::new();
    doc.insert_str(&(lines("x", before) + "\n"));
    doc.insert_columns_define(kind, count, 600, None, spacing);
    for (i, &(name, n)) in parts.iter().enumerate() {
        if i > 0 {
            doc.insert_column_break();
        }
        doc.insert_str(&lines(name, n));
    }
    doc.insert_columns_off();
    doc.insert_str("z0\nz1\n");
    doc
}

const ONE: u32 = 0x1_0000;

#[test]
fn a_break_in_the_last_column_starts_a_row_on_the_same_page() {
    let parts = [("a", 3), ("b", 2), ("c", 2), ("d", 4), ("e", 1)];
    let doc = columns(ColumnType::Newspaper, 2, ONE, 2, &parts);
    at(&doc, &[("a0", 1, 0, 2), ("b0", 1, 1, 2), ("c0", 1, 0, 6), ("d0", 1, 1, 6), ("e0", 1, 0, 11), ("z0", 1, 0, 13)]);
    let doc = columns(ColumnType::Newspaper, 2, 0, 2, &parts);
    at(&doc, &[("c0", 1, 0, 5), ("d3", 1, 1, 8), ("e0", 1, 0, 9), ("z0", 1, 0, 10)]);
    let doc = columns(ColumnType::Newspaper, 2, 2 * ONE, 2, &parts[..3]);
    at(&doc, &[("c0", 1, 0, 7), ("z0", 1, 0, 11)]);
}

#[test]
fn the_space_below_columns_also_follows_the_last_row() {
    let doc = columns(ColumnType::Parallel, 2, ONE, 2, &[("a", 3), ("b", 2), ("c", 2), ("d", 1)]);
    at(&doc, &[("c0", 1, 0, 6), ("d0", 1, 1, 6), ("z0", 1, 0, 9)]);
    let doc = columns(ColumnType::Newspaper, 2, ONE, 2, &[("a", 3)]);
    at(&doc, &[("z0", 1, 0, 6)]);
    // A return before the break leaves an empty line, which counts.
    let mut doc = Document::new();
    doc.insert_columns_define(ColumnType::Parallel, 2, 600, None, ONE);
    doc.insert_str("a0\n");
    doc.insert_column_break();
    doc.insert_str("b0");
    doc.insert_columns_off();
    doc.insert_str("z0");
    at(&doc, &[("b0", 1, 1, 0), ("z0", 1, 0, 3)]);
}

#[test]
fn a_row_that_does_not_fit_goes_on_over_the_page() {
    let doc = columns(ColumnType::Newspaper, 2, ONE, 30, &[("a", 10), ("b", 5), ("c", 20), ("d", 2), ("e", 3)]);
    at(&doc, &[("a0", 1, 0, 30), ("c0", 1, 0, 41), ("c7", 1, 1, 41), ("c14", 2, 0, 0), ("d0", 2, 1, 0), ("e0", 2, 0, 7), ("z0", 2, 0, 11)]);
}

#[test]
fn every_break_ends_a_row_of_balanced_columns() {
    let parts = [("a", 7), ("b", 5), ("c", 4)];
    let doc = columns(ColumnType::BalancedNewspaper, 2, ONE, 2, &parts);
    at(&doc, &[("a4", 1, 1, 2), ("b0", 1, 0, 7), ("b3", 1, 1, 7), ("c0", 1, 0, 11), ("c2", 1, 1, 11), ("z0", 1, 0, 14)]);
    let doc = columns(ColumnType::BalancedNewspaper, 3, ONE, 2, &parts);
    at(&doc, &[("a3", 1, 1, 2), ("a5", 1, 2, 2), ("b2", 1, 1, 6), ("b4", 1, 2, 6), ("c2", 1, 1, 9), ("c3", 1, 2, 9)]);
}

#[test]
fn proportional_widths_are_parts_of_the_whole() {
    let def = ColumnDef::equal(ColumnType::Newspaper, 3, 600, ONE);
    let parts: Vec<_> = def.specs.iter().step_by(2).copied().collect();
    assert_eq!(parts, [ColumnWidthSpec::Proportional(0x5555); 3]);
    // Widths of 32% and 68%, as in the file `(0x51eb, 0xae14)` of the corpus.
    let def = ColumnDef {
        specs: vec![
            ColumnWidthSpec::Proportional(0x51EB),
            ColumnWidthSpec::FixedWpu(600),
            ColumnWidthSpec::Proportional(0xAE14),
        ],
        num_cols: 2,
        ..def
    };
    assert_eq!(def.resolve_columns(1200, 1200, 10_200), [(1200, 2303), (4103, 4897)]);
}

#[test]
fn ctrl_enter_breaks_columns_inside_columns_only() {
    let mut doc = columns(ColumnType::Newspaper, 2, ONE, 2, &[("a", 3)]);
    assert_eq!(doc.break_token_at_cursor(), Token::HardPage);
    doc.set_cursor(0);
    assert_eq!(doc.break_token_at_cursor(), Token::HardPage);
    let inside = doc.tokens().iter().position(|t| *t == Token::Char('a')).unwrap();
    doc.set_cursor(inside);
    assert!(matches!(doc.break_token_at_cursor(), Token::RawVariable(rv) if rv.is_hard_column()));
}
