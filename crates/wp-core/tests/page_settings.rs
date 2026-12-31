//! Margin and paper size codes before the text decide the page; deleting them takes effect at once.

use wp_core::{Document, Token, UndoLog, Wpu};

fn reopened(d: &Document) -> Document {
    Document::from_wpd_bytes(&d.to_wpd_bytes()).unwrap()
}

#[test]
fn deleting_a_margin_or_paper_code_changes_the_page() {
    let mut d = Document::new();
    d.insert_margin(Token::MarginTop(Wpu(3000)));
    d.insert_paper_size(Wpu(13_200), Wpu(10_200));
    d.insert_str("text");
    let mut d = reopened(&d);
    assert_eq!((d.page().margin_top, d.page().width), (Wpu(3000), Wpu(13_200)));

    let mut log = UndoLog::new(10, 1 << 20);
    d.set_cursor(d.min_cursor());
    d.begin_undo_capture();
    d.delete_forward();
    log.push(d.finish_undo_capture(None, None).unwrap());
    assert_eq!((d.page().margin_top, d.page().width), (Wpu(1200), Wpu(13_200)));
    d.begin_undo_capture();
    d.delete_forward();
    log.push(d.finish_undo_capture(None, None).unwrap());
    assert_eq!(*d.page(), *Document::new().page());
    assert_eq!(*d.page(), *reopened(&d).page());

    let mut sel = None;
    log.undo(&mut d, &mut sel);
    log.undo(&mut d, &mut sel);
    assert_eq!((d.page().margin_top, d.page().width), (Wpu(3000), Wpu(13_200)));
    log.redo(&mut d, &mut sel);
    assert_eq!(d.page().margin_top, Wpu(1200));
}

#[test]
fn text_typed_before_the_codes_keeps_the_default_page() {
    let mut d = Document::new();
    d.insert_margin(Token::MarginLeft(Wpu(2400)));
    d.insert_str("text");
    d.set_cursor(0);
    d.insert_str("ab");
    assert_eq!(d.page().margin_left, Wpu(1200));
    assert_eq!(*d.page(), *reopened(&d).page());
}

#[test]
fn a_new_margin_replaces_the_code_beside_it() {
    let mut d = Document::new();
    d.insert_margin(Token::MarginLeft(Wpu(2400)));
    d.insert_margin(Token::MarginTop(Wpu(2400)));
    d.insert_str("text");
    d.set_cursor(0);
    d.insert_margin(Token::MarginLeft(Wpu(1800)));
    assert_eq!(d.page().margin_left, Wpu(1800));
    assert_eq!(d.page().margin_top, Wpu(2400));
    assert_eq!(d.tokens().iter().filter(|t| matches!(t, Token::MarginLeft(_))).count(), 1);
}
