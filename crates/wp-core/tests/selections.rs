//! Selected cells, rectangles and tabular columns: what live WP 8.1 made of the same commands
//! (docs/re/39-editing-selections.md).

use wp_core::selection::{copy_rows, delete_rows, paste_rows, select_shape};
use wp_core::*;

fn layout(doc: &Document) -> DocumentLayout {
    wp_core::layout_document_pages(doc, &FallbackMetrics, &Default::default())
}

/// A table of 3 x 3 with "a1" to "c3" between two lines.
fn table() -> Document {
    let mut doc = Document::new();
    doc.insert_str("Before\n");
    let texts = ["a1", "b1", "c1", "a2", "b2", "c2", "a3", "b3", "c3"];
    let cells: Vec<Vec<Token>> = texts.iter().map(|t| t.chars().map(Token::Char).collect()).collect();
    doc.insert_table(3, 3, None, &cells, None);
    doc.move_cursor_doc_end();
    doc.insert_str("After");
    doc
}

fn place(doc: &Document, text: &str) -> usize {
    let tokens: Vec<Option<char>> = doc.tokens().iter().map(|t| t.to_plain_text()).collect();
    let want: Vec<Option<char>> = text.chars().map(Some).collect();
    tokens.windows(want.len()).position(|w| w == want).unwrap_or_else(|| panic!("{text} not found"))
}

fn grid(doc: &mut Document, at: &str) -> Vec<String> {
    let pos = place(doc, at);
    doc.set_cursor(pos);
    doc.current_table_grid_text().unwrap().iter().map(|r| r.join(" ")).collect()
}

fn block(doc: &Document, a: &str, b: &str) -> CellBlock {
    doc.cells_of_selection(place(doc, a), place(doc, b)).unwrap()
}

#[test]
fn a_selection_that_leaves_a_cell_is_made_of_cells() {
    let doc = table();
    let b = block(&doc, "c1", "b2");
    assert_eq!((b.first_row, b.last_row, b.first_col, b.last_col), (0, 1, 1, 2));
    assert!(!b.is_whole_rows() && !b.is_whole_columns());
    let texts: Vec<String> = doc.cell_ranges(&b).iter().map(|&(lo, hi)| doc.plain_text_range(lo, hi)).collect();
    assert_eq!(texts, ["b1", "c1", "b2", "c2"]);
    // Inside one cell, and from the text into the table, it is a run of text.
    let a1 = place(&doc, "a1");
    assert!(doc.cells_of_selection(a1, a1 + 1).is_none());
    assert!(doc.cells_of_selection(place(&doc, "Before"), a1).is_none());
}

#[test]
fn cells_are_emptied_and_pasted_over_others() {
    let mut doc = table();
    let b = block(&doc, "b2", "c3");
    let copied = doc.copy_cells(&b, CellCopy::Selection).unwrap();
    assert!(doc.cut_cells(&b, CellCopy::Selection));
    assert_eq!(grid(&mut doc, "a1"), ["a1 b1 c1", "a2  ", "a3  "]);
    assert!(doc.paste_cells(None, &copied));
    assert_eq!(grid(&mut doc, "c1"), ["b2 c2 c1", "b3 c3 ", "a3  "]);
    // Past the edge of the table nothing is added.
    let mut doc = table();
    doc.set_cursor(place(&doc, "c3"));
    doc.paste_cells(None, &copied);
    assert_eq!(grid(&mut doc, "a1"), ["a1 b1 c1", "a2 b2 c2", "a3 b3 b2"]);
    // Outside it becomes a table.
    doc.move_cursor_doc_end();
    doc.paste_cells(None, &copied);
    assert_eq!(doc.current_table_grid_text().unwrap(), [["b2", "c2"], ["b3", "c3"]]);
}

#[test]
fn rows_go_above_and_columns_to_the_left() {
    let mut doc = table();
    let b = block(&doc, "a1", "b1");
    let row = doc.copy_cells(&b, CellCopy::Row).unwrap();
    doc.set_cursor(place(&doc, "b3"));
    doc.paste_cells(None, &row);
    assert_eq!(grid(&mut doc, "a2"), ["a1 b1 c1", "a2 b2 c2", "a1 b1 c1", "a3 b3 c3"]);

    let mut doc = table();
    let b = block(&doc, "a1", "a2");
    let column = doc.copy_cells(&b, CellCopy::Column).unwrap();
    doc.set_cursor(place(&doc, "c1"));
    doc.paste_cells(None, &column);
    assert_eq!(grid(&mut doc, "a2"), ["a1 b1 a1 c1", "a2 b2 a2 c2", "a3 b3 a3 c3"]);
    // A column in front of the first keeps the table whole in the file too.
    doc.set_cursor(place(&doc, "a1"));
    doc.paste_cells(None, &column);
    let mut back = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
    assert_eq!(grid(&mut back, "b2"), ["a1 a1 b1 a1 c1", "a2 a2 b2 a2 c2", "a3 a3 b3 a3 c3"]);

    let mut doc = table();
    let b = block(&doc, "a1", "a2");
    assert!(doc.cut_cells(&b, CellCopy::Column));
    assert_eq!(grid(&mut doc, "b2"), ["b1 c1", "b2 c2", "b3 c3"]);
    let b = block(&doc, "b1", "c2");
    assert!(doc.delete_cell_rows(&b));
    assert_eq!(grid(&mut doc, "b3"), ["b3 c3"]);
}

#[test]
fn a_table_is_deleted_in_five_ways() {
    let text = |how| {
        let mut doc = table();
        assert!(doc.delete_table(0, how));
        doc.plain_text()
    };
    assert_eq!(text(DeleteTable::Entire), "Before\nAfter");
    assert_eq!(text(DeleteTable::Structure), "Before\na1\tb1\tc1\na2\tb2\tc2\na3\tb3\tc3After");
    let mut doc = table();
    assert!(doc.delete_table(0, DeleteTable::Contents));
    assert!(!doc.plain_text().contains("a1"));
    assert!(doc.reveal_codes_string().contains("Row"));
}

#[test]
fn attributes_and_justification_belong_to_the_cells() {
    let mut doc = table();
    let b = block(&doc, "a1", "b2");
    assert!(doc.toggle_cell_attribute(&b, Attribute::Bold));
    assert!(doc.set_cells_justification(&b, CellJustify::Center));
    assert!(!doc.reveal_codes_string().contains("Bold"));
    let view = layout(&doc);
    let bold = |text: &str| {
        let at = place(&doc, text);
        let line = view.pages[0].lines.iter().find(|l| l.start_token == at).unwrap();
        (line.glyphs[0].style.bold, line.justification == Justification::Center)
    };
    assert_eq!([bold("a1"), bold("b2"), bold("c1"), bold("a3")], [(true, true), (true, true), (false, false), (false, false)]);
    // The same again takes it off.
    assert!(doc.toggle_cell_attribute(&b, Attribute::Bold));
    let view = layout(&doc);
    assert!(view.pages[0].lines.iter().all(|l| l.glyphs.iter().all(|g| !g.style.bold)));
}

fn lines(text: &str) -> Document {
    let mut doc = Document::new();
    doc.insert_font_face("Courier 10cpi", None);
    for c in text.chars() {
        doc.insert_token(match c {
            '\t' => Token::Tab,
            '\n' => Token::HardReturn,
            c => Token::Char(c),
        });
    }
    doc
}

fn cut(doc: &mut Document, kind: SelectKind, a: usize, b: usize) -> wp_core::selection::CopiedRows {
    let view = layout(doc);
    let ranges = select_shape(doc, &view, kind, a, b).ranges(doc, &view, a, b);
    let rows = copy_rows(doc, kind == SelectKind::TabularColumn, &ranges);
    doc.set_cursor(b);
    delete_rows(doc, &ranges);
    rows
}

#[test]
fn a_rectangle_is_cut_and_pasted_into_the_lines_below_the_cursor() {
    let mut doc = lines("abcdefghijklmnop\nABCDEFGHIJKLMNOP\n0123456789012345\nxy\nqrstuvwxyzqrstuv\n\n1111111111\n2222222222");
    let (a, b) = (place(&doc, "defgh"), place(&doc, "yzq"));
    let rows = cut(&mut doc, SelectKind::Rectangle, a, b);
    assert_eq!(
        doc.plain_text(),
        "abcijklmnop\nABCIJKLMNOP\n01289012345\nxy\nqrsyzqrstuv\n\n1111111111\n2222222222"
    );
    // The cursor is on the last line of the rectangle: a typed letter goes there.
    assert_eq!(doc.cursor(), place(&doc, "yzq"));
    // Pasted behind "xy": an empty line gets spaces, a row that was empty leaves its line alone,
    // and a line that is missing is added.
    doc.set_cursor(place(&doc, "xy") + 2);
    let view = layout(&doc);
    paste_rows(&mut doc, &view, None, &rows);
    assert_eq!(
        doc.plain_text(),
        "abcijklmnop\nABCIJKLMNOP\n01289012345\nxydefgh\nqrDEFGHsyzqrstuv\n  34567\n1111111111\n22tuvwx22222222"
    );
}

#[test]
fn tabular_columns_are_cut_between_the_tabs() {
    let mut doc = lines("one\ttwo\tthree\nuno\tdos\ttres\neins\tzwei\tdrei");
    let (a, b) = (place(&doc, "wo"), place(&doc, "wei"));
    let rows = cut(&mut doc, SelectKind::TabularColumn, a, b);
    assert_eq!(doc.plain_text(), "one\t\tthree\nuno\t\ttres\neins\t\tdrei");
    // In the middle of a column: in front of it. At the end of a line: behind it.
    doc.set_cursor(place(&doc, "hree"));
    let view = layout(&doc);
    paste_rows(&mut doc, &view, None, &rows);
    assert_eq!(doc.plain_text(), "one\t\ttwothree\nuno\t\tdostres\neins\t\tzweidrei");
    doc.set_cursor(place(&doc, "three") + 5);
    let view = layout(&doc);
    paste_rows(&mut doc, &view, None, &rows);
    assert_eq!(doc.plain_text(), "one\t\ttwothreetwo\nuno\t\tdostresdos\neins\t\tzweidreizwei");
}
