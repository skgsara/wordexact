//! Attributes in WP's Styles Editor: one code that stays on, and a second press takes it out (docs/re/42).

use wp_core::{Attribute, Document, Token};

#[test]
fn an_attribute_of_a_style_has_no_off_code() {
    let mut doc = Document::new();
    doc.switch_in_style(Attribute::Italic);
    doc.switch_in_style(Attribute::Bold);
    let attrs = |d: &Document| d.tokens().iter().filter(|t| matches!(t, Token::AttrOn(_) | Token::AttrOff(_))).cloned().collect::<Vec<_>>();
    assert_eq!(attrs(&doc), [Token::AttrOn(Attribute::Italic), Token::AttrOn(Attribute::Bold)]);
    // The first one goes, from a place behind both.
    doc.switch_in_style(Attribute::Italic);
    assert_eq!(attrs(&doc), [Token::AttrOn(Attribute::Bold)]);
    assert!(doc.is_attribute_active(Attribute::Bold));
}
