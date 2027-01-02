//! Drawing of WP 8.1's own graphics boxes and lines.

use wp_core::native_graphics::{BoxSpec, LineSpec, CONTENT_TEXT, STYLE_USER};
use wp_core::{Document, Token};
use wp_render::{PageRenderer, RenderConfig};

/// Left, top, right and bottom of the pixels of the page for which `is` holds, without its edge and shadow.
fn bounds(doc: &Document, is: fn(&[u8]) -> bool) -> [usize; 4] {
    let config = RenderConfig { width_px: 850, height_px: 700, show_margin_guides: false, ..RenderConfig::default() };
    let buf = PageRenderer::new().render(doc, &config);
    let mut b = [usize::MAX, usize::MAX, 0, 0];
    for (i, px) in buf.as_bytes().chunks_exact(4).enumerate() {
        if is(px) {
            let (x, y) = (i % 850, i / 850);
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    b
}

#[test]
fn line_is_drawn_in_its_color_and_size() {
    let mut doc = Document::new();
    doc.insert_graphics_line(&LineSpec::new(false, (Some(2400), Some(2400)), Some(1200), Some(60), [255, 0, 0]));
    let b = bounds(&doc, |p| p[0] > 200 && p[1] < 60);
    assert_eq!((b[2] - b[0] + 1, b[3] - b[1] + 1), (100, 5));
}

#[test]
fn turned_text_is_drawn_upwards() {
    let ink = |turns| {
        let mut doc = Document::new();
        let mut spec = BoxSpec::system(STYLE_USER);
        // These need no font.
        let text: Vec<Token> = "────────".chars().map(Token::Char).collect();
        spec.content = CONTENT_TEXT;
        spec.text_pid = doc.ensure_wpd_prefix_mut().add_subdocument_packet(&text);
        (spec.width, spec.height, spec.text_turns) = ((0, 2400), (0, 2400), turns);
        let code = spec.write(doc.ensure_wpd_prefix_mut());
        doc.insert_token(Token::RawVariable(code));
        let b = bounds(&doc, |p| p[0] < 90 && p[1] < 90 && p[2] < 90);
        (b[2] - b[0], b[3] - b[1])
    };
    let (upright, turned) = (ink(0), ink(1));
    assert!(upright.0 > 4 * upright.1, "{upright:?}");
    assert!(turned.1 > 4 * turned.0, "{turned:?}");
}
