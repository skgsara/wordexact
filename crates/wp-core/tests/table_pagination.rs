//! Tables, columns and rows must continue on following pages: no text may be laid out off the
//! paper or lost. Expected breaks were read from live WP 8.1 prints of the same documents
//! (`docs/re/19-table-pagination.md`).

use std::collections::BTreeMap;
use wp_core::{
    layout_document_pages, ColumnType, Document, DocumentLayout, FallbackMetrics, LayoutOptions,
    IncrementalLayoutCache, RawVariableFunction, TableCellSpan, Token,
};

fn chars(s: &str) -> Vec<Token> {
    s.chars().map(Token::Char).collect()
}

/// `A001`, `A002`, ... on `n` hard-return separated lines.
fn numbered(prefix: char, n: usize) -> Vec<Token> {
    let mut v = Vec::new();
    for i in 1..=n {
        if i > 1 {
            v.push(Token::HardReturn);
        }
        v.extend(chars(&format!("{prefix}{i:03}")));
    }
    v
}

/// `P` paragraphs, then `body`, then two trailing `Z` paragraphs.
fn doc_with(paras: usize, body: impl FnOnce(&mut Document)) -> Document {
    let mut d = Document::new();
    d.insert_tokens(&numbered('P', paras));
    d.insert_tokens(&[Token::HardReturn]);
    body(&mut d);
    d.move_cursor_doc_end();
    d.insert_tokens(&numbered('Z', 2));
    d
}

fn row_doc(paras: usize, cells: &[Vec<Token>], spans: Option<&[TableCellSpan]>) -> Document {
    doc_with(paras, |d| {
        d.insert_table(2, cells.len() / 2, None, cells, spans);
    })
}

/// Rebuild `doc` after changing its table boundary codes.
fn map_codes(doc: &Document, mut f: impl FnMut(&mut RawVariableFunction)) -> Document {
    let mut toks: Vec<Token> = doc.tokens().iter().cloned().collect();
    for t in &mut toks {
        if let Token::RawVariable(rv) = t {
            f(rv);
        }
    }
    let mut out = Document::new();
    out.insert_tokens(&toks);
    out
}

/// Turn on "divide row across pages" (row flag `0x08`) for every row.
fn divide_rows(doc: &Document) -> Document {
    map_codes(doc, |rv| {
        if rv.is_table_row() {
            rv.body.splice(14..14, [0x80, 0x08, 0x00, 0x00, 0x80]);
            let len = u16::from_le_bytes([rv.body[1], rv.body[2]]) + 5;
            rv.body[1..3].copy_from_slice(&len.to_le_bytes());
            assert!(rv.table_row_divides_across_pages());
        }
    })
}

fn layout(doc: &Document) -> DocumentLayout {
    layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default())
}

/// Every body character is laid out exactly once, inside the body area of its page.
fn assert_nothing_lost(doc: &Document, dl: &DocumentLayout) {
    assert_eq!(dl.off_page_glyphs(), (0, Vec::new()));
    let mut seen: BTreeMap<usize, usize> = BTreeMap::new();
    for p in &dl.pages {
        for l in &p.lines {
            assert!(
                l.y_top_wpu >= p.body_top_wpu
                    && l.y_top_wpu + l.line_height_wpu <= p.body_bottom_wpu,
                "page {} line {:?} outside body",
                p.page_index,
                l.text()
            );
            for g in &l.glyphs {
                *seen.entry(g.token_index).or_default() += 1;
            }
        }
    }
    for (i, t) in doc.tokens().iter().enumerate() {
        if matches!(t, Token::Char(_)) {
            assert_eq!(seen.get(&i), Some(&1), "token {i} {t:?}");
        }
    }
}

/// First and last numbered line of `prefix` on each page.
fn ranges(dl: &DocumentLayout, prefix: char) -> Vec<Option<(usize, usize)>> {
    dl.pages
        .iter()
        .map(|p| {
            let nums: Vec<usize> = p
                .lines
                .iter()
                .filter_map(|l| l.text().trim().strip_prefix(prefix)?.parse().ok())
                .collect();
            Some((*nums.iter().min()?, *nums.iter().max()?))
        })
        .collect()
}

fn check(doc: &Document, expected: &[(char, &[Option<(usize, usize)>])]) {
    let dl = layout(doc);
    for (prefix, want) in expected {
        assert_eq!(&ranges(&dl, *prefix), want, "lines {prefix}");
    }
    assert_nothing_lost(doc, &dl);
}

#[test]
fn table_boundary_subgroups_follow_break_context() {
    let mut rv = RawVariableFunction::table_row(None);
    for sub in 0x0A..=0x14u8 {
        rv.subgroup = sub;
        assert_eq!(rv.is_table_row(), (0x0B..=0x10).contains(&sub), "{sub:#x}");
        assert_eq!(rv.is_table_off(), (0x11..=0x13).contains(&sub), "{sub:#x}");
        assert_eq!(rv.is_table_row_hard_page(), sub == 0x10);
    }
}

/// Corpus 436801, 285797, 498293: a table that ended at a page break (`0xD0 0x13`) swallowed the
/// rest of the document as one endless row.
#[test]
fn table_off_at_soft_page_ends_the_table() {
    let doc = row_doc(5, &[numbered('A', 2), numbered('B', 1)], None);
    let mut doc = map_codes(&doc, |rv| {
        if rv.is_table_off() {
            rv.subgroup = 0x13;
        }
    });
    doc.move_cursor_doc_end();
    doc.insert_tokens(&[Token::HardReturn]);
    doc.insert_tokens(&numbered('Q', 120));
    let dl = layout(&doc);
    assert_nothing_lost(&doc, &dl);
    assert_eq!(dl.page_count(), 3);
    // Text after the table is back at the left margin.
    let q = dl.pages[0].lines.iter().find(|l| l.text() == "Q001").unwrap();
    assert_eq!(q.x_start_wpu, dl.pages[0].margin_left_wpu);
}

#[test]
fn hard_page_row_starts_a_page_and_stays_in_the_table() {
    let cells: Vec<_> = "ABCDEF".chars().map(|c| numbered(c, 1)).collect();
    let mut row = 0;
    let doc = map_codes(&row_doc(5, &cells, None), |rv| {
        if rv.is_table_row() {
            row += 1;
            if row == 2 {
                rv.subgroup = 0x10;
            }
        }
    });
    let one = Some((1, 1));
    check(
        &doc,
        &[('B', &[one, None]), ('C', &[None, one]), ('F', &[None, one])],
    );
    let dl = layout(&doc);
    assert!(!dl.pages[1].table_rules.is_empty());
}

/// Rows deleted by the user stay in the file between Undo codes (`0xF1 0x00` .. `0xF1 0x01`).
#[test]
fn rows_kept_for_undo_are_not_laid_out() {
    let cells: Vec<_> = "ABCD".chars().map(|c| numbered(c, 1)).collect();
    let doc = row_doc(1, &cells, None);
    let mut toks: Vec<Token> = doc.tokens().iter().cloned().collect();
    let find = |toks: &[Token], f: fn(&RawVariableFunction) -> bool| {
        toks.iter()
            .rposition(|t| matches!(t, Token::RawVariable(rv) if f(rv)))
            .unwrap()
    };
    let undo = |sub| Token::RawFixed {
        code: 0xF1,
        payload: Box::new(vec![sub, 0, 0]),
    };
    let off = find(&toks, RawVariableFunction::is_table_off);
    toks.insert(off, undo(1));
    let row = find(&toks, RawVariableFunction::is_table_row);
    toks.insert(row, undo(0));
    let mut doc = Document::new();
    doc.insert_tokens(&toks);
    let dl = layout(&doc);
    let text: Vec<String> = dl.pages[0].lines.iter().map(|l| l.text()).collect();
    assert_eq!(text, ["P001", "A001", "B001", "Z001", "Z002"]);
}

#[test]
fn row_that_fits_a_page_moves_down_whole() {
    let cells = [
        numbered('A', 1),
        numbered('B', 1),
        numbered('C', 15),
        numbered('D', 2),
    ];
    let doc = row_doc(45, &cells, None);
    let want: &[_] = &[None, Some((1, 15))];
    check(&doc, &[('A', &[Some((1, 1)), None]), ('C', want)]);
    check(&divide_rows(&doc), &[('C', want)]);
}

#[test]
fn undivided_tall_row_starts_on_a_fresh_page_and_continues() {
    let doc = row_doc(5, &[numbered('A', 120), numbered('B', 3)], None);
    // WP 8.1 also starts at A001 on page 2 and stops at A047, but then drops A048..A120.
    check(
        &doc,
        &[
            ('A', &[None, Some((1, 47)), Some((48, 95)), Some((96, 120))]),
            ('B', &[None, Some((1, 3)), None, None]),
        ],
    );
}

#[test]
fn divided_tall_row_starts_in_place() {
    let cells = [
        numbered('A', 120),
        numbered('B', 60),
        numbered('C', 1),
        numbered('D', 1),
    ];
    check(
        &divide_rows(&row_doc(5, &cells, None)),
        &[
            ('A', &[Some((1, 42)), Some((43, 90)), Some((91, 120))]),
            ('B', &[Some((1, 42)), Some((43, 60)), None]),
            ('C', &[None, None, Some((1, 1))]),
        ],
    );
}

#[test]
fn rows_joined_by_a_span_stay_together_or_continue() {
    let span = |row_span| TableCellSpan {
        col_span: 1,
        row_span,
        covered_from_above: false,
    };
    let spans = [span(3), span(1), span(1), span(1), span(1), span(1)];
    let cells = |n| {
        [
            numbered('A', n),
            numbered('B', 1),
            Vec::new(),
            numbered('C', 1),
            Vec::new(),
            numbered('D', 1),
        ]
    };
    check(
        &row_doc(40, &cells(20), Some(&spans)),
        &[('A', &[None, Some((1, 20))]), ('B', &[None, Some((1, 1))])],
    );
    check(
        &row_doc(5, &cells(120), Some(&spans)),
        &[('A', &[None, Some((1, 47)), Some((48, 95)), Some((96, 120))])],
    );
}

#[test]
fn nested_table_taller_than_a_page_continues() {
    let mut inner = Document::new();
    let inner_cells: Vec<_> = (1..=90).map(|i| chars(&format!("N{i:03}"))).collect();
    inner.insert_table(1, 90, Some(&[2000]), &inner_cells, None);
    let nested: Vec<Token> = inner.tokens().iter().cloned().collect();
    let doc = row_doc(5, &[nested, numbered('B', 1)], None);
    let dl = layout(&doc);
    assert_nothing_lost(&doc, &dl);
    assert!(dl.page_count() >= 3);
    for p in &dl.pages {
        for r in &p.table_rules {
            assert!(r.y0_wpu >= p.body_top_wpu && r.y1_wpu <= p.body_bottom_wpu);
        }
    }
}

fn column_doc(paras: usize, ty: ColumnType, body: impl FnOnce(&mut Document)) -> Document {
    doc_with(paras, |d| {
        d.insert_columns_define(ty, 2, 600, None, 65_536);
        body(d);
        d.move_cursor_doc_end();
        d.insert_columns_off();
    })
}

#[test]
fn tall_parallel_columns_continue() {
    let doc = |ty| {
        column_doc(40, ty, |d| {
            d.insert_tokens(&numbered('A', 80));
            d.insert_column_break();
            d.insert_tokens(&numbered('B', 3));
        })
    };
    check(
        &doc(ColumnType::Parallel),
        &[
            ('A', &[Some((1, 8)), Some((9, 56)), Some((57, 80))]),
            ('B', &[Some((1, 3)), None, None]),
        ],
    );
    check(
        &doc(ColumnType::ParallelBlockProtect),
        &[('A', &[None, Some((1, 48)), Some((49, 80))])],
    );
}

#[test]
fn table_inside_newspaper_columns_continues() {
    let cells: Vec<_> = (1..=70).map(|i| chars(&format!("A{i:03}"))).collect();
    for ty in [ColumnType::Newspaper, ColumnType::BalancedNewspaper] {
        let doc = column_doc(5, ty, |d| {
            d.insert_table(1, 70, Some(&[3000]), &cells, None);
        });
        check(&doc, &[('A', &[Some((1, 52)), Some((53, 70))])]);
    }
}

#[test]
fn cursor_and_incremental_layout_follow_a_divided_row() {
    let mut doc = row_doc(5, &[numbered('A', 120), numbered('B', 3)], None);
    let mut cache = IncrementalLayoutCache::new();
    let opts = LayoutOptions::default();
    let last_a = {
        let dl = layout(&doc);
        let line = dl.pages[3].lines.iter().find(|l| l.text() == "A110").unwrap();
        line.start_token
    };
    doc.set_cursor(last_a);
    let dl = cache.update(&doc, &FallbackMetrics, &opts).clone();
    assert_eq!(dl, layout(&doc));
    assert_eq!(dl.cursor.as_ref().unwrap().page_index, 3);
    doc.insert_char('x');
    let dl = cache.update(&doc, &FallbackMetrics, &opts).clone();
    assert_eq!(dl, layout(&doc));
}

#[test]
fn fixtures_have_no_glyph_off_the_page() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut n = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "wpd") {
            let doc = Document::from_wpd_bytes(&std::fs::read(&path).unwrap()).unwrap();
            let dl = layout(&doc);
            assert_eq!(dl.off_page_glyphs().0, 0, "{}", path.display());
            assert_eq!(dl.off_page_warning(), None);
            n += 1;
        }
    }
    assert!(n >= 10);
}

#[test]
fn text_off_the_paper_is_reported() {
    let cells: Vec<_> = "ABC".chars().map(|c| numbered(c, 1)).collect();
    let mut doc = Document::new();
    doc.insert_table(3, 1, Some(&[5000, 5000, 5000]), &cells, None);
    let dl = layout(&doc);
    assert_eq!(dl.off_page_glyphs(), (4, vec![0]));
    assert!(dl.off_page_warning().unwrap().contains("4 character(s)"));
}
