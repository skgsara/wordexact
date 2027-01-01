//! The icons WP shows in the left margin where a linked spreadsheet begins and ends.

use crate::buffer::PixelBuffer;
use crate::renderer::{PageScreenRect, ScaleRatio};
use wp_core::{Document, DocumentLayout, Token};

pub(crate) const HEIGHT: i32 = 13;

/// Place of an icon in the window, and whether it is that of the end.
pub(crate) type LinkIcon = (i32, i32, bool);

/// The icons of the pages `shown`.
pub(crate) fn places<'a>(
    doc: &Document,
    layout: &DocumentLayout,
    shown: impl Iterator<Item = &'a PageScreenRect>,
    scale: ScaleRatio,
    dpi: u32,
) -> Vec<LinkIcon> {
    // Most documents have none: their prefix knows no such file.
    let named = wp_core::sheet_link::PACKET_LINK_NAME;
    if !doc.wpd_prefix().is_some_and(|p| p.packets.iter().any(|k| k.packet_type == named)) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for rect in shown {
        let page = &layout.pages[rect.page_index];
        let lines = || page.lines.iter();
        let first_of = |lines: &[wp_core::LayoutLine]| lines.iter().map(|l| l.start_token).min();
        let Some(a) = first_of(&page.lines) else { continue };
        // Codes behind the last line of a page belong to it.
        let b = layout.pages.get(rect.page_index + 1).and_then(|p| first_of(&p.lines)).unwrap_or(doc.tokens().len());
        for i in a..b.min(doc.tokens().len()) {
            let Token::RawVariable(f) = &doc.tokens()[i] else { continue };
            let end = f.is_sheet_link_end();
            if !end && f.sheet_link_begin().is_none() {
                continue;
            }
            // The line that holds the code, or the next one for a code between lines.
            let line = lines().filter(|l| l.end_token > i).min_by_key(|l| (l.start_token.max(i), l.y_top_wpu));
            let below = || lines().map(|l| l.y_top_wpu + l.line_height_wpu).max();
            if let Some(top) = line.map(|l| l.y_top_wpu).or_else(below) {
                let y = rect.y + scale.wpu_to_px(top - rect.content_y_offset_wpu, dpi);
                let x = (rect.x + scale.wpu_to_px(page.margin_left_wpu, dpi) - 24).max(rect.x + 2);
                out.push((x, y, end));
            }
        }
    }
    out
}

/// Two sheets side by side with an arrow: down where the link begins, up where it ends.
pub(crate) fn draw(buf: &mut PixelBuffer, icons: &[LinkIcon], clip: [i32; 4]) {
    let (paper, ink, arrow) = ([255, 255, 255, 255], [40, 40, 40, 255], [0, 0, 200, 255]);
    for &(x, y, end) in icons {
        for left in [0, 8] {
            buf.fill_rect_clipped(x + left, y, 7, 8, ink, clip);
            buf.fill_rect_clipped(x + left + 1, y + 1, 5, 6, paper, clip);
            buf.fill_rect_clipped(x + left + 2, y + 3, 3, 1, ink, clip);
        }
        buf.fill_rect_clipped(x + 3, y + 9, 9, 1, [200, 0, 0, 255], clip);
        for row in 0..3 {
            let w = if end { 1 + 2 * row } else { 5 - 2 * row };
            buf.fill_rect_clipped(x + 14 - w / 2, y + 9 + row, w, 1, arrow, clip);
        }
    }
}
