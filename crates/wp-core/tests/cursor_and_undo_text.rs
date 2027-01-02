//! The cursor does not stand in text that WP keeps in the file for its Undo (`F1 00` .. `F1 01`).
use wp_core::{Attribute, Document, Token};

fn mark(n: u8) -> Token {
    Token::RawFixed { code: 0xF1, payload: Box::new(vec![n, 1, 0]) }
}

#[test]
fn arrows_and_word_steps_leave_out_deleted_text() {
    let mut doc = Document::new();
    doc.insert_str("a");
    for t in [mark(0), Token::Char('o'), mark(1), mark(2), Token::Char('O'), mark(3)] {
        doc.insert_token(t);
    }
    doc.insert_str("ne two");
    doc.move_cursor_doc_start();
    let first = doc.cursor();
    assert!(doc.move_cursor_word_right());
    let two = doc.cursor();
    assert_eq!(doc.tokens()[two], Token::Char('t'));
    assert!(doc.move_cursor_word_left());
    assert_eq!(doc.cursor(), first);
    // "aOne": four steps to the space.
    for c in ['a', 'O', 'n', 'e'] {
        doc.move_cursor_right();
        assert_eq!(doc.tokens()[doc.cursor() - 1], Token::Char(c));
    }
    for _ in 0..4 {
        doc.move_cursor_left();
    }
    assert_eq!(doc.cursor(), first);
}

#[test]
fn a_code_in_a_word_does_not_end_it() {
    let mut doc = Document::new();
    doc.insert_str("ab");
    doc.insert_token(Token::AttrOn(Attribute::Bold));
    doc.insert_str("cd ef");
    doc.move_cursor_doc_start();
    doc.move_cursor_word_right();
    assert_eq!(doc.tokens()[doc.cursor()], Token::Char('e'));
    doc.move_cursor_word_left();
    assert_eq!(doc.cursor(), doc.min_cursor());
}
