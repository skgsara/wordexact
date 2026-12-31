//! WP keeps recently deleted text in the file between `0xF1 0x00` and `0xF1 0x01`. Editing next to
//! it must never remove one marker of a pair: the text up to the next marker would vanish, and
//! WP 8.1 crashes on opening such a file.

use wp_core::{Document, Token};

fn mark(sub: u8) -> Token {
    Token::RawFixed {
        code: 0xF1,
        payload: Box::new(vec![sub, 1, 0]),
    }
}

fn chars(s: &str) -> Vec<Token> {
    s.chars().map(Token::Char).collect()
}

/// `(`, `)`, `[` and `]` stand for the markers `0xF1 0x00` to `0xF1 0x03`.
fn doc(text: &str) -> Document {
    let toks: Vec<Token> = text
        .chars()
        .map(|c| match c {
            '(' => mark(0),
            ')' => mark(1),
            '[' => mark(2),
            ']' => mark(3),
            c => Token::Char(c),
        })
        .collect();
    let mut d = Document::new();
    d.insert_tokens(&toks);
    d
}

fn show(d: &Document) -> String {
    d.tokens()
        .iter()
        .map(|t| match t {
            Token::Char(c) => *c,
            Token::RawFixed { code: 0xF1, payload } => ['(', ')', '[', ']'][payload[0] as usize],
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn backspace_and_delete_step_over_deleted_text() {
    // (document, cursor, after Backspace, after Delete)
    for (text, cursor, back, del) in [
        ("ab(xy)cd", 6, "a(xy)cd", "ab(xy)d"),
        ("ab(xy)cd", 2, "a(xy)cd", "ab(xy)d"),
        ("ab(xy)cd", 4, "a(xy)cd", "ab(xy)d"),
        ("ab(x(y)z)cd", 9, "a(x(y)z)cd", "ab(x(y)z)d"),
        ("ab(x)(y)cd", 8, "a(x)(y)cd", "ab(x)(y)d"),
        ("a[bc]d", 5, "a[b]d", "a[bc]"),
        ("a[bc]d", 2, "[bc]d", "a[c]d"),
        ("(x)c", 3, "(x)c", "(x)"),
        ("c(x)", 1, "(x)", "c(x)"),
    ] {
        let mut d = doc(text);
        d.set_cursor(cursor);
        d.delete_backward();
        assert_eq!(show(&d), back, "Backspace in {text} at {cursor}");
        let mut d = doc(text);
        d.set_cursor(cursor);
        d.delete_forward();
        assert_eq!(show(&d), del, "Delete in {text} at {cursor}");
    }
}

#[test]
fn deleting_a_selection_keeps_marker_pairs() {
    for (text, lo, hi, want) in [
        ("ab(xy)cd", 1, 7, "ad"),
        ("ab(xy)cd", 1, 4, "a(xy)cd"),
        ("ab(xy)cd", 4, 7, "ab(xy)d"),
        ("ab(xy)cd", 3, 4, "ab(xy)cd"),
        ("a[bc]d", 0, 3, "[c]d"),
        ("a[bc]d", 3, 6, "a[b]"),
        ("a[b(x)c]d", 2, 8, "a[]d"),
    ] {
        let mut d = doc(text);
        d.delete_range(lo, hi);
        assert_eq!(show(&d), want, "{text} {lo}..{hi}");
    }
}

#[test]
fn typed_and_pasted_text_stays_visible() {
    let mut d = doc("ab(xy)cd");
    d.set_cursor(4);
    d.insert_char('Q');
    assert_eq!(show(&d), "ab(xy)Qcd");

    let mut d = doc("ab(xy)cd");
    let copied = d.tokens_range(1, 4);
    d.move_cursor_doc_end();
    d.insert_tokens(&copied);
    d.insert_tokens(&chars("Z"));
    assert_eq!(show(&d), "ab(xy)cdbZ");
}

#[test]
fn undo_and_redo_restore_the_markers() {
    let mut d = doc("ab(xy)cd");
    d.set_cursor(6);
    d.begin_undo_capture();
    d.delete_backward();
    let after = show(&d);
    let entry = d.finish_undo_capture(None, None).expect("an edit");
    d.apply_undo(&entry);
    assert_eq!(show(&d), "ab(xy)cd");
    d.apply_redo(&entry);
    assert_eq!(show(&d), after);
}
