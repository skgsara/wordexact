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
    doc.insert_token(Token::RawVariable(RawVariableFunction::new(
        0xD0,
        0x01,
        vec![0x00, 0x00, 0x00],
    )));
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
    let undo = |b: u8| Token::RawFixed {
        code: 0xF1,
        payload: Box::new(vec![b, 1, 0]),
    };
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

/// `aaaa bbbb cccc` with codes around `bbbb`.
fn enclosed(kind: &str) -> Document {
    let mut doc = Document::new();
    doc.insert_str("aaaa ");
    match kind {
        "toc" => mark(&mut doc, "bbbb", |d, a, b| d.mark_toc_range(2, a, b)),
        "list" => mark(&mut doc, "bbbb", |d, a, b| d.mark_list_range("Figures", a, b)),
        "link" => {
            let def = HyperlinkDef { target: "x.wpd".into(), bookmark: String::new() };
            doc.insert_hyperlink(&def, "bbbb");
        }
        "generated" => {
            doc.insert_def_index(FOLLOWS);
            let begin = doc.tokens().iter().position(|t| {
                matches!(t, Token::RawVariable(v) if v.is_gen_txt_begin())
            });
            let mut tokens = doc.tokens().to_vec().split_off(begin.unwrap());
            tokens.retain(|t| matches!(t, Token::RawVariable(_)));
            tokens.splice(1..1, chars("bbbb"));
            doc = Document::new();
            doc.insert_str("aaaa ");
            doc.insert_tokens(&tokens);
        }
        _ => {
            // Tests that run at the same time must not write the same file.
            static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("wx_enclosed_{}_{made}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let mut sub = Document::new();
            sub.insert_str("bbbb");
            std::fs::write(dir.join("sub.wpd"), sub.to_wpd_bytes()).unwrap();
            doc.insert_subdoc_link("sub.wpd");
            expand_master_document(&mut doc, &dir).unwrap();
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
    doc.set_cursor(doc.tokens().len());
    doc.insert_str(" cccc");
    doc
}

/// Text with `<` and `>` for the codes of [`enclosed`].
fn show(tokens: &[Token]) -> String {
    let show = |t: &Token| match t {
        Token::RawVariable(v) => match (v.group, v.subgroup) {
            (0xD4, 0x0A | 0x0C | 0x0E | 0x34) | (0xD3, 0x08) => Some('<'),
            (0xD4, 0x0B | 0x0D | 0x0F | 0x36) | (0xD3, 0x09) => Some('>'),
            _ => None,
        },
        t => t.to_plain_text(),
    };
    tokens.iter().filter_map(show).collect()
}

fn show_doc(doc: &Document) -> String {
    show(&doc.tokens().to_vec()[doc.min_cursor()..])
}

const ENCLOSED: [&str; 5] = ["toc", "list", "link", "generated", "subdocument"];

/// Results of the same keys in live WP 8.1. Where they differ (see `block_edit`), WP itself hangs
/// or leaves an underline on.
#[test]
fn blocks_keep_both_ends_of_marks_links_and_subdocuments() {
    for kind in ENCLOSED {
        let doc = enclosed(kind);
        assert_eq!(show_doc(&doc), "aaaa <bbbb> cccc", "{kind}");
        let at = |c: char, n: usize| {
            let is = |t: &Token| *t == Token::Char(c);
            doc.tokens().iter().enumerate().filter(|(_, t)| is(t)).nth(n).unwrap().0
        };
        let completes = matches!(kind, "toc" | "list" | "generated");
        for (lo, hi, left, copy) in [
            (at('a', 2), at('b', 2), "aa<bb> cccc", if completes { "aa <bb>" } else { "aa bb" }),
            (at('b', 2), at('c', 2), "aaaa <bb>cc", "bb cc"),
            (at('a', 2), at('b', 3) + 1, "aa<> cccc", if completes { "aa <bbbb>" } else { "aa bbbb" }),
            (at('b', 0), at('c', 1), "aaaa <>ccc", "bbbb c"),
            (at('b', 1), at('b', 3), "aaaa <bb> cccc", "bb"),
            (at('a', 3), at('c', 1), "aaaccc", "a <bbbb> c"),
        ] {
            let mut d = doc.clone();
            let clip = d.tokens_range(lo, hi);
            assert_eq!(show(&clip), copy, "{kind} {lo}..{hi}");
            let attrs = |on: bool| {
                let is = |t: &&Token| matches!((t, on), (Token::AttrOn(_), true) | (Token::AttrOff(_), false));
                clip.iter().filter(is).count()
            };
            assert_eq!(attrs(true), attrs(false), "{kind} {lo}..{hi}");
            d.delete_range(lo, hi);
            assert_eq!(show_doc(&d), left, "{kind} {lo}..{hi}");
            assert_eq!(show_doc(&reload(&d)), left, "{kind} {lo}..{hi}");
        }
    }
}

/// Codes that cross the edge of the old generated text, or stand before it, survive generating.
#[test]
fn generating_keeps_the_codes_around_the_old_text() {
    let mut doc = Document::new();
    doc.insert_str("Title\n");
    doc.insert_def_toc(&Default::default());
    doc.insert_str("tail\n");
    let has = |t: &Token, sub| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xD3, sub));
    let find = |doc: &Document, sub| doc.tokens().iter().position(|t| has(t, sub)).unwrap();
    let (begin, end) = (find(&doc, 0x08), find(&doc, 0x09));
    doc.apply_attribute_to_range(wp_core::Attribute::Bold, begin + 5, end + 3);
    let title = doc.min_cursor();
    let link = wp_core::HyperlinkDef { target: "x.wpd".into(), bookmark: String::new() };
    doc.apply_hyperlink_to_range(&link, title, find(&doc, 0x08));
    let count = |doc: &Document, f: &dyn Fn(&Token) -> bool| doc.tokens().iter().filter(|t| f(t)).count();
    wp_core::generate_document(&mut doc, &wp_core::FallbackMetrics, &Default::default());
    for doc in [&doc, &reload(&doc)] {
        assert_eq!(count(doc, &|t| has(t, 0x08)), 1);
        assert_eq!(count(doc, &|t| has(t, 0x09)), 1);
        assert_eq!(doc.hyperlinks().len(), 1);
        for attr in [wp_core::Attribute::Bold, wp_core::Attribute::Underline] {
            assert_eq!(
                count(doc, &|t| *t == Token::AttrOn(attr)),
                count(doc, &|t| *t == Token::AttrOff(attr)),
                "{attr:?}"
            );
        }
        assert_eq!(count(doc, &|t| *t == Token::AttrOn(wp_core::Attribute::Bold)), 1);
        let link_ends = |t: &Token| matches!(t, Token::RawVariable(v) if v.group == 0xD4 && (0x34..=0x37).contains(&v.subgroup));
        assert_eq!(count(doc, &link_ends), 4);
    }
}

/// The style of a link is not confused with a character style in it.
#[test]
fn a_block_over_the_end_of_a_link_with_a_style_in_it() {
    let mut doc = enclosed("link");
    let italic = [Token::AttrOn(wp_core::Attribute::Italic)];
    let pid = doc.create_style("Emph", wp_core::wpd::StyleKind::Character, &italic, &[]);
    let at = |doc: &Document, c: char, n: usize| {
        let is = |t: &Token| *t == Token::Char(c);
        doc.tokens().iter().enumerate().filter(|(_, t)| is(t)).nth(n).unwrap().0
    };
    let b = at(&doc, 'b', 1);
    assert!(doc.apply_style_to_range(pid, b, b + 1));
    for (lo, hi) in [(('b', 3), ('c', 1)), (('a', 2), ('b', 0)), (('b', 2), ('c', 0)), (('a', 1), ('b', 3))] {
        let mut d = doc.clone();
        let (lo, hi) = (at(&d, lo.0, lo.1), at(&d, hi.0, hi.1));
        d.delete_range(lo, hi);
        let text = show_doc(&d);
        assert!(text.contains('<') && text.contains('>'), "{text}");
        let open = d.tokens().iter().fold(0i32, |n, t| match t {
            Token::AttrOn(_) => n + 1,
            Token::AttrOff(_) => n - 1,
            _ => n,
        });
        assert_eq!(open, 0, "{text}");
        assert_eq!(show_doc(&reload(&d)), text);
    }
}

/// A block that holds just one of the codes leaves both, as in live WP 8.1; Backspace and Delete
/// remove both.
#[test]
fn deleting_one_end_of_a_mark_deletes_the_other() {
    for kind in ENCLOSED {
        let doc = enclosed(kind);
        let place = |end: char| (0..).find(|&n| show(&doc.tokens().to_vec()[..n]).ends_with(end)).unwrap();
        let (begin, end) = (place('<') - 1, place('>') - 1);
        let mut d = doc.clone();
        d.delete_range(begin, begin + 1);
        assert_eq!(show_doc(&d), "aaaa <bbbb> cccc", "{kind}");
        for (cursor, backward) in [(begin, false), (begin + 1, true), (end, false), (end + 1, true)] {
            let mut d = doc.clone();
            d.set_cursor(cursor);
            d.begin_undo_capture();
            if backward { d.delete_backward() } else { d.delete_forward() };
            let undo = d.finish_undo_capture(None, None).unwrap();
            assert_eq!(show_doc(&d), "aaaa bbbb cccc", "{kind} {cursor}");
            assert!(!codes(&reload(&d)).iter().any(|c| matches!(c, (0xD3, 0x08 | 0x09) | (0xD4, 0x0A..=0x0F | 0x34..=0x37))));
            d.apply_undo(&undo);
            assert_eq!(show_doc(&d), show_doc(&doc), "{kind} {cursor}");
        }
    }
}

/// Subdocuments in subdocuments: every code finds its own other end.
#[test]
fn nested_subdocuments_stay_paired() {
    let dir = std::env::temp_dir().join(format!("wx_nested_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let save = |name: &str, link: Option<&str>| {
        let mut sub = Document::new();
        sub.insert_str("x ");
        link.into_iter().for_each(|l| sub.insert_subdoc_link(l));
        sub.insert_str(" y");
        std::fs::write(dir.join(name), sub.to_wpd_bytes()).unwrap();
    };
    save("inner.wpd", None);
    save("outer.wpd", Some("inner.wpd"));
    let mut doc = Document::new();
    doc.insert_str("a ");
    doc.insert_subdoc_link("outer.wpd");
    doc.insert_str(" b");
    expand_master_document(&mut doc, &dir).unwrap();
    assert_eq!(show_doc(&doc), "a <x <x  y> y> b");
    let balanced = |d: &Document, what: &str| {
        let mut depth = 0i32;
        for c in show_doc(d).chars() {
            depth += i32::from(c == '<') - i32::from(c == '>');
            assert!(depth >= 0, "{what}");
        }
        assert_eq!(depth, 0, "{what}");
    };
    for lo in doc.min_cursor()..doc.tokens().len() {
        for hi in lo + 1..=doc.tokens().len() {
            let mut d = doc.clone();
            d.delete_range(lo, hi);
            balanced(&d, &format!("{lo}..{hi}"));
        }
        let mut d = doc.clone();
        d.set_cursor(lo);
        d.delete_forward();
        balanced(&d, &format!("Delete at {lo}"));
    }
    condense_master_document(&mut doc, &dir, true).unwrap();
    assert_eq!(show_doc(&doc), "a  b");
    std::fs::remove_dir_all(&dir).unwrap();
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
    doc.insert_token(Token::RawFixed {
        code: 0xFB,
        payload: Box::new(vec![0xFF, 0xFF, 0, 50]),
    });
    doc.insert_str("b");
    doc.insert_token(Token::RawFixed {
        code: 0xFC,
        payload: Box::new(vec![0xFF, 0xFF, 0, 50]),
    });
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
        Token::RawVariable(RawVariableFunction::new(group, subgroup, body.to_vec()))
    };
    let mut tokens = Vec::new();
    for _ in 0..30_000 {
        tokens.push(code(0xD4, 0x0A, &[1, 3, 0, 0, 0, 0]));
        tokens.push(code(0xD3, 0x09, &[1, 2, 0, 0, 0, 9, 9, 9, 9]));
        tokens.push(code(0xD5, 0x04, &[3, 0, 0]));
    }
    tokens.extend((0..30_000).map(|_| Token::RawFixed {
        code: 0xF1,
        payload: Box::new(vec![0, 0, 0]),
    }));
    let mut doc = Document::new();
    doc.insert_tokens(&tokens);
    doc.insert_str("end");
    layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
    generate(&mut doc);
    let saved = reload(&doc);
    assert!(saved.to_wpd_bytes().len() > 30_000);
}
