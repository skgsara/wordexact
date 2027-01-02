//! Codes whose numbers WP 8.1 reads differently from what they look like.

use wp_core::*;

#[test]
fn an_open_style_is_named_by_the_hash_in_its_packet() {
    let mut doc = Document::new();
    let pid = doc.create_style("MyOpen", StyleKind::Open, &[Token::AttrOn(Attribute::Bold)], &[]);
    assert!(doc.insert_open_style(pid));
    let hash = compute_style_hash("MyOpen").to_le_bytes();
    let codes: Vec<_> = doc
        .tokens()
        .iter()
        .filter_map(|t| match t {
            Token::RawVariable(rv) if rv.group == 0xDD && rv.prefix_ids().first() == Some(&pid) => Some(rv.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(codes.len(), 1);
    // `FF`: not a system style.
    assert_eq!(codes[0].body[4..], [3, 0, hash[0], hash[1], 0xFF]);
}

#[test]
fn note_numbers_are_not_secondary_page_numbers() {
    for (kind, sub) in [(NoteKind::Footnote, 7), (NoteKind::Endnote, 8)] {
        let number = RawVariableFunction::note_set_number_code(kind, 125);
        assert_eq!((number.group, number.subgroup), (0xD8, sub));
        assert_eq!(number.note_set_number(), Some((kind, 125)));
        let method = RawVariableFunction::note_method_code(kind, PageNumberMethod::LowerRoman);
        assert_eq!((method.group, method.subgroup), (0xD9, sub));
        assert_eq!(method.note_method(), Some((kind, PageNumberMethod::LowerRoman)));
        // Secondary page and chapter numbers use the same layout under 3 and 4.
        for code in [&number, &method] {
            let other = RawVariableFunction::new(code.group, sub - 4, code.body.clone());
            assert_eq!((other.note_set_number(), other.note_method()), (None, None));
        }
    }
}

/// Bytes and labels from live WP 8.1, where the characters `**+` were given.
#[test]
fn notes_can_be_numbered_with_characters() {
    use wp_core::{layout_document_pages, FallbackMetrics, LayoutOptions, NoteNumbering};
    let numbering = NoteNumbering::characters("**+".chars()).unwrap();
    let labels: Vec<String> = (1..=5).map(|n| numbering.format_number(n)).collect();
    assert_eq!(labels, ["*", "*", "+", "**", "**"]);

    let mut doc = Document::new();
    doc.set_note_method(NoteKind::Footnote, numbering);
    for c in ['a', 'b', 'c', 'd'] {
        doc.insert_char(c);
        doc.insert_footnote(&[Token::Char('n')]);
    }
    let body = [0x00, 0x0A, 0x00, 0x00, 0x05, 0x2A, 0x00, 0x2A, 0x00, 0x2B, 0x00, 0x00, 0x00];
    let code = |t: &Token| matches!(t, Token::RawVariable(v) if v.group == 0xD9 && v.body == body);
    assert!(doc.tokens().iter().any(code));
    let doc = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
    let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    assert_eq!(layout.pages[0].lines[0].text(), "a*b*c+d**");

    // A WP character of another set (4,5: the section sign) and a list without characters.
    let section = NoteNumbering::characters(['\u{A7}']).unwrap();
    let code = RawVariableFunction::note_numbering_code(NoteKind::Endnote, section);
    assert_eq!(code.note_numbering(), Some((NoteKind::Endnote, section)));
    assert_eq!(NoteNumbering::characters([]), None);
}

/// What live WP 8.1 added behind the chart box of a wordexact file when it saved it: twelve
/// times `E2 00` (flag 1, room for text from 1200 to 1201) with the line end `B0`, then `E2 00`
/// with the full width. Its Reveal Codes shows `[Box ...][HRt]` and nothing between.
#[test]
fn the_lines_wp_leaves_empty_beside_a_box_are_not_shown() {
    let room = |flag: u8, right: u16| {
        let mut nd = vec![flag];
        for edge in [1200u16, right, 1200, right] {
            nd.extend(edge.to_le_bytes());
        }
        let mut body = vec![0x00];
        body.extend((nd.len() as u16).to_le_bytes());
        body.extend(nd);
        Token::RawVariable(RawVariableFunction::new(0xE2, 0x00, body))
    };
    let mut tokens = vec![Token::Char('a')];
    for _ in 0..12 {
        tokens.extend([room(1, 1201), Token::RawSingleByte(0xB0)]);
    }
    tokens.extend([room(0, 9000), Token::HardReturn, Token::Char('b')]);
    let mut doc = Document::new();
    doc.insert_tokens(&tokens);
    let again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
    assert_eq!(again.reveal_codes_string(), "[Open Style: InitialStyle]a[HRt]b");
    assert_eq!(again.plain_text(), "a\nb");
    // The codes themselves stay in the file.
    assert_eq!(again.tokens().iter().filter(|t| **t == Token::RawSingleByte(0xB0)).count(), 12);
}
