//! Edits around styles, columns and table cells keep every code pair whole, as live WP 8.1 does
//! (docs/re/18-native-formatting.md).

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
    let area = u32::from_le_bytes(good[4..8].try_into().unwrap()) as usize;
    let mut old = good[..area].to_vec();
    old.extend(wp_core::wpd::encode_document_area(&half));
    let len = old.len() as u32;
    old[20..24].copy_from_slice(&len.to_le_bytes());

    let mut opened = Document::from_wpd_bytes(&old).unwrap();
    assert_eq!(styles(&opened, StyleMarkerKind::ParaBeginOn2), 1);
    assert_eq!(styles(&opened, StyleMarkerKind::ParaBeginOff2), 1);
    assert_eq!(opened.plain_text(), "Title");
    opened.set_cursor(opened.tokens().len());
    assert_eq!(Document::from_wpd_bytes(&opened.to_wpd_bytes()).unwrap().tokens().len(), opened.tokens().len());
}
