//! Advance (`0xD4 0x04` to the side, `0xD4 0x05` up and down), as WP 8.1 prints it in headers, notes,
//! cells and columns and past the foot of the page (docs/re/39-editing-selections.md, section 12).

use super::*;
use crate::codes::AdvanceKind;
use std::ops::Range;

/// How near to the left, right, upper and lower edge of the paper WP puts text: with a PostScript printer
/// chosen and without one. Measured in its print and its window.
pub(super) fn edges_wpu() -> [i32; 4] {
    if printed::OutputDevice::postscript_fonts() { [360; 4] } else { [348, 300, 300, 264] }
}

/// The top of a line that stands at `y` after an Advance up or down. `area` is where lines can stand,
/// `foot` the bottom margin, where an Advance down ends, and `origin` the height on the page from which the
/// text counts its heights.
pub(super) fn vertical(kind: AdvanceKind, amount: i32, y: i32, area: (i32, i32), foot: i32, origin: i32) -> i32 {
    let (top, bottom) = area;
    match kind {
        AdvanceKind::Up => y.saturating_sub(amount).max(top.min(y)),
        AdvanceKind::Down => y.saturating_add(amount).min(foot.max(y)),
        _ => amount.saturating_sub(origin).clamp(top, bottom.max(top)),
    }
}

/// An empty room in a line, which can be negative.
pub(super) fn gap(token_index: usize, sub: i64, line_metrics: FontLineMetrics) -> PendingItem {
    PendingItem {
        token_index,
        kind: PendingKind::Gap,
        sub_wpu_width: sub,
        drawn_less_sub: 0,
        advance_wpu: div_round_i64(sub, SUB_WPU_PER_WPU) as i32,
        y_shift_wpu: 0,
        line_metrics,
        can_break_after: false,
        suppress_at_wrap: false,
        glyph: None,
        tab_meta: None,
        hyperlink_slot: None,
    }
}

/// The room that an Advance to the side makes behind `line`; `None` for the ones up and down.
#[allow(clippy::too_many_arguments)]
pub(super) fn gap_to_side(
    kind: AdvanceKind,
    amount: i32,
    token_index: usize,
    line: &mut PendingLine,
    max_sub: i64,
    line_left: i32,
    page_width: i32,
    line_metrics: FontLineMetrics,
) -> Option<PendingItem> {
    let now_sub = line.end_sub(None, max_sub);
    let now = div_round_i64(now_sub, SUB_WPU_PER_WPU) as i32;
    let to = match kind {
        AdvanceKind::Left => now - amount,
        AdvanceKind::Right => now + amount,
        AdvanceKind::FromLeftEdge => amount - line_left,
        _ => return None,
    };
    // Text can go left of the margin, but not off the paper.
    let to = to.clamp(-line_left, page_width.max(-line_left));
    Some(gap(token_index, i64::from(to) * SUB_WPU_PER_WPU - now_sub, line_metrics))
}

/// Whether the text of a cell goes to a height counted from the top of the page.
pub(super) fn to_height_on_page(tokens: &TokenBuffer, cell: Range<usize>) -> bool {
    tokens.iter_range(cell).any(|t| {
        matches!(t, Token::RawVariable(v) if matches!(v.advance_spec(), Some((AdvanceKind::FromTopEdge, _))))
    })
}
