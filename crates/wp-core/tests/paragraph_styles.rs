//! Editing around paragraph styles. The expected results are what WP 8.1 did with the same keys.

use wp_core::*;

/// Text with `<` and `>` where a paragraph style starts and ends its codes, `\n` for returns.
fn marked(doc: &Document) -> String {
    doc.tokens()
        .iter()
        .filter_map(|t| match t {
            Token::RawVariable(v) => match v.style_marker() {
                Some((StyleMarkerKind::ParaBeginOn1, _)) => Some('<'),
                Some((StyleMarkerKind::ParaEndOn, _)) => Some('>'),
                _ => None,
            },
            t => t.to_plain_text(),
        })
        .collect()
}

fn with_heading(text: &str, lines: &[&str]) -> Document {
    let mut doc = Document::new();
    doc.insert_str(text);
    let pid = doc.ensure_builtin_heading_style(1);
    for line in lines {
        let at = doc.tokens().iter().position(|t| t.to_plain_text() == line.chars().next()).unwrap();
        assert!(doc.apply_style_to_range(pid, at, at + 1));
    }
    doc
}

fn cursor_after(doc: &mut Document, c: char) {
    let at = doc.tokens().iter().position(|t| *t == Token::Char(c)).unwrap();
    doc.set_cursor(at + 1);
}

#[test]
fn delete_at_the_end_of_a_heading_joins_the_next_line_and_keeps_the_heading_closed() {
    let mut doc = with_heading("ab\ncd\nef\n", &["cd"]);
    cursor_after(&mut doc, 'd');
    doc.delete_forward();
    assert_eq!(marked(&doc), "ab\n<cd>ef\n");
    doc.delete_forward();
    assert_eq!(marked(&doc), "ab\n<cd>f\n");
    // A styled paragraph loses its own style when it is joined.
    let mut doc = with_heading("ab\ncd\nef\ngh", &["cd", "ef"]);
    cursor_after(&mut doc, 'd');
    doc.delete_forward();
    assert_eq!(marked(&doc), "ab\n<cd>ef\ngh");
}

#[test]
fn backspace_behind_the_end_codes_of_a_heading_deletes_text() {
    let mut doc = with_heading("ab\ncd\nef\n", &["ab"]);
    let end = doc.tokens().iter().position(|t| *t == Token::HardReturn).unwrap();
    doc.set_cursor(end);
    doc.delete_backward();
    assert_eq!(marked(&doc), "<a>\ncd\nef\n");
}

#[test]
fn a_heading_applied_to_an_empty_line_takes_the_text_typed_there() {
    let mut doc = Document::new();
    doc.insert_str("ab\n\ncd");
    let pid = doc.ensure_builtin_heading_style(1);
    let c = doc.tokens().iter().position(|t| *t == Token::Char('c')).unwrap();
    doc.set_cursor(c - 1);
    let (lo, hi) = doc.line_token_bounds(doc.cursor());
    assert!(doc.apply_style_to_range(pid, lo, hi));
    doc.insert_str("x");
    assert_eq!(marked(&doc), "ab\n<x>\ncd");
}

#[test]
fn typing_goes_on_inside_a_heading_applied_with_the_cursor_at_the_end_of_the_line() {
    let mut doc = Document::new();
    doc.insert_str("ab\ncd");
    let pid = doc.ensure_builtin_heading_style(1);
    let (lo, hi) = doc.line_token_bounds(doc.cursor());
    assert!(doc.apply_style_to_range(pid, lo, hi));
    doc.enter_paragraph_style();
    doc.insert_str("x");
    assert_eq!(marked(&doc), "ab\n<cdx>");
}
