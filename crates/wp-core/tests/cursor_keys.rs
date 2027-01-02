//! The cursor and delete keys with Reveal Codes closed: codes are no places. The same keys were
//! pressed in live WP 8.1, by hand and by macro (docs/re/18, section 11).

use wp_core::{execute_macro, move_by_character, step_to_letter, Attribute, Document, HeadlessMacroHost, Token};

/// `ab`, `cd` in bold, `ef`; shown with `+` and `-` for the codes of bold.
fn text() -> Document {
    let mut doc = Document::new();
    doc.insert_str("ab");
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_str("cd");
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_str("ef");
    doc
}

fn shown(doc: &Document) -> String {
    doc.tokens()
        .iter()
        .map(|t| match t {
            Token::AttrOn(_) => '+',
            Token::AttrOff(_) => '-',
            t => t.to_plain_text().unwrap_or('?'),
        })
        .collect()
}

/// `<` `>` cursor keys, `D` Delete, `B` Backspace, `^` the start of the text; others are typed.
fn keys(doc: &mut Document, keys: &str) -> String {
    for k in keys.chars() {
        match k {
            '<' => move_by_character(doc, false),
            '>' => move_by_character(doc, true),
            '^' => doc.move_cursor_doc_start(),
            'D' if step_to_letter(doc, true) => drop(doc.delete_forward()),
            'B' if step_to_letter(doc, false) => drop(doc.delete_backward()),
            'D' | 'B' => {}
            c => doc.insert_char(c),
        }
    }
    shown(doc)
}

#[test]
fn the_cursor_passes_codes_and_stands_behind_a_letter() {
    assert_eq!(keys(&mut text(), "<<1<<<2<<3"), "a3b2+cd1-ef");
    assert_eq!(keys(&mut text(), "^>>>1>2>3"), "ab+c1d2-e3f");
}

#[test]
fn delete_and_backspace_take_the_next_letter_and_leave_codes() {
    assert_eq!(keys(&mut text(), "^>>D1"), "ab+1d-ef");
    assert_eq!(keys(&mut text(), "^>>DDD1"), "ab+-1f");
    assert_eq!(keys(&mut text(), "BBB1"), "ab+c1-");
    assert_eq!(keys(&mut text(), "BBBBB"), "a+-");
    assert_eq!(keys(&mut text(), "BBBBBBBB"), "+-");
}

#[test]
fn macro_commands_do_the_same_unless_reveal_codes_is_open() {
    let play = |source: &str| {
        let mut doc = text();
        let source = format!("Application (A1; \"WordPerfect\"; Default; \"US\")\n{source}");
        execute_macro(&source, &mut HeadlessMacroHost::new(&mut doc), 1000).unwrap();
        shown(&doc)
    };
    let back = "PosCharPrevious ()\n".repeat(3);
    assert_eq!(play(&format!("PosDocBottom ()\n{back}Type (\"1\")")), "ab+c1d-ef");
    assert_eq!(play("PosDocBottom ()\nDeleteCharPrevious ()\nDeleteCharPrevious ()\nDeleteCharPrevious ()"), "ab+c-");
    assert_eq!(play(&format!("RevealCodes (On!)\nPosDocBottom ()\n{back}Type (\"1\")")), "ab+cd1-ef");
    // The hyphen of `Type` is the code of the hyphen key.
    assert!(play("PosDocBottom ()\nType (\"x-y\")").ends_with("x-y"));
}

#[test]
fn an_overstrike_is_one_letter() {
    let two = |more: &str| {
        let mut doc = Document::new();
        doc.insert_str("two");
        doc.insert_overstrike("a/");
        doc.insert_str(more);
        doc
    };
    assert_eq!(keys(&mut two(""), "<1"), "two1?");
    assert_eq!(keys(&mut two(""), "<<1"), "tw1o?");
    assert_eq!(keys(&mut two("z"), "^>>>>1"), "two?1z");
    assert_eq!(keys(&mut two(""), "B"), "two");
    assert_eq!(keys(&mut two("z"), "^>>>D"), "twoz");
}
