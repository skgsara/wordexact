//! Paragraph borders (`0xD3 0x0F`). One frame goes around all paragraphs in a row that have the same
//! border. Measured in WP 8.1; see `docs/re/27-line-breaking.md`.

use super::boxes::style_rules;
use super::{LayoutLine, LayoutRect, LayoutRule, LayoutState};
use crate::codes::RawVariableFunction;
use crate::document::Document;
use crate::native_graphics::{read_border, read_fill, Border, LineStyle};
use std::sync::Arc;

/// Automatic space inside a frame of thin or no lines, and of thick or double ones.
const AUTO_INSIDE_WPU: (i32, i32) = (17, 33);
/// Thickest line that has the smaller space.
const THIN_LINE_WPU: i32 = 16;

const LEFT: usize = 0;
const RIGHT: usize = 1;
const TOP: usize = 2;
const BOTTOM: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ParagraphBorder {
    border: Border,
    fill: Option<[u8; 3]>,
}

impl ParagraphBorder {
    /// The border a code turns on, `Some(None)` if it turns it off, `None` for other codes.
    pub(super) fn read(rv: &RawVariableFunction, doc: &Document) -> Option<Option<Arc<Self>>> {
        if (rv.group, rv.subgroup) != (0xD3, 0x0F) {
            return None;
        }
        let pids = rv.prefix_ids();
        let prefix = doc.wpd_prefix();
        let pid = |n: usize| pids.get(n).copied().filter(|&p| p != 0);
        let border = pid(0).zip(prefix).and_then(|(p, prefix)| read_border(prefix, p));
        let fill = pid(1).zip(prefix).and_then(|(p, prefix)| read_fill(prefix, p)).map(|(average, _)| average);
        if border.is_none() && fill.is_none() {
            return Some(None);
        }
        Some(Some(Arc::new(Self { border: border.unwrap_or_default(), fill })))
    }

    fn line(&self, edge: usize) -> i32 {
        self.border.edges[edge].as_ref().map_or(0, LineStyle::thickness)
    }

    fn inside(&self, edge: usize) -> i32 {
        let given = i32::from(self.border.inside[edge]);
        if given > 0 || self.border.exact_spacing {
            return given;
        }
        let thick = (LEFT..=BOTTOM).any(|e| self.line(e) > THIN_LINE_WPU);
        if thick { AUTO_INSIDE_WPU.1 } else { AUTO_INSIDE_WPU.0 }
    }

    /// Space the frame takes below the last line in it.
    pub(super) fn foot(&self) -> i32 {
        self.inside(BOTTOM) + self.line(BOTTOM)
    }
}

/// A frame on the page.
pub(super) struct Frame {
    border: Arc<ParagraphBorder>,
    /// Left and right margin.
    sides: (i32, i32),
    top: i32,
    bottom: Option<i32>,
}

impl LayoutState {
    /// Space below each paragraph in a frame.
    pub(super) fn space_in_frame(&self) -> i32 {
        self.open_border.as_ref().map_or(0, |b| b.inside(BOTTOM))
    }

    /// A line starts at `y_top`: close the frame above it and open the one it stands in.
    pub(super) fn enter_frame(&mut self, y_top: &mut i32, frames: &mut Vec<Frame>) {
        if self.border == self.open_border {
            return;
        }
        if let Some(open) = self.open_border.take() {
            *y_top += open.line(BOTTOM);
            if let Some(frame) = frames.last_mut() {
                frame.bottom = Some(*y_top);
            }
        }
        if let Some(border) = &self.border {
            let sides = (self.margin_left_wpu, self.page_width_wpu - self.margin_right_wpu);
            frames.push(Frame { border: border.clone(), sides, top: *y_top, bottom: None });
            *y_top += border.line(TOP) + border.inside(TOP);
        }
        self.open_border = self.border.clone();
    }
}

/// Draw the frames of a page. One that is still open ends below the last of `lines`.
pub(super) fn draw(frames: Vec<Frame>, lines: &[LayoutLine], fills: &mut Vec<LayoutRect>, rules: &mut Vec<LayoutRule>) {
    let end = lines.last().map_or(0, |l| l.y_top_wpu + l.line_height_wpu);
    for f in frames {
        let b = &f.border;
        let bottom = f.bottom.unwrap_or(i32::MAX).min(end + b.foot());
        if end <= f.top {
            continue;
        }
        let x0 = f.sides.0 - b.inside(LEFT) - b.line(LEFT);
        let x1 = f.sides.1 + b.inside(RIGHT) + b.line(RIGHT);
        let (width, height) = ((x1 - x0).max(1), bottom - f.top);
        if let Some(rgb) = b.fill {
            fills.push(LayoutRect { x_wpu: x0, y_wpu: f.top, width_wpu: width, height_wpu: height, rgb });
        }
        for (edge, vertical, x, y, length) in [
            (TOP, false, x0, f.top, width),
            (BOTTOM, false, x0, bottom - b.line(BOTTOM), width),
            (LEFT, true, x0, f.top, height),
            (RIGHT, true, x1 - b.line(RIGHT), f.top, height),
        ] {
            if let Some(style) = &b.border.edges[edge] {
                style_rules(rules, style, vertical, x, y, length);
            }
        }
    }
}
