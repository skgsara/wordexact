//! `0x88`, the end of centred or flush-right text: every case below was typed into live
//! WP 8.1 with a macro and the saved codes were compared (docs/re/18).

use wp_core::{Document, FindOptions, TabAction, TabAlign, TabKeyPlace, Token};

const CENTER: TabAction = TabAction::CenterOnMargins { dot_leader: false };
const RIGHT: TabAction = TabAction::FlushRight { dot_leader: false };

/// The text with `|` for a Hard Return, `C` `c` `R` `r` for centre and flush right without and
/// with dot leader, and `~` for `0x88`.
fn shown(doc: &Document) -> String {
    doc.tokens().iter().skip(doc.min_cursor()).map(shown_token).collect()
}

fn shown_token(t: &Token) -> String {
    let c = match t {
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
    };
    c.to_string()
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
    // A second alignment code behind the typed text brings a mark of its own.
    assert_eq!(after("Cmid|^$XRr"), "CmidX~Rr~|");
    assert_eq!(after("Cmid|^$R"), "Cmid~R~|");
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

// ---- Decimal and other tabs, pasted text, the Tab key (2027-01-01) ----

/// A text like `shown`, with `.` for a decimal tab, `t` for the Tab key's tab, `i` for an indent,
/// `b` for a back tab and `x`/`y` for centre and right tabs.
fn tabs(doc: &Document) -> String {
    let sub = |t: &Token| match &*t.typed() {
        Token::RawVariable(v) if v.group == 0xE0 => Some(v.subgroup),
        Token::Tab => Some(0x11),
        _ => None,
    };
    let one = |t: &Token| match (sub(t), t) {
        (Some(0x11), _) => "<tab>".into(),
        (Some(0x30), _) => "<ind>".into(),
        (Some(0x00), _) => "<back>".into(),
        (Some(s), _) => format!("<{s:02X}>"),
        (None, Token::Char(c)) => c.to_string(),
        (None, Token::RawSingleByte(0x88)) => "~".into(),
        (None, t) if t.is_paragraph_end() => "|".into(),
        _ => "?".into(),
    };
    doc.tokens().iter().skip(doc.min_cursor()).map(one).collect()
}

fn insert(doc: &mut Document, action: TabAction) {
    doc.insert_tab_action(action);
}

#[test]
fn a_decimal_tab_has_the_mark_in_front_of_the_decimal_character() {
    const DEC: TabAction = TabAction::DecimalTab { dot_leader: false };
    let typed = |text: &str| {
        let mut doc = Document::new();
        insert(&mut doc, DEC);
        doc.insert_str(text);
        doc
    };
    assert_eq!(tabs(&typed("12.50\nx")), "<D0>12~.50|x");
    assert_eq!(tabs(&typed("12\nx")), "<D0>12~|x");
    assert_eq!(tabs(&typed("12.50.7 a.b\nx")), "<D0>12~.50.7 a.b|x");
    // Typed letter by letter, and a second one behind it.
    let mut doc = Document::new();
    insert(&mut doc, DEC);
    "12.5".chars().for_each(|c| doc.insert_char(c));
    insert(&mut doc, DEC);
    doc.insert_str("13");
    doc.insert_char('\n');
    assert_eq!(tabs(&doc), "<D0>12~.5<D0>13~|");
    // The character goes: the mark moves to the end; a new one brings it back.
    let mut doc = typed("12.50\nx");
    doc.move_cursor_doc_start();
    (0..4).for_each(|_| _ = doc.move_cursor_right());
    doc.delete_backward();
    doc.move_cursor_line_end();
    assert_eq!(tabs(&doc), "<D0>1250~|x", "cursor {}", doc.cursor());
    doc.insert_char('.');
    assert_eq!(tabs(&doc), "<D0>1250~.|x");
    // Another decimal character.
    let mut doc = Document::new();
    doc.insert_decimal_align_char(',');
    insert(&mut doc, DEC);
    doc.insert_str("1.5,6\n");
    assert_eq!(tabs(&doc), "?<D0>1.5~,6|");
}

#[test]
fn centre_and_right_tabs_have_the_mark_and_flush_right_text_only_at_the_line_end() {
    let line = |actions: &[(TabAction, &str)]| {
        let mut doc = Document::new();
        for (action, text) in actions {
            insert(&mut doc, *action);
            doc.insert_str(text);
        }
        doc.insert_char('\n');
        tabs(&doc)
    };
    let (ctab, rtab, dec) = (
        TabAction::CenterTab { dot_leader: false },
        TabAction::RightTab { dot_leader: false },
        TabAction::DecimalTab { dot_leader: false },
    );
    assert_eq!(line(&[(ctab, "mid")]), "<50>mid~|");
    assert_eq!(line(&[(RIGHT, "right"), (dec, "1.5")]), "<80>right<D0>1.5~|");
    assert_eq!(line(&[(RIGHT, "right"), (rtab, "15"), (rtab, "15")]), "<80>right<90>15<90>15~|");
    assert_eq!(line(&[(rtab, "15"), (dec, "1.5"), (RIGHT, "a")]), "<90>15~<D0>1~.5<80>a~|");
}

#[test]
fn pasted_replaced_and_deleted_text_leaves_the_mark_at_the_end() {
    let mut doc = Document::new();
    keys(&mut doc, "foo|Cmid|z");
    let copy = doc.copied_range(doc.min_cursor() + 1, doc.min_cursor() + 3);
    doc.move_cursor_up();
    doc.move_cursor_line_end();
    doc.insert_copied_from(None, &copy);
    assert_eq!(shown(&doc), "foo|Cmidoo~|z");
    // Two lines: the first is centred, the rest is not any more.
    let copy = doc.copied_range(doc.min_cursor(), doc.min_cursor() + 4);
    doc.move_cursor_left();
    doc.insert_copied_from(None, &copy);
    assert_eq!(shown(&doc), "foo|Cmidofoo~|o|z");
    // A centred line with its end, pasted into plain text.
    let mut doc = Document::new();
    keys(&mut doc, "Cmid|aabb");
    let start = doc.min_cursor();
    let copy = doc.copied_range(start, start + 6);
    doc.move_cursor_left();
    doc.move_cursor_left();
    doc.insert_copied_from(None, &copy);
    assert_eq!(shown(&doc), "Cmid~|aaCmid~|bb");
    let opts = FindOptions::default();
    assert_eq!(doc.replace_all("mid", "new", opts), 2);
    assert_eq!(shown(&doc), "Cnew~|aaCnew~|bb");
    // A heading centres its line.
    let mut doc = Document::new();
    keys(&mut doc, "Title|body");
    let pid = doc.ensure_builtin_heading_style(1);
    let start = doc.min_cursor();
    doc.apply_style_to_range(pid, start, start + 1);
    let end = doc.tokens().iter().position(|t| *t == Token::RawSingleByte(0x88)).expect("a mark");
    assert!(doc.tokens()[end + 1].is_paragraph_end());
}

/// A file saved straight after a letter was typed into the line lacks the mark, as WP's does.
#[test]
fn a_letter_typed_last_takes_the_mark_out_of_the_file() {
    let saved = |doc: &Document| shown(&Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap());
    let mut doc = Document::new();
    keys(&mut doc, "Cmid|^>>X");
    assert_eq!(shown(&doc), "CmXid~|");
    assert_eq!(saved(&doc), "CmXid|");
    doc.move_cursor_right();
    assert_eq!(saved(&doc), "CmXid~|");
    // In front of the code too, and only the next mark of the line.
    let mut doc = Document::new();
    keys(&mut doc, "aCmidRrs|^X");
    assert_eq!(saved(&doc), "XaCmidRrs~|");
    // Not where the alignment code came into a line that had its end.
    let mut doc = Document::new();
    keys(&mut doc, "Cmid|^$XRr");
    assert_eq!(saved(&doc), "CmidX~Rr~|");
}

/// Every line was typed in live WP 8.1 with `TabKey ()` (docs/re/18, "The Tab key").
#[test]
fn the_tab_key_writes_a_tab_an_indent_or_the_tab_of_the_stop() {
    let place = TabKeyPlace::default();
    let run = |text: &str, place: TabKeyPlace| {
        let mut doc = Document::new();
        for c in text.chars() {
            match c {
                '>' => doc.press_tab_key(place),
                'C' => doc.insert_tab_action(CENTER),
                'R' => doc.insert_tab_action(RIGHT),
                c => doc.insert_char(c),
            }
        }
        tabs(&doc)
    };
    assert_eq!(run(">>abc>>def\n>x", place), "<tab><tab>abc<ind><ind>def|<tab>x");
    assert_eq!(run("abc >def", place), "abc <ind>def");
    assert_eq!(run("Cmid>x\n", place), "<40>mid~<ind>x|");
    // Nothing behind flush-right text or the last tab stop.
    assert_eq!(run("Rright>x\n", place), "<80>rightx~|");
    assert_eq!(run("a>x", TabKeyPlace { stop: None, ..place }), "ax");
    // A tab in the later lines of a paragraph, and the kinds of stops.
    assert_eq!(run("a>x", TabKeyPlace { first_line: false, ..place }), "a<tab>x");
    let stop = |align, dots| TabKeyPlace { stop: Some((align, dots)), ..place };
    assert_eq!(run("a>x", stop(TabAlign::Center, false)), "a<51>x");
    assert_eq!(run("a>x", stop(TabAlign::Right, true)), "a<93>x");
    assert_eq!(run("a>x", stop(TabAlign::Decimal, false)), "a<D1>x");
    assert_eq!(run("a>x", stop(TabAlign::Left, true)), "a<13>x");
}

#[test]
fn the_tab_key_at_the_left_of_a_later_line_indents_the_paragraph() {
    let later = TabKeyPlace { first_line: false, line_start: true, ..TabKeyPlace::default() };
    let run = |before: &[TabAction], text: &str| {
        let mut doc = Document::new();
        before.iter().for_each(|a| doc.insert_tab_action(*a));
        doc.insert_str(text);
        doc.press_tab_key(later);
        doc.insert_char('X');
        tabs(&doc)
    };
    let tab = TabAction::LeftTab { dot_leader: false };
    use TabAction::{BackTab, LeftIndent};
    assert_eq!(run(&[], "abc"), "<ind><back>abcX");
    assert_eq!(run(&[tab, tab], "abc"), "<ind><ind>abcX");
    assert_eq!(run(&[LeftIndent, tab], "abc"), "<ind><ind>abcX");
    assert_eq!(run(&[LeftIndent], "abc"), "<ind><ind><back>abcX");
    assert_eq!(run(&[LeftIndent, BackTab], "abc"), "<ind><ind><back>abcX");
}

/// Live WP 8.1: no mark at all under centre and right justification, and none between two centre
/// codes, which meet when two centred lines are joined.
#[test]
fn where_wp_writes_no_mark() {
    use wp_core::Justification;
    let line = |just: Option<Justification>| {
        let mut doc = Document::new();
        if let Some(just) = just {
            doc.insert_justification(just);
        }
        for action in [TabAction::DecimalTab { dot_leader: false }, TabAction::RightTab { dot_leader: false }, RIGHT] {
            doc.insert_tab_action(action);
            doc.insert_str("1.5");
            doc.insert_token(Token::HardReturn);
        }
        doc.tokens().iter().filter(|t| **t == Token::RawSingleByte(0x88)).count()
    };
    assert_eq!(line(None), 3);
    assert_eq!(line(Some(Justification::Full)), 3);
    assert_eq!(line(Some(Justification::Center)), 0);
    assert_eq!(line(Some(Justification::Right)), 0);
    assert_eq!(after("Cone|Ctwo|^$D"), "ConeCtwo~|");
    assert_eq!(after("Cone|Rtwo|^$D"), "Cone~Rtwo~|");
}

/// Attribute codes at the end of aligned text stand in front of the mark (live WP 8.1).
#[test]
fn attributes_at_the_end_of_aligned_text_stand_in_front_of_the_mark() {
    use wp_core::Attribute::Bold;
    let codes = |doc: &Document| -> String {
        let letter = |t: &Token| match t {
            Token::AttrOn(_) => "+".into(),
            Token::AttrOff(_) => "-".into(),
            t => shown_token(t),
        };
        doc.tokens().iter().skip(doc.min_cursor()).map(letter).collect()
    };
    let mut doc = Document::new();
    keys(&mut doc, "Cab|^$");
    doc.toggle_attribute(Bold);
    doc.insert_char('c');
    assert_eq!(codes(&doc), "Cab+c-~|");
    // A block that ends there, by both ways to format it.
    for toggle in [true, false] {
        let mut doc = Document::new();
        keys(&mut doc, "Cab|");
        let (from, to) = (doc.min_cursor() + 2, doc.min_cursor() + 4);
        if toggle { doc.toggle_attribute_over(Bold, from, to) } else { doc.apply_attribute_to_range(Bold, from, to) }
        assert_eq!(codes(&doc), "Ca+b-~|");
    }
}

/// Live WP 8.1: the next tab stop must lie in front of the right margin. With the stops of a new
/// document twelve tabs fit in a line of 6.5 inches.
#[test]
fn a_tab_stop_at_the_right_margin_is_none() {
    use wp_core::{layout_document_pages, FallbackMetrics, LayoutOptions};
    let press = |doc: &mut Document| {
        let layout = layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default());
        doc.press_tab_key(TabKeyPlace::of(doc, &layout));
    };
    let mut doc = Document::new();
    (0..15).for_each(|_| press(&mut doc));
    assert_eq!(doc.tokens().len() - doc.min_cursor(), 12);
    let mut doc = Document::new();
    let stop = |pos_wpu| wp_core::TabStop { pos_wpu, align: TabAlign::Left, dot_leader: false };
    doc.insert_tab_set(&wp_core::TabSetDef { relative: false, origin_wpu: 0, stops: vec![stop(3000), stop(9600)] });
    let before = doc.tokens().len();
    (0..4).for_each(|_| press(&mut doc));
    assert_eq!(doc.tokens().len() - before, 1);
}

/// Nothing is left of a copied half of WP's undo marks; the paste stopped the program.
#[test]
fn pasting_half_an_undo_mark_changes_nothing() {
    let mut doc = Document::new();
    keys(&mut doc, "Cab|");
    let half = Token::RawFixed { code: 0xF1, payload: Box::new(vec![0, 1, 0]) };
    doc.insert_tokens(&[half]);
    assert_eq!(shown(&doc), "Cab~|");
}
