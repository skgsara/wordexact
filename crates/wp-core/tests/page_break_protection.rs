//! Widow/Orphan and Block Protect must move text to the next page, not drop it.

use wp_core::*;

fn text_on_pages(doc: &Document) -> Vec<String> {
    let layout = layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default());
    let page = |p: &PageLayout| p.lines.iter().map(|l| l.text()).collect::<Vec<_>>().join(" ");
    layout.pages.iter().map(|p| page(p)).collect()
}

fn paragraphs(doc: &mut Document, from: usize, to: usize) {
    for i in from..to {
        doc.insert_str(&format!("para{i:02} {}\n", "lorem ipsum dolor sit amet consectetur ".repeat(5)));
    }
}

fn assert_all_once(doc: &Document, count: usize, what: &str) {
    let pages = text_on_pages(doc);
    let all = pages.join(" ");
    for i in 0..count {
        let name = format!("para{i:02}");
        assert_eq!(all.matches(&name).count(), 1, "{what}: {name} on {} pages", pages.len());
    }
    let letters = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).count();
    assert_eq!(letters(&all), letters(&doc.plain_text()), "{what}");
}

#[test]
fn protection_keeps_all_text_of_columns() {
    for kind in [ColumnType::Parallel, ColumnType::Newspaper] {
        for protect in [Document::insert_widow_orphan as fn(&mut Document, bool), Document::insert_block_protect] {
            for before in 0..8 {
                let mut doc = Document::new();
                protect(&mut doc, true);
                doc.insert_str(&"x\n".repeat(before));
                paragraphs(&mut doc, 0, 3);
                doc.insert_columns_define(kind, 2, 600, None, 65536);
                paragraphs(&mut doc, 3, 40);
                assert_all_once(&doc, 40, &format!("{kind:?}, {before} lines before"));
            }
        }
    }
}

/// The block starts inside a line that moves to the next page as a whole.
#[test]
fn block_protect_inside_a_line_keeps_the_start_of_the_line() {
    for before in 0..12 {
        let mut doc = Document::new();
        paragraphs(&mut doc, 0, 14);
        doc.insert_str(&"x\n".repeat(before));
        doc.insert_str("start of the line ");
        doc.insert_block_protect(true);
        paragraphs(&mut doc, 14, 18);
        doc.insert_block_protect(false);
        assert_all_once(&doc, 18, &format!("{before} lines before"));
        let page = text_on_pages(&doc).into_iter().find(|p| p.contains("start of the line")).unwrap();
        assert!(page.contains("para14") && page.contains("para17"), "{before}: {page}");
    }
}

/// WP counts only the part up to Block Protect Off, so a longer table behind it stays in place.
#[test]
fn a_block_that_ends_in_a_table_cell_does_not_move_the_table() {
    let mut doc = Document::new();
    doc.insert_str(&"x\n".repeat(20));
    doc.insert_block_protect(true);
    doc.insert_str("title\n");
    let mut cells: Vec<Vec<Token>> = (0..60).map(|i| format!("row{i}").chars().map(Token::Char).collect()).collect();
    cells[2].push(Token::RawVariable(RawVariableFunction::block_protect_code(false)));
    assert!(doc.insert_table(1, 60, None, &cells, None));
    let pages = text_on_pages(&doc);
    assert!(pages[0].contains("title") && pages[0].contains("row10"), "{pages:?}");
}
