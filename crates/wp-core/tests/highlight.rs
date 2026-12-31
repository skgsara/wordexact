//! Tools > Highlight: codes as saved by live WP 8.1 (docs/re/26-native-refs.md).

use wp_core::{execute_macro, Document, HeadlessMacroHost, Token, DEFAULT_HIGHLIGHT, DEFAULT_MAX_MACRO_STEPS};

fn text(doc: &Document) -> String {
    let codes = doc.reveal_codes_string();
    let body = codes.split_once("InitialStyle]").map_or(codes.as_str(), |x| x.1);
    body.replace("[Highlight On]", "<").replace("[Highlight Off]", ">")
}

fn at(doc: &Document, c: char) -> usize {
    doc.tokens().iter().position(|t| *t == Token::Char(c)).unwrap()
}

#[test]
fn highlight_is_one_pair_over_several_lines_and_can_be_split() {
    let mut doc = Document::new();
    doc.insert_str("ab\ncdef");
    doc.set_highlight(at(&doc, 'b'), at(&doc, 'f'), Some(DEFAULT_HIGHLIGHT));
    assert_eq!(text(&doc), "a<b[HRt]cde>f");
    let on = Token::RawFixed { code: 0xFB, payload: vec![255, 255, 0, 100].into() };
    assert!(doc.tokens().iter().any(|t| *t == on));

    // Another color in the middle, and none at all.
    doc.set_highlight(at(&doc, 'c'), at(&doc, 'd'), Some(([0, 255, 0], 50)));
    assert_eq!(text(&doc), "a<b[HRt]><c><de>f");
    doc.set_highlight(at(&doc, 'd'), at(&doc, 'e'), None);
    assert_eq!(text(&doc), "a<b[HRt]><c>d<e>f");

    let all = doc.highlight_at(at(&doc, 'c')).unwrap();
    doc.set_highlight(all.start, all.end, None);
    assert_eq!(text(&doc), "a<b[HRt]>cd<e>f");
    // Deleting one of the codes deletes both.
    doc.set_cursor(at(&doc, 'e'));
    doc.delete_backward();
    assert_eq!(text(&doc), "a<b[HRt]>cdef");
    // A deletion or copy that holds one of the codes leaves whole pairs.
    let copy = doc.tokens_range(at(&doc, 'a'), at(&doc, 'b') + 1);
    assert_eq!(copy.len(), 4, "{copy:?}");
    doc.delete_range(at(&doc, 'a'), at(&doc, 'b') + 1);
    assert_eq!(text(&doc), "<[HRt]>cdef");
}

#[test]
fn macros_highlight_with_the_commands_wp_records() {
    let source = "Type (\"one two\")\nPosDocTop ()\nSelectCharNext ()\nSelectCharNext ()\n\
                  HighlightColor (Red: 0; Green: 255; Blue: 255; Shade: 40)\nHighlightToggle ()\n";
    let mut doc = Document::new();
    execute_macro(source, &mut HeadlessMacroHost::new(&mut doc), DEFAULT_MAX_MACRO_STEPS).unwrap();
    let on = Token::RawFixed { code: 0xFB, payload: vec![0, 255, 255, 40].into() };
    assert!(doc.tokens().iter().any(|t| *t == on), "{}", text(&doc));
}
