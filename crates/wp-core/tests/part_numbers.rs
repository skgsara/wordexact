//! Secondary page, chapter and volume numbers, and how WP 8.1 shows them on a page.

use wp_core::*;
use PartNumber::{Chapter, SecondaryPage, Volume};
use PartNumberOp::{Decrease, Increase, Method, Set};

fn show(doc: &mut Document, label: &str) {
    for token in text_with_numbers(&format!("{label} [Pg #]/[SPg #]/[Chp #]/[Vol #]/[Tot Pages #]\n")) {
        doc.insert_token(token);
    }
}

/// The document that was checked in WP 8.1, with the numbers it shows.
fn example() -> Document {
    let mut doc = Document::new();
    doc.insert_page_number_format("p[Pg #] s[SPg #] c[Chp #] v[Vol #] t[Tot Pages #]");
    doc.insert_page_number_position(PageNumberPosition::TopCenter);
    show(&mut doc, "start");
    doc.insert_part_number_code(Some(Chapter), Increase);
    doc.insert_part_number_code(Some(SecondaryPage), Increase);
    doc.insert_part_number_code(None, Set(20));
    show(&mut doc, "later");
    doc.insert_token(Token::HardPage);
    show(&mut doc, "two");
    doc.insert_token(Token::HardPage);
    doc.insert_part_number_code(None, Set(1));
    doc.insert_part_number_code(Some(Volume), Set(4));
    show(&mut doc, "three");
    doc
}

fn page_texts(doc: &Document) -> Vec<Vec<String>> {
    let layout = layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default());
    let text = |l: &LayoutLine| l.glyphs.iter().map(|g| g.ch).collect::<String>();
    layout
        .pages
        .iter()
        .map(|p| p.page_number_line.iter().chain(&p.lines).map(text).filter(|t| !t.is_empty()).collect())
        .collect()
}

#[test]
fn text_shows_the_numbers_at_its_place_and_the_page_number_those_at_the_end_of_the_page() {
    let expected = [
        vec!["p20 s2 c2 v1 t1", "start 1/1/1/1/1", "later 20/2/2/1/1"],
        vec!["p21 s3 c2 v1 t1", "two 21/3/2/1/1"],
        vec!["p1 s4 c2 v4 t1", "three 1/4/2/4/1"],
    ];
    let doc = example();
    assert_eq!(page_texts(&doc), expected);
    let reopened = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
    assert_eq!(page_texts(&reopened), expected);
}

#[test]
fn codes_are_those_of_wp() {
    let code = |part, op| {
        let c = RawVariableFunction::part_number_code(part, op);
        assert_eq!(c.part_number_op(), Some((part, op)));
        (c.group, c.subgroup, c.body.clone())
    };
    assert_eq!(code(Some(Chapter), Set(3)), (0xD8, 4, vec![0, 4, 0, 1, 0, 3, 0]));
    assert_eq!(code(Some(Volume), Increase), (0xDB, 5, vec![0, 1, 0, 0]));
    assert_eq!(code(None, Decrease), (0xDC, 2, vec![0, 1, 0, 0]));
    assert_eq!(
        code(Some(SecondaryPage), Method(PageNumberMethod::LowerAlpha)),
        (0xD9, 3, vec![0, 2, 0, 0, 1])
    );
}

#[test]
fn references_and_macros_use_chapter_and_volume_numbers() {
    let source = "ChapterNumber (Chapter: 4)\nChapterNumberMethod (Method: UpperRoman!)\n\
         ChapterNumberIncrement ()\nVolumeNumber (Volume: 3)\nVolumeNumberDecrement ()\n\
         ChapterNumberDisplay ()\n";
    let mut doc = Document::new();
    execute_macro(source, &mut HeadlessMacroHost::new(&mut doc), DEFAULT_MAX_MACRO_STEPS).unwrap();
    assert_eq!(page_texts(&doc), [["V"]]);
    doc.insert_cross_ref_target("here");
    let index = collect_layout_index(&doc, &FallbackMetrics, &LayoutOptions::default());
    assert_eq!(index.targets["here"].part_numbers, ["1", "V", "2"]);
}
