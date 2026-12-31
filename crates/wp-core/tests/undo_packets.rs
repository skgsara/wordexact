//! Undo takes back every packet an edit added, also when the edit changed older packets as well.

use wp_core::codes::{BoxAnchor, GraphicsBoxDef};
use wp_core::{Document, Token};

#[test]
fn undoing_a_box_leaves_no_packet_behind() {
    let text = [Token::Char('c')];
    let mut doc = Document::new();
    doc.insert_text_box(&text, GraphicsBoxDef::default(), Some(&text));
    doc.insert_str("word");
    let before = doc.wpd_prefix().unwrap().packets.clone();
    let bytes = doc.to_wpd_bytes();

    doc.begin_undo_capture();
    let def = GraphicsBoxDef { anchor: BoxAnchor::Character, ..Default::default() };
    doc.insert_text_box(&text, def, None);
    let entry = doc.finish_undo_capture(None, None).unwrap();
    let with_box = doc.to_wpd_bytes();

    doc.apply_undo(&entry);
    assert_eq!(doc.wpd_prefix().unwrap().packets, before);
    assert_eq!(doc.to_wpd_bytes(), bytes);
    doc.apply_redo(&entry);
    assert_eq!(doc.to_wpd_bytes(), with_box);
}
