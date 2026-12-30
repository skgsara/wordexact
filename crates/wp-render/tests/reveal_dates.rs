//! Reveal Codes shows an automatic date as one code, as WP 8.1 does.

use wp_core::dates::DateTime;
use wp_core::{Document, IncrementalLayoutCache};
use wp_render::{PageRenderer, RenderConfig};

/// Rows of the Reveal Codes pane for a document with the date `day`.
fn pane(day: &str) -> Vec<u8> {
    let mut doc = Document::new();
    doc.insert_str("Today ");
    doc.insert_date_code(&DateTime::parse(day).unwrap());
    doc.insert_str(" end");
    let cfg = RenderConfig {
        width_px: 850,
        height_px: 400,
        dpi: 100,
        show_reveal_codes: true,
        ..RenderConfig::default()
    };
    let mut view = None;
    PageRenderer::new().render_with_cache_into(
        &doc,
        &cfg,
        &mut IncrementalLayoutCache::new(),
        &mut view,
    );
    let view = view.unwrap();
    view.buffer.as_bytes()[view.split_y_px as usize * 850 * 4..].to_vec()
}

#[test]
fn reveal_codes_leaves_out_the_text_of_an_automatic_date() {
    assert!(pane("2026-03-01").iter().any(|b| *b != 0xFF));
    assert!(pane("2026-03-01") == pane("2026-12-30"), "the text of the date is visible");
}
