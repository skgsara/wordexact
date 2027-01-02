//! Every character of an Overstrike code is to be seen: a later one does not take the earlier ones away.

use wp_core::Document;
use wp_render::{PageRenderer, RenderConfig};

fn ink(chars: &str) -> usize {
    let mut doc = Document::new();
    doc.insert_overstrike(chars);
    let config = RenderConfig { width_px: 850, height_px: 400, show_margin_guides: false, ..RenderConfig::default() };
    let view = PageRenderer::new().render(&doc, &config);
    view.as_bytes().chunks_exact(4).filter(|p| p[..3] == [0u8; 3][..]).count()
}

#[test]
fn characters_over_each_other_all_stay() {
    let (o, slash) = (ink("o"), ink("/"));
    let both = ink("o/");
    assert!(both > o && both > slash && both + 8 > o + slash, "{o} {slash} {both}");
}

/// Live WP 8.1 shows the text of a page of the Web in the color of Format > Text/Background Colors.
#[test]
fn text_of_a_web_page_has_the_color_of_the_page() {
    let mut doc = Document::new();
    doc.insert_str("Text");
    let config = RenderConfig { width_px: 400, height_px: 200, view_mode: wp_render::ViewMode::WebPage, web_ink: [120, 0, 0], ..RenderConfig::default() };
    let view = PageRenderer::new().render(&doc, &config);
    let count = |c: [u8; 3]| view.as_bytes().chunks_exact(4).filter(|p| p[..3] == c[..]).count();
    assert!(count([120, 0, 0]) > 50 && count([0; 3]) < 30, "{} {}", count([120, 0, 0]), count([0; 3]));
}
