//! Codes WP 8.1 keeps in the text for itself, and codes it shows under its own names
//! (docs/re/22, section 4). Every expectation here was seen in the live program.

use wp_core::{Document, RawVariableFunction, Token};

fn var(group: u8, sub: u8, body: &[u8]) -> Token {
    Token::RawVariable(RawVariableFunction::new(group, sub, body.to_vec()))
}

fn doc_of(tokens: &[Token]) -> Document {
    let mut doc = Document::new();
    doc.insert_tokens(tokens);
    // Through a file, so that the tokens are what a loaded document holds.
    let bytes = doc.to_wpd_bytes();
    let doc = Document::from_wpd_bytes(&bytes).unwrap();
    assert_eq!(doc.to_wpd_bytes(), bytes);
    doc
}

fn chars(text: &str) -> Vec<Token> {
    text.chars().map(Token::Char).collect()
}

/// `ab`, the mark, `cd`.
fn around(mark: Token) -> Document {
    let mut tokens = chars("ab");
    tokens.push(mark);
    tokens.extend(chars("cd"));
    doc_of(&tokens)
}

fn unseen() -> Vec<Token> {
    let mut marks: Vec<Token> =
        [0x85, 0x88, 0x8C, 0x8D, 0x8E, 0x9B, 0x9C, 0xA2, 0xA3, 0xB0, 0xB3, 0xBC].map(Token::RawSingleByte).to_vec();
    marks.extend([
        var(0xE2, 0x01, &[0, 0, 0]),
        var(0xE2, 0x02, &[0, 0, 0]),
        var(0xE2, 0x0A, &[0, 4, 0, 0x50, 0, 0, 0]),
        var(0xD1, 0x0F, &[0, 3, 0, 0, 0, 0]),
        var(0xD4, 0x10, &[3, 2, 0, 0xFF, 0xFF]),
        var(0xD4, 0x11, &[3, 0, 0]),
        var(0xD4, 0x5F, &[0, 6, 0, 5, 0, 0, 0, 0, 1]),
    ]);
    marks
}

#[test]
fn wp_shows_nothing_for_its_own_marks() {
    for mark in unseen() {
        let doc = around(mark.clone());
        assert!(doc.reveal_codes_string().ends_with("abcd"), "{mark:?}: {}", doc.reveal_codes_string());
        assert_eq!(doc.plain_text(), "abcd");
    }
}

#[test]
fn the_cursor_has_no_place_at_a_mark() {
    for mark in unseen() {
        let mut doc = around(mark.clone());
        let b = doc.tokens().iter().position(|t| *t == Token::Char('b')).unwrap();
        // Right from between a and b: behind b, then behind c.
        doc.set_cursor(b);
        assert!(doc.move_cursor_right());
        doc.insert_char('X');
        assert!(doc.plain_text().starts_with("abX") || doc.plain_text() == "abXcd", "{mark:?}");
        let mut doc = around(mark.clone());
        doc.set_cursor(b);
        doc.move_cursor_right();
        doc.move_cursor_right();
        doc.insert_char('X');
        assert_eq!(doc.plain_text(), "abcXd", "{mark:?}");
        // Left from the end: two keys lead to the place between b and c, a third behind a.
        let mut doc = around(mark.clone());
        doc.move_cursor_doc_end();
        for _ in 0..3 {
            assert!(doc.move_cursor_left());
        }
        doc.insert_char('X');
        assert_eq!(doc.plain_text(), "aXbcd", "{mark:?}");
    }
}

#[test]
fn delete_and_backspace_take_the_letter_beside_a_mark() {
    for mark in unseen() {
        let whole = around(mark.clone());
        let b = whole.tokens().iter().position(|t| *t == Token::Char('b')).unwrap();
        // Delete from behind b, on either side of the mark, takes c.
        for pos in [b + 1, b + 2] {
            let mut doc = whole.clone();
            doc.set_cursor(pos);
            assert_eq!(doc.delete_forward(), Some(Token::Char('c')), "{mark:?} at {pos}");
            assert_eq!(doc.plain_text(), "abd");
        }
        // Backspace from in front of c, on either side of the mark, takes b.
        for pos in [b + 1, b + 2] {
            let mut doc = whole.clone();
            doc.set_cursor(pos);
            assert_eq!(doc.delete_backward(), Some(Token::Char('b')), "{mark:?} at {pos}");
            assert_eq!(doc.plain_text(), "acd");
        }
    }
}

/// `[HPg]`, then the codes of a Delay code that have come due, as in the corpus file `44de..`:
/// `D1 16`, top and bottom margin, `D1 17`, then `[Suppress]`.
fn due_delay_codes() -> Document {
    let mut tokens = chars("ab");
    tokens.push(Token::HardPage);
    tokens.push(var(0xD1, 0x16, &[3, 7, 0, 1, 4, 0, 0x8D, 0xAA, 2, 0]));
    tokens.push(var(0xE2, 0x0A, &[0, 4, 0, 0x50, 0, 0, 0]));
    tokens.push(Token::MarginTop(wp_core::Wpu(1800)));
    tokens.push(Token::MarginBottom(wp_core::Wpu(1800)));
    tokens.push(var(0xD1, 0x17, &[3, 0, 0]));
    tokens.push(var(0xD1, 0x02, &[0, 1, 0, 1, 0, 0x0A]));
    tokens.extend(chars("cd"));
    doc_of(&tokens)
}

#[test]
fn due_delayed_codes_are_one_code() {
    let whole = due_delay_codes();
    let codes = whole.reveal_codes_string();
    assert!(codes.ends_with("ab[HPg][Delay Codes][Suppress]cd"), "{codes}");
    let begin = whole.tokens().iter().position(|t| t.due_delay_codes() == Some(true)).unwrap();
    let end = whole.tokens().iter().position(|t| t.due_delay_codes() == Some(false)).unwrap();
    // One key each way.
    let mut doc = whole.clone();
    doc.set_cursor(begin);
    assert!(doc.move_cursor_right());
    assert_eq!(doc.cursor(), end + 1);
    assert!(doc.move_cursor_left());
    assert_eq!(doc.cursor(), begin);
    // Delete in front of it and Backspace behind it take the run and nothing else.
    for backward in [false, true] {
        let mut doc = whole.clone();
        doc.set_cursor(if backward { end + 1 } else { begin });
        if backward { doc.delete_backward() } else { doc.delete_forward() };
        assert!(doc.reveal_codes_string().ends_with("ab[HPg][Suppress]cd"), "{}", doc.reveal_codes_string());
        assert_eq!(doc.tokens().len(), whole.tokens().len() - (end + 1 - begin));
    }
}

#[test]
fn wp_names_of_codes_that_were_shown_raw() {
    let named = [
        (var(0xD4, 0x01, &[0, 2, 0, 0x2E, 0, 0x2C, 0]), "[Thousands Sep]"),
        (var(0xD4, 0x02, &[0, 1, 0, 0, 1]), "[Undrln Space]"),
        (var(0xD4, 0x03, &[0, 1, 0, 1, 0]), "[Undrln Tab]"),
        (var(0xD3, 0x07, &[0, 2, 0, 0x64, 0]), "[Leading Adj]"),
        (var(0xD1, 0x13, &[0, 1, 0, 1]), "[Dbl-Sided Print]"),
        (var(0xD1, 0x0C, &[0, 1, 0, 1]), "[Footnote Cont Msg]"),
        (var(0xD4, 0x16, &[0, 1, 0, 1]), "[Kern]"),
        (var(0xE0, 0x18, &[0, 0, 0, 0xE1, 0x19]), "[Hd Tbl Tab]"),
        (var(0xE0, 0x48, &[0, 0, 0, 0x68, 0x10, 0x68, 0x10, 0x32, 0, 0x68, 0x10]), "[Hd Center on Pos]"),
        (var(0xE0, 0xC0, &[0, 0, 0, 0xAF, 0x1C, 0xAF, 0x1C, 0x3B, 0, 0x25, 0x1E]), "[Hd Tab]"),
        (Token::RawSingleByte(0x87), "[Dorm HRt]"),
    ];
    for (code, name) in named {
        let doc = around(code.clone());
        assert!(doc.reveal_codes_string().ends_with(&format!("ab{name}cd")), "{}", doc.reveal_codes_string());
        // A code WP shows is a place for the cursor and goes with one key.
        let at = doc.tokens().iter().position(|t| *t == code).unwrap();
        let mut edited = doc.clone();
        edited.set_cursor(at);
        assert_eq!(edited.delete_forward(), Some(code.clone()));
        assert_eq!(edited.plain_text(), doc.plain_text());
    }
}

#[test]
fn a_tab_in_a_table_cell_goes_to_the_next_stop() {
    let tab = var(0xE0, 0x18, &[0, 0, 0, 0xE1, 0x19]);
    let Token::RawVariable(v) = &tab else { unreachable!() };
    assert!(matches!(v.tab_action(), Some(wp_core::TabAction::LeftTab { dot_leader: false })));
}

#[test]
fn an_attribute_inside_itself_is_shown_as_ignored() {
    // WP 8.1 shows `[Ignore: Bold>` and `<Ignore: Bold]` for `F2 8C` and `F3 8C`.
    let fixed = |code: u8, attr: u8| Token::RawFixed { code, payload: Box::new(vec![attr]) };
    let mut tokens = vec![Token::AttrOn(wp_core::Attribute::Bold)];
    tokens.extend(chars("ab"));
    tokens.push(fixed(0xF2, 0x8C));
    tokens.extend(chars("cd"));
    tokens.push(fixed(0xF3, 0x8C));
    tokens.push(Token::AttrOff(wp_core::Attribute::Bold));
    let doc = doc_of(&tokens);
    let codes = doc.reveal_codes_string();
    assert!(codes.ends_with("[Bold On]ab[Ignore: Bold On]cd[Ignore: Bold Off][Bold Off]"), "{codes}");
}
