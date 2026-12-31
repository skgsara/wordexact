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
    let mut doc = Document::new();
    doc.insert_str(text);
    let start = doc.ensure_initial_codes();
    let pid = doc.ensure_builtin_heading_style(1);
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

#[test]
fn enter_in_a_heading_makes_two_headings() {
    let mut doc = heading("abXcd");
    doc.set_cursor(at(&doc, 'X'));
    doc.insert_str("\n");
    assert_eq!(styles(&doc, StyleMarkerKind::ParaBeginOn1), 2);
    assert_eq!(styles(&doc, StyleMarkerKind::ParaEndOn), 2);
    assert_eq!(doc.plain_text(), "ab\nXcd");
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
    let doc = heading("Title");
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
/// page break there makes two headings, and both are saved with both pairs.
#[test]
fn a_break_between_the_start_codes_of_a_heading_saves_two_whole_headings() {
    let doc = heading("Title");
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

/// WP keeps deleted text just before the end codes of a style. Backspace behind the paragraph used
/// to remove the marker that ends that text, and the rest of the document vanished with it.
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
