//! Edits around styles, columns and table cells keep every code pair whole, as live WP 8.1 does
//! (docs/re/18-native-outline-encoding.md).

use wp_core::codes::{ColumnType, StyleMarkerKind};
use wp_core::layout::{layout_document_pages, FallbackMetrics, LayoutOptions};
use wp_core::outline::OutlinePreset;
use wp_core::wpd::StyleKind;
use wp_core::{Attribute, Document, Token};

fn styles(doc: &Document, kind: StyleMarkerKind) -> usize {
    let of_kind = |t: &&Token| matches!(t, Token::RawVariable(v) if v.style_marker().is_some_and(|m| m.0 == kind));
    doc.tokens().iter().filter(of_kind).count()
}

fn at(doc: &Document, c: char) -> usize {
    doc.tokens().iter().position(|t| matches!(t, Token::Char(x) if *x == c)).unwrap()
}

fn heading(text: &str) -> Document {
    heading_of(1, text)
}

fn heading_of(level: u8, text: &str) -> Document {
    let mut doc = Document::new();
    doc.insert_str(text);
    let start = doc.ensure_initial_codes();
    let pid = doc.ensure_builtin_heading_style(level);
    let (lo, hi) = (doc.min_cursor() + start, doc.tokens().len());
    doc.apply_style_to_range(pid, lo.min(hi), hi);
    doc
}

/// The file `good` with other tokens as its text.
fn with_text(good: &[u8], tokens: &[Token]) -> Vec<u8> {
    let area = u32::from_le_bytes(good[4..8].try_into().unwrap()) as usize;
    let mut file = good[..area].to_vec();
    file.extend(wp_core::wpd::encode_document_area(tokens));
    let len = file.len() as u32;
    file[20..24].copy_from_slice(&len.to_le_bytes());
    file
}

/// Attributes on in the main text after the last code.
fn open_attributes(doc: &Document) -> i32 {
    doc.tokens()
        .iter()
        .map(|t| match t {
            Token::AttrOn(_) => 1,
            Token::AttrOff(_) => -1,
            _ => 0,
        })
        .sum()
}

/// The paragraphs, `1` to `5` in front of those with a heading of that level, and `+` behind the
/// text of a heading without end codes. `^` marks text behind the end codes of its paragraph.
fn headings(doc: &Document) -> String {
    let mut out = String::new();
    let (mut open, mut ended) = (false, false);
    for t in doc.tokens().iter() {
        if t.is_paragraph_end() {
            ended = false;
        } else if ended && matches!(t, Token::Char(_)) {
            out.push('^');
            ended = false;
        }
        match t {
            Token::RawVariable(v) => match v.style_marker() {
                Some((StyleMarkerKind::ParaBeginOn1, Some(pid))) => {
                    let name = doc.styles().into_iter().find(|s| s.pid == pid).unwrap().name;
                    out.extend(name.chars().last());
                    open = true;
                }
                Some((StyleMarkerKind::ParaEndOn, _)) => (open, ended) = (false, true),
                _ => out.extend(t.to_plain_text().filter(|c| !c.is_whitespace())),
            },
            t => out.extend(t.to_plain_text()),
        }
    }
    out + if open { "+" } else { "" }
}

/// Live WP 8.1 (docs/re/18, section 10): after Enter in Heading 1 the text behind is plain, in
/// Heading 4 it is a heading too; at the start of a heading Enter moves the heading down.
#[test]
fn enter_in_a_heading_ends_it_unless_the_style_goes_on() {
    let run = |level: u8, before: char, keys: &[Token]| {
        let mut doc = heading_of(level, "abXcd");
        doc.set_cursor(if before == '$' { doc.tokens().len() } else { at(&doc, before) });
        for key in keys {
            doc.insert_token(key.clone());
        }
        doc.insert_char('y');
        assert_eq!(open_attributes(&doc), 0);
        let back = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        assert_eq!(headings(&back), headings(&doc));
        headings(&doc)
    };
    let enter = [Token::HardReturn, Token::HardReturn];
    for (level, mid, twice, start, end) in [
        (1, "1ab\nyXcd", "1ab\n\nyXcd", "\n1yabXcd", "1abXcd\ny"),
        (4, "4ab\n4yXcd", "4ab\n\n4yXcd", "\n4yabXcd", "4abXcd\n4y"),
    ] {
        assert_eq!(run(level, 'X', &enter[..1]), mid);
        assert_eq!(run(level, 'X', &[Token::HardPage]), mid);
        assert_eq!(run(level, 'X', &enter), twice);
        assert_eq!(run(level, 'a', &enter[..1]), start);
        assert_eq!(run(level, '$', &enter[..1]), end);
    }
}

/// A file of WP's ends inside the heading that was typed last. Every edit there was compared with
/// live WP 8.1: no text changes its order, and no end codes come into the definition of a table.
#[test]
fn a_heading_without_end_codes_can_be_edited() {
    let open = || {
        let mut doc = heading_of(2, "abcd");
        let end = doc.tokens().iter().position(|t| matches!(t, Token::RawVariable(v) if v.style_marker().is_some_and(|m| m.0 == StyleMarkerKind::ParaEndOn)));
        let tokens = doc.tokens().to_vec()[..end.unwrap()].to_vec();
        doc = Document::from_wpd_bytes(&with_text(&doc.to_wpd_bytes(), &tokens)).unwrap();
        assert_eq!(headings(&doc), "2abcd+");
        doc
    };
    let mut doc = open();
    doc.set_cursor(at(&doc, 'd'));
    doc.insert_token(Token::HardReturn);
    doc.insert_char('z');
    assert_eq!(headings(&doc), "2abc\nzd");
    let mut doc = open();
    doc.move_cursor_doc_end();
    doc.insert_str("z");
    assert_eq!(headings(&doc), "2abcdz+");
    doc.insert_token(Token::HardPage);
    doc.insert_str("y");
    assert_eq!(headings(&doc), "2abcdz\ny");
    let mut doc = open();
    doc.move_cursor_doc_end();
    doc.insert_table(1, 1, None, &[vec![Token::Char('t')]], None);
    let codes: Vec<(u8, u8)> = doc.tokens().iter().filter_map(|t| match t {
        Token::RawVariable(v) if v.style_marker().is_some() || v.group == 0xD4 && v.subgroup >= 0x2A => Some((v.group, v.subgroup)),
        _ => None,
    }).collect();
    assert_eq!(codes[codes.len() - 5..], [(0xDD, 8), (0xDD, 9), (0xD4, 0x2A), (0xD4, 0x2C), (0xD4, 0x2B)]);
}

/// The codes of the two paragraphs of a heading stay apart when a style is applied to one of them.
#[test]
fn a_style_applied_behind_a_heading_leaves_that_heading_alone() {
    let mut doc = two_headings(false);
    doc.set_cursor(at(&doc, 'w'));
    let (lo, hi) = doc.line_token_bounds(doc.cursor());
    let pid = doc.ensure_builtin_heading_style(3);
    assert!(doc.apply_style_to_range(pid, lo, hi));
    assert_eq!(headings(&doc), "1One\n3Two\nplain\n");
}

#[test]
fn a_bullet_replaces_the_heading_of_its_paragraph() {
    let mut doc = heading("abXcd");
    doc.set_cursor(at(&doc, 'X'));
    doc.insert_bullet_item(1);
    assert_eq!(styles(&doc, StyleMarkerKind::ParaBeginOn1), 1);
    assert_eq!(styles(&doc, StyleMarkerKind::ParaEndOn), 1);
    assert!(doc.plain_text().trim_start().starts_with('\u{2022}'), "{:?}", doc.plain_text());
}

#[test]
fn backspace_takes_away_both_ends_of_a_character_style() {
    let mut doc = Document::new();
    let pid = doc.create_style("Emph", StyleKind::Character, &[Token::AttrOn(Attribute::Italic)], &[]);
    doc.insert_str("abcd");
    doc.ensure_initial_codes();
    let (b, d) = (at(&doc, 'b'), at(&doc, 'd'));
    doc.apply_style_to_range(pid, b, d);
    // Behind the end of the style the letter goes, and the style stays whole.
    doc.set_cursor(at(&doc, 'd'));
    doc.delete_backward();
    assert_eq!(doc.plain_text(), "abd");
    assert_eq!(styles(&doc, StyleMarkerKind::CharBeginOn), 1);
    assert_eq!(styles(&doc, StyleMarkerKind::CharEndOn), 1);
    assert_eq!(open_attributes(&doc), 0);
    // Deleting its start takes the style from the text.
    doc.set_cursor(at(&doc, 'b'));
    doc.delete_backward();
    assert_eq!(doc.plain_text(), "abd");
    assert_eq!(styles(&doc, StyleMarkerKind::CharBeginOn), 0);
    assert_eq!(styles(&doc, StyleMarkerKind::CharEndOn), 0);
    assert_eq!(open_attributes(&doc), 0);
}

#[test]
fn the_codes_that_end_columns_go_together() {
    let mut doc = Document::new();
    doc.insert_columns_define(ColumnType::Newspaper, 2, 600, None, 65_536);
    doc.insert_str("ab");
    doc.insert_columns_off();
    doc.insert_str("X");
    let columns = |doc: &Document| {
        let code = |t: &&Token| {
            matches!(t, Token::RawVariable(v) if v.is_terminating_hard_column()
                || v.column_def_info() == Some(None))
        };
        doc.tokens().iter().filter(code).count()
    };
    assert_eq!(columns(&doc), 2);
    doc.set_cursor(at(&doc, 'X'));
    doc.delete_backward();
    assert_eq!(columns(&doc), 0);
    assert_eq!(doc.plain_text().trim(), "abX");
}

#[test]
fn bold_over_several_cells_stays_in_each_cell() {
    let mut doc = Document::new();
    let cells = ['a', 'b', 'c', 'd'].map(|c| vec![Token::Char(c)]);
    doc.insert_table(2, 2, None, &cells, None);
    let (lo, hi) = (at(&doc, 'a'), at(&doc, 'd') + 1);
    doc.apply_attribute_to_range(Attribute::Bold, lo, hi);
    doc.set_cursor(at(&doc, 'a'));
    doc.delete_table_row();
    assert_eq!(open_attributes(&doc), 0);
}

#[test]
fn an_outline_definition_in_columns_holds_behind_them() {
    let mut doc = Document::new();
    doc.insert_columns_define(ColumnType::Newspaper, 2, 600, None, 65_536);
    doc.insert_str("a\n");
    doc.insert_outline_define(OutlinePreset::Outline, None);
    doc.insert_columns_off();
    doc.insert_outline_item(1, false, "");
    doc.insert_str("item");
    let text: String = doc.plain_text().lines().last().unwrap().chars().take(2).collect();
    let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    let last = layout.pages.iter().flat_map(|p| &p.lines).last().unwrap().text();
    assert!(last.starts_with(&text), "{last:?} {text:?}");
}

/// Early versions left out the codes `0xDD 0x06` and `0x07`, on which WP 8.1 can hang.
#[test]
fn a_heading_with_half_its_start_codes_is_completed_on_opening() {
    let doc = heading_of(2, "Title");
    let good = doc.to_wpd_bytes();
    let half: Vec<Token> = {
        let mut skip = false;
        doc.tokens()
            .iter()
            .filter(|t| {
                let kind = match t {
                    Token::RawVariable(v) => v.style_marker().map(|m| m.0),
                    _ => None,
                };
                skip |= kind == Some(StyleMarkerKind::ParaBeginOn2);
                let keep = !skip;
                skip &= kind != Some(StyleMarkerKind::ParaBeginOff2);
                keep
            })
            .cloned()
            .collect()
    };
    let old = with_text(&good, &half);

    let mut opened = Document::from_wpd_bytes(&old).unwrap();
    assert_eq!(styles(&opened, StyleMarkerKind::ParaBeginOn2), 1);
    assert_eq!(styles(&opened, StyleMarkerKind::ParaBeginOff2), 1);
    assert_eq!(opened.plain_text(), "Title");
    opened.set_cursor(opened.tokens().len());
    assert_eq!(Document::from_wpd_bytes(&opened.to_wpd_bytes()).unwrap().tokens().len(), opened.tokens().len());
}

/// WP 8.1 puts tabs and fonts at the start of a heading between its two pairs of start codes. A
/// page break there makes two headings if the style goes on, and both are saved with both pairs.
#[test]
fn a_break_between_the_start_codes_of_a_heading_saves_two_whole_headings() {
    let doc = heading_of(5, "Title");
    let mut tokens: Vec<Token> = doc.tokens().iter().cloned().collect();
    let second = tokens
        .iter()
        .position(|t| matches!(t, Token::RawVariable(v) if v.style_marker().is_some_and(|m| m.0 == StyleMarkerKind::ParaBeginOn2)))
        .unwrap();
    tokens.insert(second, Token::Tab);
    tokens.insert(second, Token::Tab);
    let file = with_text(&doc.to_wpd_bytes(), &tokens);

    let mut doc = Document::from_wpd_bytes(&file).unwrap();
    assert_eq!(doc.to_wpd_bytes(), file, "WP's order of the codes is kept");
    doc.set_cursor(second + 1);
    doc.insert_token(Token::HardPage);
    let saved = doc.to_wpd_bytes();
    let opened = raw_tokens(&saved);
    for kind in [
        StyleMarkerKind::ParaBeginOn1,
        StyleMarkerKind::ParaBeginOff1,
        StyleMarkerKind::ParaBeginOn2,
        StyleMarkerKind::ParaBeginOff2,
        StyleMarkerKind::ParaEndOn,
        StyleMarkerKind::ParaEndOff,
    ] {
        let of_kind = |t: &&Token| matches!(t, Token::RawVariable(v) if v.style_marker().is_some_and(|m| m.0 == kind));
        assert_eq!(opened.iter().filter(of_kind).count(), 2, "{kind:?}");
    }
    assert_eq!(Document::from_wpd_bytes(&saved).unwrap().to_wpd_bytes(), saved);
}

/// The codes of a file as they are, without the repairs made on opening.
fn raw_tokens(file: &[u8]) -> Vec<Token> {
    let area = u32::from_le_bytes(file[4..8].try_into().unwrap()) as usize;
    wp_core::wpd::decode_document_area(&file[area..]).unwrap()
}

/// Deleted text that WP keeps just before the end codes of a style. Backspace behind the paragraph
/// used to remove the marker that ends that text, and the rest of the document vanished with it.
/// Where live WP 8.1 really put such text is in `heading_with_wp_undo_text` below.
#[test]
fn backspace_behind_a_styled_line_that_ends_in_undo_text() {
    let doc = heading("Name");
    let mut tokens: Vec<Token> = doc.tokens().iter().cloned().collect();
    let end_codes = tokens
        .iter()
        .position(|t| matches!(t, Token::RawVariable(v) if v.style_marker().is_some_and(|m| m.0 == StyleMarkerKind::ParaEndOn)))
        .unwrap();
    let mark = |sub: u8| Token::RawFixed { code: 0xF1, payload: Box::new(vec![sub, 1, 0]) };
    // WP keeps the Hard Return of the paragraph between the end codes.
    tokens.insert(end_codes + 1, Token::HardReturn);
    tokens.splice(end_codes..end_codes, [mark(0), Token::Char('o'), Token::Char('l'), Token::Char('d'), mark(1)]);
    tokens.extend([Token::Char('X'), Token::Char('Y')]);
    let file = with_text(&doc.to_wpd_bytes(), &tokens);

    let whole = Document::from_wpd_bytes(&file).unwrap();
    assert_eq!(whole.plain_text().trim_end(), "Name\nXY");
    for pos in whole.min_cursor()..=whole.tokens().len() {
        for backward in [true, false] {
            let mut doc = whole.clone();
            doc.set_cursor(pos);
            if backward { doc.delete_backward() } else { doc.delete_forward() };
            let left = doc.plain_text().trim_end().chars().count();
            assert!(left >= 6, "at {pos}, backward {backward}: {:?}", doc.plain_text());
        }
    }
    let mut doc = whole.clone();
    doc.set_cursor(end_codes + 6);
    doc.delete_backward();
    assert_eq!(doc.plain_text().trim_end(), "Nam\nXY");
    // Behind the end codes Backspace joins the two paragraphs.
    let mut doc = whole;
    doc.set_cursor(doc.tokens().len() - 2);
    doc.delete_backward();
    assert_eq!(doc.plain_text().trim_end(), "NameXY");
}

/// WP 8.1 hangs on a paragraph style that reaches over the definition of a list when the document
/// has a note. It ends the style before the definition, which begins a line of its own.
#[test]
fn a_style_ends_before_the_definition_of_a_list() {
    let lists: [fn(&mut Document); 2] = [
        |d| d.insert_def_toc(&wp_core::codes::DefToc::default()),
        |d| d.insert_def_list(&wp_core::codes::DefList { name: "Mine".into(), format: Default::default() }),
    ];
    // Text before and behind the definition, and which paragraph gets the style.
    for (insert, behind) in lists.iter().flat_map(|l| [(l, ""), (l, "more")]) {
        let mut doc = Document::new();
        doc.insert_str("Contents");
        insert(&mut doc);
        if !behind.is_empty() {
            assert_eq!(doc.delete_backward(), Some(Token::HardReturn));
        }
        doc.insert_str(behind);
        doc.insert_str("\nbody");
        let shift = doc.ensure_initial_codes();
        let pid = doc.ensure_builtin_heading_style(1);
        let start = doc.min_cursor() + shift;
        let text = doc.plain_text();
        assert!(doc.apply_style_to_range(pid, start, start + 8));
        assert_eq!(doc.plain_text(), text);
        let place = |f: &dyn Fn(&wp_core::RawVariableFunction) -> bool| {
            doc.tokens().iter().position(|t| matches!(t, Token::RawVariable(v) if f(v))).unwrap()
        };
        let end = place(&|v| v.style_marker().is_some_and(|m| m.0 == StyleMarkerKind::ParaEndOff));
        assert!(end < place(&|v| (v.group, v.subgroup) == (0xD3, 0x16)));
        assert_eq!(styles(&doc, StyleMarkerKind::ParaBeginOn1), 1);
        // The text behind it is a paragraph without the style, and can get its own.
        if !behind.is_empty() {
            let at = doc.tokens().len() - "more\nbody".len();
            assert!(doc.apply_style_to_range(pid, at, at + 1));
            let last = doc.tokens().iter().rposition(|t| matches!(t, Token::RawVariable(v) if v.style_marker().is_some_and(|m| m.0 == StyleMarkerKind::ParaBeginOn1))).unwrap();
            let list_end = doc.tokens().iter().position(|t| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xD3, 0x09))).unwrap();
            assert_eq!(last, list_end + 1);
        }
    }
}

/// Codes of `attr` in the text, without those a style brings with it: `+` On, `-` Off, letters
/// for text. Text WP keeps for its undo is left out.
fn own_codes(doc: &Document, attr: Attribute) -> String {
    use StyleMarkerKind as K;
    let (mut in_codes, mut hidden, mut out) = (false, 0, String::new());
    for t in doc.tokens().iter() {
        match t {
            Token::RawFixed { code: 0xF1, payload } => match payload.first() {
                Some(0) => hidden += 1,
                Some(1) => hidden -= 1,
                _ => {}
            },
            _ if hidden > 0 => {}
            Token::RawVariable(v) if v.style_marker().is_some() => {
                let kind = v.style_marker().unwrap().0;
                in_codes = matches!(kind, K::ParaBeginOn1 | K::ParaBeginOn2 | K::ParaEndOn
                    | K::CharBeginOn | K::CharEndOn | K::OpenOn);
            }
            _ if in_codes => {}
            Token::AttrOn(a) if *a == attr => out.push('+'),
            Token::AttrOff(a) if *a == attr => out.push('-'),
            Token::Char(c) => out.push(*c),
            _ => {}
        }
    }
    out
}

/// The codes between a style's markers, as text.
fn style_codes(doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    let mut open: Option<String> = None;
    for t in doc.tokens().iter() {
        match t {
            Token::RawVariable(v) if v.style_marker().is_some() => {
                if let Some(codes) = open.take() {
                    out.push(codes);
                } else {
                    open = Some(String::new());
                }
            }
            other => {
                if let Some(codes) = open.as_mut() {
                    codes.push_str(&format!("{other:?};"));
                }
            }
        }
    }
    out
}

/// The audit's five steps: Bold is toggled in a heading whose style sets Bold, which writes
/// `[Bold Off][Bold On]`; deleting that `[Bold On]` took the `[Bold Off]` out of the style's end
/// codes and left the user's own `[Bold Off]` alone.
#[test]
fn deleting_half_of_a_reversed_pair_in_a_heading_keeps_the_style_codes() {
    for forward in [true, false] {
        for first_half in [true, false] {
            let mut doc = heading("Title words");
            let style = style_codes(&doc);
            // At the start of a word: inside one WP toggles the whole word.
            doc.set_cursor(at(&doc, 'w'));
            doc.toggle_attribute(Attribute::Bold);
            assert_eq!(own_codes(&doc, Attribute::Bold), "Title -+words");
            // The cursor is between the two codes.
            let between = doc.cursor();
            match (forward, first_half) {
                (true, true) => drop(doc.set_cursor(between - 1)),
                (false, false) => drop(doc.set_cursor(between + 1)),
                _ => {}
            }
            let removed = if forward { doc.delete_forward() } else { doc.delete_backward() };
            assert!(matches!(removed, Some(Token::AttrOn(_) | Token::AttrOff(_))), "{removed:?}");
            assert_eq!(own_codes(&doc, Attribute::Bold), "Title words", "forward {forward}, first {first_half}");
            assert_eq!(style_codes(&doc), style, "forward {forward}, first {first_half}");
            assert_eq!(open_attributes(&doc), 0);
        }
    }
}

#[test]
fn a_reversed_pair_in_one_heading_does_not_pair_with_codes_of_the_next() {
    let mut doc = heading_of(4, "OneTwo");
    doc.set_cursor(at(&doc, 'T'));
    doc.insert_str("\n");
    assert_eq!(styles(&doc, StyleMarkerKind::ParaEndOn), 2);
    // At the start of each word: inside one WP toggles the whole word.
    doc.set_cursor(at(&doc, 'O'));
    doc.toggle_attribute(Attribute::Bold);
    doc.set_cursor(at(&doc, 'T'));
    doc.toggle_attribute(Attribute::Bold);
    assert_eq!(own_codes(&doc, Attribute::Bold), "-+One-+Two");
    let style = style_codes(&doc);
    // Delete the On code of the first heading.
    doc.set_cursor(at(&doc, 'O'));
    assert_eq!(doc.delete_backward(), Some(Token::AttrOn(Attribute::Bold)));
    assert_eq!(own_codes(&doc, Attribute::Bold), "One-+Two");
    assert_eq!(style_codes(&doc), style);
}

#[test]
fn a_lone_code_takes_no_far_partner_of_another_pair() {
    let mut doc = Document::new();
    doc.insert_tokens(&[
        Token::AttrOn(Attribute::Bold),
        Token::Char('a'),
        Token::AttrOff(Attribute::Bold),
        Token::Char('b'),
        Token::AttrOn(Attribute::Bold),
        Token::Char('c'),
    ]);
    doc.set_cursor(at(&doc, 'c'));
    doc.delete_backward();
    assert_eq!(own_codes(&doc, Attribute::Bold), "+a-bc");
}

/// Live WP 8.1, case e9 of docs/re/18: Bold off, a letter, Bold again inside a bold run gives
/// `[Bold On]aaa [Bold Off]X[Bold On]Ybbb ccc[Bold Off]`. The second toggle steps over the On code.
#[test]
fn toggling_before_an_on_code_steps_into_the_run() {
    let mut doc = Document::new();
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_str("aaa bbb");
    doc.set_cursor(at(&doc, 'b'));
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_str("X");
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_str("Y");
    assert_eq!(own_codes(&doc, Attribute::Bold), "+aaa -X+Ybbb-");
}

fn block_toggle(codes: &str, from: char, to_after: char) -> String {
    let mut doc = Document::new();
    let tokens: Vec<Token> = codes
        .chars()
        .map(|c| match c {
            '+' => Token::AttrOn(Attribute::Bold),
            '-' => Token::AttrOff(Attribute::Bold),
            c => Token::Char(c),
        })
        .collect();
    doc.insert_tokens(&tokens);
    let lo = if from == '^' { doc.min_cursor() } else { at(&doc, from) };
    let hi = if to_after == '$' { doc.tokens().len() } else { at(&doc, to_after) + 1 };
    doc.toggle_attribute_over(Attribute::Bold, lo, hi);
    own_codes(&doc, Attribute::Bold)
}

/// Live WP 8.1, cases e3 to e7 of docs/re/18.
#[test]
fn toggling_over_a_block_follows_wp() {
    // e3: the block holds a whole pair: the pair goes, the block is bold.
    assert_eq!(block_toggle("plain+bold-more", '^', '$'), "+plainboldmore-");
    // e4: the block ends inside a bold run: the run grows to the left.
    assert_eq!(block_toggle("plain+bold-more", 'a', 'o'), "pl+ainbold-more");
    // e5: all of it is bold: bold goes.
    assert_eq!(block_toggle("+abcdef-", '^', '$'), "abcdef");
    // e6: words inside a bold run lose it.
    assert_eq!(block_toggle("+abcdef-", 'c', 'd'), "+ab-cd+ef-");
    // e7: the block starts in a bold run and ends in plain text: the run grows to the right.
    assert_eq!(block_toggle("plain+bold-more", 'b', '$'), "plain+boldmore-");
}

/// Live WP 8.1, cases r2, r3 and r6 of docs/re/18: a block that reaches up to a code of the
/// attribute, but not over it, leaves no pair without text.
#[test]
fn a_block_next_to_a_code_of_its_attribute_leaves_no_empty_pair() {
    // r3: exactly the bold word, between its codes.
    assert_eq!(block_toggle("plain+bold-more", 'b', 'd'), "plainboldmore");
    // r2: two runs side by side, from behind the first On code to the last letter.
    assert_eq!(block_toggle("+abc-+def-", 'a', 'f'), "abcdef");
    // r6: taking bold from a word and giving it back leaves the one pair there was.
    let mut doc = Document::new();
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_str("ab cd ef");
    for expected in ["+ab -cd+ ef-", "+ab cd ef-"] {
        let (lo, hi) = (at(&doc, 'c'), at(&doc, 'd') + 1);
        doc.toggle_attribute_over(Attribute::Bold, lo, hi);
        assert_eq!(own_codes(&doc, Attribute::Bold), expected);
    }
    // Codes of another attribute between do not hide the code at the edge.
    let mut doc = Document::new();
    doc.toggle_attribute(Attribute::Bold);
    doc.toggle_attribute(Attribute::Italic);
    doc.insert_str("word");
    let (lo, hi) = (at(&doc, 'w'), at(&doc, 'd') + 1);
    doc.toggle_attribute_over(Attribute::Bold, lo, hi);
    assert_eq!(own_codes(&doc, Attribute::Bold), "word");
    assert_eq!(own_codes(&doc, Attribute::Italic), "+word-");
}

#[test]
fn toggling_over_the_text_of_a_bold_heading_leaves_the_style_codes() {
    let mut doc = heading("Title");
    let style = style_codes(&doc);
    let (lo, hi) = (at(&doc, 'T'), at(&doc, 'e') + 1);
    doc.toggle_attribute_over(Attribute::Bold, lo, hi);
    assert_eq!(own_codes(&doc, Attribute::Bold), "-Title+");
    assert_eq!(style_codes(&doc), style);
    let (lo, hi) = (at(&doc, 'T'), at(&doc, 'e') + 1);
    doc.toggle_attribute_over(Attribute::Bold, lo, hi);
    assert_eq!(own_codes(&doc, Attribute::Bold), "Title");
    assert_eq!(style_codes(&doc), style);
}

/// What live WP 8.1 wrote after "old" was typed and deleted at the end of a Heading 1 line of a
/// wordexact file (docs/re/18): the text it keeps for undo stands behind the end codes of the
/// style, then the invisible end of the centred text (`0x88`), then the Hard Return.
fn heading_with_wp_undo_text() -> Document {
    let doc = heading("Name");
    let mut tokens: Vec<Token> = doc.tokens().iter().cloned().collect();
    let mark = |sub: u8, id: u8| Token::RawFixed { code: 0xF1, payload: Box::new(vec![sub, id, 0]) };
    tokens.extend([mark(0, 2), mark(2, 1), Token::Char('o'), Token::Char('l'), Token::Char('d'), mark(3, 1), mark(1, 2)]);
    tokens.extend([Token::RawSingleByte(0x88), Token::HardReturn, Token::Char('X'), Token::Char('Y')]);
    let file = with_text(&doc.to_wpd_bytes(), &tokens);
    let doc = Document::from_wpd_bytes(&file).unwrap();
    assert_eq!(doc.to_wpd_bytes(), file, "WP's arrangement is kept");
    doc
}

#[test]
fn one_key_joins_paragraphs_over_wp_undo_text_and_the_end_of_centred_text() {
    let whole = heading_with_wp_undo_text();
    assert_eq!(whole.plain_text(), "Name\nXY");
    assert!(!whole.reveal_codes_string().contains("0x88"), "WP shows nothing for 0x88");
    let end_of_name = at(&whole, 'e') + 1;
    let start_of_xy = at(&whole, 'X');
    // Delete from the end of "Name", from every place between it and the Hard Return.
    for pos in end_of_name..start_of_xy {
        let mut doc = whole.clone();
        doc.set_cursor(pos);
        let removed = doc.delete_forward();
        assert!(removed.as_ref().is_some_and(Token::is_paragraph_end), "at {pos}: {removed:?}");
        assert_eq!(doc.plain_text(), "NameXY", "at {pos}");
        assert!(!doc.tokens().iter().any(|t| *t == Token::RawSingleByte(0x88)), "at {pos}");
        assert_eq!(styles(&doc, StyleMarkerKind::ParaEndOn), 1);
    }
    // Backspace at the start of "XY".
    let mut doc = whole.clone();
    doc.set_cursor(start_of_xy);
    assert!(doc.delete_backward().as_ref().is_some_and(Token::is_paragraph_end));
    assert_eq!(doc.plain_text(), "NameXY");
    assert!(!doc.tokens().iter().any(|t| *t == Token::RawSingleByte(0x88)));
    // Backspace just behind the invisible code takes a letter, not the code.
    let mut doc = whole.clone();
    doc.set_cursor(start_of_xy - 1);
    assert_eq!(doc.delete_backward(), Some(Token::Char('e')));
    assert_eq!(doc.plain_text(), "Nam\nXY");
    // No single key loses more than one character.
    for pos in whole.min_cursor()..=whole.tokens().len() {
        for backward in [true, false] {
            let mut doc = whole.clone();
            doc.set_cursor(pos);
            if backward { doc.delete_backward() } else { doc.delete_forward() };
            assert!(doc.plain_text().chars().count() >= 6, "at {pos}, backward {backward}: {:?}", doc.plain_text());
        }
    }
}

/// `One` as Heading 1, `Two` as Heading 2, then `plain`; or with `plain` between the headings.
fn two_headings(plain_between: bool) -> Document {
    let mut doc = Document::new();
    doc.insert_str(if plain_between { "One\nplain\nTwo\n" } else { "One\nTwo\nplain\n" });
    doc.ensure_initial_codes();
    for (level, c) in [(2u8, 'T'), (1, 'O')] {
        let pid = doc.ensure_builtin_heading_style(level);
        let pos = at(&doc, c);
        doc.apply_style_to_range(pid, pos, pos);
    }
    assert_eq!(styles(&doc, StyleMarkerKind::ParaBeginOn1), 2);
    doc
}

/// The level of the heading style whose begin codes stand in front of `c`'s paragraph, by its
/// size attribute: Heading 1 is Very Large, Heading 2 Large.
fn sizes_on(doc: &Document) -> Vec<Attribute> {
    doc.tokens()
        .iter()
        .filter_map(|t| match t {
            Token::AttrOn(a @ (Attribute::VeryLarge | Attribute::Large)) => Some(*a),
            _ => None,
        })
        .collect()
}

#[test]
fn joining_two_headings_keeps_the_style_of_the_first_only() {
    // Live WP 8.1 (docs/re/18): Delete at the end of `One` in front of `Two`.
    let whole = two_headings(false);
    let end_of_one = at(&whole, 'e') + 1;
    let line_end = (end_of_one..whole.tokens().len()).find(|&i| whole.tokens()[i].is_paragraph_end()).unwrap();
    // From every place between the text and its Hard Return.
    for pos in end_of_one..=line_end {
        let mut doc = whole.clone();
        doc.set_cursor(pos);
        let removed = doc.delete_forward();
        assert!(removed.as_ref().is_some_and(Token::is_paragraph_end), "at {pos}: {removed:?}");
        assert_eq!(doc.plain_text(), "OneTwo\nplain\n", "at {pos}");
        assert_eq!(styles(&doc, StyleMarkerKind::ParaBeginOn1), 1, "at {pos}");
        assert_eq!(styles(&doc, StyleMarkerKind::ParaEndOn), 1, "at {pos}");
        assert_eq!(sizes_on(&doc), [Attribute::VeryLarge], "at {pos}: Heading 1 stays");
        assert_eq!(open_attributes(&doc), 0, "at {pos}");
    }
}

#[test]
fn backspace_at_a_heading_takes_its_style_first_and_then_joins() {
    // With Reveal Codes open WP's first Backspace at the start of `Two` took the style and
    // left the Hard Return; wordexact works as WP does with Reveal Codes open.
    let mut doc = two_headings(false);
    doc.set_cursor(at(&doc, 'T'));
    doc.delete_backward();
    assert_eq!(doc.plain_text(), "One\nTwo\nplain\n");
    assert_eq!(sizes_on(&doc), [Attribute::VeryLarge]);
    doc.set_cursor(at(&doc, 'T'));
    assert!(doc.delete_backward().as_ref().is_some_and(Token::is_paragraph_end));
    assert_eq!(doc.plain_text(), "OneTwo\nplain\n");
    assert_eq!(styles(&doc, StyleMarkerKind::ParaBeginOn1), 1);
    assert_eq!(open_attributes(&doc), 0);
}

#[test]
fn a_heading_joined_to_plain_text_loses_its_style() {
    // Live WP 8.1: Delete at the end of `plain` in front of the heading `Two` gave `plainTwo`
    // without any style code; Delete at the end of `One` in front of `plain` kept Heading 1.
    let whole = two_headings(true);
    let mut doc = whole.clone();
    doc.set_cursor(at(&doc, 'p') + 5);
    assert!(doc.delete_forward().as_ref().is_some_and(Token::is_paragraph_end));
    assert_eq!(doc.plain_text(), "One\nplainTwo\n");
    assert_eq!(sizes_on(&doc), [Attribute::VeryLarge]);
    assert_eq!(styles(&doc, StyleMarkerKind::ParaEndOn), 1);
    assert_eq!(open_attributes(&doc), 0);
    let mut doc = whole.clone();
    doc.set_cursor(at(&doc, 'e') + 1);
    assert!(doc.delete_forward().as_ref().is_some_and(Token::is_paragraph_end));
    assert_eq!(doc.plain_text(), "Oneplain\nTwo\n");
    assert_eq!(sizes_on(&doc), [Attribute::VeryLarge, Attribute::Large]);
}

#[test]
fn a_block_deleted_or_pasted_across_two_headings_leaves_one_style() {
    let whole = two_headings(false);
    let mut doc = whole.clone();
    doc.delete_range(at(&whole, 'n'), at(&whole, 'w'));
    assert_eq!(doc.plain_text(), "Owo\nplain\n");
    assert_eq!(styles(&doc, StyleMarkerKind::ParaBeginOn1), 1);
    assert_eq!(sizes_on(&doc), [Attribute::VeryLarge]);
    assert_eq!(open_attributes(&doc), 0);
    // The first heading with its line end, pasted into the second.
    let mut doc = whole.clone();
    let copied = doc.tokens_range(doc.min_cursor(), at(&whole, 'T'));
    doc.set_cursor(at(&whole, 'w'));
    doc.insert_tokens(&copied);
    let mut in_paragraph = 0;
    for t in doc.tokens().iter() {
        if t.is_paragraph_end() {
            in_paragraph = 0;
        }
        if matches!(t, Token::RawVariable(v) if matches!(v.style_marker(), Some((StyleMarkerKind::ParaBeginOn1, _)))) {
            in_paragraph += 1;
            assert!(in_paragraph < 2, "{}", doc.reveal_codes_string());
        }
    }
    assert_eq!(open_attributes(&doc), 0);
}

#[test]
fn an_attribute_toggled_inside_a_word_goes_to_the_whole_word() {
    // Live WP 8.1: `alpha beta`, cursor between `al` and `pha`, Bold, `X` gave
    // `[Bold On]alXpha[Bold Off] beta`; Bold twice and `X` gave no code at all.
    let typed = |toggles: usize| {
        let mut doc = Document::new();
        doc.insert_str("alpha beta");
        doc.set_cursor(at(&doc, 'p'));
        for _ in 0..toggles {
            doc.toggle_attribute(Attribute::Bold);
        }
        doc.insert_str("X");
        doc.reveal_codes_string()
    };
    assert!(typed(1).ends_with("[Bold On]alXpha[Bold Off] beta"), "{}", typed(1));
    assert!(typed(2).ends_with("alXpha beta") && !typed(2).contains("Bold"), "{}", typed(2));
    // At the start or the end of a word the pair stands at the cursor.
    let mut doc = Document::new();
    doc.insert_str("alpha beta");
    doc.set_cursor(at(&doc, 'b'));
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_str("X");
    assert!(doc.reveal_codes_string().ends_with("alpha [Bold On]X[Bold Off]beta"), "{}", doc.reveal_codes_string());
    // Inside a bold heading the word gets an Off/On pair, which WP draws without bold.
    let mut doc = heading("Title words");
    doc.set_cursor(at(&doc, 't'));
    doc.toggle_attribute(Attribute::Bold);
    assert!(doc.reveal_codes_string().contains("[Bold Off]Title[Bold On] words"), "{}", doc.reveal_codes_string());
}

/// The word WP 8.1 takes runs from space to space and ends with its first and last letter:
/// `ab,cd` of `ab,cd.`, all of `ab/cd=ef`, `cd` of `(cd)`, and all of `abcdef` where `cd` was
/// bold before. Beside a comma or a full stop the cursor is not inside a word.
#[test]
fn a_word_runs_over_punctuation_and_attribute_codes_inside_it() {
    let toggled = |text: &str, before: char| {
        let mut doc = Document::new();
        doc.insert_str(text);
        doc.set_cursor(at(&doc, before));
        doc.toggle_attribute(Attribute::Bold);
        doc.reveal_codes_string()
    };
    let ends = |codes: String, tail: &str| assert!(codes.ends_with(tail), "{codes}");
    ends(toggled("zz ab,cd. xx", 'b'), "zz [Bold On]ab,cd[Bold Off]. xx");
    ends(toggled("zz ab,cd. xx", 'd'), "zz [Bold On]ab,cd[Bold Off]. xx");
    ends(toggled("zz ab,cd. xx", 'c'), "zz ab,[Bold On][Bold Off]cd. xx");
    ends(toggled("zz ab,cd. xx", '.'), "zz ab,cd[Bold On][Bold Off]. xx");
    ends(toggled("zz ab/cd=ef xx", 'f'), "zz [Bold On]ab/cd=ef[Bold Off] xx");
    ends(toggled("zz a1b2 (cd) xx", 'd'), "zz a1b2 ([Bold On]cd[Bold Off]) xx");
    // `cd` bold already, cursor between `e` and `f`.
    let mut doc = Document::new();
    doc.insert_str("zz ab");
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_str("cd");
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_str("ef xx");
    doc.set_cursor(at(&doc, 'f'));
    doc.toggle_attribute(Attribute::Bold);
    ends(doc.reveal_codes_string(), "zz [Bold On]abcdef[Bold Off] xx");
}

/// A document in the state WP 8.1 leaves after it changed its automatic Heading 1 by itself:
/// the style packet with other codes and another hash, a `0x7B` packet with the style as it
/// was, and a `D4 54` code that names both (docs/re/18). Returns it with the document before.
fn heading_changed_by_wp(with_mark: bool) -> (Document, Document) {
    let before = heading("Title");
    let mut doc = before.clone();
    let pid = doc.styles().iter().find(|s| s.kind == StyleKind::Paragraph).unwrap().pid;
    let old = doc.wpd_prefix().unwrap().packet_by_id(pid).unwrap().clone();
    assert!(doc.update_style(pid, &[Token::AttrOn(Attribute::Italic)], &[Token::AttrOff(Attribute::Italic)]));
    let prefix = doc.ensure_wpd_prefix_mut();
    let copy = prefix.packets.iter().map(|p| p.id).max().unwrap() + 1;
    prefix.packets.push(wp_core::wpd::PrefixPacket { id: copy, packet_type: 0x7B, ..old.clone() });
    let changed = prefix.packets.iter_mut().find(|p| p.id == pid).unwrap();
    changed.data[28] ^= 0x5A;
    if with_mark {
        let [p0, p1] = pid.to_le_bytes();
        let [c0, c1] = copy.to_le_bytes();
        doc.set_cursor(at(&doc, 't'));
        doc.insert_token(Token::RawVariable(wp_core::RawVariableFunction::new(
            0xD4,
            0x54,
            vec![0x80, 0x02, p0, p1, c0, c1, 0x00, 0x00],
        )));
    }
    // The codes in the text carry the new hash, as WP writes them.
    let tokens: Vec<Token> = doc
        .tokens()
        .iter()
        .cloned()
        .map(|t| match t {
            Token::RawVariable(mut v) if v.style_marker().is_some_and(|m| m.1 == Some(pid)) => {
                v.body[6] ^= 0x5A;
                Token::RawVariable(v)
            }
            t => t,
        })
        .collect();
    let doc = Document::from_wpd_bytes(&with_text(&doc.to_wpd_bytes(), &tokens)).unwrap();
    assert!(doc.reveal_codes_string().contains("[Italic On]"));
    (doc, before)
}

#[test]
fn a_style_wp_changed_by_itself_comes_back_as_wp_shows_it_on_opening() {
    let (mut doc, before) = heading_changed_by_wp(true);
    let file = doc.to_wpd_bytes();
    assert_eq!(Document::from_wpd_bytes(&file).unwrap().to_wpd_bytes(), file, "loading alone changes nothing");
    assert_eq!(doc.refresh_styles(), 1);
    assert_eq!(doc.reveal_codes_string(), before.reveal_codes_string(), "D4 54 shows nothing");
    let pid = doc.styles().iter().find(|s| s.kind == StyleKind::Paragraph).unwrap().pid;
    let data = |d: &Document| d.wpd_prefix().unwrap().packet_by_id(pid).unwrap().data.clone();
    assert_eq!(data(&doc), data(&before), "the style packet is the old one again");
    let marker_hashes = |d: &Document| -> Vec<Vec<u8>> {
        d.tokens()
            .iter()
            .filter_map(|t| match t {
                Token::RawVariable(v) if v.style_marker().is_some_and(|m| m.1.is_some()) => {
                    v.non_deletable_and_deletable().map(|(nd, _)| nd.to_vec())
                }
                _ => None,
            })
            .collect()
    };
    assert_eq!(marker_hashes(&doc), marker_hashes(&before));
    assert_eq!(doc.refresh_styles(), 0, "once is enough");
}

#[test]
fn a_changed_style_without_wps_mark_is_left_alone() {
    // Three corpus files hold style codes whose hash is not the packet's; refreshing them
    // moved their lines away from WP's, so nothing is done without a `D4 54` code.
    let (mut doc, _) = heading_changed_by_wp(false);
    let file = doc.to_wpd_bytes();
    assert_eq!(doc.refresh_styles(), 0);
    assert_eq!(doc.to_wpd_bytes(), file);
}

/// A style applied in the empty first cell of a table went around the definition of the table.
#[test]
fn a_heading_in_the_first_cell_of_a_table_stays_in_the_cell() {
    let mut doc = Document::new();
    doc.insert_table(2, 1, None, &[Vec::new(), Vec::new()], None);
    let cell = doc.tokens().iter().position(|t| matches!(t, Token::RawVariable(v) if v.is_table_row())).unwrap() + 1;
    doc.set_cursor(cell);
    let pid = doc.ensure_builtin_heading_style(2);
    let (lo, hi) = doc.line_token_bounds(doc.cursor());
    assert!(doc.apply_style_to_range(pid, lo, hi));
    doc.insert_str("a");
    let of = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_table_row() || v.is_table_def_on());
    let last = doc.tokens().iter().rposition(of).unwrap();
    assert!(doc.tokens().iter().take(last).all(|t| !matches!(t, Token::RawVariable(v) if v.style_marker().is_some_and(|m| m.0 == StyleMarkerKind::ParaBeginOn1))));
    assert_eq!(styles(&doc, StyleMarkerKind::ParaEndOn), 1);
}

/// A copy out of the heading that WP saved without end codes brings no half of its style along.
#[test]
fn a_part_of_a_heading_without_end_codes_is_pasted_without_its_style() {
    let whole = two_headings(false);
    let t = whole.tokens().to_vec();
    let is_end = |t: &Token| matches!(t, Token::RawVariable(v) if v.style_marker().is_some_and(|m| m.0 == StyleMarkerKind::ParaEndOn));
    let last = t.iter().rposition(is_end).unwrap();
    let source = Document::from_wpd_bytes(&with_text(&whole.to_wpd_bytes(), &t[..last])).unwrap();
    assert_eq!(headings(&source), "1One\n2Two+");
    let copied = source.tokens_range(at(&source, 'n'), at(&source, 'w'));
    for whole in [source.clone(), whole] {
        for c in ['O', 'n', 'T', 'w', 'o'] {
            let mut doc = whole.clone();
            doc.set_cursor(at(&doc, c));
            doc.insert_tokens_from(source.wpd_prefix(), &copied);
            let text = headings(&doc);
            assert!(!text.trim_end_matches('+').contains('+') && !text.contains('^'), "{c}: {text}");
            let plain = whole.plain_text();
            let (before, behind) = plain.split_at(plain.find(c).unwrap());
            assert_eq!(doc.plain_text(), format!("{before}ne\nT{behind}"));
            let back = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
            assert_eq!(headings(&back), text);
            // Only the style without end codes leaves its attributes on.
            assert_eq!(open_attributes(&doc), if text.ends_with('+') { 2 } else { 0 }, "{c}: {text}");
        }
    }
}

/// Backspace between two headings of which WP left the second without end codes.
#[test]
fn joining_a_heading_without_end_codes_keeps_the_order_of_the_text() {
    let doc = two_headings(false);
    let t = doc.tokens().to_vec();
    let last = t.iter().rposition(|t| matches!(t, Token::RawVariable(v) if v.style_marker().is_some_and(|m| m.0 == StyleMarkerKind::ParaEndOn))).unwrap();
    let mut doc = Document::from_wpd_bytes(&with_text(&doc.to_wpd_bytes(), &t[..last])).unwrap();
    doc.set_cursor(at(&doc, 'T'));
    assert!(wp_core::step_to_letter(&mut doc, false));
    assert!(doc.delete_backward().is_some_and(|t| t.is_paragraph_end()));
    doc.insert_str("z");
    assert_eq!(headings(&doc), "1OnezTwo");
}
