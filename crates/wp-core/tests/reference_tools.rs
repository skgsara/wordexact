//! Tools > Reference, Define Outline and the Styles Editor (docs/re/40-tools-menu.md). The codes
//! expected here are those live WP 8.1 wrote for the same actions.

use wp_core::codes::{Attribute, CrossRefKind, DefList, NoteKind, TocPageFormat, Token};
use wp_core::outline::OutlineStylePacket;
use wp_core::reference_tools::{page_format_from_names, page_format_with_names};
use wp_core::refs::{DefinitionOptions, RefDefinition};
use wp_core::style_contents::EditedStyle;
use wp_core::{generate_document, generate::generate_document_in, Document, FallbackMetrics, LayoutOptions, StyleKind};

const FOLLOWS: TocPageFormat = TocPageFormat::FollowsEntry;

fn generate(doc: &mut Document) {
    generate_document(doc, &FallbackMetrics, &LayoutOptions::default());
}

fn again(doc: &Document) -> Document {
    Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap()
}

/// Four pages with the index mark "Head" on the first three.
fn pages() -> Document {
    let mut doc = Document::new();
    for n in 1..=4 {
        if n < 4 {
            doc.insert_index_mark("Head", "");
        }
        if n > 2 {
            doc.insert_index_mark("Pair", "");
        }
        doc.insert_str("x");
        doc.insert_token(Token::HardPage);
    }
    doc
}

#[test]
fn page_numbers_follow_the_format_of_the_document_or_of_the_definition() {
    let index = RefDefinition::Index { format: FOLLOWS, combine: true };
    let mut doc = Document::new();
    doc.insert_page_number_format("Seite [Pg #]x");
    let rest: Vec<Token> = pages().tokens().iter().cloned().collect();
    let mut with_format = pages();
    with_format.move_cursor_doc_start();
    with_format.insert_page_number_format("Seite [Pg #]x");
    with_format.move_cursor_doc_end();
    with_format.insert_definition_with(&index, &DefinitionOptions::default());
    generate(&mut with_format);
    let text = with_format.plain_text();
    assert!(text.contains("Head Seite 1x-3x"), "{text:?}");
    assert!(text.contains("Pair Seite 3x, Seite 4x"), "{text:?}");
    assert!(!rest.is_empty());

    let own = DefinitionOptions { page_format: Some(page_format_from_names("S. [Pg #]/[Tot Pages #].")), ..Default::default() };
    let mut doc = pages();
    doc.insert_definition_with(&index, &own);
    let mut doc = again(&doc);
    generate(&mut doc);
    let text = doc.plain_text();
    assert!(text.contains("Head S. 1/5.-3/5."), "{text:?}");
    assert_eq!(page_format_with_names(own.page_format.as_deref().unwrap()), "S. [Pg #]/[Tot Pages #].");
}

#[test]
fn a_concordance_marks_whole_words_and_is_listed_as_it_is_written() {
    let dir = std::env::temp_dir().join(format!("wordexact_concordance_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut words = Document::new();
    words.insert_str("Zebra\napple pie\nhorse");
    words.insert_index_mark("Animals", "horse");
    words.insert_str("\ndog \n");
    std::fs::write(dir.join("words.wpd"), words.to_wpd_bytes()).unwrap();

    let mut doc = Document::new();
    doc.insert_str("A zebra-crossing (ZEBRA) zebra\u{2019}s zebras apple  pie then apple\npie, a Horse, dogs, dog.");
    doc.insert_token(Token::HardPage);
    let index = RefDefinition::Index { format: FOLLOWS, combine: true };
    let options = DefinitionOptions { concordance: "words.wpd".into(), ..Default::default() };
    doc.insert_definition_with(&index, &options);
    let mut doc = again(&doc);
    let (_, missing) = generate_document_in(&mut doc, &FallbackMetrics, &LayoutOptions::default(), Some(&dir));
    assert!(missing.is_empty());
    let marks = |d: &Document| {
        d.tokens().iter().filter(|t| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xD4, 0x14))).count()
    };
    assert_eq!(marks(&doc), 5);
    let text = doc.plain_text();
    let list: Vec<&str> = text.lines().skip_while(|l| !l.starts_with("Animals")).collect();
    assert_eq!(list[..5], ["Animals", "horse 1", "apple pie 1", "dog 1", "Zebra 1"], "{text:?}");
    // Again: the old marks go. Without the file they stay, and the report says so.
    generate_document_in(&mut doc, &FallbackMetrics, &LayoutOptions::default(), Some(&dir));
    assert_eq!(marks(&doc), 5);
    std::fs::remove_dir_all(&dir).unwrap();
    let (_, missing) = generate_document_in(&mut doc, &FallbackMetrics, &LayoutOptions::default(), Some(&dir));
    assert_eq!(missing, ["words.wpd"]);
    assert_eq!(marks(&doc), 5);
}

#[test]
fn a_list_is_stored_changed_and_deleted() {
    let mut doc = Document::new();
    let list = |format| RefDefinition::List(DefList { name: "Figs".into(), format });
    let options = DefinitionOptions { captions: Some(0x81), ..Default::default() };
    doc.store_definition(&list(FOLLOWS), &options);
    doc.store_definition(&list(TocPageFormat::FlushRight), &options);
    assert_eq!(doc.named_definitions().len(), 1);
    let stored = &doc.named_definitions()[0];
    assert_eq!((&stored.definition, stored.options.captions), (&list(TocPageFormat::FlushRight), Some(0x81)));
    doc.insert_str("Some text");
    doc.insert_definition_with(&list(FOLLOWS), &options);
    let doc = again(&doc);
    assert_eq!(doc.list_names(), ["Figs"]);
    // WP puts the code in front of the paragraph.
    assert!(doc.plain_text().starts_with("<< List will generate here >>Some text"));
    // Deleted while it is in the text: WP keeps the code and makes its packet one of type 2E.
    let mut doc = doc;
    assert!(doc.delete_definition(&list(FOLLOWS)));
    assert!(!doc.delete_definition(&list(FOLLOWS)), "it is gone");
    let doc = again(&doc);
    assert!(doc.named_definitions().is_empty());
    let codes: Vec<(u8, u8)> = doc.tokens().iter().filter_map(|t| if let Token::RawVariable(v) = t { Some((v.group, v.subgroup)) } else { None }).collect();
    assert!(codes.contains(&(0xD3, 0x16)));
    assert!(doc.wpd_prefix().unwrap().packets.iter().any(|p| p.packet_type == 0x2E));
}

#[test]
fn full_forms_are_renamed_and_listed() {
    let mut doc = Document::new();
    let text: Vec<Token> = "Smith v. Doe".chars().map(Token::Char).collect();
    doc.insert_toa_full("Cases", "Smith", &text);
    let at = doc.full_forms()[0].at;
    assert!(doc.rename_full_form(at, "Smit", "Laws"));
    let mut doc = again(&doc);
    let form = &doc.full_forms()[0];
    assert_eq!((&form.short_form[..], &form.section[..]), ("Smit", "Laws"));
    assert_eq!(doc.section_names(), ["Laws"]);
    let (_, _, part) = doc.part_document(at, false).unwrap();
    assert_eq!(part.plain_text(), "Smith v. Doe");
    let at = doc.full_forms()[0].at;
    assert!(doc.set_part_text(at, "Smith v. Roe"));
    assert_eq!(doc.part_text(at).unwrap().1, "Smith v. Roe");
}

fn mine(with_styles: bool) -> OutlineStylePacket {
    let levels = ["I-", "I.a*", "i.", "(1)", "(a)", "(i)", "1)", "a)"].map(String::from);
    OutlineStylePacket::custom("Mine", "My outline", &levels, with_styles)
}

#[test]
fn items_of_an_outline_with_styles_go_on_with_enter_and_tab() {
    let mut doc = Document::new();
    let pid = doc.store_outline_definition(&mine(true), None);
    doc.begin_outline(pid, true);
    doc.insert_outline_item(1, false, "");
    doc.insert_str("one");
    doc.press_enter_key();
    assert_eq!(doc.outline_item_level(), Some(1));
    doc.insert_str("two");
    doc.press_enter_key();
    assert!(doc.demote_outline_at_cursor());
    assert_eq!(doc.outline_item_level(), Some(2));
    doc.insert_str("below");
    doc.press_enter_key();
    // Enter in an empty item leaves an empty line in front of it.
    doc.press_enter_key();
    doc.insert_str("last");
    assert_eq!(doc.plain_text(), "I-one\nII-two\nII.a*below\n\nII.b*last");
    let mut doc = again(&doc);
    let (pid, def) = doc.outline_definitions().remove(0);
    assert_eq!((&def.name[..], &def.description[..], def.uses_level_styles()), ("Mine", "My outline", true));
    // A changed definition writes the numbers again.
    let levels = std::array::from_fn(|i| if i == 0 { "(A)".to_string() } else { def.templates[i].clone() });
    doc.store_outline_definition(&OutlineStylePacket::custom("Mine", "", &levels, true), Some(pid));
    assert!(doc.plain_text().starts_with("(A)one\n(B)two\n"), "{:?}", doc.plain_text());
    // Live WP 8.1: its items go on in WP's Paragraph, the code goes and the packet stays as type 2E.
    doc.delete_outline_definition(pid);
    assert_eq!(doc.plain_text(), "1.one\n2.two\na.below\n\nb.last");
    assert!(!doc.tokens().iter().any(|t| matches!(t, Token::RawVariable(v) if v.outline_define().is_some())));
    assert!(doc.outline_definitions().is_empty());
}

#[test]
fn numbers_only_has_no_style_and_restart_needs_an_item_before() {
    let mut doc = Document::new();
    let pid = doc.store_outline_definition(&mine(false), None);
    let resets = |d: &Document| d.tokens().iter().filter(|t| matches!(t, Token::RawVariable(v) if v.para_number_set().is_some())).count();
    doc.begin_outline(pid, true);
    assert_eq!(resets(&doc), 0);
    doc.insert_outline_item(1, false, "");
    doc.insert_str("one");
    doc.press_enter_key();
    assert_eq!(doc.outline_item_level(), None);
    doc.begin_outline(pid, true);
    assert_eq!(resets(&doc), 1);
    doc.insert_outline_item(1, false, "");
    assert_eq!(doc.plain_text(), "I-one\nI-");
}

#[test]
fn a_reference_to_a_box_repeats_the_number_of_its_caption() {
    use wp_core::{GraphicsBoxDef, GraphicsBoxKind};
    let mut doc = Document::new();
    let text: Vec<Token> = "Box".chars().map(Token::Char).collect();
    let def = GraphicsBoxDef { kind: GraphicsBoxKind::TextBox, ..GraphicsBoxDef::default() };
    doc.insert_text_box(&text, def, None);
    doc.insert_cross_ref_target("t");
    doc.insert_str(" see ");
    doc.insert_cross_ref(&CrossRefKind::Box(String::new()), "t");
    generate(&mut doc);
    let bold = doc.tokens().iter().filter(|t| **t == Token::AttrOn(Attribute::Bold)).count();
    let text = doc.plain_text();
    assert!(text.trim_end().ends_with('1') && !text.contains('?'), "{text:?}");
    assert!(bold <= 1);
}

#[test]
fn the_contents_of_styles_are_edited_as_documents() {
    // A paragraph style with text in two paragraphs: the line ends stay.
    let mut doc = Document::new();
    let pid = doc.create_style("Mine", StyleKind::Paragraph, &[Token::AttrOn(Attribute::Bold)], &[]);
    doc.insert_str("one\ntwo\nthree");
    doc.apply_style_to_range(pid, 0, doc.tokens().len());
    let mut part = doc.style_document(EditedStyle::Style(pid)).unwrap();
    part.insert_token(Token::AttrOn(Attribute::Italic));
    assert!(doc.set_style_document(EditedStyle::Style(pid), &part));
    assert_eq!(doc.plain_text(), "one\ntwo\nthree");
    let count = |d: &Document, t: Token| d.tokens().iter().filter(|x| **x == t).count();
    for token in [Token::AttrOn(Attribute::Italic), Token::AttrOff(Attribute::Italic), Token::AttrOff(Attribute::Bold)] {
        assert_eq!(count(&doc, token), 3);
    }
    // The document style.
    let mut doc = Document::new();
    doc.insert_str("text");
    let codes = [Token::MarginLeft(wp_core::Wpu(2400))];
    assert!(doc.set_style_contents(EditedStyle::Document, &codes));
    assert_eq!(again(&doc).style_contents(EditedStyle::Document).unwrap(), codes);
    assert_eq!(doc.plain_text(), "text");
}

#[test]
fn the_number_style_of_notes_changes_old_and_new_notes() {
    let mut doc = Document::new();
    let body: Vec<Token> = "Note".chars().map(Token::Char).collect();
    doc.insert_str("a");
    doc.insert_footnote(&body);
    for in_note in [false, true] {
        let style = EditedStyle::NoteNumber { kind: NoteKind::Footnote, in_note };
        let mut part = doc.style_document(style).unwrap();
        part.move_cursor_doc_end();
        part.insert_str(if in_note { "]" } else { ")" });
        assert!(doc.set_style_document(style, &part));
        // Without the number it is refused.
        assert!(!doc.set_style_contents(style, &[Token::Char('x')]));
    }
    doc.insert_str("b");
    doc.insert_footnote(&body);
    let doc = again(&doc);
    assert_eq!(doc.plain_text(), "a1)b2)");
    let notes: Vec<String> = doc.list_notes(None).into_iter().map(|n| n.3).collect();
    assert_eq!(notes, ["1 ]Note", "2 ]Note"]);
}

/// The last level of contents that wraps: a hanging line, and the number behind the text in every
/// format, as live WP 8.1 writes it. Without numbers the two codes around them stay.
#[test]
fn the_last_level_of_contents_can_wrap() {
    use wp_core::codes::DefToc;
    let made = |format: TocPageFormat, wrap_last_level: bool| {
        let mut doc = Document::new();
        doc.insert_str("Head");
        let at = doc.min_cursor();
        doc.mark_toc_range(1, at, doc.tokens().len());
        doc.move_cursor_doc_end();
        doc.insert_token(Token::HardPage);
        doc.insert_definition_with(&RefDefinition::Toc(DefToc { num_levels: 1, formats: [format; 5], wrap_last_level }), &DefinitionOptions::default());
        generate(&mut doc);
        let codes: Vec<u8> = doc.tokens().iter().filter_map(|t| match t {
            Token::RawVariable(v) if v.group == 0xE0 => Some(v.subgroup),
            Token::RawSingleByte(b) => Some(*b),
            _ => None,
        }).collect();
        (doc.plain_text().lines().last().unwrap().to_string(), codes)
    };
    use TocPageFormat as F;
    for format in [F::FlushRight, F::FlushRightDotLeader, F::FollowsEntryParens] {
        assert_eq!(made(format, true), ("Head (1)".into(), vec![0x30, 0, 0, 0x30, 0x8A, 0x8B]), "{format:?}");
    }
    assert_eq!(made(F::FollowsEntry, true).0, "Head 1");
    assert_eq!(made(F::None, true), ("Head".into(), vec![0x30, 0, 0, 0x30, 0x8A, 0x8B]));
    assert_eq!(made(F::None, false), ("Head".into(), vec![0x30, 0, 0x8A, 0x8B]));
}

/// Build Hypertext Links: the numbers of an index lead to bookmarks WP names with a 1 and a number. The bytes are those
/// of live WP 8.1, which also takes links and bookmarks away when it generates without the option.
#[test]
fn generated_page_numbers_can_be_links() {
    use wp_core::generate::{generate_document_as, GenerateOptions};
    let run = |doc: &mut Document, links| {
        let how = GenerateOptions { links, ..Default::default() };
        generate_document_as(doc, &FallbackMetrics, &LayoutOptions::default(), None, how);
    };
    let mut doc = pages();
    doc.move_cursor_doc_start();
    doc.insert_definition_with(&RefDefinition::Index { format: FOLLOWS, combine: true }, &DefinitionOptions::default());
    run(&mut doc, true);
    for doc in [&doc, &again(&doc)] {
        let links: Vec<String> = doc.hyperlinks().into_iter().map(|l| l.3).collect();
        assert_eq!(links, ["1", "3", "3", "4"], "1-3 is two links");
        for (.., def, _) in doc.hyperlinks() {
            assert!(doc.find_bookmark(&def.bookmark).is_some());
        }
        assert_eq!(doc.hyperlinks()[0].2.bookmark, "_Page1");
        let packets: Vec<&[u8]> = doc.wpd_prefix().unwrap().packets.iter().filter(|p| p.packet_type == 0x09).map(|p| &p.data[..]).collect();
        assert_eq!(packets[0], [0, 0, 0x0C, 0, 1, 0, 1, 0, 0, 0]);
        assert_eq!(packets.len(), 4);
    }
    let text = doc.plain_text();
    let mut doc = again(&doc);
    run(&mut doc, false);
    assert_eq!((doc.hyperlinks().len(), doc.bookmarks().len(), doc.plain_text()), (0, 0, text));
}

/// The text of subdocuments counts for Generate. Live WP 8.1 leaves them expanded with Save Subdocuments and makes them
/// links again without it, and the files stay as they are.
#[test]
fn subdocuments_are_read_to_generate() {
    use wp_core::generate::{generate_document_as, GenerateOptions};
    let dir = std::env::temp_dir().join(format!("wordexact-generate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut sub = Document::new();
    sub.insert_index_mark("Inside", "");
    sub.insert_str("text");
    std::fs::write(dir.join("sub.wpd"), sub.to_wpd_bytes()).unwrap();
    for save_subdocuments in [true, false] {
        let mut doc = Document::new();
        doc.insert_definition_with(&RefDefinition::Index { format: FOLLOWS, combine: true }, &DefinitionOptions::default());
        doc.insert_token(Token::HardPage);
        doc.insert_subdoc_link("sub.wpd");
        let how = GenerateOptions { save_subdocuments, links: false };
        let (_, missing) = generate_document_as(&mut doc, &FallbackMetrics, &LayoutOptions::default(), Some(&dir), how);
        assert!(missing.is_empty());
        assert!(doc.plain_text().contains("Inside 2"), "{}", doc.plain_text());
        let [links, expanded] = wp_core::generate::subdocument_paths(&doc);
        assert_eq!((links.len(), expanded.len()), if save_subdocuments { (0, 1) } else { (1, 0) });
    }
    assert_eq!(std::fs::read(dir.join("sub.wpd")).unwrap(), sub.to_wpd_bytes());
    std::fs::remove_dir_all(&dir).unwrap();
}
