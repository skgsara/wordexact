//! Blocks that hold only part of a style or table. The expected results are those of live WP 8.1
//! for the same keys; the broken files wordexact used to write made it hang or drop words.

use wp_core::codes::{Attribute, RawVariableFunction, StyleMarkerKind};
use wp_core::wpd::StyleKind;
use wp_core::{Document, FindOptions, Token};

fn chars(s: &str) -> Vec<Token> {
    s.chars().map(Token::Char).collect()
}

fn find(doc: &Document, text: &str) -> usize {
    let opts = FindOptions { case_sensitive: true, ..Default::default() };
    doc.find_text(text, 0, opts).unwrap_or_else(|| panic!("{text:?} not found")).0
}

/// Text with `{H`, `}H`, `{c` and `}c` for the start and end codes of headings and character
/// styles, and `<T`, `|`, `/` and `T>` for a table's definition, cells, rows and end.
fn show(tokens: &[Token]) -> String {
    let mut out = String::new();
    for t in tokens {
        if let Token::RawVariable(v) = t {
            out += match v.style_marker().map(|m| m.0) {
                Some(StyleMarkerKind::ParaBeginOn1) => "{H",
                Some(StyleMarkerKind::ParaEndOff) => "}H",
                Some(StyleMarkerKind::CharBeginOn) => "{c",
                Some(StyleMarkerKind::CharEndOff) => "}c",
                _ if v.is_table_def_on() => "<T",
                _ if v.is_table_row() => "/",
                _ if v.is_table_cell() => "|",
                _ if v.is_table_off() => "T>",
                _ => "",
            };
        } else {
            out.extend(t.to_plain_text());
        }
    }
    out
}

fn show_doc(doc: &Document) -> String {
    show(&doc.tokens().to_vec())
}

fn reload(doc: &Document) -> Document {
    Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap()
}

fn styled() -> Document {
    let mut doc = Document::new();
    doc.insert_str("intro\nalpha one\nbravo three\ncharlie\n");
    let mut style = |text: &str, heading: bool| {
        doc.ensure_initial_codes();
        let pid = if heading {
            doc.ensure_builtin_heading_style(1)
        } else {
            doc.create_style("Emph", StyleKind::Character, &[Token::AttrOn(Attribute::Italic)], &[])
        };
        let lo = find(&doc, text);
        assert!(doc.apply_style_to_range(pid, lo, lo + text.chars().count()));
    };
    style("three", false);
    style("alpha one", true);
    style("charlie", true);
    assert_eq!(show_doc(&doc), "intro\n{Halpha one}H\nbravo {cthree}c\n{Hcharlie}H\n");
    doc
}

fn table() -> Document {
    let mut doc = Document::new();
    doc.insert_str("intro\n");
    let cells: Vec<_> = ["A1", "B1", "A2", "B2"].map(chars).to_vec();
    doc.insert_table(2, 2, None, &cells, None);
    doc.set_cursor(doc.tokens().len());
    doc.insert_str("tail\n");
    assert_eq!(show_doc(&doc), "intro\n<T/A1|B1/A2|B2T>tail\n");
    doc
}

fn open_attributes(tokens: &[Token]) -> i32 {
    tokens
        .iter()
        .map(|t| match t {
            Token::AttrOn(_) => 1,
            Token::AttrOff(_) => -1,
            _ => 0,
        })
        .sum()
}

#[test]
fn deleting_part_of_a_style_keeps_its_codes_paired() {
    for (from, to, want) in [
        ("tro", "ha", "in{Hha one}H\nbravo {cthree}c\n{Hcharlie}H\n"),
        ("intro", "one", "{Hone}H\nbravo {cthree}c\n{Hcharlie}H\n"),
        // The next paragraph joins the heading, whose end moves behind it.
        ("ha one", "avo", "intro\n{Halpavo {cthree}c}H\n{Hcharlie}H\n"),
        ("ha one", "ree", "intro\n{Halp{cree}c}H\n{Hcharlie}H\n"),
        ("ha one", "lie", "intro\n{Halplie}H\n"),
        ("avo", "ree", "intro\n{Halpha one}H\nbr{cree}c\n{Hcharlie}H\n"),
        ("ree", "lie", "intro\n{Halpha one}H\nbravo {cth}c{Hlie}H\n"),
        ("tro", "lie", "in{Hlie}H\n"),
    ] {
        let mut doc = styled();
        let (lo, hi) = (find(&doc, from), find(&doc, to));
        doc.delete_range(lo, hi);
        assert_eq!(show_doc(&doc), want, "{from}..{to}");
        assert_eq!(open_attributes(&doc.tokens().to_vec()), 0, "{from}..{to}");
        assert_eq!(show_doc(&reload(&doc)), want, "{from}..{to} saved");
    }
}

#[test]
fn copying_part_of_a_style_copies_attributes_only() {
    for (from, to, want) in [
        ("one", "charlie", "one\nbravo {cthree}c\n"),
        ("tro", "ha", "tro\nalp"),
        ("ree", "lie", "ree\nchar"),
    ] {
        let doc = styled();
        let clip = doc.tokens_range(find(&doc, from), find(&doc, to));
        assert_eq!(show(&clip), want, "{from}..{to}");
        assert_eq!(open_attributes(&clip), 0);
        assert!(clip.contains(&Token::AttrOn(if from == "ree" { Attribute::Italic } else { Attribute::Bold })));
    }
}

/// WP 8.1 may save the Hard Return of a styled paragraph inside the style's end codes.
#[test]
fn hard_return_inside_style_end_codes() {
    let doc = || {
        let mut doc = styled();
        let end = |doc: &Document, sub: u8| {
            doc.tokens()
                .iter()
                .position(|t| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, sub)))
                .unwrap()
        };
        let mut body = doc.tokens().to_vec();
        let (on, off) = (end(&doc, 8), end(&doc, 9));
        body.remove(off + 1);
        body.insert(on + 1, Token::HardReturn);
        doc.replace_body_tokens_preserving_prefix(body.split_off(doc.min_cursor()));
        assert_eq!(show_doc(&doc), "intro\n{Halpha one\n}Hbravo {cthree}c\n{Hcharlie}H\n");
        doc
    };
    let joined = "intro\n{Halpha onebravo {cthree}c}H\n{Hcharlie}H\n";
    let mut d = doc();
    d.set_cursor(find(&d, "bravo"));
    assert_eq!(d.delete_backward(), Some(Token::HardReturn));
    assert_eq!(show_doc(&d), joined);
    let mut d = doc();
    d.set_cursor(find(&d, "one") + 3);
    assert_eq!(d.delete_forward(), Some(Token::HardReturn));
    assert_eq!(show_doc(&d), joined);
    // A block that ends in front of that Hard Return leaves it alone.
    let mut d = doc();
    let lo = find(&d, "one");
    d.delete_range(lo, lo + 4);
    assert_eq!(show_doc(&d), "intro\n{Halpha \n}Hbravo {cthree}c\n{Hcharlie}H\n");
}

#[test]
fn style_ends_in_deleted_text_do_not_count() {
    let mark = |sub| Token::RawFixed { code: 0xF1, payload: vec![sub, 1, 0] };
    let mut doc = styled();
    let body = doc.tokens().to_vec();
    let sub = |s: u8| {
        body.iter()
            .position(|t| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, s)))
            .unwrap()
    };
    // As WP leaves it after two paragraphs were joined.
    let end: Vec<Token> = body[sub(8)..=sub(9)].to_vec();
    let mut hidden = vec![mark(0)];
    hidden.extend_from_slice(&end);
    hidden.push(mark(1));
    let at = find(&doc, "one");
    doc.replace_body_tokens_preserving_prefix(
        [&body[doc.min_cursor()..at], &hidden, &body[at..]].concat(),
    );
    doc.delete_range(find(&doc, "one"), find(&doc, "ree"));
    // The first `}H` is the hidden one.
    assert_eq!(show_doc(&doc), "intro\n{Halpha }H{cree}c}H\n{Hcharlie}H\n");
}

#[test]
fn deleting_across_a_table_only_empties_its_cells() {
    for (from, to, want) in [
        ("tro", "1|", "in<T/1|B1/A2|B2T>tail\n"),
        ("1|", "2|", "intro\n<T/A|/2|B2T>tail\n"),
        ("2T", "il", "intro\n<T/A1|B1/A2|BT>il\n"),
        ("intro", "tail", "tail\n"),
    ] {
        let mut doc = table();
        let at = |doc: &Document, s: &str| match s {
            "1|" => find(doc, "A1") + 1,
            "2|" => find(doc, "A2") + 1,
            "2T" => find(doc, "B2") + 1,
            s => find(doc, s),
        };
        let (lo, hi) = (at(&doc, from), at(&doc, to));
        let before = doc.to_wpd_bytes();
        doc.begin_undo_capture();
        doc.delete_range(lo, hi);
        assert_eq!(show_doc(&doc), want, "{from}..{to}");
        let entry = doc.finish_undo_capture(None, None).unwrap();
        doc.apply_undo(&entry);
        assert!(doc.to_wpd_bytes() == before, "undo {from}..{to}");
        doc.apply_redo(&entry);
        assert_eq!(show_doc(&doc), want, "redo {from}..{to}");
    }
}

#[test]
fn part_of_a_table_is_copied_as_text() {
    let doc = table();
    let (a1, a2, b2) = (find(&doc, "A1"), find(&doc, "A2"), find(&doc, "B2"));
    for (lo, hi, want) in [
        (find(&doc, "tro"), a2 + 1, "tro\nA1\tB1\nA"),
        (a1, b2, "A1\tB1\nA2\t"),
        (b2, find(&doc, "il"), "B2ta"),
        (find(&doc, "tro"), find(&doc, "il"), "tro\n<T/A1|B1/A2|B2T>ta"),
    ] {
        assert_eq!(show(&doc.tokens_range(lo, hi)), want);
    }
}

#[test]
fn backspace_and_delete_leave_tables_whole() {
    let mut doc = table();
    let whole = show_doc(&doc);
    doc.set_cursor(find(&doc, "A1"));
    assert_eq!(doc.delete_backward(), None);
    assert_eq!(doc.cursor(), find(&doc, "intro") + 6, "in front of the table");
    assert_eq!(doc.delete_forward(), None);
    assert_eq!(show_doc(&doc), whole);
    doc.set_cursor(find(&doc, "B1"));
    assert_eq!(doc.delete_backward(), None);
    assert_eq!(doc.cursor(), find(&doc, "A1") + 2);
    assert_eq!(doc.delete_forward(), None);
    assert_eq!(show_doc(&doc), whole);
    assert_eq!(doc.delete_backward(), Some(Token::Char('1')));
    doc.set_cursor(find(&doc, "tail"));
    assert_eq!(doc.delete_backward(), None);
    assert_eq!(doc.delete_backward(), Some(Token::Char('2')));
    assert_eq!(show_doc(&doc), "intro\n<T/A|B1/A2|BT>tail\n");
}

#[test]
fn table_commands_ignore_a_table_without_rows() {
    let mut doc = Document::new();
    let def = [RawVariableFunction::table_def_on(2, [0; 4]), RawVariableFunction::table_def_off()];
    doc.insert_tokens(&def.map(Token::RawVariable));
    doc.insert_str("text");
    doc.set_cursor(3);
    assert!(!doc.merge_table_cells(0, 0, 0, 1));
    assert!(!doc.split_table_cell(2, 1));
    assert!(!doc.delete_table_row());
    assert!(!doc.is_in_table());
    // Its codes can still be deleted.
    doc.delete_range(0, 2);
    assert_eq!(doc.tokens().to_vec(), chars("text"));
}

#[test]
fn find_and_replace_skip_text_wp_deleted() {
    let mark = |sub| Token::RawFixed { code: 0xF1, payload: vec![sub, 1, 0] };
    let build = || {
        let mut doc = Document::new();
        doc.insert_tokens(&chars("the a"));
        doc.insert_tokens(&[&[mark(0)], &chars("the")[..], &[mark(1)]].concat());
        doc.insert_tokens(&chars("b t"));
        doc.insert_tokens(&[&[mark(0)], &chars("x")[..], &[mark(1)]].concat());
        doc.insert_tokens(&chars("he end"));
        doc
    };
    let opts = FindOptions { case_sensitive: true, ..Default::default() };
    for (with, want) in [("", " ab  end"), ("THE", "THE ab THE end"), ("the the", "the the ab the the end")] {
        let mut doc = build();
        assert_eq!(doc.plain_text(), "the ab the end");
        assert_eq!(doc.replace_all("the", with, opts), 2);
        assert_eq!(doc.plain_text(), want);
        let marks = |d: &Document| d.tokens().iter().filter(|t| matches!(t, Token::RawFixed { .. })).count();
        // Hidden text inside a match goes with it; the rest stays.
        assert_eq!(marks(&doc), 2);
    }
}

/// Text typed with the cursor between a style's codes went into them, where WP 8.1 drops it.
#[test]
fn text_is_never_typed_between_style_codes() {
    let doc = styled();
    for pos in doc.min_cursor()..=doc.tokens().len() {
        let mut d = doc.clone();
        d.set_cursor(pos);
        d.insert_char('Q');
        let at = d.tokens().iter().position(|t| *t == Token::Char('Q')).unwrap();
        let open = d.tokens().iter().take(at).fold(false, |open, t| match t {
            Token::RawVariable(v) if v.group == 0xDD => v.subgroup % 2 == 0,
            _ => open,
        });
        assert!(!open, "typed at {pos}: inside style codes");
        assert_eq!(d.replace_all("Q", "", FindOptions::default()), 1);
        assert_eq!(d.tokens().to_vec(), doc.tokens().to_vec());
    }
}
