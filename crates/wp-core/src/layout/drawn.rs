//! Text in a font of the printer, as WP 8.1's window draws it.
//!
//! WP ends lines by the widths of the printer's fonts and its cursor position counts them, but the window
//! draws the letters in faces of its own (`font_choice::screen_face`), each letter as wide as that face has it. Centered, flush right and justified lines are placed by these widths too, and a tab
//! goes to its place by the layout. Measured on 2027-01-01 (`docs/re/29-glyph-rasterizer.md`, section 9.13).

use super::*;

impl LayoutLine {
    /// Horizontal position of a caret at `token` as WP's application bar shows it, if it is not the place
    /// at which the caret is drawn.
    pub fn position_wpu(&self, token: usize) -> Option<i32> {
        let at = self.glyphs.partition_point(|g| g.token_index < token);
        self.measured.get(at).or(self.measured.last()).copied()
    }
}

/// How much narrower than `width_sub` the window draws a character.
pub(super) fn narrower_by(metrics: &dyn FontMetricsProvider, style: &FontStyle, ch: char, width_sub: i64) -> i32 {
    if style.family.screen().is_none() || printed::active() {
        return 0;
    }
    metrics.drawn_width_em(style, ch).map_or(0, |em| (width_sub - advance_sub(em, style.size_50pt)) as i32)
}

pub(super) fn differs(items: &[PendingItem]) -> bool {
    items.iter().any(|it| it.drawn_less_sub != 0)
}

/// The items with the widths of the layout only.
pub(super) fn by_layout(items: &[PendingItem]) -> PendingLine {
    let mut items = items.to_vec();
    items.iter_mut().for_each(|it| it.drawn_less_sub = 0);
    items.into()
}

/// Gives the items the widths of the window. A tab still ends where it does in the layout.
pub(super) fn swap_widths(items: &mut [PendingItem]) {
    let mut behind = 0;
    for it in items {
        let less = i64::from(std::mem::take(&mut it.drawn_less_sub));
        if it.kind == PendingKind::Tab {
            it.sub_wpu_width += std::mem::take(&mut behind);
        } else if less != 0 {
            it.sub_wpu_width -= less;
            it.advance_wpu = div_round_i64(it.sub_wpu_width, SUB_WPU_PER_WPU) as i32;
            behind += less;
        }
    }
}

/// Places of the letters of a line by the widths of the layout, and its end, as `finalize_line_core` gives them.
/// Empty for a line with tabs, or with so few spaces that its letters are spread: that is left to it.
pub(super) fn places(items: &[PendingItem], left: i32, room: i32, just: Justification, ended_by: LineBreakKind) -> Vec<i32> {
    if items.iter().any(|it| it.kind == PendingKind::Tab) {
        return Vec::new();
    }
    let soft = matches!(ended_by, LineBreakKind::SoftReturn | LineBreakKind::SoftPage);
    let shown = if soft { items.iter().rposition(|it| !it.suppress_at_wrap).map_or(0, |i| i + 1) } else { items.len() };
    let width: i64 = items[..shown].iter().map(|it| it.sub_wpu_width).sum();
    let width = div_round_i64(width, SUB_WPU_PER_WPU) as i32;
    let spaces = items[..shown].iter().filter(|it| it.kind == PendingKind::Space).count() as i64;
    let mut extra = measure::SpaceExtra::default();
    let mut x = i64::from(left) * SUB_WPU_PER_WPU;
    match just {
        Justification::Center => x += i64::from((room - width).max(0) / 2) * SUB_WPU_PER_WPU,
        Justification::Right => x += i64::from((room - width).max(0)) * SUB_WPU_PER_WPU,
        Justification::Full if soft || width > room => extra = measure::SpaceExtra::of_line(room, width, spaces),
        Justification::All => extra = measure::SpaceExtra::of_line(room, width, spaces),
        _ => {}
    }
    let justified = just == Justification::All || just == Justification::Full && soft;
    if justified && i64::from(room - width) > spaces * MAX_SPACE_STRETCH_WPU {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(shown + 1);
    let mut seen = 0;
    for it in &items[..shown] {
        if it.glyph.is_some() {
            out.push(div_round_i64(x, SUB_WPU_PER_WPU) as i32);
        }
        x += it.sub_wpu_width;
        if it.kind == PendingKind::Space {
            x += extra.of_space(seen);
            seen += 1;
        }
    }
    out.push(div_round_i64(x, SUB_WPU_PER_WPU) as i32);
    out
}
