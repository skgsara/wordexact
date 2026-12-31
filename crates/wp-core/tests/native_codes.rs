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
