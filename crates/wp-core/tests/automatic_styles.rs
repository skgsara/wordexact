//! An attribute switched inside a heading with an automatic style changes the style, in WP 8.1's
//! own form. The codes of every case were compared with live WP 8.1 (docs/re/18); the style here
//! is made for the test.

use wp_core::wpd::PACKET_STYLE_DATA;
use wp_core::{Attribute, Document, StyleKind, Token};

/// Two headings in an automatic style that is bold and very large, and a plain line.
fn headings() -> (Document, u16) {
    let on = [Token::AttrOn(Attribute::Bold), Token::AttrOn(Attribute::VeryLarge)];
    let off = [Token::AttrOff(Attribute::Bold), Token::AttrOff(Attribute::VeryLarge)];
    let mut doc = Document::new();
    let prefix = doc.ensure_wpd_prefix_mut();
    let (pid, _) = prefix.add_style_data_packet("Heading 1", StyleKind::Paragraph, &on, &[], &[], &off);
    prefix.packets.iter_mut().find(|p| p.id == pid).unwrap().data[27] |= 0x40;
    doc.insert_str("One\nTwo\nplain");
    let (start, end) = (doc.min_cursor(), doc.tokens().len());
    doc.apply_style_to_range(pid, start, end - 6);
    (doc, pid)
}

/// Codes of the text: `+b` on, `-b` off for bold, `i`, `v`, `l`; `{` `}` for the start and end
/// codes of the style, which hold the Hard Return, `#` for `D4 54`.
fn shown(doc: &Document) -> String {
    let letter = |a: &Attribute| match a {
        Attribute::Bold => 'b',
        Attribute::Italic => 'i',
        Attribute::VeryLarge => 'v',
        Attribute::Large => 'l',
        _ => '?',
    };
    doc.tokens()
        .iter()
        .skip(doc.min_cursor())
        .map(|t| match t {
            Token::Char(c) => c.to_string(),
            Token::AttrOn(a) => format!("+{}", letter(a)),
            Token::AttrOff(a) => format!("-{}", letter(a)),
            Token::HardReturn => "|".into(),
            Token::RawVariable(v) => match (v.group, v.subgroup) {
                (0xDD, 0x04) => "{".into(),
                (0xDD, 0x08) => "}".into(),
                (0xD4, 0x54) => "#".into(),
                _ => String::new(),
            },
            Token::RawSingleByte(0x8C) => String::new(),
            _ => "?".into(),
        })
        .collect()
}

fn switch(doc: &mut Document, attr: Attribute) -> bool {
    let at = doc.cursor();
    doc.switch_in_automatic_style(attr, at, at)
}

#[test]
fn every_paragraph_of_the_style_follows_and_the_old_form_is_kept() {
    let (mut doc, pid) = headings();
    let before = doc.wpd_prefix().unwrap().packet_by_id(pid).unwrap().data.clone();
    assert_eq!(shown(&doc), "{+b+vOne}|-b-v{+b+vTwo}|-b-vplain");
    let n = doc.tokens().iter().position(|t| *t == Token::Char('n')).unwrap();
    doc.set_cursor(n);
    assert!(switch(&mut doc, Attribute::Italic));
    assert_eq!(shown(&doc), "{+b+v+iO#ne}|-b-v-i{+b+v+iTwo}|-b-v-iplain");
    assert_eq!(doc.tokens()[doc.cursor()], Token::Char('n'));
    let prefix = doc.wpd_prefix().unwrap();
    let copy = prefix.packets.iter().find(|p| p.packet_type == 0x7B).unwrap();
    assert_eq!(copy.data, before);
    let style = prefix.packet_by_id(pid).unwrap();
    assert_eq!(style.packet_type, PACKET_STYLE_DATA);
    assert_ne!(style.data[28..30], before[28..30], "the hash tells the forms apart");
    // The codes of the paragraphs name the new hash.
    let hash = style.data[28..30].to_vec();
    let bytes = doc.to_wpd_bytes();
    let count = |needle: &[u8]| bytes.windows(needle.len()).filter(|w| *w == needle).count();
    let marker = [&[0xDD, 0x04, 0x10, 0, 0x82, 1][..], &pid.to_le_bytes(), &[3, 0], &hash].concat();
    assert_eq!(count(&marker), 2);
    // Opened again, the old form comes back, as in WP 8.1.
    let mut again = Document::from_wpd_bytes(&bytes).unwrap();
    assert_eq!(again.to_wpd_bytes(), bytes);
    assert_eq!(again.refresh_styles(), 2);
    assert_eq!(shown(&again), "{+b+vO#ne}|-b-v{+b+vTwo}|-b-vplain");
}

#[test]
fn switching_back_takes_the_code_away_again() {
    let (mut doc, pid) = headings();
    let first = doc.wpd_prefix().unwrap().packet_by_id(pid).unwrap().data.clone();
    let o = doc.tokens().iter().position(|t| *t == Token::Char('O')).unwrap();
    doc.set_cursor(o);
    // The On code of bold stands in the same part of the style, so it goes.
    assert!(switch(&mut doc, Attribute::Bold));
    assert_eq!(shown(&doc), "{+v#One}|-v{+vTwo}|-vplain");
    assert!(switch(&mut doc, Attribute::Italic) && switch(&mut doc, Attribute::Italic));
    assert_eq!(shown(&doc), "{+v###One}|-v{+vTwo}|-vplain");
    // One size takes the place of another, in two steps.
    assert!(switch(&mut doc, Attribute::Large));
    assert_eq!(shown(&doc), "{+l#####One}|-l{+lTwo}|-lplain");
    // A form that was there before has its number again.
    let (mut doc, pid2) = headings();
    doc.set_cursor(o);
    assert!(switch(&mut doc, Attribute::Italic) && switch(&mut doc, Attribute::Italic));
    assert_eq!(doc.wpd_prefix().unwrap().packet_by_id(pid2).unwrap().data, first);
}

#[test]
fn other_styles_and_plain_text_are_left_to_the_text() {
    let (mut doc, pid) = headings();
    doc.move_cursor_doc_end();
    assert!(!switch(&mut doc, Attribute::Bold));
    // A block over two paragraphs.
    let (lo, hi) = (doc.min_cursor(), doc.tokens().len());
    assert!(!doc.switch_in_automatic_style(Attribute::Bold, lo, hi));
    // A style that does not follow its text.
    doc.ensure_wpd_prefix_mut().packets.iter_mut().find(|p| p.id == pid).unwrap().data[27] &= !0x40;
    let o = doc.tokens().iter().position(|t| *t == Token::Char('O')).unwrap();
    doc.set_cursor(o);
    assert!(!switch(&mut doc, Attribute::Bold));
}
