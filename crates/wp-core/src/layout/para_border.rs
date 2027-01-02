//! Paragraph borders (`0xD3 0x0F`). One frame goes around all paragraphs in a row that have the same
//! border. Measured in WP 8.1; see `docs/re/37-format-commands.md`.

use super::boxes::style_rules;
use super::{LayoutBoxContent, LayoutGraphicsBox, LineBreakKind, LayoutLine, LayoutRect, LayoutRule, LayoutState, RulePart};
use crate::codes::{BoxAnchor, BoxWrapType, GraphicsBoxKind, RawVariableFunction};
use crate::document::Document;
use crate::border_styles::{own_colors, own_spacing};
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
    if let Some(border) = &mut border {
        let own = own_spacing(rv);
        if own.automatic == Some(false) {
            border.exact_spacing = true;
            border.inside = own.inside.unwrap_or(border.inside);
            border.outside = own.outside.unwrap_or(border.outside);
        }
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
#[derive(Clone)]
pub(super) struct Frame {
    border: Arc<ParagraphBorder>,
    /// Left and right margin, from a height on. Each paragraph keeps its own in one frame.
    sides: Vec<(i32, (i32, i32))>,
    top: i32,
    bottom: Option<i32>,
}

impl LayoutState {
    /// Space below each paragraph in a frame.
    pub(super) fn space_in_frame(&self) -> i32 {
        self.open_border.as_ref().map_or(0, |b| b.below_paragraph())
    }

    /// Room a frame needs below the last line in it.
    pub(super) fn frame_foot(&self) -> i32 {
        self.open_border.as_ref().map_or(0, |b| b.foot())
    }

    /// Room below a line of a cell or column that has to stay on its page, besides its height: that
    /// of a frame, but not the leading adjustment.
    pub(super) fn foot_of_line(&self) -> i32 {
        self.frame_foot() - self.leading_wpu.max(0)
    }

    /// A line starts at `y_top`: close the frame above it and open the one it stands in.
    pub(super) fn enter_frame(&mut self, y_top: &mut i32, frames: &mut Vec<Frame>) {
        if self.border.is_none() && self.open_border.is_none() {
            return;
        }
        let sides = (
            self.margin_left_wpu + self.para_format.left,
            self.page_width_wpu - self.margin_right_wpu - self.para_format.right,
        );
        if self.border == self.open_border {
            if let Some(frame) = frames.last_mut().filter(|f| f.sides.last().is_some_and(|s| s.1 != sides)) {
                frame.sides.push((*y_top, sides));
            }
            return;
        }
        self.close_frame(y_top, frames);
        if let Some(border) = &self.border {
            *y_top += border.outside(TOP);
            frames.push(Frame { border: border.clone(), sides: vec![(*y_top, sides)], top: *y_top, bottom: None });
            *y_top += border.line(TOP) + border.inside(TOP);
        }
        self.open_border = self.border.clone();
    }

    /// End the open frame at `y_top`, where the space below the last paragraph already stands.
    fn close_frame(&mut self, y_top: &mut i32, frames: &mut [Frame]) {
        let Some(open) = self.open_border.take() else { return };
        // The space below the text and outside of the line stands there already.
        *y_top += open.line(BOTTOM) - open.between.as_ref().map_or(0, LineStyle::thickness);
        if let Some(frame) = frames.last_mut() {
            frame.bottom = Some(*y_top - open.outside(BOTTOM));
        }
        *y_top += open.shadow_below();
    }

    /// End the open frame below `lines`: a table, columns or the end of a cell follow.
    pub(super) fn leave_frame(&mut self, y_top: &mut i32, frames: &mut [Frame], lines: &[LayoutLine]) {
        let text_end = lines.last().map_or(i32::MIN, |l| l.y_top_wpu + l.line_height_wpu);
        if *y_top <= text_end {
            *y_top += self.space_in_frame();
        }
        self.close_frame(y_top, frames);
    }

    /// As [`Self::leave_frame`], before a table. WP leaves the room for the top of a frame above a
    /// table where none is open yet, but draws nothing there.
    pub(super) fn leave_frame_for_table(&mut self, y_top: &mut i32, frames: &mut [Frame], lines: &[LayoutLine]) {
        match &self.border {
            Some(b) if self.open_border.is_none() => *y_top += b.outside(TOP) + b.line(TOP) + b.inside(TOP),
            _ => self.leave_frame(y_top, frames, lines),
        }
    }
}

impl Frame {
    /// From the top of the frame to its first line.
    fn head(&self) -> i32 {
        self.border.line(TOP) + self.border.inside(TOP)
    }

    fn has(&self, line: &LayoutLine) -> bool {
        line.y_top_wpu >= self.top && self.bottom.is_none_or(|b| line.y_top_wpu < b)
    }
}

/// Room above a line of a flow that stands first in a column: that of the frame around it.
pub(super) fn room_above(frames: &[Frame], line: &LayoutLine) -> i32 {
    frames.iter().find(|f| f.has(line)).map_or(0, |f| f.border.outside(TOP) + f.head())
}

/// The parts of `frames` around lines that balanced columns took from a flow of text: `flow` as
/// they stood there and `placed`, moved by `dx`, as they stand now. Also the end of the last frame.
pub(super) fn frames_in_column(
    frames: &[Frame],
    flow: &[LayoutLine],
    placed: &[LayoutLine],
    dx: i32,
) -> (Vec<Frame>, Option<i32>) {
    let (mut out, mut end) = (Vec::new(), None);
    for f in frames {
        let mut inside = flow.iter().zip(placed).filter(|(line, _)| f.has(line)).map(|(_, now)| now);
        let Some(first) = inside.next() else { continue };
        let last = inside.next_back().unwrap_or(first);
        let bottom = last.y_top_wpu + last.line_height_wpu + f.border.inside(BOTTOM) + f.border.line(BOTTOM);
        let mut sides: Vec<(i32, (i32, i32))> = Vec::new();
        for &(y, (left, right)) in &f.sides {
            let Some((_, now)) = flow.iter().zip(placed).find(|(line, _)| line.y_top_wpu >= y) else { continue };
            sides.pop_if(|s| s.0 == now.y_top_wpu);
            sides.push((now.y_top_wpu, (left + dx, right + dx)));
        }
        end = Some(bottom + f.border.outside(BOTTOM) + f.border.shadow_below());
        out.push(Frame { border: f.border.clone(), sides, top: first.y_top_wpu - f.head(), bottom: Some(bottom) });
    }
    (out, end)
}

/// The border around columns (`0xD2 0x03`), measured in live WP 8.1: its lines stand half of the space between two
/// columns outside of the margins, and it takes room above and below the columns. A fill alone takes none and ends
/// at the margins.
impl ParagraphBorder {
    pub(super) fn around_columns(rv: &RawVariableFunction, doc: &Document) -> Option<Option<Arc<Self>>> {
        if (rv.group, rv.subgroup) != (0xD2, 0x03) {
            return None;
        }
        let pid = rv.prefix_ids().first().copied()?;
        let (border, fill) = read_pids(rv, doc);
        let between = match doc.wpd_prefix().filter(|p| pid == 0 || p.packet_by_id(pid).is_some()) {
            Some(prefix) => line_between_columns(prefix, pid),
            None => Some(LineStyle::system(0)),
        };
        if border.is_none() && fill.is_none() && between.is_none() {
            return Some(None);
        }
        Some(Some(Arc::new(Self { border, fill, between })))
    }

    /// Room between the text above and the first line of the columns.
    pub(super) fn above_columns(&self) -> i32 {
        self.outside(TOP) + self.line(TOP) + self.inside(TOP)
    }

    /// Room between the last line of the columns and the text below.
    pub(super) fn below_columns(&self) -> i32 {
        self.foot()
    }

    /// Draw it around `columns` (left edge and width), whose lines stand from `top` to `end`.
    pub(super) fn draw_columns(
        &self,
        columns: &[(i32, i32)],
        (top, end): (i32, i32),
        lines: &mut [LayoutLine],
        fills: &mut Vec<LayoutRect>,
        rules: &mut Vec<LayoutRule>,
    ) {
        let (Some(first), Some(last)) = (columns.first(), columns.last()) else { return };
        // The empty line behind the end of the last column does not count.
        let text = lines.iter().filter(|l| !l.glyphs.is_empty()).map(|l| l.y_top_wpu + l.line_height_wpu).max();
        let bottom = text.unwrap_or(end).clamp(top, end.max(top));
        let half = columns.get(1).map_or(0, |next| (next.0 - first.0 - first.1).max(0) / 2);
        let beside = |edge: usize| match &self.border {
            Some(b) if b.exact_spacing => i32::from(b.inside[edge]) + self.line(edge),
            Some(_) => half + self.line(edge),
            None => 0,
        };
        let x0 = first.0 - beside(LEFT);
        let y0 = top - self.line(TOP) - self.inside(TOP);
        let below = self.inside(BOTTOM) + self.line(BOTTOM) + if self.border.is_some() { self.outside(BOTTOM) / 2 } else { 0 };
        let area = LayoutRect {
            x_wpu: x0,
            y_wpu: y0,
            width_wpu: (last.0 + last.1 + beside(RIGHT) - x0).max(1),
            height_wpu: (bottom + below - y0).max(1),
            rgb: self.fill.map_or([0xFF; 3], |f| f.0),
        };
        match self.fill {
            Some((_, Some(pattern))) => {
                if let Some(line) = lines.first_mut() {
                    line.boxes.push(LayoutGraphicsBox { anchor: BoxAnchor::Paragraph, ..painted(area, Some(pattern), Vec::new()) });
                }
            }
            Some(_) => fills.push(area),
            None => {}
        }
        if let Some(border) = &self.border {
            border_rules(rules, border, &area);
            fills.extend(shadow_rects(border, &area));
        }
    }

    /// The line between two columns. WP leaves it out of its style Column All around columns, which has a line on every side.
    pub(super) fn between_columns(&self) -> Option<&LineStyle> {
        let around = self.border.as_ref().is_some_and(|b| b.edges.iter().all(Option::is_some));
        self.between.as_ref().filter(|_| !around)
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
        // Where the frame goes on on the next page there is no inner space below the last line.
        let bottom = f.bottom.unwrap_or(end + b.line(BOTTOM)).min(end + b.inside(BOTTOM) + b.line(BOTTOM));
        if end <= f.top {
            continue;
        }
        for (i, &(from, sides)) in f.sides.iter().enumerate() {
            let (first, last) = (i == 0, i + 1 == f.sides.len());
            let from = if first { f.top } else { from };
            let to = f.sides.get(i + 1).map_or(bottom, |next| next.0);
            if to <= from {
                continue;
            }
            let x0 = sides.0 - b.inside(LEFT) - b.line(LEFT);
            let x1 = sides.1 + b.inside(RIGHT) + b.line(RIGHT);
            let area = LayoutRect {
                x_wpu: x0,
                y_wpu: from,
                width_wpu: (x1 - x0).max(1),
                height_wpu: to - from,
                rgb: b.fill.map_or([0xFF; 3], |fill| fill.0),
            };
            match b.fill {
                Some((_, Some(pattern))) => {
                    let fill = painted(area, Some(pattern), Vec::new());
                    patterns.push(LayoutGraphicsBox { anchor: BoxAnchor::Paragraph, ..fill });
                }
                Some(_) => fills.push(area),
                None => {}
            }
            if let Some(between) = &b.between {
                for pair in lines.windows(2) {
                    let foot = pair[0].y_top_wpu + pair[0].line_height_wpu;
                    if pair[0].ended_by == LineBreakKind::HardReturn && pair[0].y_top_wpu >= from && pair[1].y_top_wpu < to {
                        style_rules(rules, between, false, x0, foot + b.inside(BOTTOM), x1 - x0);
                    }
                }
            }
            if let Some(border) = &b.border {
                let mut part = border.clone();
                part.edges[TOP] = part.edges[TOP].take().filter(|_| first);
                part.edges[BOTTOM] = part.edges[BOTTOM].take().filter(|_| last);
                border_rules(rules, &part, &area);
                let strips = shadow_rects(border, &area);
                let beside_end = if matches!(border.shadow.0, 2 | 3) { last } else { first };
                fills.extend(strips.into_iter().enumerate().filter(|(n, _)| *n == 0 || beside_end).map(|s| s.1));
            }
        }
    }
    patterns
}

/// [`draw`] for a cell, a column, a header or a note. Patterns go with the first line in them.
pub(super) fn draw_in_region(
    frames: Vec<Frame>,
    lines: &mut [LayoutLine],
    fills: &mut Vec<LayoutRect>,
    rules: &mut Vec<LayoutRule>,
) {
    for pattern in draw(frames, lines, fills, rules) {
        if let Some(line) = lines.iter_mut().find(|l| l.y_top_wpu >= pattern.y_wpu) {
            line.boxes.push(pattern);
        }
    }
}

/// [`draw`] for text that is known by its lines alone, as notes are: all goes with the first line
/// in a frame.
pub(super) fn draw_in_lines(frames: Vec<Frame>, lines: &mut [LayoutLine]) {
    for frame in frames {
        let (top, mut fills, mut rules) = (frame.top, Vec::new(), Vec::new());
        let patterns = draw(vec![frame], lines, &mut fills, &mut rules);
        let Some(line) = lines.iter_mut().find(|l| l.y_top_wpu >= top) else { continue };
        let paragraph = |b: LayoutGraphicsBox| LayoutGraphicsBox { anchor: BoxAnchor::Paragraph, ..b };
        let around = LayoutRect { x_wpu: 0, y_wpu: top, width_wpu: 1, height_wpu: 1, rgb: [0xFF; 3] };
        line.boxes.extend(fills.into_iter().map(|area| paragraph(painted(area, None, Vec::new()))));
        line.boxes.extend(patterns);
        line.boxes.push(paragraph(painted(around, None, rules)));
    }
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
                let room = if length > 2 * from_outside { from_outside } else { 0 };
                // Where a side is missing the lines go on to the end.
                let ends = if vertical { [TOP, BOTTOM] } else { [LEFT, RIGHT] };
                let [inset, last] = ends.map(|e| if border.edges[e].is_some() { room } else { 0 });
                let (x, y) = if vertical { (x + at, y + inset) } else { (x + inset, y + at) };
                let first_rule = rules.len();
                style_rules(rules, &own, vertical, x, y, length - inset - last);
                if n > 1 {
                    let far = matches!(edge, BOTTOM | RIGHT);
                    let part = RulePart { offset_wpu: from_outside, total_wpu: thick(edge), far, in_table: false, insets: [inset, last] };
                    rules[first_rule..].iter_mut().for_each(|r| r.part = Some(part));
                }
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
        layer: 0,
        frame: None,
        turned_caption: None,
        inline_origin: (0, 0),
    }
}
