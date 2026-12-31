//! Links, marks, definitions, generated text, cross-references and subdocuments must be stored as
//! WP 8.1's own codes and generated as WP does it. See `docs/re/26-native-refs.md`.

use wp_core::{
    condense_master_document, expand_master_document, generate_document, layout_document_pages,
    CrossRefKind, DefList, DefToa, DefToc, Document, FallbackMetrics, HyperlinkDef, LayoutOptions,
    OutlinePreset, RawVariableFunction, TocPageFormat, Token, WpdPrefix,
};

const FOLLOWS: TocPageFormat = TocPageFormat::FollowsEntry;

fn reload(doc: &Document) -> Document {
    Document::from_wpd_bytes(&doc.to_wpd_bytes()).expect("valid wpd")
}

fn generate(doc: &mut Document) {
    generate_document(doc, &FallbackMetrics, &LayoutOptions::default());
}

fn chars(text: &str) -> Vec<Token> {
    text.chars().map(Token::Char).collect()
}

fn doc_area(bytes: &[u8]) -> &[u8] {
    &bytes[u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize..]
}

/// Offset of the first `code` in `area`.
fn find(area: &[u8], code: &[u8]) -> usize {
    area.windows(code.len())
        .position(|w| w == code)
        .unwrap_or_else(|| panic!("{code:02X?} is not in {area:02X?}"))
}

fn codes(doc: &Document) -> Vec<(u8, u8)> {
    let code = |t: &Token| match t {
        Token::RawVariable(v) => Some((v.group, v.subgroup)),
        _ => None,
    };
    doc.tokens().iter().filter_map(code).collect()
}

fn packet(prefix: &WpdPrefix, packet_type: u8) -> (u8, Vec<u8>) {
    let p = prefix.packets.iter().find(|p| p.packet_type == packet_type).expect("packet");
    (p.flags, p.data.clone())
}

fn mark(doc: &mut Document, text: &str, wrap: impl Fn(&mut Document, usize, usize)) {
    let start = doc.cursor();
    doc.insert_str(text);
    let end = doc.cursor();
    wrap(doc, start, end);
}

/// Text between `[Gen Txt]` number `n` (from 0) and its end, one string per line.
fn generated(doc: &Document, n: usize) -> Vec<String> {
    let at = |sub: u8| {
        let is = |t: &Token| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xD3, sub));
        doc.tokens().iter().enumerate().filter(|(_, t)| is(t)).nth(n).expect("generated text").0
    };
    let text: String = doc
        .tokens()
        .iter_range(at(8)..at(9))
        .filter_map(|t| t.typed().to_plain_text())
        .collect();
    text.lines().filter(|l| !l.trim().is_empty()).map(|l| l.trim().to_string()).collect()
}

#[test]
fn definitions_and_marks_are_the_bytes_of_wp() {
    let mut doc = Document::new();
    doc.insert_def_toc(&DefToc { num_levels: 1, ..DefToc::default() });
    mark(&mut doc, "Head", |d, a, b| d.mark_toc_range(1, a, b));
    doc.insert_index_mark("alpha", "beta");
    doc.insert_toa_full("Cases", "Smith", &chars("Smith v. Jones"));
    doc.insert_toa_short("Smith");
    doc.insert_cross_ref_target("here");
    let bytes = doc.to_wpd_bytes();
    let area = doc_area(&bytes);

    // Each end code has the place of its begin code.
    let gen = find(area, &[0xD3, 0x08, 0x0C, 0, 1, 2, 0, 0, 0, 0x0C, 0, 0xD3]) as u8;
    find(area, &[0xD3, 0x09, 0x10, 0, 1, 2, 0, 0, 0, gen, 0, 0, 0, 0x10, 0, 0xD3, 0xCC]);
    let toc = find(area, &[0xD4, 0x0A, 0x0D, 0, 1, 3, 0, 0, 0, 0, 0x0D, 0, 0xD4]) as u8;
    find(area, &[b'd', 0xD4, 0x0B, 0x11, 0, 1, 3, 0, 0, 0, 0, toc, 0, 0, 0, 0x11, 0, 0xD4]);

    let loaded = Document::from_wpd_bytes(&bytes).unwrap();
    let prefix = loaded.wpd_prefix().unwrap();
    let (flags, data) = packet(prefix, 0x0B);
    assert_eq!(flags, 5, "with flags 9 WP does not find the definition");
    assert_eq!((data[0], &data[4..]), (2, &[0, 0, 0, 4, 0, 0, 0][..]));
    let utf16 = |s: &str| s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<_>>();
    assert_eq!(packet(prefix, 0x0E).1, [vec![0, 0], utf16("alpha"), utf16("beta")].concat());
    // Short form first, then the section.
    let (_, full) = packet(prefix, 0x0D);
    assert_eq!(full[4..], [utf16("Smith"), utf16("Cases")].concat());
    assert_eq!(packet(prefix, 0x0F).1, utf16("here"));
}

#[test]
fn loaded_files_keep_the_offsets_in_their_end_codes() {
    let mut doc = Document::new();
    mark(&mut doc, "Head", |d, a, b| d.mark_toc_range(1, a, b));
    let mut bytes = doc.to_wpd_bytes();
    let end = find(&bytes, &[0xD4, 0x0B]);
    bytes[end + 10] ^= 0x55;
    let mut loaded = Document::from_wpd_bytes(&bytes).unwrap();
    assert_eq!(loaded.to_wpd_bytes(), bytes);
    loaded.insert_str("x");
    let stored = |b: &[u8]| b[find(b, &[0xD4, 0x0B])..][..17].to_vec();
    assert_eq!(stored(&loaded.to_wpd_bytes()), stored(&bytes));
}

/// The orders and texts are what live WP 8.1 generated from the same marks.
#[test]
fn generated_lists_have_the_order_and_text_of_wp() {
    let mut doc = Document::new();
    doc.insert_def_toc(&DefToc { num_levels: 1, formats: [FOLLOWS; 5], ..DefToc::default() });
    doc.insert_def_list(&DefList { name: "Figs".into(), format: FOLLOWS });
    doc.insert_def_index(FOLLOWS);
    let toa = DefToa { section: "Cases".into(), format: FOLLOWS, combine: true, ..DefToa::default() };
    doc.insert_def_toa(&toa);
    doc.insert_token(Token::HardPage);
    mark(&mut doc, "Zulu", |d, a, b| d.mark_toc_range(1, a, b));
    mark(&mut doc, "Fig z", |d, a, b| d.mark_list_range("Figs", a, b));
    mark(&mut doc, "Fig a", |d, a, b| d.mark_list_range("figs", a, b));
    let index = [
        "\u{2022}k", "[k", "zz", "\u{e6}b", "aec", "aab", "\u{e5}b", "ac", "\u{f1}b", "nc", "co-op",
        "coop", "co op", "1x", "9", "10", "_k", "&k", "\u{a3}k", "$k", "'k", "\"k", ".k", ",k",
        "b", "B", "(k",
    ];
    for heading in index {
        doc.insert_index_mark(heading, "");
    }
    for name in ["Smith b", "in re B", "In re A", "adams", "Adams, J", "Adams v. B", "\u{c9}mile", "Emile a", "emilf"] {
        doc.insert_toa_full("Cases", name, &chars(name));
    }
    for _ in 0..2 {
        doc.insert_token(Token::HardPage);
        doc.insert_toa_short("adams");
        doc.insert_index_mark("9", "");
    }
    // The lists fill two pages.
    generate(&mut doc);
    assert_eq!(generated(&doc, 0), ["Zulu 3"]);
    assert_eq!(generated(&doc, 1), ["Fig z 3", "Fig a 3"]);
    let expected = [
        ".k", ",k", "\"k", "'k", "(k", "$k", "\u{a3}k", "&k", "_k", "10", "1x", "9", "aab", "\u{e5}b",
        "ac", "aec", "\u{e6}b", "b", "co op", "co-op", "coop", "nc", "\u{f1}b", "zz", "[k", "\u{2022}k",
    ];
    let expected = expected.map(|h| format!("{h} {}", if h == "9" { "3-5" } else { "3" }));
    assert_eq!(generated(&doc, 2), expected);
    let expected = [
        "adams 3-5", "Adams v. B 3", "Adams, J 3", "emilf 3", "\u{c9}mile 3", "Emile a 3", "in re B 3",
        "In re A 3", "Smith b 3",
    ];
    assert_eq!(generated(&doc, 3), expected);

    let once = doc.to_wpd_bytes();
    generate(&mut doc);
    assert_eq!(doc.to_wpd_bytes(), once, "a second run changes nothing");
    let mut loaded = reload(&doc);
    generate(&mut loaded);
    assert_eq!(loaded.to_wpd_bytes(), once, "nor does one after loading");
}

#[test]
fn a_contents_entry_keeps_bold_but_not_notes() {
    let mut doc = Document::new();
    doc.insert_def_toc(&DefToc { num_levels: 1, formats: [FOLLOWS; 5], ..DefToc::default() });
    let start = doc.cursor();
    doc.insert_token(Token::AttrOn(wp_core::Attribute::Bold));
    doc.insert_str("Head");
    doc.insert_footnote(&chars("note"));
    let end = doc.cursor();
    doc.insert_token(Token::AttrOff(wp_core::Attribute::Bold));
    doc.mark_toc_range(1, start, end);
    generate(&mut doc);
    assert_eq!(generated(&doc, 0), ["Head 1"]);
    let bold = |on: bool| {
        doc.tokens().iter().filter(move |t| match t {
            Token::AttrOn(a) => on && *a == wp_core::Attribute::Bold,
            Token::AttrOff(a) => !on && *a == wp_core::Attribute::Bold,
            _ => false,
        })
    };
    assert_eq!((bold(true).count(), bold(false).count()), (2, 2));
}

/// In files of WP a wrapped line has a soft return code and tabs are variable-length codes.
#[test]
fn a_contents_entry_keeps_tabs_and_words_of_wrapped_lines_apart() {
    let mut doc = Document::new();
    doc.insert_def_toc(&DefToc { num_levels: 1, formats: [FOLLOWS; 5], ..DefToc::default() });
    let start = doc.cursor();
    doc.insert_str("I.");
    doc.insert_token(Token::Tab);
    doc.insert_str("JUST");
    doc.insert_token(Token::RawVariable(RawVariableFunction {
        group: 0xD0,
        subgroup: 0x01,
        body: vec![0x00, 0x00, 0x00],
    }));
    doc.insert_str("THE");
    let end = doc.cursor();
    doc.mark_toc_range(1, start, end);
    let mut doc = reload(&doc);
    generate(&mut doc);
    assert_eq!(generated(&doc, 0), ["I.\tJUST THE 1"]);
}

#[test]
fn a_reference_to_a_paragraph_names_all_levels() {
    let mut doc = Document::new();
    doc.insert_cross_ref(&CrossRefKind::ParagraphNumber, "t");
    doc.insert_str("\n");
    doc.insert_outline_define(OutlinePreset::Paragraph, None);
    for level in [1, 2, 2, 3] {
        doc.insert_outline_item(level, false, "");
        if level == 3 {
            doc.insert_cross_ref_target("t");
        }
        doc.insert_str("x\n");
    }
    generate(&mut doc);
    assert!(doc.plain_text().starts_with("1.b.i\n"), "{:?}", doc.plain_text());
}

/// WP keeps deleted text for its Undo between `F1 00` and `F1 01`.
#[test]
fn marks_in_deleted_text_do_not_count() {
    let mut doc = Document::new();
    doc.insert_def_index(FOLLOWS);
    let undo = |b: u8| Token::RawFixed { code: 0xF1, payload: vec![b, 1, 0] };
    doc.insert_token(undo(0));
    doc.insert_index_mark("gone", "");
    doc.insert_token(undo(1));
    doc.insert_index_mark("kept", "");
    generate(&mut doc);
    assert_eq!(generated(&doc, 0), ["kept 1"]);
    assert!(!doc.reveal_codes_string().contains("gone"));
}

#[test]
fn private_codes_of_older_versions_become_native() {
    let old = include_bytes!("../../../tests/fixtures/legacy_reference_codes.wpd");
    let private = |area: &[u8]| area.windows(2).any(|w| w[0] == 0xDB && matches!(w[1], 0x40..=0x72));
    assert!(private(doc_area(old)));
    let mut doc = Document::from_wpd_bytes(old).unwrap();
    let native = codes(&doc);
    assert!(native.iter().all(|&(g, s)| g != 0xDB || !matches!(s, 0x40..=0x72)));
    for code in [
        (0xD4, 0x0A), (0xD4, 0x0B), (0xD4, 0x06), (0xD4, 0x07), (0xD4, 0x08), (0xD4, 0x09), (0xD3, 0x16),
        (0xD3, 0x08), (0xD3, 0x09), (0xD4, 0x34), (0xD4, 0x37), (0xD5, 0x04), (0xD5, 0x05),
    ] {
        assert!(native.contains(&code), "{code:02X?}");
    }
    let links: Vec<_> = doc.hyperlinks().into_iter().map(|(_, _, def, text)| (def.target, def.bookmark, text)).collect();
    assert_eq!(links[0], ("https://example.org/spec".into(), String::new(), "External Spec".into()));
    assert_eq!(links[1], (String::new(), "sec_findings".into(), "Jump to Findings".into()));
    let bytes = doc.to_wpd_bytes();
    assert_eq!(reload(&doc).to_wpd_bytes(), bytes);
    generate(&mut doc);
    assert_eq!(generated(&doc, 0), ["Section Findings 2"]);
    assert_eq!(generated(&doc, 1), ["Pagination 2-4"]);
    assert_eq!(generated(&doc, 2), ["Smith v. Doe, 123 U.S. 456 2-7"]);
}

#[test]
fn links_are_hypertext_and_can_be_removed_and_copied() {
    let mut doc = Document::new();
    let def = HyperlinkDef { target: "http://example.org/a".into(), bookmark: "b".into() };
    doc.insert_hyperlink(&def, "label");
    let mut loaded = reload(&doc);
    let (from, to, found, text) = loaded.hyperlinks().remove(0);
    assert_eq!((&found, text.as_str()), (&def, "label"));

    let copied: Vec<Token> = loaded.tokens().iter_range(from..to + 1).cloned().collect();
    let mut other = Document::new();
    other.insert_index_mark("packet of its own", "");
    other.insert_tokens_from(loaded.wpd_prefix(), &copied);
    let pasted = reload(&other).hyperlinks();
    assert_eq!((&pasted[0].2, pasted[0].3.as_str()), (&def, "label"));

    assert!(loaded.remove_hyperlink_at(from));
    assert_eq!(loaded.plain_text(), "label");
    assert!(codes(&loaded).iter().all(|&(g, s)| g != 0xD4 || !(0x34..=0x37).contains(&s)));
}

#[test]
fn deleting_one_end_of_a_mark_deletes_the_other() {
    let mut doc = Document::new();
    mark(&mut doc, "Head", |d, a, b| d.mark_toc_range(2, a, b));
    let begin = doc.tokens().iter().position(|t| matches!(t, Token::RawVariable(v) if v.group == 0xD4)).unwrap();
    doc.delete_range(begin, begin + 1);
    assert_eq!(doc.plain_text(), "Head");
    assert!(codes(&reload(&doc)).iter().all(|c| c.0 != 0xD4));
}

/// The text of a subdocument takes the place of the link to it, and the other way round.
#[test]
fn subdocuments_expand_and_condense_as_in_wp() {
    let dir = std::env::temp_dir().join(format!("wx_native_refs_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut sub = Document::new();
    sub.insert_str("inner");
    std::fs::write(dir.join("sub.wpd"), sub.to_wpd_bytes()).unwrap();
    let mut doc = Document::new();
    doc.insert_str("A ");
    doc.insert_subdoc_link("sub.wpd");
    let subdoc_codes = |d: &Document| codes(d).into_iter().filter(|c| c.0 == 0xD4).collect::<Vec<_>>();
    assert_eq!(subdoc_codes(&doc), [(0xD4, 0x09)]);
    expand_master_document(&mut doc, &dir).unwrap();
    let mut doc = reload(&doc);
    assert_eq!((doc.plain_text().as_str(), subdoc_codes(&doc)), ("A inner", vec![(0xD4, 0x0E), (0xD4, 0x0F)]));
    condense_master_document(&mut doc, &dir, false).unwrap();
    assert_eq!((doc.plain_text().as_str(), subdoc_codes(&doc)), ("A ", vec![(0xD4, 0x09)]));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn highlighted_text_has_a_background() {
    let mut doc = Document::new();
    doc.insert_str("a");
    doc.insert_token(Token::RawFixed { code: 0xFB, payload: vec![0xFF, 0xFF, 0, 50] });
    doc.insert_str("b");
    doc.insert_token(Token::RawFixed { code: 0xFC, payload: vec![0xFF, 0xFF, 0, 50] });
    doc.insert_str("c");
    let doc = reload(&doc);
    let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    let colors: Vec<_> = layout.pages[0].lines[0].glyphs.iter().map(|g| g.highlight_rgb).collect();
    assert_eq!(colors, [None, Some([255, 255, 128]), None]);
    assert!(doc.reveal_codes_string().ends_with("a[Highlight On]b[Highlight Off]c"));
}

/// Ends without a begin, begins without an end and deleted text that never ends.
#[test]
fn unmatched_codes_are_handled_in_linear_time() {
    let code = |group, subgroup, body: &[u8]| {
        Token::RawVariable(RawVariableFunction { group, subgroup, body: body.to_vec() })
    };
    let mut tokens = Vec::new();
    for _ in 0..30_000 {
        tokens.push(code(0xD4, 0x0A, &[1, 3, 0, 0, 0, 0]));
        tokens.push(code(0xD3, 0x09, &[1, 2, 0, 0, 0, 9, 9, 9, 9]));
        tokens.push(code(0xD5, 0x04, &[3, 0, 0]));
    }
    tokens.extend((0..30_000).map(|_| Token::RawFixed { code: 0xF1, payload: vec![0, 0, 0] }));
    let mut doc = Document::new();
    doc.insert_tokens(&tokens);
    doc.insert_str("end");
    layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    generate(&mut doc);
    let saved = reload(&doc);
    assert!(saved.to_wpd_bytes().len() > 30_000);
}
