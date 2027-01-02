//! Sheets that hold several pages: labels and subdivided pages, as WP 8.1's Page View shows them.

use crate::buffer::PixelBuffer;
use crate::renderer::{PageScreenRect, ScaleRatio, INTER_PAGE_GAP_PX};
use wp_core::layout::{DocumentLayout, PageLayout};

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
        let px = |wpu| scale.wpu_to_px(wpu, dpi);
        (px(s.x_wpu), px(s.y_wpu))
    })
}

/// Space between the pages of Page View, and how far the shadow of a page reaches to the right and below.
const PAGE_GAP_WPU: i32 = 108;
pub(crate) const SHADOW_WPU: i32 = 60;

/// The space between two pages in whole pixels, rounded up.
pub(crate) fn page_gap_px(dpi: u32, scale: ScaleRatio) -> i32 {
    scale.wpu_to_px(PAGE_GAP_WPU, dpi) + 1
}

/// First pixel row of every page in Page View. The pages and the space between them add up before they are
/// rounded, down to whole pixels (live, two pages at 75 %).
pub fn page_tops_px(pages: &[std::sync::Arc<PageLayout>], dpi: u32, scale: ScaleRatio) -> Vec<i32> {
    let (num, den) = (i64::from(dpi) * i64::from(scale.num), 1200 * i64::from(scale.den.max(1)));
    let mut above = 0i64;
    let mut tops: Vec<i32> = Vec::with_capacity(pages.len());
    for (i, page) in pages.iter().enumerate() {
        match i.checked_sub(1).filter(|&j| same_sheet(&pages[j], page)) {
            Some(j) => tops.push(tops[j]),
            None => {
                tops.push(i32::try_from(above * num / den).unwrap_or(i32::MAX / 2));
                above += i64::from(sheet_size_wpu(page).1.max(1) + PAGE_GAP_WPU);
            }
        }
    }
    tops
}

/// The black edge and the shadow of a page of Page View, in pixels: `w` and `h` is its size.
pub(crate) fn paint_shadow(buf: &mut PixelBuffer, page: &PageLayout, [x, y, w, h]: [i32; 4], dpi: u32, scale: ScaleRatio, ink: [u8; 4], clip: [i32; 4]) {
    let px = |wpu| scale.wpu_to_px(wpu, dpi);
    // To the right the fraction of a pixel is dropped, below it makes one more.
    let right = crate::rules::round_down(&px, page.page_width_wpu + SHADOW_WPU) - px(page.page_width_wpu);
    let below = crate::rules::round_up(&px, page.page_height_wpu + SHADOW_WPU) - px(page.page_height_wpu);
    let from = px(SHADOW_WPU) - 1;
    buf.fill_rect_clipped(x - 1, y, 1, h + 1, ink, clip);
    buf.fill_rect_clipped(x + w, y, 1, h, ink, clip);
    buf.fill_rect_clipped(x - 1, y + h, w + 2, 1, ink, clip);
    buf.fill_rect_clipped(x + w, y + from, right.max(1), h - from, ink, clip);
    buf.fill_rect_clipped(x + from, y + h, w - from + right.max(1), below.max(1), ink, clip);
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
        let px = |wpu| scale.wpu_to_px(wpu, dpi).max(1);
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
