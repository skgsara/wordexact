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

/// Columns of lines `a0`, `a1`, ... with some lines in 48 point and notes behind some, and `z0` below.
fn balanced(count: u8, n: usize, tall: &[usize], notes: &[usize]) -> Document {
    let mut doc = Document::new();
    doc.insert_columns_define(ColumnType::BalancedNewspaper, count, 600, None, ONE);
    for i in 0..n {
        if tall.contains(&i) {
            doc.insert_font_size(2400);
        }
        doc.insert_str(&format!("a{i}"));
        if notes.contains(&i) {
            doc.insert_footnote(&"note".chars().map(Token::Char).collect::<Vec<_>>());
        }
        if i + 1 < n {
            doc.insert_str("\n");
        }
        if tall.contains(&i) {
            doc.insert_font_size(600);
        }
    }
    doc.insert_columns_off();
    doc.insert_str("z0");
    doc
}

/// The numbers of the lines at the top of each column, page by page.
fn column_tops(doc: &Document) -> Vec<Vec<String>> {
    let layout = layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default());
    let tops = |p: &PageLayout| {
        let mut tops: Vec<(i32, String)> = Vec::new();
        for l in &p.lines {
            let x = l.glyphs.first().map_or(l.x_start_wpu, |g| g.x_wpu);
            if !l.glyphs.is_empty() && tops.last().is_none_or(|t| x > t.0 + 600) {
                // Without the raised number of a note.
                let own = l.glyphs.iter().filter(|g| matches!(g.style.size_50pt, 600 | 2400));
                tops.push((x, own.map(|g| g.ch).collect()));
            }
        }
        tops.into_iter().map(|t| t.1).collect()
    };
    layout.pages.iter().map(|p| tops(p)).collect()
}

/// Each column takes lines until it is as high as the average of what is left, notes included.
#[test]
fn balanced_columns_are_balanced_by_height() {
    let tops = |count, n, tall: &[usize]| column_tops(&balanced(count, n, tall, &[]));
    assert_eq!(tops(2, 7, &[]), [["a0", "a4"]]);
    assert_eq!(tops(2, 8, &[0]), [["a0", "a3"]]);
    assert_eq!(tops(2, 9, &[0]), [["a0", "a4"]]);
    assert_eq!(tops(2, 12, &[5]), [["a0", "a6"]]);
    assert_eq!(tops(2, 9, &[8]), [["a0", "a6"]]);
    assert_eq!(tops(3, 8, &[0]), [["a0", "a1", "a5"]]);
    assert_eq!(tops(3, 11, &[0]), [["a0", "a2", "a7"]]);
    assert_eq!(tops(3, 11, &[4]), [["a0", "a5", "a8"]]);
    // More than a page: both columns are filled, and the rest is balanced on the next page.
    assert_eq!(tops(2, 130, &[0]), [["a0", "a45"], ["a93", "a112"]]);
}

#[test]
fn balanced_columns_have_their_notes_at_their_foot() {
    let tops = |count, n, notes: &[usize]| column_tops(&balanced(count, n, &[], notes));
    let with_z = |page: Vec<&'static str>| vec![page, vec!["z0"]];
    assert_eq!(tops(2, 10, &[2]), with_z(vec!["a0", "a4"]));
    assert_eq!(tops(2, 10, &[7]), with_z(vec!["a0", "a7"]));
    assert_eq!(tops(2, 11, &[2, 7]), with_z(vec!["a0", "a6"]));
    assert_eq!(tops(3, 14, &[2, 7, 12]), with_z(vec!["a0", "a5", "a9"]));
    assert_eq!(tops(3, 26, &[1, 2, 3, 14, 15, 16]), with_z(vec!["a0", "a7", "a16"]));
    assert_eq!(tops(2, 130, &[2]), [["a0", "a45"], ["a93", "a112"]]);
    assert_eq!(tops(2, 130, &[62]), [["a0", "a48"], ["a93", "a112"]]);

    // One taller line and a note together used to give hundreds of empty pages.
    let doc = balanced(2, 130, &[0], &[1]);
    let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    assert_eq!(layout.pages.len(), 2);
    let shown = layout.pages.iter().flat_map(|p| &p.lines).filter(|l| !l.glyphs.is_empty()).count();
    assert_eq!(shown, 131);

    let layout = layout_document_pages(&balanced(2, 11, &[], &[2, 7]), &FallbackMetrics, &LayoutOptions::default());
    let feet: Vec<i32> = layout.pages[0].footnote_lines.iter().map(|l| l.y_top_wpu).collect();
    assert_eq!((feet.len(), feet[0]), (2, feet[1]));
}

/// The space below a row is a line in the font at its end.
#[test]
fn the_space_between_rows_follows_the_font_at_the_end_of_a_row() {
    for kind in [ColumnType::Newspaper, ColumnType::Parallel] {
        let mut doc = Document::new();
        doc.insert_columns_define(kind, 2, 600, None, ONE);
        doc.insert_str("a0\na1\na2");
        doc.insert_column_break();
        doc.insert_str("b0");
        doc.insert_font_size(1200);
        doc.insert_column_break();
        doc.insert_str("c0");
        let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        let line = |text: &str| layout.pages[0].lines.iter().find(|l| l.text() == text).unwrap();
        let (last, next) = (line("a2"), line("c0"));
        let bottom = last.y_top_wpu + last.line_height_wpu;
        assert_eq!(next.y_top_wpu - bottom, next.line_height_wpu, "{kind:?}");
        assert!(next.line_height_wpu > last.line_height_wpu);
    }
}

/// WP 8.1 prints the footnotes of parallel columns behind the text of the document, as endnotes.
#[test]
fn footnotes_of_parallel_columns_stand_at_the_end_of_the_document() {
    for kind in [ColumnType::Parallel, ColumnType::ParallelBlockProtect] {
        let mut doc = columns(kind, 2, ONE, 0, &[("a", 5), ("b", 3), ("c", 2)]);
        for (text, note) in [('c', "third"), ('b', "second"), ('a', "first")] {
            let at = doc.tokens().iter().position(|t| *t == Token::Char(text)).unwrap();
            doc.set_cursor(at + 2);
            doc.insert_footnote(&note.chars().map(Token::Char).collect::<Vec<_>>());
        }
        doc.move_cursor_doc_end();
        doc.insert_str(&"x\n".repeat(60));
        let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        assert_eq!(layout.pages.len(), 2);
        assert!(layout.pages.iter().all(|p| p.footnote_lines.is_empty()));
        assert!(layout.pages[0].endnote_lines.is_empty());
        let page = &layout.pages[1];
        let notes: Vec<String> = page.endnote_lines.iter().map(|l| l.text()).collect();
        assert!(notes.len() == 3 && notes[0].contains("first") && notes[2].contains("third"), "{notes:?}");
        // They begin on the empty line behind the last Hard Return.
        assert_eq!(page.endnote_lines[0].y_top_wpu, page.lines.last().unwrap().y_top_wpu);
    }
}

/// Two long notes and a small page made this add pages until memory was gone.
#[test]
fn long_notes_in_block_protected_columns_end() {
    let mut doc = Document::new();
    doc.insert_columns_define(ColumnType::ParallelBlockProtect, 4, 600, None, ONE);
    doc.insert_paper_size(Wpu(6000), Wpu(7000));
    for _ in 0..2 {
        doc.insert_footnote(&"words ".repeat(30).chars().map(Token::Char).collect::<Vec<_>>());
    }
    doc.insert_str(&"word ".repeat(25));
    let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    assert!(layout.pages.len() < 10, "{}", layout.pages.len());
}

/// WP 8.1 opens WP 5.1 files with indents within columns by putting its last hard column code
/// (`D0 1A`) in front of each: a break like any other when text follows. That text was not laid
/// out at all. Newspaper columns are as in a picture of live WP 8.1.
#[test]
fn text_behind_the_last_hard_column_code_is_laid_out() {
    for kind in [ColumnType::Newspaper, ColumnType::BalancedNewspaper, ColumnType::Parallel] {
        let mut doc = Document::new();
        doc.insert_str("x0\n");
        doc.insert_columns_define(kind, 2, 600, None, 0x1_0000);
        doc.insert_str("a0");
        for word in ["b", "c"] {
            for _ in 0..2 {
                doc.insert_token(Token::RawVariable(RawVariableFunction::terminating_hard_column()));
            }
            doc.insert_str(word);
        }
        // In balanced columns each of the two codes ends a row.
        let lines = if kind == ColumnType::BalancedNewspaper { [5, 9] } else { [3, 5] };
        at(&doc, &[("a0", 1, 0, 1), ("b", 1, 0, lines[0]), ("c", 1, 0, lines[1])]);
    }
}
