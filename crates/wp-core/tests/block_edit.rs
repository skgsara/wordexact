//! Blocks that hold only part of a style or table. The expected results are those of live WP 8.1
//! for the same keys; the broken files wordexact used to write made it hang or drop words.

use wp_core::codes::{Attribute, RawVariableFunction, StyleMarkerKind};
use wp_core::dates::DateTime;
use wp_core::merge_codes::{merge_command_by_name, merge_command_name, MergeCode};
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
        // The end mark of the centred heading goes with the Hard Return.
        let ret: Vec<Token> = body.drain(off + 1..off + 3).collect();
        assert_eq!(ret, [Token::RawSingleByte(0x88), Token::HardReturn]);
        body.splice(on + 1..on + 1, ret);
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
    let mark = |sub| Token::RawFixed {
        code: 0xF1,
        payload: Box::new(vec![sub, 1, 0]),
    };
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
    let mark = |sub| Token::RawFixed {
        code: 0xF1,
        payload: Box::new(vec![sub, 1, 0]),
    };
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

/// Live WP 8.1: pasting a table while the cursor is in a cell gives `one[Tab]two[HRt]three..`, and
/// Table Create is disabled there.
#[test]
fn a_table_inside_a_table_becomes_text() {
    let source = table();
    let whole = source.tokens_range(find(&source, "intro") + 6, find(&source, "tail"));
    assert_eq!(show(&whole), "<T/A1|B1/A2|B2T>");
    for (at, want) in [
        ("A1", "intro\n<T/A1\tB1\nA2\tB2A1|B1/A2|B2T>tail\n"),
        ("B1", "intro\n<T/A1|A1\tB1\nA2\tB2B1/A2|B2T>tail\n"),
        ("tail", "intro\n<T/A1|B1/A2|B2T><T/A1|B1/A2|B2T>tail\n"),
    ] {
        let mut doc = table();
        doc.set_cursor(find(&doc, at));
        doc.insert_tokens(&whole);
        assert_eq!(show_doc(&doc), want);
        assert_eq!(show_doc(&reload(&doc)), want);
    }
    let mut doc = table();
    let before = show_doc(&doc);
    doc.set_cursor(find(&doc, "B1"));
    assert!(!doc.insert_table(2, 2, None, &[], None));
    assert_eq!(show_doc(&doc), before);
    // In front of the table is not in the table.
    doc.set_cursor(find(&doc, "intro") + 6);
    assert!(doc.insert_table(1, 1, None, &[chars("x")], None));
    assert_eq!(show_doc(&doc), "intro\n<T/xT><T/A1|B1/A2|B2T>tail\n");
}

#[test]
fn text_is_never_typed_into_a_table_definition() {
    let source = table();
    for pos in source.min_cursor()..=source.tokens().len() {
        let mut doc = source.clone();
        doc.set_cursor(pos);
        doc.insert_char('Q');
        let shown = show_doc(&doc);
        assert!(!shown.contains("<TQ"), "typed at {pos}: {shown}");
    }
}

/// Table codes as WP writes them when they carry nothing: one byte long.
fn table_of_one_byte_codes() -> Document {
    let mut doc = table();
    let short = |t: &Token| match t {
        Token::RawVariable(v) if v.is_table_row() || v.is_table_cell() || v.is_table_off() => {
            Token::RawVariable(RawVariableFunction::new(v.group, v.subgroup, Vec::new()))
        }
        t => t.clone(),
    };
    let tokens: Vec<Token> = doc.tokens().iter().map(short).collect();
    doc.replace_range_with_tokens(0, tokens.len(), &tokens);
    let bytes = doc.to_wpd_bytes();
    assert!([0xC5, 0xC6, 0xBF].iter().all(|b| bytes.contains(b)));
    let doc = Document::from_wpd_bytes(&bytes).unwrap();
    assert_eq!(show_doc(&doc), show_doc(&table()));
    doc
}

#[test]
fn one_byte_table_codes_are_kept_whole() {
    let whole = "intro\n<T/A1|B1/A2|B2T>tail\n";
    for (from, to, copy, left) in [
        ("tro", "B1", "tro\nA1\t", "in<T/|B1/A2|B2T>tail\n"),
        ("B1", "B2", "B1\nA2\t", "intro\n<T/A1|/|B2T>tail\n"),
        ("A2", "il", "A2\tB2ta", "intro\n<T/A1|B1/|T>il\n"),
        ("tro", "il", "tro\n<T/A1|B1/A2|B2T>ta", "inil\n"),
    ] {
        let mut doc = table_of_one_byte_codes();
        let (lo, hi) = (find(&doc, from), find(&doc, to));
        assert_eq!(show(&doc.tokens_range(lo, hi)), copy);
        doc.delete_range(lo, hi);
        assert_eq!(show_doc(&doc), left, "{from}..{to}");
        assert_eq!(show_doc(&reload(&doc)), left);
    }
    let mut doc = table_of_one_byte_codes();
    for at in ["A1", "B1", "A2", "B2", "tail"] {
        doc.set_cursor(find(&doc, at));
        assert_eq!(doc.delete_backward(), None);
        assert_eq!(doc.delete_forward(), None, "{at}");
        assert_eq!(show_doc(&doc), whole);
    }
}

/// Rows WP keeps for its own undo are not rows of the table when a block is copied or deleted.
#[test]
fn old_rows_kept_for_undo_do_not_come_back() {
    let mark = |sub| Token::RawFixed {
        code: 0xF1,
        payload: Box::new(vec![sub, 1, 0]),
    };
    let mut doc = table();
    let at = find(&doc, "A2") - 1;
    let mut tokens: Vec<Token> = doc.tokens().iter().cloned().collect();
    let old = [mark(0), Token::RawVariable(RawVariableFunction::table_off()), tokens[at].clone(), mark(1)];
    tokens.splice(at..at, old);
    let (start, end) = (0, doc.tokens().len());
    doc.replace_range_with_tokens(start, end, &tokens);
    let (lo, hi) = (find(&doc, "B1"), find(&doc, "B2"));
    let visible = |tokens: &[Token]| {
        let mut hidden = false;
        let mut out = Vec::new();
        for t in tokens {
            match t {
                Token::RawFixed { code: 0xF1, payload } => hidden = payload[0] == 0,
                _ if !hidden => out.push(t.clone()),
                _ => {}
            }
        }
        show(&out)
    };
    assert_eq!(visible(&doc.tokens_range(lo, hi)), "B1\nA2\t");
    doc.delete_range(lo, hi);
    assert_eq!(visible(&doc.tokens().to_vec()), "intro\n<T/A1|/|B2T>tail\n");
}

/// Text with `<NAME ` and `>` for the codes of merge commands.
fn show_merge(tokens: &[Token]) -> String {
    let mut out = String::new();
    for t in tokens {
        match t {
            Token::RawVariable(v) => match v.merge_code() {
                Some(MergeCode::On(c)) => out += &format!("<{} ", merge_command_name(c).unwrap()),
                Some(MergeCode::Off(_)) => out.push('>'),
                _ if v.group == 0xD4 && v.subgroup == 0x20 => out.push('{'),
                _ if v.group == 0xD4 && v.subgroup == 0x21 => out.push('}'),
                _ => {}
            },
            t => out.extend(t.to_plain_text()),
        }
    }
    out
}

fn show_merge_doc(doc: &Document) -> String {
    show_merge(&doc.tokens().iter().skip(doc.min_cursor()).cloned().collect::<Vec<_>>())
}

/// Alpha FIELD(Name) beta <automatic date> gamma
fn merge_doc() -> (Document, usize) {
    let mut doc = Document::new();
    doc.insert_str("Alpha ");
    doc.insert_merge_field("Name");
    doc.insert_str(" beta ");
    doc.insert_date_code(&DateTime::parse("2026-12-31").unwrap());
    doc.insert_str(" gamma");
    let start = doc.min_cursor();
    (doc, start)
}

#[test]
fn blocks_keep_both_codes_of_a_merge_command() {
    let (doc, at) = merge_doc();
    assert_eq!(show_merge_doc(&doc), "Alpha <FIELD Name> beta {December 31, 2026} gamma");
    // Start and end of the block, what is left with an X typed there, and the copy of the block.
    for (lo, hi, left, copy) in [
        (3, 9, "AlpX<FIELD me> beta ", "ha <FIELD Na>"),
        (9, 14, "Alpha <FIELD NaX>eta ", "me b"),
        (7, 11, "Alpha <FIELD X> beta ", "Name"),
        (8, 10, "Alpha <FIELD NXe> beta ", "am"),
        (5, 13, "AlphaXbeta ", " <FIELD Name> "),
    ] {
        let mut d = doc.clone();
        assert_eq!(show_merge(&d.tokens_range(at + lo, at + hi)), copy, "{lo}..{hi}");
        d.delete_range(at + lo, at + hi);
        d.insert_str("X");
        let want = format!("{left}{{December 31, 2026}} gamma");
        assert_eq!(show_merge_doc(&d), want, "{lo}..{hi}");
        assert_eq!(show_merge_doc(&reload(&d)).trim_end(), want, "{lo}..{hi}");
    }
}

#[test]
fn deleting_one_code_of_a_merge_command_deletes_both() {
    let (doc, at) = merge_doc();
    let mut d = doc.clone();
    d.set_cursor(at + 12);
    d.begin_undo_capture();
    assert!(d.delete_backward().is_some());
    let undo = d.finish_undo_capture(None, None).unwrap();
    assert_eq!(d.cursor(), at + 10);
    assert_eq!(show_merge_doc(&d), "Alpha Name beta {December 31, 2026} gamma");
    d.apply_undo(&undo);
    assert_eq!(show_merge_doc(&d), show_merge_doc(&doc));
    d.set_cursor(at + 6);
    assert!(d.delete_forward().is_some());
    assert_eq!(d.cursor(), at + 6);
    assert_eq!(show_merge_doc(&d), "Alpha Name beta {December 31, 2026} gamma");
}

#[test]
fn nested_merge_commands_and_hidden_parameters_stay_paired() {
    let mut doc = Document::new();
    doc.insert_str("a ");
    doc.insert_merge_command(merge_command_by_name("CAPS").unwrap(), "x FIELD(Name) y");
    doc.insert_str(" b");
    let hidden = |sub: u8, tail: &[u8]| {
        let body = [&[3u8, 0, 0], tail].concat();
        Token::RawVariable(RawVariableFunction::new(0xDE, sub, body))
    };
    doc.insert_token(hidden(0x4C, &[]));
    doc.insert_token(Token::RawSingleByte(0x8D));
    doc.insert_str("City");
    doc.insert_token(Token::RawSingleByte(0x8E));
    doc.insert_token(hidden(0x4D, &[0; 4]));
    doc.insert_str(" c");
    let balanced = |tokens: &[Token], what: &str| {
        let mut open = Vec::new();
        for (i, t) in tokens.iter().enumerate() {
            let bytes = |i: usize, b: u8| tokens.get(i) == Some(&Token::RawSingleByte(b));
            match t {
                Token::RawVariable(v) => match v.merge_code() {
                    Some(MergeCode::On(c)) => {
                        assert_eq!(bytes(i + 1, 0x8D), v.body[0] == 3, "{what}");
                        open.push(c);
                    }
                    Some(MergeCode::Off(c)) => {
                        assert_eq!(bytes(i - 1, 0x8E), v.body[0] == 3, "{what}");
                        assert_eq!(open.pop(), Some(c), "{what}");
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        assert!(open.is_empty(), "{what}");
        let count = |b: u8| tokens.iter().filter(|t| **t == Token::RawSingleByte(b)).count();
        assert_eq!(count(0x8D), count(0x8E), "{what}");
    };
    let all = |d: &Document| d.tokens().iter().cloned().collect::<Vec<_>>();
    balanced(&all(&doc), "whole");
    for lo in doc.min_cursor()..doc.tokens().len() {
        for hi in lo + 1..=doc.tokens().len() {
            balanced(&doc.tokens_range(lo, hi), &format!("copy {lo}..{hi}"));
            let mut d = doc.clone();
            d.delete_range(lo, hi);
            balanced(&all(&d), &format!("delete {lo}..{hi}"));
        }
        for backward in [true, false] {
            let mut d = doc.clone();
            d.set_cursor(lo);
            if backward { d.delete_backward() } else { d.delete_forward() };
            balanced(&all(&d), &format!("one key at {lo}, backward {backward}"));
        }
    }
}

#[test]
fn an_automatic_date_is_deleted_and_copied_whole() {
    let (doc, at) = merge_doc();
    let gone = "Alpha <FIELD Name> beta  gamma";
    for (cursor, backward) in [(18, false), (18 + 19, true)] {
        let mut d = doc.clone();
        d.set_cursor(at + cursor);
        if backward { d.delete_backward() } else { d.delete_forward() };
        assert_eq!(show_merge_doc(&d), gone);
    }
    let mut d = doc.clone();
    assert_eq!(show_merge(&d.tokens_range(at + 16, at + 20)), "a {December 31, 2026}");
    d.delete_range(at + 16, at + 20);
    assert_eq!(show_merge_doc(&d), "Alpha <FIELD Name> bet gamma");
    let mut d = doc.clone();
    d.set_cursor(at + 22);
    d.insert_str("X");
    assert_eq!(show_merge_doc(&d), "Alpha <FIELD Name> beta {December 31, 2026}X gamma");
}
