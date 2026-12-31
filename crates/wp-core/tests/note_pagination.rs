//! Footnotes and endnotes continue on following pages, and notes inside tables and columns are
//! numbered and printed. Expected breaks were read from live WP 8.1 prints of the same documents
//! (`docs/re/19-table-pagination.md`, section 4).

use wp_core::{
    layout_document_pages, ColumnType, Document, DocumentLayout, FallbackMetrics, LayoutLine,
    LayoutOptions, Token,
};

fn chars(s: &str) -> Vec<Token> {
    s.chars().map(Token::Char).collect()
}

/// `A000`, `A001`, ... on `n` lines.
fn numbered(prefix: &str, n: usize) -> Vec<Token> {
    let mut v = Vec::new();
    for i in 0..n {
        if i > 0 {
            v.push(Token::HardReturn);
        }
        v.extend(chars(&format!("{prefix}{i:03}")));
    }
    v
}

fn layout(doc: &Document) -> DocumentLayout {
    let dl = layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default());
    assert_eq!(dl.off_page_glyphs().0, 0);
    dl
}

/// First and last number of the lines containing `prefix` + three digits.
fn range<'a>(lines: impl IntoIterator<Item = &'a LayoutLine>, prefix: &str) -> Option<(usize, usize)> {
    let nums: Vec<usize> = lines
        .into_iter()
        .filter_map(|l| {
            let t = l.text();
            let at = t.find(prefix)? + prefix.len();
            t.get(at..at + 3)?.parse().ok()
        })
        .collect();
    for w in nums.windows(2) {
        assert_eq!(w[0] + 1, w[1], "{prefix}: out of order or missing");
    }
    Some((*nums.first()?, *nums.last()?))
}

fn body(dl: &DocumentLayout, prefix: &str) -> Vec<Option<(usize, usize)>> {
    dl.pages.iter().map(|p| range(&p.lines, prefix)).collect()
}

fn feet(dl: &DocumentLayout, prefix: &str) -> Vec<Option<(usize, usize)>> {
    dl.pages.iter().map(|p| range(&p.footnote_lines, prefix)).collect()
}

fn ends(dl: &DocumentLayout, prefix: &str) -> Vec<Option<(usize, usize)>> {
    dl.pages.iter().map(|p| range(&p.endnote_lines, prefix)).collect()
}

/// Footnotes must stay below the text of their page.
fn assert_no_overlap(dl: &DocumentLayout) {
    for p in &dl.pages {
        let text = p.lines.iter().chain(&p.endnote_lines).map(|l| l.y_top_wpu + l.line_height_wpu).max();
        let foot = p.footnote_lines.iter().map(|l| l.y_top_wpu).min();
        if let (Some(text), Some(foot)) = (text, foot) {
            assert!(text <= foot, "page {}: text ends at {text}, notes start at {foot}", p.page_index);
        }
    }
}

/// `above` lines, a line referring to a footnote of `note` lines, then 60 more lines.
fn footnote_doc(above: usize, note: usize) -> Document {
    let mut d = Document::new();
    d.insert_tokens(&numbered("A", above));
    d.insert_tokens(&[Token::HardReturn]);
    d.insert_tokens(&chars("Ref"));
    d.insert_footnote(&numbered("FN", note));
    d.insert_tokens(&chars(" tail"));
    d.insert_tokens(&[Token::HardReturn]);
    d.insert_tokens(&numbered("B", 60));
    d
}

#[test]
fn footnote_continues_on_the_next_page() {
    for (above, note, b, f) in [
        (40, 20, vec![None, Some((0, 30)), Some((31, 59))], vec![Some((0, 4)), Some((5, 19)), None]),
        // Two lines are the least WP starts a note with; otherwise the text line moves too.
        (43, 20, vec![None, Some((0, 27)), Some((28, 59))], vec![Some((0, 1)), Some((2, 19)), None]),
        (44, 20, vec![None, Some((0, 24)), Some((25, 59))], vec![None, Some((0, 19)), None]),
        // A long note fills whole pages by itself.
        (
            5,
            150,
            vec![None, None, None, Some((0, 27)), Some((28, 59))],
            vec![Some((0, 39)), Some((40, 85)), Some((86, 131)), Some((132, 149)), None],
        ),
    ] {
        let dl = layout(&footnote_doc(above, note));
        assert_eq!(body(&dl, "B"), b, "{above} lines, note of {note}");
        assert_eq!(feet(&dl, "FN"), f, "{above} lines, note of {note}");
        assert_no_overlap(&dl);
    }
}

#[test]
fn many_footnotes_on_one_line_are_all_placed() {
    let mut d = Document::new();
    for i in 0..12 {
        d.insert_tokens(&chars(&format!(" w{i}")));
        d.insert_footnote(&numbered(&format!("N{i:02}x"), 6));
    }
    let dl = layout(&d);
    for i in 0..12 {
        let placed: usize =
            feet(&dl, &format!("N{i:02}x")).iter().flatten().map(|(a, b)| b - a + 1).sum();
        assert_eq!(placed, 6, "note {i}");
    }
    assert_no_overlap(&dl);
}

#[test]
fn tall_endnote_after_another_note_ends() {
    let mut d = Document::new();
    d.insert_tokens(&chars("one"));
    d.insert_endnote(&chars("short note"));
    d.insert_tokens(&chars(" two"));
    d.insert_endnote(&numbered("EN", 130));
    let dl = layout(&d);
    let e = ends(&dl, "EN");
    assert_eq!(e.len(), 3);
    assert_eq!((e[0].unwrap().0, e[2].unwrap().1), (0, 129));
    assert_eq!(e[0].unwrap().1 + 1, e[1].unwrap().0);
    assert_eq!(e[1].unwrap().1 + 1, e[2].unwrap().0);
}

#[test]
fn endnotes_placed_before_more_text_stay_before_it() {
    let mut d = Document::new();
    d.insert_tokens(&chars("one"));
    d.insert_endnote(&numbered("EN", 70));
    d.insert_endnote_placement(false);
    d.insert_tokens(&numbered("B", 60));
    let dl = layout(&d);
    let (e, b) = (ends(&dl, "EN"), body(&dl, "B"));
    let last_note_page = e.iter().rposition(Option::is_some).unwrap();
    assert_eq!(e[last_note_page].unwrap().1, 69);
    assert_eq!(b.iter().position(Option::is_some), Some(last_note_page));
    assert_eq!(b.iter().flatten().last().unwrap().1, 59);
}

#[test]
fn notes_in_table_cells_are_numbered_and_printed() {
    let mut d = Document::new();
    let cells: Vec<Vec<Token>> = (0..4).map(|i| chars(&format!("cell{i}"))).collect();
    d.insert_table(2, 2, None, &cells, None);
    d.table_move_prev_cell();
    d.insert_footnote(&chars("CELLFOOT"));
    d.insert_endnote(&chars("CELLEND"));
    d.move_cursor_doc_end();
    d.insert_tokens(&chars("After"));
    d.insert_footnote(&chars("BODYFOOT"));
    let dl = layout(&d);
    let p = &dl.pages[0];
    let text = |l: &[LayoutLine]| l.iter().map(LayoutLine::text).collect::<Vec<_>>().join("|");
    assert!(text(&p.lines).contains("11cell3"), "{}", text(&p.lines));
    assert!(text(&p.lines).contains("After2"), "{}", text(&p.lines));
    let foot = text(&p.footnote_lines);
    assert!(foot.contains("CELLFOOT") && foot.contains("BODYFOOT"), "{foot}");
    assert!(foot.find("CELLFOOT") < foot.find("BODYFOOT"), "{foot}");
    assert!(text(&p.endnote_lines).contains("CELLEND"));
}

#[test]
fn table_rows_leave_room_for_their_footnotes() {
    // Read from WP 8.1: 40 rows, 12-line note in row `r`; rows above and note lines on page 1.
    for (r, rows1, notes) in [
        (20, 21, [Some((0, 10)), Some((11, 11))]),
        (24, 25, [Some((0, 4)), Some((5, 11))]),
        (26, 26, [None, Some((0, 11))]),
    ] {
        let mut d = Document::new();
        let cells: Vec<Vec<Token>> = (0..40).map(|i| chars(&format!("R{i:03}"))).collect();
        d.insert_table(1, 40, None, &cells, None);
        for _ in r..40 {
            d.table_move_prev_cell();
        }
        d.insert_footnote(&numbered("CA", 12));
        let dl = layout(&d);
        assert_eq!(body(&dl, "R"), [Some((0, rows1 - 1)), Some((rows1, 39))], "note in row {r}");
        assert_eq!(feet(&dl, "CA"), notes, "note in row {r}");
        assert_no_overlap(&dl);
    }
}

#[test]
fn notes_in_columns_are_placed_once() {
    for ty in [ColumnType::Newspaper, ColumnType::BalancedNewspaper, ColumnType::Parallel] {
        let mut d = Document::new();
        d.insert_columns_define(ty, 2, 600, None, 65_536);
        for i in 0..90 {
            d.insert_tokens(&chars(&format!("L{i:03}")));
            if i % 10 == 0 {
                d.insert_footnote(&chars(&format!("NOTE{i:03}")));
            }
            d.insert_tokens(&[Token::HardReturn]);
            if ty == ColumnType::Parallel && i % 30 == 29 {
                d.insert_column_break();
            }
        }
        let dl = layout(&d);
        let notes: Vec<String> = dl
            .pages
            .iter()
            // Those of parallel columns stand at the end of the document (WP 8.1 print).
            .flat_map(|p| p.footnote_lines.iter().chain(&p.endnote_lines))
            .map(LayoutLine::text)
            .collect();
        for i in 0..90 {
            let found = notes.iter().filter(|t| t.contains(&format!("NOTE{i:03}"))).count();
            assert_eq!(found, usize::from(i % 10 == 0), "{ty:?} note at line {i}");
        }
        assert_no_overlap(&dl);
    }
}
