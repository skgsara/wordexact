//! The border and fill of a page (`0xD1 0x10`). Measured in the PostScript of WP 8.1; see
//! `docs/re/37-format-commands.md`.

use super::para_border::{border_rules, painted, read_pids, shadow_rects, Fill};
use super::{LayoutGraphicsBox, LayoutRect, LayoutState};
use crate::codes::RawVariableFunction;
use crate::document::Document;
use crate::native_graphics::{Border, LineStyle};
use std::sync::Arc;

/// The edge of the paper the printer of a new document cannot reach.
const PRINTER_EDGE_WPU: i32 = 360;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PageBorder {
    border: Option<Border>,
    fill: Option<Fill>,
}

impl PageBorder {
    /// The border a code turns on, `Some(None)` if it turns it off, `None` for other codes.
    pub(super) fn read(rv: &RawVariableFunction, doc: &Document) -> Option<Option<Arc<Self>>> {
        if !is_code(rv) {
            return None;
        }
        let (border, fill) = read_pids(rv, doc);
        Some((border.is_some() || fill.is_some()).then(|| Arc::new(Self { border, fill })))
    }
}

pub(super) fn is_code(rv: &RawVariableFunction) -> bool {
    (rv.group, rv.subgroup) == (0xD1, 0x10)
}

/// The frame of a page with the margins of `state`, behind everything else on it.
pub(super) fn draw(state: &LayoutState) -> Vec<LayoutGraphicsBox> {
    let Some(page) = &state.page_border else { return Vec::new() };
    let border = page.border.clone().unwrap_or_default();
    // WP puts the inner side of the lines at three quarters of each margin, unless the style has
    // spacing of its own, which counts from the edge of the paper.
    let margins = [state.margin_left_wpu, state.margin_right_wpu, state.margin_top_wpu, state.margin_bottom_wpu];
    let outer = |edge: usize| {
        let line = border.edges[edge].as_ref().map_or(0, LineStyle::thickness);
        let at = if border.exact_spacing {
            border.outside[edge].into()
        } else {
            margins[edge] * 3 / 4 - line
        };
        at.max(PRINTER_EDGE_WPU)
    };
    let (x, y) = (outer(0), outer(2));
    let area = LayoutRect {
        x_wpu: x,
        y_wpu: y,
        width_wpu: (state.page_width_wpu - outer(1) - x).max(1),
        height_wpu: (state.page_height_wpu - outer(3) - y).max(1),
        rgb: page.fill.map_or([0xFF; 3], |fill| fill.0),
    };
    let mut rules = Vec::new();
    border_rules(&mut rules, &border, &area);
    let shadows = shadow_rects(&border, &area).into_iter().map(|strip| painted(strip, None, Vec::new()));
    shadows.chain([painted(area, page.fill.and_then(|fill| fill.1), rules)]).collect()
}
