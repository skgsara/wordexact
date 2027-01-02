//! The icons WP shows in the left margin: where a linked spreadsheet begins and ends, where tabs are set, and for
//! a subdocument. The pictures are wordexact's own; place and size are WP's (note 29, section 9.18).

use crate::buffer::PixelBuffer;
use crate::renderer::{PageScreenRect, ScaleRatio};
use wp_core::{Document, DocumentLayout, Token};

pub(crate) const HEIGHT: i32 = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    LinkBegin,
    LinkEnd,
    Tabs,
    Subdocument,
}

/// Place of an icon in the window.
pub(crate) type LinkIcon = (i32, i32, Kind);

/// First row of an icon `height` pixels high, in the middle of its line. `line`: top and height in WPU.
pub(crate) fn row(rect: &PageScreenRect, line: (i32, i32), height: i32, scale: ScaleRatio, dpi: u32) -> i32 {
    let top = rect.y + scale.wpu_to_px(line.0 - rect.content_y_offset_wpu, dpi);
    top + (scale.wpu_to_px(line.1, dpi) - height).max(0) / 2
}

/// Whether the text of a packet has a Tab Set code.
fn sets_tabs(data: &[u8]) -> bool {
    let size = |at: usize| data.get(at..at + 2).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])));
    data.windows(2).enumerate().filter(|(_, w)| *w == [0xD3, 0x04]).any(|(i, _)| {
        // The code ends with its size and group again.
        size(i + 2).is_some_and(|n| n > 8 && data.get(i + n - 1) == Some(&0xD3) && size(i + n - 3) == Some(n))
    })
}

/// The icons of the pages `shown`. `links`: those of linked spreadsheets too.
pub(crate) fn places<'a>(
    doc: &Document,
    layout: &DocumentLayout,
    shown: impl Iterator<Item = &'a PageScreenRect>,
    links: bool,
    scale: ScaleRatio,
    dpi: u32,
) -> Vec<LinkIcon> {
    let mut out: Vec<LinkIcon> = Vec::new();
    for rect in shown {
        let page = &layout.pages[rect.page_index];
        let lines = || page.lines.iter();
        let first_of = |lines: &[wp_core::LayoutLine]| lines.iter().map(|l| l.start_token).min();
        // The notes at the foot that set tabs, most often with the style for notes.
        for l in page.footnote_lines.iter().chain(&page.endnote_lines) {
            let packet = || doc.wpd_prefix()?.packet_by_id(l.first_of_part()?);
            if packet().is_some_and(|p| sets_tabs(&p.data)) {
                out.push((rect.x + 3, row(rect, (l.y_top_wpu, l.line_height_wpu), 13, scale, dpi), Kind::Tabs));
            }
        }
        let Some(a) = first_of(&page.lines) else { continue };
        // So do the codes before the first line of the document.
        let a = if rect.page_index == 0 { 0 } else { a };
        // Codes behind the last line of a page belong to it.
        let b = layout.pages.get(rect.page_index + 1).and_then(|p| first_of(&p.lines)).unwrap_or(doc.tokens().len());
        for i in a..b.min(doc.tokens().len()) {
            let Token::RawVariable(f) = &doc.tokens()[i] else { continue };
            let kind = match (f.group, f.subgroup) {
                (0xD3, 0x04) => Kind::Tabs,
                (0xD4, 0x09) => Kind::Subdocument,
                _ if links && f.is_sheet_link_end() => Kind::LinkEnd,
                _ if links && f.sheet_link_begin().is_some() => Kind::LinkBegin,
                _ => continue,
            };
            // The line that holds the code, or the next one for a code between lines.
            let line = lines().filter(|l| l.end_token > i).min_by_key(|l| (l.start_token.max(i), l.y_top_wpu));
            let below = || lines().map(|l| l.y_top_wpu + l.line_height_wpu).max();
            let is_link = matches!(kind, Kind::LinkBegin | Kind::LinkEnd);
            let place = line.map(|l| (l.y_top_wpu, l.line_height_wpu)).or_else(|| below().filter(|_| is_link).map(|y| (y, 0)));
            let Some(line) = place else { continue };
            let icon = if is_link {
                let x = (rect.x + scale.wpu_to_px(page.margin_left_wpu, dpi) - 24).max(rect.x + 2);
                (x, row(rect, (line.0, 0), 13, scale, dpi), kind)
            } else {
                (rect.x + 3, row(rect, line, if kind == Kind::Tabs { 13 } else { 14 }, scale, dpi), kind)
            };
            // One line shows one of them, and the icon of a comment before all others.
            if is_link || !out.iter().any(|o| o.0 == icon.0 && o.1.abs_diff(icon.1) < 4) && !page.comments.iter().any(|c| c.y_top_wpu == line.0) {
                out.push(icon);
            }
        }
    }
    out
}

/// A link: two sheets side by side with an arrow, down where it begins, up where it ends. Tabs: an arrow to a
/// stop. A subdocument: a sheet with a small one on it.
pub(crate) fn draw(buf: &mut PixelBuffer, icons: &[LinkIcon], clip: [i32; 4]) {
    let (paper, ink, blue) = ([255, 255, 255, 255], [40, 40, 40, 255], [0, 0, 200, 255]);
    for &(x, y, kind) in icons {
        let mut bar = |dx: i32, dy: i32, w: i32, h: i32, rgba: [u8; 4]| buf.fill_rect_clipped(x + dx, y + dy, w, h, rgba, clip);
        match kind {
            Kind::LinkBegin | Kind::LinkEnd => {
                for left in [0, 8] {
                    bar(left, 0, 7, 8, ink);
                    bar(left + 1, 1, 5, 6, paper);
                    bar(left + 2, 3, 3, 1, ink);
                }
                bar(3, 9, 9, 1, [200, 0, 0, 255]);
                for row in 0..3 {
                    let w = if kind == Kind::LinkEnd { 1 + 2 * row } else { 5 - 2 * row };
                    bar(14 - w / 2, 9 + row, w, 1, blue);
                }
            }
            Kind::Tabs => {
                let arrow = [140, 140, 140, 255];
                bar(0, 6, 14, 1, arrow);
                for step in 1..4 {
                    bar(13 - step, 6 - step, 1, 2 * step + 1, arrow);
                }
                bar(15, 1, 2, 11, blue);
                bar(18, 3, 3, 1, blue);
                bar(18, 6, 3, 1, blue);
                bar(18, 9, 3, 1, blue);
            }
            Kind::Subdocument => {
                bar(0, 2, 10, 12, ink);
                bar(1, 3, 8, 10, paper);
                for row in [5, 7, 9] {
                    bar(2, row, 4, 1, blue);
                }
                bar(8, 0, 8, 7, blue);
                bar(9, 1, 6, 5, paper);
                bar(10, 3, 4, 1, blue);
            }
        }
    }
}

/// The icon of a comment: 19 by 12 pixels.
pub(crate) fn draw_comment(buf: &mut PixelBuffer, (x, y): (i32, i32), is_one_of_more: bool, clip: [i32; 4]) {
    let (paper, ink, blue) = ([255, 255, 255, 255], [0, 0, 0, 255], [0, 0, 200, 255]);
    let mut bar = |dx: i32, dy: i32, w: i32, h: i32, rgba: [u8; 4]| buf.fill_rect_clipped(x + dx, y + dy, w, h, rgba, clip);
    let mut bubble = |dx: i32, dy: i32| {
        bar(dx, dy, 17, 9, ink);
        bar(dx + 1, dy + 1, 15, 7, paper);
    };
    if is_one_of_more {
        bubble(4, 0);
    }
    bubble(0, 1);
    for step in 0..3 {
        bar(4, 9 + step, 5 - step, 1, ink);
        bar(5, 9 + step, 3 - step, 1, paper);
    }
    bar(3, 4, 11, 1, blue);
    bar(3, 6, 8, 1, blue);
}
