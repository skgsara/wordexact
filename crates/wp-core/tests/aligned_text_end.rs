//! `0x88`, the end of centred or flush-right text: every case below was typed into live
//! WP 8.1 with a macro and the saved codes were compared (docs/re/18).

use wp_core::{Document, TabAction, Token};

const CENTER: TabAction = TabAction::CenterOnMargins { dot_leader: false };
const RIGHT: TabAction = TabAction::FlushRight { dot_leader: false };

/// The text with `|` for a Hard Return, `C` `c` `R` `r` for centre and flush right without and
/// with dot leader, and `~` for `0x88`.
fn shown(doc: &Document) -> String {
    doc.tokens()
        .iter()
        .skip(doc.min_cursor())
        .map(|t| match t {
            Token::Char(c) => *c,
            Token::RawSingleByte(0x88) => '~',
            Token::RawVariable(v) if v.group == 0xE0 => match v.subgroup {
                0x40 => 'C',
                0x42 => 'c',
                0x80 => 'R',
                0x82 => 'r',
                _ => '?',
            },
            t if t.is_paragraph_end() => '|',
            _ => '?',
        })
        .collect()
}

/// Keys: letters are typed, `|` Enter, `C` Center, `R` Flush Right, `<` and `>` cursor keys,
/// `^` document start, `$` line end, `v` one line down (by tokens), `D` Delete, `B` Backspace.
fn keys(doc: &mut Document, keys: &str) {
    for k in keys.chars() {
        match k {
            '|' => doc.insert_token(Token::HardReturn),
            'C' => doc.insert_tab_action(CENTER),
            'R' => doc.insert_tab_action(RIGHT),
            '<' => drop(doc.move_cursor_left()),
            '>' => drop(doc.move_cursor_right()),
            '^' => doc.move_cursor_doc_start(),
            '$' => doc.move_cursor_line_end(),
            'v' => {
                doc.move_cursor_line_end();
                doc.move_cursor_right();
            }
            'D' => drop(doc.delete_forward()),
            'B' => drop(doc.delete_backward()),
            c => doc.insert_char(c),
        }
    }
}

fn after(k: &str) -> String {
    let mut doc = Document::new();
    keys(&mut doc, k);
    shown(&doc)
}

const BASE: &str = "plain|Cmid|Rright|leftCmidRright|last|";

#[test]
fn the_line_end_and_the_next_alignment_code_end_aligned_text() {
    assert_eq!(after(BASE), "plain|Cmid~|Rright~|leftCmid~Rright~|last|");
    // A Hard Return directly behind the code, and a Hard Page.
    assert_eq!(after("abc^C|"), "C~|abc");
    assert_eq!(after("Rmid|"), "Rmid~|");
    // Flush-right text gets none in front of another alignment code.
    assert_eq!(after("RaCbCc|"), "RaCbCc~|");
}

/// WP takes the mark away while a letter is typed and writes it again with the next cursor key
/// or attribute (seen: `X` at the end and save gave `CmidX|`; the same followed by one cursor
/// key, by a Bold toggle or by typing elsewhere gave `CmidX~|`). wordexact keeps it at the end.
#[test]
fn text_typed_at_the_end_of_aligned_text_stands_in_front_of_the_mark() {
    assert_eq!(after(&format!("{BASE}^v$X")), "plain|CmidX~|Rright~|leftCmid~Rright~|last|");
    assert_eq!(after(&format!("{BASE}^v$XY<<Z")), "plain|CmidZXY~|Rright~|leftCmid~Rright~|last|");
    assert_eq!(after(&format!("{BASE}^v$X|")), "plain|CmidX~||Rright~|leftCmid~Rright~|last|");
    assert_eq!(after(&format!("{BASE}^v$XB")), "plain|Cmid~|Rright~|leftCmid~Rright~|last|");
    assert_eq!(after(&format!("{BASE}^v$XD")), "plain|CmidX~Rright~|leftCmid~Rright~|last|");
    // One cursor key leads from the end of the typed text to the next line.
    assert_eq!(after("Cmid|next^$X>Y"), "CmidX~|Ynext");
    // A second alignment code behind the typed text.
    assert_eq!(after("Cmid|^$XRr"), "CmidX~Rr|");
    // Backspace at the end of the line leaves it.
    assert_eq!(after(&format!("{BASE}^v$B")), "plain|Cmi~|Rright~|leftCmid~Rright~|last|");
}

#[test]
fn a_line_end_inside_aligned_text_ends_it_there() {
    assert_eq!(after("Cabcdef<<<|"), "Cabc~|def");
    // The rest of the line is not centred any more and loses its mark.
    assert_eq!(after(&format!("{BASE}^v$<|")), "plain|Cmi~|d|Rright~|leftCmid~Rright~|last|");
}

#[test]
fn joined_lines_have_the_mark_at_the_new_end() {
    // Plain text joined to a centred line: nothing changes.
    assert_eq!(after(&format!("{BASE}^$D")), "plainCmid~|Rright~|leftCmid~Rright~|last|");
    // Centred text followed by a flush-right line keeps its mark in front of the code.
    assert_eq!(after(&format!("{BASE}^v$D")), "plain|Cmid~Rright~|leftCmid~Rright~|last|");
    // Plain text joined behind aligned text: the mark moves to the end.
    assert_eq!(after("Cmid|plain|^$D"), "Cmidplain~|");
    let mut doc = Document::new();
    keys(&mut doc, BASE);
    let last = doc.tokens().iter().position(|t| *t == Token::Char('l') ).unwrap();
    let last = (last + 1..doc.tokens().len()).find(|&i| doc.tokens()[i] == Token::Char('l') && doc.tokens()[i + 1] == Token::Char('a')).unwrap();
    doc.set_cursor(last);
    doc.delete_backward();
    assert_eq!(shown(&doc), "plain|Cmid~|Rright~|leftCmid~Rrightlast~|");
}

#[test]
fn deleting_the_alignment_code_takes_its_mark() {
    let mut doc = Document::new();
    keys(&mut doc, BASE);
    let center = doc.tokens().iter().position(|t| matches!(t, Token::RawVariable(v) if v.subgroup == 0x40)).unwrap();
    doc.set_cursor(center);
    doc.delete_forward();
    assert_eq!(shown(&doc), "plain|mid|Rright~|leftCmid~Rright~|last|");
    // The flush-right code of a line with both: its text joins the centred text.
    let mut doc = Document::new();
    keys(&mut doc, "leftCmidRright|");
    let right = doc.tokens().iter().position(|t| matches!(t, Token::RawVariable(v) if v.subgroup == 0x80)).unwrap();
    doc.set_cursor(right + 1);
    doc.delete_backward();
    assert_eq!(shown(&doc), "leftCmidright~|");
}

#[test]
fn center_and_flush_right_given_again_switch_the_dot_leader() {
    assert_eq!(after("CaCbRRc|"), "cab~rc~|");
    assert_eq!(after("CaCCb|RRRc|"), "Cab~|Rc~|");
}

#[test]
fn wp_files_keep_their_marks_when_saved_unchanged() {
    let mut doc = Document::new();
    keys(&mut doc, BASE);
    let bytes = doc.to_wpd_bytes();
    let again = Document::from_wpd_bytes(&bytes).unwrap();
    assert_eq!(again.to_wpd_bytes(), bytes);
    assert_eq!(shown(&again), shown(&doc));
    assert!(!again.reveal_codes_string().contains("0x88"));
}

/// In WP's own files the mark also stands alone in a table cell (`mileage.wpt`): text typed
/// behind it and taken away again leaves the file as it was.
#[test]
fn a_mark_without_an_alignment_code_stays_when_text_is_typed_behind_it() {
    let mut doc = Document::new();
    doc.insert_tokens(&[Token::Char('a'), Token::HardReturn, Token::RawSingleByte(0x88), Token::HardReturn, Token::Char('b')]);
    let before = doc.to_wpd_bytes();
    let mark = doc.tokens().iter().position(|t| *t == Token::RawSingleByte(0x88)).unwrap();
    doc.set_cursor(mark + 1);
    doc.insert_char('x');
    assert_eq!(doc.tokens()[mark], Token::RawSingleByte(0x88));
    doc.delete_backward();
    assert_eq!(doc.to_wpd_bytes(), before);
}
