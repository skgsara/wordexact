//! Indents, back tabs and `0xE0` codes that have no effect. Rules checked with live WP 8.1; see
//! `docs/re/27-line-breaking.md`.

use super::{
    indent_stop, max_sub_of, resolve_next_tab_stop, FontMetricsProvider, FontStyle, Justification, LayoutOptions, LayoutState, PendingItem,
    PendingKind, PendingLine, TabTarget, SUB_WPU_PER_WPU,
};
use super::measure::space_sub;
use crate::codes::{RawVariableFunction, TabAction, TabAlign, Token};

/// Leftmost place the default printer of WP can print at. A double indent to the first tab stop is
/// measured from here.
const PRINTER_LEFT_EDGE_WPU: i64 = 348;

/// What the paragraph format codes (`0xD3 0x0A..=0x0D`) set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct ParagraphFormat {
    /// Left and right margin adjustments.
    pub(super) left: i32,
    pub(super) right: i32,
    /// Further indent of the first line, negative for one that hangs out.
    pub(super) first: i32,
    /// Spacing between paragraphs less one, in 1/65536 of the last line.
    extra_fp16: i32,
}

impl ParagraphFormat {
    /// Take over a paragraph format code. `false` for other codes.
    pub(super) fn read(&mut self, rv: &RawVariableFunction) -> bool {
        if rv.group != 0xD3 || !(0x0A..=0x0D).contains(&rv.subgroup) {
            return false;
        }
        let Some((data, _)) = rv.non_deletable_and_deletable() else { return false };
        match (rv.subgroup, data) {
            (0x0A, &[a, b, c, d, ..]) => {
                let spacing = u32::from_le_bytes([a, b, c, d]).min(0x7F_FFFF);
                self.extra_fp16 = spacing as i32 - 0x1_0000;
            }
            (0x0B, &[lo, hi, ..]) => self.first = i32::from(i16::from_le_bytes([lo, hi])),
            (0x0C, &[lo, hi, ..]) => self.left = i32::from(i16::from_le_bytes([lo, hi])),
            (0x0D, &[lo, hi, ..]) => self.right = i32::from(i16::from_le_bytes([lo, hi])),
            _ => return false,
        }
        true
    }

    /// Space below the last line of a paragraph, besides that line of height `line_wpu`.
    pub(super) fn space_below(&self, line_wpu: i32) -> i32 {
        ((i64::from(line_wpu) * i64::from(self.extra_fp16)) >> 16) as i32
    }
}

/// What moves the lines of a paragraph in from the margins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Indents {
    pub(super) format: ParagraphFormat,
    /// From indent codes; the left one counts from the first tab position.
    pub(super) left: i32,
    pub(super) right: i32,
    /// The line being filled is the first of its paragraph.
    pub(super) first_line: bool,
    /// How far right of the margin the line begins that the last Center on Margins code stands in.
    pub(super) behind_margin: i32,
    /// Where the first line begins that a Back Tab moved back, from the edge of the page. Codes that follow
    /// the tab do not start the paragraph again.
    pub(super) back_to: Option<i32>,
}

impl Default for Indents {
    fn default() -> Self {
        Self::of_paragraph(ParagraphFormat::default())
    }
}

impl Indents {
    pub(super) fn of_paragraph(format: ParagraphFormat) -> Self {
        Self { format, left: 0, right: 0, first_line: true, behind_margin: 0, back_to: None }
    }

    /// How much of a line an indent code on it takes, if the line begins `further` left of those after it.
    pub(super) fn on_line(&self, further: i32) -> i32 {
        if self.left == 0 { 0 } else { further.max(0) }
    }

    /// Left and right distances of the line from the margins.
    pub(super) fn line(&self) -> (i32, i32) {
        let first = if self.first_line { self.format.first } else { 0 };
        (self.format.left + self.left + first, self.format.right + self.right)
    }
}

/// Left and right margins of the line being filled, from the edges of the page.
pub(super) struct LineMargins<'a> {
    pub(super) left: &'a mut i32,
    pub(super) right: &'a mut i32,
}

/// Whether WP passes over a tab, indent or alignment code. It marks such codes with flag `0x40`.
/// In centered and right-aligned text that is all of them, and after Flush Right those on the same line.
/// In a paragraph with an indent also a tab or indent that has no stop left on its line, of which
/// `margins` are the left and right ones.
pub(super) fn is_ignored(
    token: &Token,
    line: &mut PendingLine,
    margins: (i32, i32),
    state: &LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> bool {
    let code = match token {
        Token::Tab => None,
        Token::RawVariable(rv) if rv.group == 0xE0 => Some(rv),
        _ => return false,
    };
    if code.and_then(RawVariableFunction::flags).is_some_and(|flags| flags & 0x40 != 0)
        || matches!(state.justification, Justification::Center | Justification::Right)
    {
        return true;
    }
    let at_margins = matches!(
        code.and_then(RawVariableFunction::tab_action),
        Some(TabAction::FlushRight { .. } | TabAction::CenterOnMargins { .. } | TabAction::BackTab)
    );
    if state.indents.left != 0 && !at_margins {
        let avail_sub = max_sub_of(state.page_width_wpu, margins.0, margins.1);
        let at = line.end_sub(None, avail_sub) / SUB_WPU_PER_WPU;
        let avail = avail_sub / SUB_WPU_PER_WPU;
        let stop = resolve_next_tab_stop(at, space_wpu(state, metrics), margins.0, state, options);
        let on_line = stop.is_some_and(|(pos, align, _)| pos < avail || pos == avail && align == TabAlign::Right);
        // Behind text that ends at a tab stop the code goes on in the next line (`67e3`).
        let behind_aligned = line.iter().any(|it| it.tab_meta.as_ref().is_some_and(|m| m.align == TabAlign::Right));
        if !on_line && !behind_aligned {
            return true;
        }
    }
    let has = |target: TabTarget| line.iter().any(|it| it.tab_meta.as_ref().is_some_and(|m| m.target == target));
    has(TabTarget::MarginRight)
        || (matches!(code.and_then(RawVariableFunction::tab_action), Some(TabAction::CenterOnMargins { .. })) && line.iter().any(|it| it.tab_meta.as_ref().is_some_and(|m| matches!(m.target, TabTarget::MarginCenter { .. }))))
}

/// Tab stops from the left margin. The place the stops are measured from counts as one: the edge
/// of the paper, or for stops that go with the margin the place the margin had when they were set.
fn stops(state: &LayoutState, options: &LayoutOptions) -> Vec<i64> {
    let Some(set) = &state.tab_set else {
        let step = i64::from(options.tab_interval_wpu.max(120));
        return (-(i64::from(state.tab_zero_wpu()) / step)..=i64::from(state.page_width_wpu) / step)
            .map(|n| n * step)
            .collect();
    };
    let origin = state.tab_origin(set);
    set.stops.iter().map(|stop| i64::from(stop.pos_wpu)).chain([0]).map(|pos| pos - origin).collect()
}

/// The stop before position `at`, both from the left margin. Without one it is the leftmost
/// place the printer reaches, and no stop lies further left than that.
fn stop_before(at: i64, state: &LayoutState, options: &LayoutOptions) -> i64 {
    let printer_edge = PRINTER_LEFT_EDGE_WPU - i64::from(state.tab_zero_wpu());
    let before = stops(state, options).into_iter().filter(|&stop| stop < at).max();
    before.unwrap_or(printer_edge).max(printer_edge.min(at))
}

/// Apply an indent or back tab to the lines of its paragraph. Returns `true` if nothing is left to
/// place on the line itself.
pub(super) fn apply(
    rv: &RawVariableFunction,
    token_index: usize,
    line: &mut PendingLine,
    margins: LineMargins<'_>,
    state: &mut LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> bool {
    let action = rv.tab_action();
    if matches!(action, Some(TabAction::FlushRight { .. } | TabAction::CenterOnMargins { .. })) {
        // Text set at the margins goes by those of the page, also in a paragraph that a double indent
        // moved in from the right.
        let (left, right) = state.line_margins();
        let avail_sub = max_sub_of(state.page_width_wpu, *margins.left, *margins.right);
        if !line.is_empty() && line.end_sub(None, avail_sub) >= avail_sub {
            // The text fills the line: the code begins the next one, which ends at the margin.
            state.indents.right = 0;
            return false;
        }
        if *margins.right == right {
            *margins.right -= state.indents.right;
        }
        state.indents.behind_margin = if *margins.left == left { state.indents.left } else { 0 };
        // What wraps behind the code has no indent any more.
        (state.indents.left, state.indents.right) = (0, 0);
        return false;
    }
    if !matches!(action, Some(TabAction::LeftIndent | TabAction::DoubleIndent | TabAction::BackTab)) {
        return false;
    }
    let avail_sub = max_sub_of(state.page_width_wpu, *margins.left, *margins.right);
    let at = line.end_sub(None, avail_sub) / SUB_WPU_PER_WPU;
    if action == Some(TabAction::BackTab) {
        back_tab(at, token_index, line, margins.left, state, metrics, options);
        return true;
    }
    let space = space_wpu(state, metrics);
    let on_next_line = at * SUB_WPU_PER_WPU >= avail_sub;
    let (at, left) = if !on_next_line {
        (at, *margins.left)
    } else {
        (0, state.line_margins().0)
    };
    let stop = indent_stop(at, space, left, state, options);
    let widest = i64::from((state.page_width_wpu - state.tab_zero_wpu() - state.margin_right_wpu).max(0));
    let left_indent = stop.clamp(0, widest) as i32;
    if action == Some(TabAction::DoubleIndent) {
        let by = (stop - stop_before(stop, state, options)).max(0) as i32;
        let (_, right) = state.line_margins();
        let room = state.page_width_wpu - state.tab_zero_wpu() - left_indent - right - by;
        if room <= 0 {
            // No room between the two indents: WP passes over the code.
            return true;
        }
        state.indents.right += by;
        if !on_next_line {
            *margins.right += by;
        }
    }
    state.indents.left = left_indent;
    false
}

/// How far a tab goes at least.
fn space_wpu(state: &LayoutState, metrics: &dyn FontMetricsProvider) -> i64 {
    let (_, style, _) = state.effective_style_and_offset(' ');
    space_sub(metrics, &FontStyle { bold: false, ..style }) / SUB_WPU_PER_WPU
}

/// Go back to the tab stop before position `at`. With nothing but tabs on `line` the line starts
/// there; after text the pen goes back and what follows is printed over it.
fn back_tab(
    at: i64,
    token_index: usize,
    line: &mut PendingLine,
    left: &mut i32,
    state: &mut LayoutState,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) {
    let only_tabs = line.iter().all(|it| matches!(it.kind, PendingKind::Tab | PendingKind::Gap) && it.tab_meta.is_none());
    let from_tab_zero = i64::from(*left - state.tab_zero_wpu());
    let pen = at + from_tab_zero;
    let target = stop_before(pen, state, options);
    if only_tabs {
        line.clear();
        *left = state.tab_zero_wpu() + target as i32;
        state.indents.back_to = Some(*left);
        return;
    }
    let back_sub = (target - pen) * SUB_WPU_PER_WPU;
    line.push(PendingItem {
        token_index,
        kind: PendingKind::Tab,
        sub_wpu_width: back_sub,
        drawn_less_sub: 0,
        advance_wpu: (target - pen) as i32,
        y_shift_wpu: 0,
        line_metrics: super::default_metrics_for(state, metrics),
        can_break_after: false,
        suppress_at_wrap: false,
        glyph: None,
        tab_meta: None,
        hyperlink_slot: None,
    });
}
