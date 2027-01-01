//! Paragraph borders (`0xD3 0x0F`). One frame goes around all paragraphs in a row that have the same
//! border. Measured in WP 8.1; see `docs/re/35-format-commands.md`.

use super::boxes::style_rules;
use super::{LayoutBoxContent, LayoutGraphicsBox, LineBreakKind, LayoutLine, LayoutRect, LayoutRule, LayoutState};
use crate::codes::{BoxAnchor, BoxWrapType, GraphicsBoxKind, RawVariableFunction};
use crate::document::Document;
use crate::border_styles::own_colors;
use crate::fill::{FillKind, FillPattern};
use crate::native_graphics::{line_between_columns, read_border, read_fill_in, tint, Border, LineStyle};
use std::sync::Arc;

/// Space WP sets by itself between the lines of a frame and the text.
const AUTO_INSIDE_WPU: i32 = 33;

const LEFT: usize = 0;
const RIGHT: usize = 1;
const TOP: usize = 2;
const BOTTOM: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ParagraphBorder {
    /// `None` for a fill without a border, which takes no room.
    border: Option<Border>,
    fill: Option<Fill>,
    /// Line between the paragraphs in the frame (WP's styles Column All and Column Between).
    between: Option<LineStyle>,
}

/// A fill: its color, or its average color and how it is painted.
pub(super) type Fill = ([u8; 3], Option<FillPattern>);

/// Border and fill of a Paragraph Border or Page Border code. WP shows nothing for a fill that
/// changes from one colour to another, neither on the screen nor in print.
pub(super) fn read_pids(rv: &RawVariableFunction, doc: &Document) -> (Option<Border>, Option<Fill>) {
    let pids = rv.prefix_ids();
    let prefix = doc.wpd_prefix();
    let pid = |n: usize| pids.get(n).copied().filter(|&p| p != 0);
    let (border_color, fill_colors) = own_colors(rv).unwrap_or_default();
    let mut border = pid(0).zip(prefix).and_then(|(p, prefix)| read_border(prefix, p));
    if let (Some(border), Some([r, g, b, shade])) = (&mut border, border_color) {
        let lines = border.edges.iter_mut().flatten().flat_map(|edge| &mut edge.lines);
        lines.for_each(|line| line.rgb = tint([r, g, b], shade));
    }
    let fill = pid(1).zip(prefix).and_then(|(p, prefix)| read_fill_in(prefix, p, fill_colors));
    (border, fill.filter(|f| !matches!(f.1, Some(FillPattern { kind: FillKind::Gradient { .. }, .. }))))
}

impl ParagraphBorder {
    /// The border a code turns on, `Some(None)` if it turns it off, `None` for other codes.
    pub(super) fn read(rv: &RawVariableFunction, doc: &Document) -> Option<Option<Arc<Self>>> {
        if (rv.group, rv.subgroup) != (0xD3, 0x0F) {
            return None;
        }
        let (border, fill) = read_pids(rv, doc);
        if border.is_none() && fill.is_none() {
            return Some(None);
        }
        let pid = rv.prefix_ids().first().copied().unwrap_or(0);
        let between = doc.wpd_prefix().and_then(|prefix| line_between_columns(prefix, pid));
        Some(Some(Arc::new(Self { border, fill, between })))
    }

    fn line(&self, edge: usize) -> i32 {
        self.border.as_ref().and_then(|b| b.edges[edge].as_ref()).map_or(0, LineStyle::thickness)
    }

    /// Space between the line and the text. The spacing in the style counts only when it says so.
    fn inside(&self, edge: usize) -> i32 {
        match &self.border {
            Some(b) if b.exact_spacing => i32::from(b.inside[edge]),
            Some(_) if edge != BOTTOM => AUTO_INSIDE_WPU,
            _ => 0,
        }
    }

    /// Space on the other side of the line. WP's own spacing at the bottom is there.
    fn outside(&self, edge: usize) -> i32 {
        match &self.border {
            Some(b) if b.exact_spacing => i32::from(b.outside[edge]),
            Some(_) if edge == BOTTOM => AUTO_INSIDE_WPU,
            _ => 0,
        }
    }

    /// Space the frame takes below each paragraph in it.
    fn below_paragraph(&self) -> i32 {
        self.inside(BOTTOM) + self.outside(BOTTOM) + self.between.as_ref().map_or(0, LineStyle::thickness)
    }

    /// Width of the shadow below and to the right.
    fn shadow_below(&self) -> i32 {
        self.border.as_ref().filter(|b| matches!(b.shadow.0, 2 | 3)).map_or(0, |b| b.shadow.1.into())
    }

    /// Space the frame takes below the last line in it.
    pub(super) fn foot(&self) -> i32 {
        self.inside(BOTTOM) + self.line(BOTTOM) + self.outside(BOTTOM) + self.shadow_below()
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
        self.open_border.as_ref().map_or(0, |b| b.below_paragraph())
    }

    /// A line starts at `y_top`: close the frame above it and open the one it stands in.
    pub(super) fn enter_frame(&mut self, y_top: &mut i32, frames: &mut Vec<Frame>) {
        if self.border == self.open_border {
            return;
        }
        if let Some(open) = self.open_border.take() {
            // The space below the text and outside of the line stands there already.
            *y_top += open.line(BOTTOM) - open.between.as_ref().map_or(0, LineStyle::thickness);
            if let Some(frame) = frames.last_mut() {
                frame.bottom = Some(*y_top - open.outside(BOTTOM));
            }
            *y_top += open.shadow_below();
        }
        if let Some(border) = &self.border {
            let sides = (self.margin_left_wpu, self.page_width_wpu - self.margin_right_wpu);
            *y_top += border.outside(TOP);
            frames.push(Frame { border: border.clone(), sides, top: *y_top, bottom: None });
            *y_top += border.line(TOP) + border.inside(TOP);
        }
        self.open_border = self.border.clone();
    }
}

/// Draw the frames of a page. One that is still open ends below the last of `lines`. Returns the
/// fills that are not one color.
pub(super) fn draw(
    frames: Vec<Frame>,
    lines: &[LayoutLine],
    fills: &mut Vec<LayoutRect>,
    rules: &mut Vec<LayoutRule>,
) -> Vec<LayoutGraphicsBox> {
    let end = lines.last().map_or(0, |l| l.y_top_wpu + l.line_height_wpu);
    let mut patterns = Vec::new();
    for f in frames {
        let b = &f.border;
        let bottom = f.bottom.unwrap_or(i32::MAX).min(end + b.inside(BOTTOM) + b.line(BOTTOM));
        if end <= f.top {
            continue;
        }
        let x0 = f.sides.0 - b.inside(LEFT) - b.line(LEFT);
        let x1 = f.sides.1 + b.inside(RIGHT) + b.line(RIGHT);
        let area = LayoutRect {
            x_wpu: x0,
            y_wpu: f.top,
            width_wpu: (x1 - x0).max(1),
            height_wpu: bottom - f.top,
            rgb: b.fill.map_or([0xFF; 3], |fill| fill.0),
        };
        match b.fill {
            Some((_, Some(pattern))) => {
                let fill = painted(area, Some(pattern), Vec::new());
                patterns.push(LayoutGraphicsBox { anchor: BoxAnchor::Paragraph, ..fill });
            },
            Some(_) => fills.push(area),
            None => {}
        }
        if let Some(between) = &b.between {
            for pair in lines.windows(2) {
                let foot = pair[0].y_top_wpu + pair[0].line_height_wpu;
                if pair[0].ended_by == LineBreakKind::HardReturn && pair[0].y_top_wpu >= f.top && pair[1].y_top_wpu < bottom {
                    style_rules(rules, between, false, x0, foot + b.inside(BOTTOM), x1 - x0);
                }
            }
        }
        if let Some(border) = &b.border {
            border_rules(rules, border, &area);
            fills.extend(shadow_rects(border, &area));
        }
    }
    patterns
}

/// The lines of a border around `area`, which they are part of.
pub(super) fn border_rules(rules: &mut Vec<LayoutRule>, border: &Border, area: &LayoutRect) {
    let thick = |edge: usize| border.edges[edge].as_ref().map_or(0, LineStyle::thickness);
    let (x0, y0, width, height) = (area.x_wpu, area.y_wpu, area.width_wpu, area.height_wpu);
    for (edge, vertical, x, y, length) in [
        (TOP, false, x0, y0, width),
        (BOTTOM, false, x0, y0 + height - thick(BOTTOM), width),
        (LEFT, true, x0, y0, height),
        (RIGHT, true, x0 + width - thick(RIGHT), y0, height),
    ] {
        if let Some(style) = &border.edges[edge] {
            // Lines one inside the other, the first one of the style innermost: each is as long as
            // the frame is there.
            let n = style.lines.len();
            let mut from_inside = 0;
            for (i, line) in style.lines.iter().enumerate() {
                let own = LineStyle { lines: vec![*line] };
                let t = i32::from(line.width);
                let from_outside = thick(edge) - from_inside - t;
                let at = if matches!(edge, TOP | LEFT) { from_outside } else { from_inside };
                let inset = if length > 2 * from_outside { from_outside } else { 0 };
                let (x, y) = if vertical { (x + at, y + inset) } else { (x + inset, y + at) };
                style_rules(rules, &own, vertical, x, y, length - 2 * inset);
                from_inside += t + if i + 1 < n { i32::from(line.gap) } else { 0 };
            }
        }
    }
}

/// The two strips of a shadow.
pub(super) fn shadow_rects(border: &Border, area: &LayoutRect) -> Vec<LayoutRect> {
    let (corner, width, rgb) = (border.shadow.0, i32::from(border.shadow.1), border.shadow.2);
    if !(1..=4).contains(&corner) || width == 0 {
        return Vec::new();
    }
    let (right, below) = (matches!(corner, 3 | 4), matches!(corner, 2 | 3));
    let x = area.x_wpu + if right { area.width_wpu } else { -width };
    let y = area.y_wpu + if below { area.height_wpu } else { -width };
    let (dx, dy) = (if right { width } else { -width }, if below { width } else { -width });
    vec![
        LayoutRect { x_wpu: x, y_wpu: area.y_wpu + dy, width_wpu: width, height_wpu: area.height_wpu, rgb },
        LayoutRect { x_wpu: area.x_wpu + dx, y_wpu: y, width_wpu: area.width_wpu, height_wpu: width, rgb },
    ]
}

/// A frame and its fill behind everything else on the page.
pub(super) fn painted(area: LayoutRect, pattern: Option<FillPattern>, rules: Vec<LayoutRule>) -> LayoutGraphicsBox {
    LayoutGraphicsBox {
        token_index: 0,
        kind: GraphicsBoxKind::UserBox,
        wrap: BoxWrapType::NoWrapBehind,
        anchor: BoxAnchor::Page,
        x_wpu: area.x_wpu,
        y_wpu: area.y_wpu,
        width_wpu: area.width_wpu,
        height_wpu: area.height_wpu,
        content_x_wpu: area.x_wpu,
        content_y_wpu: area.y_wpu,
        content_w_wpu: area.width_wpu,
        content_h_wpu: area.height_wpu,
        fill_rect: (pattern.is_some() || area.rgb != [0xFF; 3]).then_some(area),
        fill_pattern: pattern,
        border_rules: rules,
        caption_lines: Vec::new(),
        content: LayoutBoxContent::TextBox { lines: Vec::new() },
        text_turns: 0,
        inline_origin: (0, 0),
    }
}
