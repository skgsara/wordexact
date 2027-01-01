//! Text in a font of the printer, as WP 8.1's window draws it.
//!
//! WP ends lines by the widths of the printer's fonts and its cursor position counts them, but the window
//! draws the letters in faces of its own (`font_choice::screen_face`), each letter as wide as that face has it. Centered, flush right and justified lines are placed by these widths too, and a tab
//! goes to its place by the layout. Measured on 2027-01-01 (`docs/re/29-glyph-rasterizer.md`, section 9.13).

use super::*;

/// Places of a line by the widths of the layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Measured {
    /// Of each glyph of the line.
    glyphs: Box<[i32]>,
    end_x_wpu: i32,
}

impl Measured {
    pub(super) fn of(plain: &LayoutLine, drawn: &LayoutLine) -> Option<Arc<Self>> {
        // The dots of a leader fill the room that is left: there can be one more or less.
        (plain.glyphs.len() == drawn.glyphs.len()).then(|| {
            Arc::new(Self { glyphs: plain.glyphs.iter().map(|g| g.x_wpu).collect(), end_x_wpu: plain.end_x_wpu })
        })
    }
}

impl LayoutLine {
    /// Horizontal position of a caret at `token` as WP's application bar shows it, if it is not the place
    /// at which the caret is drawn.
    pub fn position_wpu(&self, token: usize) -> Option<i32> {
        let measured = self.measured.as_ref()?;
        let at = self.glyphs.partition_point(|g| g.token_index < token);
        Some(measured.glyphs.get(at).copied().unwrap_or(measured.end_x_wpu))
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

/// The items of a line with the widths of the layout only, and with those of the window.
pub(super) fn split(items: &[PendingItem]) -> (PendingLine, PendingLine) {
    let mut plain = items.to_vec();
    let mut drawn = items.to_vec();
    let mut behind = 0;
    for (plain, drawn) in plain.iter_mut().zip(&mut drawn) {
        plain.drawn_less_sub = 0;
        let less = i64::from(std::mem::take(&mut drawn.drawn_less_sub));
        if drawn.kind == PendingKind::Tab {
            drawn.sub_wpu_width += std::mem::take(&mut behind);
        } else {
            drawn.sub_wpu_width -= less;
            drawn.advance_wpu = div_round_i64(drawn.sub_wpu_width, SUB_WPU_PER_WPU) as i32;
            behind += less;
        }
    }
    (plain.into(), drawn.into())
}
