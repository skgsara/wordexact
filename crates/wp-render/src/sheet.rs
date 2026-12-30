//! Sheets that hold several pages: labels and subdivided pages, as WP 8.1's Page View shows them.

use crate::buffer::PixelBuffer;
use crate::renderer::{PageScreenRect, ScaleRatio, INTER_PAGE_GAP_PX};
use wp_core::layout::{DocumentLayout, PageLayout};
use wp_core::Wpu;

/// Space around labels in WP 8.1's document window.
pub(crate) const LABEL_SHEET: [u8; 4] = [200, 200, 200, 255];

/// Index of the first page of the sheet that `page` is on, if it shares one.
fn sheet_start(page: &PageLayout) -> Option<usize> {
    page.sheet.map(|s| page.page_index.saturating_sub(usize::from(s.index)))
}

/// `true` if `next` continues the sheet of `page`.
pub(crate) fn same_sheet(page: &PageLayout, next: &PageLayout) -> bool {
    sheet_start(page).is_some_and(|s| sheet_start(next) == Some(s))
}

/// Size of the paper that `page` is on.
pub(crate) fn sheet_size_wpu(page: &PageLayout) -> (i32, i32) {
    page.sheet.map_or((page.page_width_wpu, page.page_height_wpu), |s| {
        (s.sheet_width_wpu, s.sheet_height_wpu)
    })
}

/// Pixels from the corner of the paper to `page`.
pub(crate) fn page_offset_px(page: &PageLayout, dpi: u32, scale: ScaleRatio) -> (i32, i32) {
    page.sheet.map_or((0, 0), |s| {
        let px = |wpu| scale.scale_i32(Wpu(wpu).to_pixels(dpi));
        (px(s.x_wpu), px(s.y_wpu))
    })
}

pub(crate) struct SheetColors {
    pub paper: [u8; 4],
    pub border: [u8; 4],
    pub ink: [u8; 4],
    pub gap: [u8; 4],
}

/// Paint the paper under the pages that share a sheet, and the break after it.
pub(crate) fn paint_sheets(
    buf: &mut PixelBuffer,
    layout: &DocumentLayout,
    rects: &[PageScreenRect],
    dpi: u32,
    scale: ScaleRatio,
    colors: &SheetColors,
    clip: [i32; 4],
) {
    let mut painted = None;
    for rect in rects {
        let page = &layout.pages[rect.page_index];
        let (Some(slot), Some(start)) = (page.sheet, sheet_start(page)) else { continue };
        if painted.replace(start) == Some(start) {
            continue;
        }
        let (dx, dy) = page_offset_px(page, dpi, scale);
        let (x, y) = (rect.x - dx, rect.y - dy);
        let px = |wpu| scale.scale_i32(Wpu(wpu).to_pixels(dpi)).max(1);
        let (w, h) = (px(slot.sheet_width_wpu), px(slot.sheet_height_wpu));
        if y > clip[3] || y + h + INTER_PAGE_GAP_PX < clip[1] {
            continue;
        }
        let paper = if slot.labels { LABEL_SHEET } else { colors.paper };
        buf.fill_rect_clipped(x, y, w, h, paper, clip);
        buf.fill_rect_clipped(x - 1, y, 1, h, colors.border, clip);
        buf.fill_rect_clipped(x + w, y, 1, h, colors.border, clip);
        if start == 0 {
            buf.fill_rect_clipped(x - 1, y - 1, w + 2, 1, colors.border, clip);
        }
        let rest = &layout.pages[rect.page_index..];
        if rest.iter().any(|p| !same_sheet(page, p)) {
            buf.fill_rect_clipped(x - 1, y + h, w + 2, 5, colors.ink, clip);
            buf.fill_rect_clipped(x - 1, y + h + 5, w + 2, 3, colors.gap, clip);
            buf.fill_rect_clipped(x - 1, y + h + 8, w + 2, 1, colors.ink, clip);
        } else {
            buf.fill_rect_clipped(x - 1, y + h, w + 2, 1, colors.border, clip);
        }
    }
}
