//! Placement of graphics boxes and graphics lines in the text, in table cells, columns, headers,
//! footers, notes and other boxes.
//!
//! Positions follow what WP 8.1 stores in the `0xDF` codes it has formatted; see
//! `docs/re/23-native-graphics.md`.

use super::*;
use crate::codes::{BoxAnchor, BoxWrapType, GraphicsBoxKind, RawVariableFunction};
use super::advance::edges_wpu;
use crate::native_graphics::{BoxSpec, LineSpec, LineStyle, CONTENT_EQUATION, STYLE_EQUATION};

/// Automatic space around a box with a border, and between the border and text.
const AUTO_OUTSIDE_WPU: i32 = 200;
const AUTO_INSIDE_WPU: i32 = 100;
/// Space between a box and the caption beside, above or below it, measured in WP's PostScript.
const CAPTION_GAP_WPU: i32 = 21;
/// Boxes laid out inside the text of one box. A damaged file can make boxes contain each other.
const MAX_NESTED_BOXES: usize = 8;
/// `inline_origin` of a graphics line, which the text line only moves vertically.
const FIXED_X: i32 = i32::MIN;
/// The same at the top and the bottom for a line that is as thick as the page is high (print of `e6dc`).
const LINE_EDGE: i32 = 360;

/// A graphics code met in the text.
pub(super) enum Graphics {
    Box(Box<BoxSpec>),
    Line(LineSpec),
    BarCode(String),
}

/// Codes that [`Graphics::read`] reads.
pub(super) fn is_drawn(rv: &RawVariableFunction) -> bool {
    crate::native_graphics::is_graphics_code(rv) || (rv.group, rv.subgroup) == (0xD4, 0x30)
}

/// Where a graphics code stands.
#[derive(Clone, Copy)]
pub(super) struct Place<'a> {
    pub doc: &'a Document,
    pub state: &'a LayoutState,
    pub metrics: &'a dyn FontMetricsProvider,
    pub options: &'a LayoutOptions,
    pub token: usize,
    pub paragraph_top: i32,
    /// Top and bottom of the page area.
    pub page: (i32, i32),
    pub depth: usize,
    /// Sides of the room beside other boxes, for a box as wide as that.
    pub room: Option<(i32, i32)>,
}

pub(super) struct Placed {
    pub layout: LayoutGraphicsBox,
    /// The area text stays out of.
    pub exclusion: Option<BoxExclusion>,
    /// Size on the text line of a box or line that stands in it.
    inline: Option<(FontLineMetrics, i32)>,
    flow: Option<Flow>,
}

/// How a box or its text goes beside the boxes before it.
#[derive(Clone, Copy)]
struct Flow {
    /// 0 left, 1 right, 2 center, 3 full width.
    align: u8,
    offset: i32,
    /// Sides of the column the box stands in.
    sides: (i32, i32),
    /// How far the caption reaches out of the box: left, right, top, bottom.
    reach: [i32; 4],
}

/// Narrower room beside a box is left empty. WP 8.1 uses 170 and leaves 150.
const MIN_BOX_ROOM_WPU: i32 = 160;

impl Graphics {
    pub(super) fn read(rv: &RawVariableFunction, doc: &Document) -> Option<Self> {
        if let Some((def, content, caption)) = rv.graphics_box_full() {
            let mut spec = BoxSpec::from_def(&def);
            match def.kind {
                GraphicsBoxKind::TextBox => spec.text_pid = content,
                GraphicsBoxKind::Equation | GraphicsBoxKind::InlineEquation => spec.equation_pid = content,
                _ => spec.image_pid = content,
            }
            spec.caption_pid = caption;
            return Some(Self::Box(Box::new(spec)));
        }
        if !is_drawn(rv) {
            return None;
        }
        if let Some(digits) = crate::bar_code::digits(rv) {
            return Some(Self::BarCode(digits));
        }
        let prefix = doc.wpd_prefix()?;
        LineSpec::read(rv, prefix)
            .map(Self::Line)
            .or_else(|| BoxSpec::read(rv, prefix).map(|b| Self::Box(Box::new(b))))
    }

    pub(super) fn place(&self, at: &Place) -> Placed {
        match self {
            Self::Box(spec) => place_box(spec, at),
            Self::Line(spec) => place_line(spec, at),
            Self::BarCode(digits) => place_bar_code(digits, at),
        }
    }
}

impl Placed {
    /// The item that holds the place of the box or line in the text line.
    pub(super) fn inline_item(&self, state: &LayoutState, hyperlink_slot: Option<usize>) -> Option<PendingItem> {
        let (line_metrics, advance) = self.inline?;
        Some(PendingItem {
            token_index: self.layout.token_index,
            kind: PendingKind::HardSpace,
            sub_wpu_width: i64::from(advance) * SUB_WPU_PER_WPU,
            drawn_less_sub: 0,
            advance_wpu: advance,
            y_shift_wpu: 0,
            line_metrics,
            can_break_after: advance > 0,
            suppress_at_wrap: false,
            // No plain space: the letters behind a box begin a run of their own on the screen.
            glyph: Some((BOX_ROOM, state.effective_style_and_offset(' ').1, Decorations::default())),
            tab_meta: None,
            hyperlink_slot,
        })
    }

    /// Move the box beside or below the boxes in `others`, as WP 8.1 does: it is aligned within the
    /// first room from the left that the others leave. Without room, the place of its paragraph
    /// goes down line by line.
    pub(super) fn avoid(&mut self, others: &[BoxExclusion], g: &Graphics, at: &Place) {
        let Some(Flow { align, offset, sides, reach }) = self.flow else { return };
        let line = default_metrics_for(at.state, at.metrics).line_height_wpu.max(60);
        for _ in 0..=others.len() {
            let b = &self.layout;
            let (top, foot) = (b.y_wpu - reach[2], b.y_wpu + b.height_wpu + reach[3]);
            let beside = others.iter().filter(|o| o.y0_wpu < foot && o.y1_wpu > top);
            let taken = |o: &BoxExclusion| o.taken(sides);
            let mut start = sides.0;
            while let Some(next) = beside.clone().map(taken).find(|t| t.0 <= start && t.1 > start) {
                start = next.1;
            }
            let end = beside.clone().map(|o| taken(o).0).filter(|&x| x > start).fold(sides.1, i32::min);
            if (start, end) == sides {
                return;
            }
            if end - start >= MIN_BOX_ROOM_WPU {
                let full = align == 3;
                let shrunk = b.width_wpu + reach[0] + reach[1] > end - start;
                if full || shrunk {
                    // A box that is too wide gets the width of the room.
                    let y = b.y_wpu;
                    *self = g.place(&Place { room: Some((start, end)), ..*at });
                    self.shift_y(y - self.layout.y_wpu);
                    if full {
                        return;
                    }
                }
                let b = &self.layout;
                let width = b.width_wpu + reach[0] + reach[1];
                // The center of a room is half a unit to the right, and halves go up.
                let aligned = match align {
                    1 => end - width,
                    2 => start + (end - start - width).div_euclid(2) + 1,
                    _ => start,
                };
                // An offset takes a box into the margins of the text, but not to other boxes.
                let most = if end == sides.1 { i32::MAX } else { (end - width).max(start) };
                let least = if start == sides.0 { edges_wpu()[0].min(start) } else { start };
                let x = (aligned + offset).min(most).max(least);
                let dx = x + reach[0] - b.x_wpu;
                self.layout.shift(dx, 0);
                if let Some(e) = &mut self.exclusion {
                    e.x0_wpu += dx;
                    e.x1_wpu += dx;
                    if shrunk && end < sides.1 {
                        // Its own space stays in the room too.
                        e.x1_wpu = e.x1_wpu.min(end);
                    }
                }
                return;
            }
            let Some(free) = beside.map(|o| o.y1_wpu).min() else { return };
            self.shift_y((free - top + line - 1) / line * line);
        }
    }

    /// Bottom of the box and its caption.
    pub(super) fn foot(&self) -> i32 {
        let b = &self.layout;
        let lines = b.caption_lines.iter().map(|l| l.y_top_wpu + l.line_height_wpu);
        lines.fold(b.y_wpu + b.height_wpu, i32::max)
    }

    pub(super) fn shift_y(&mut self, dy: i32) {
        self.layout.shift(0, dy);
        if let Some(e) = &mut self.exclusion {
            e.y0_wpu += dy;
            e.y1_wpu += dy;
        }
    }
}

/// Top of the paragraph that the text at `y_top` belongs to.
pub(super) fn paragraph_top(lines: &[LayoutLine], y_top: i32) -> i32 {
    lines
        .iter()
        .rev()
        .take_while(|l| l.ended_by == LineBreakKind::SoftReturn)
        .last()
        .map_or(y_top, |l| l.y_top_wpu)
}

/// The character that holds the room of a box in its line.
const BOX_ROOM: char = '\u{a0}';

/// Move boxes in the text line to where the line put them.
pub(super) fn sync_inline_boxes(lines: &[LayoutLine], boxes: &mut [LayoutGraphicsBox]) {
    if !boxes.iter().any(|b| b.anchor == BoxAnchor::Character) {
        return;
    }
    let mut places = BTreeMap::new();
    for g in lines.iter().flat_map(|l| &l.glyphs).filter(|g| g.ch == BOX_ROOM) {
        places.entry(g.token_index).or_insert((g.x_wpu, g.baseline_y_wpu));
    }
    for b in boxes.iter_mut().filter(|b| b.anchor == BoxAnchor::Character) {
        if let Some(&(x, baseline)) = places.get(&b.token_index) {
            let dx = if b.inline_origin.0 == FIXED_X { 0 } else { x - b.inline_origin.0 };
            b.shift(dx, baseline - b.inline_origin.1);
            b.inline_origin.0 += dx;
            b.inline_origin.1 = baseline;
        }
    }
}

/// Move the boxes that lines carry to the page, and those inside their text with them.
pub(super) fn collect_boxes(lines: &mut [LayoutLine], out: &mut Vec<LayoutGraphicsBox>) {
    for l in lines {
        for b in std::mem::take(&mut l.boxes) {
            push_box(b, out);
        }
    }
}

pub(super) fn push_box(mut b: LayoutGraphicsBox, out: &mut Vec<LayoutGraphicsBox>) {
    let (token, layer) = (b.token_index, b.layer);
    let start = out.len();
    out.extend(b.frame.take().map(|f| *f));
    let mut inner = Vec::new();
    if let LayoutBoxContent::TextBox { lines } = &mut b.content {
        collect_boxes(lines, &mut inner);
    }
    collect_boxes(&mut b.caption_lines, &mut inner);
    let turned_caption = b.turned_caption.take();
    out.push(b);
    out.extend(turned_caption.map(|c| *c));
    out.extend(inner);
    out[start..].iter_mut().for_each(|b| (b.token_index, b.layer) = (token, layer));
}

/// The boxes of a table cell, a column, a header or any other text that is laid out apart.
#[derive(Default)]
pub(super) struct RegionBoxes {
    boxes: Vec<(usize, LayoutGraphicsBox)>,
    exclusions: Vec<BoxExclusion>,
    bottom: i32,
    /// Line count and top of the line that begins with boxes, before it made room for them.
    top: Option<(usize, i32)>,
    /// The row of rooms beside the boxes that the text is in.
    row: BoxRow,
    caps: Vec<super::drop_cap::PlacedCap>,
}

impl RegionBoxes {
    /// Text that runs beside the boxes `outer` of its page.
    pub(super) fn beside(outer: &[BoxExclusion]) -> Self {
        Self { exclusions: outer.to_vec(), ..Self::default() }
    }

    /// Add a graphics code. Returns the item to put in the text line, if it stands in one.
    pub(super) fn add(&mut self, g: &Graphics, at: &Place, lines: &[LayoutLine], line_is_empty: bool, y_top: i32) -> Option<PendingItem> {
        if at.depth >= 8 || at.depth > 2 && self.boxes.len() >= MAX_NESTED_BOXES {
            return None;
        }
        let line_top = match self.top {
            Some((n, y)) if n == lines.len() && line_is_empty => y,
            _ => y_top,
        };
        self.top = Some((lines.len(), line_top));
        let at = &Place { paragraph_top: paragraph_top(lines, line_top), ..*at };
        let mut placed = g.place(at);
        // A footer is laid out as if it began at the top margin and then put at the foot. So a box that
        // counts from the margin of the page belongs to the footer.
        let from_margin = matches!(g, Graphics::Box(s) if s.v_flags & 0x0F == 1);
        if let Some(origin) = at.state.footer_origin_wpu.filter(|_| placed.layout.anchor == BoxAnchor::Page && from_margin) {
            placed.layout.shift(0, origin);
            if let Some(e) = &mut placed.exclusion {
                e.y0_wpu += origin;
                e.y1_wpu += origin;
            }
            placed.layout.anchor = BoxAnchor::Paragraph;
        }
        let item = placed.inline_item(at.state, None);
        if item.is_none() {
            placed.avoid(&self.exclusions, g, at);
        }
        let mut line = lines.len();
        if at.paragraph_top < y_top {
            line = lines.iter().position(|l| l.y_top_wpu >= at.paragraph_top).unwrap_or(line);
        }
        if let Some(e) = placed.exclusion.take() {
            if placed.layout.anchor != BoxAnchor::Page {
                self.bottom = self.bottom.max(e.y1_wpu);
                self.exclusions.push(e);
            } else if !line_is_empty || y_top > 0 {
                self.exclusions.push(e);
            }
        }
        self.boxes.push((line, placed.layout));
        item
    }

    /// Margins of the next line beside the boxes.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn margins(
        &mut self,
        y_top: &mut i32,
        line_height: i32,
        page_width: i32,
        left: i32,
        right: i32,
        lines: &[LayoutLine],
        min_room: i32,
    ) -> (i32, i32) {
        constrain_margins_for_exclusions(
            &self.exclusions, y_top, line_height, page_width, left, right, lines, &mut self.row, min_room,
        )
    }

    /// Margins of the next line in the font in force.
    pub(super) fn line_margins(
        &mut self,
        state: &LayoutState,
        metrics: &dyn FontMetricsProvider,
        lines: &[LayoutLine],
        y_top: &mut i32,
    ) -> (i32, i32) {
        let (left, right) = super::drop_cap::margins(state, *y_top);
        if self.is_empty() {
            return (left, right);
        }
        let height = spaced(default_metrics_for(state, metrics).line_height_wpu, state.line_spacing_fp16);
        self.margins(y_top, height, state.page_width_wpu, left, right, lines, min_room_wpu(state, metrics))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.exclusions.is_empty()
    }

    /// Large first letters and the room they take.
    pub(super) fn add_cap(&mut self, cap: super::drop_cap::PlacedCap, area: BoxExclusion) {
        self.caps.push(cap);
        self.exclusions.push(area);
    }

    pub(super) fn take_caps(&mut self) -> Vec<super::drop_cap::PlacedCap> {
        std::mem::take(&mut self.caps)
    }

    /// Attach the boxes to the lines they stand at, so that they move and split with them.
    /// The last line grows to reach the foot of the lowest box.
    pub(super) fn finish(self, lines: &mut [LayoutLine]) -> i32 {
        if self.boxes.is_empty() || lines.is_empty() {
            return 0;
        }
        let (places, mut boxes): (Vec<usize>, Vec<_>) = self.boxes.into_iter().unzip();
        sync_inline_boxes(lines, &mut boxes);
        let last = lines.len() - 1;
        for (place, b) in places.into_iter().zip(boxes) {
            lines[place.min(last)].boxes.push(b);
        }
        let l = &mut lines[last];
        let more = (self.bottom - l.y_top_wpu - l.line_height_wpu).max(0);
        l.line_height_wpu += more;
        l.grown_wpu += more;
        more
    }
}

fn subdocument(doc: &Document, pid: u16) -> Vec<Token> {
    doc.subdocument_tokens(pid).unwrap_or_default()
}

/// What rounding can take from the width of a line.
const ROUNDED_OFF_WPU: i32 = 2;

/// Lay out the text of a box or a caption in the document's initial font.
fn box_text(at: &Place, tokens: Vec<Token>, width: i32) -> RegionLayoutOutput {
    let mut state = LayoutState::from_document(at.doc, at.options);
    state.page_width_wpu = at.state.page_width_wpu;
    state.page_height_wpu = at.state.page_height_wpu;
    // A page number in a box is that of its page.
    state.displayed_page_number = at.state.displayed_page_number;
    state.page_number_method = at.state.page_number_method;
    (state.part_numbers, state.text_numbers) = (at.state.part_numbers, at.state.text_numbers);
    let tokens = TokenBuffer::from_vec(tokens);
    layout_region_lines(
        at.doc,
        &tokens,
        0,
        tokens.len(),
        0,
        width.max(120),
        0,
        None,
        false,
        &state,
        at.metrics,
        at.options,
        None,
        at.depth + 2,
        &BlockNotes::none(at.doc, &state, at.metrics, at.options),
    )
}

fn line_right(l: &LayoutLine) -> i32 {
    l.x_start_wpu + l.width_wpu
}

/// Draw the parallel lines of a style, starting at `y0` (horizontal) or `x0` (vertical).
pub(super) fn style_rules(out: &mut Vec<LayoutRule>, style: &LineStyle, vertical: bool, x: i32, y: i32, length: i32) {
    let (mut at, total_wpu) = (0, style.thickness());
    for l in &style.lines {
        let (x, y) = if vertical { (x + at, y) } else { (x, y + at) };
        let part = (style.lines.len() > 1).then_some(RulePart { offset_wpu: at, total_wpu, far: false, in_table: false, insets: [0; 2] });
        let width = i32::from(l.width).max(1);
        // A line thicker than it is long (the rules beside pleading paper of WP 5.x) is one the other way.
        let rule = if length < width && l.dash == 0 {
            LayoutRule::new(!vertical, x, y, width, length, l.rgb)
        } else {
            LayoutRule::new(vertical, x, y, length, width, l.rgb)
        };
        out.push(LayoutRule { dash: l.dash, part, ..rule });
        at += i32::from(l.width).max(1) + i32::from(l.gap);
    }
}

fn place_line(s: &LineSpec, at: &Place) -> Placed {
    let state = at.state;
    let (left, right) = page_sides(at, s.h_flags, [s.column, s.column.saturating_add(1)]);
    let mut style = s.style.clone();
    let own = style.thickness().max(1);
    let thickness = if s.thickness == 0 { own } else { i32::from(s.thickness) };
    for l in &mut style.lines {
        let scale = |v: u16| (i64::from(v) * i64::from(thickness) / i64::from(own)).clamp(1, 0xFFFF) as u16;
        (l.width, l.gap, l.rgb) = (scale(l.width), scale(l.gap), s.rgb);
    }
    let across = right - left;
    let (top, bottom) = at.page;
    let mut length = i32::from(s.length);
    let offset = i32::from(s.h_offset);
    let gap = i32::from(if s.space[0] > 0 { s.space[0] } else { s.space[1] });
    let x = match (s.h_flags & 3, s.h_flags >> 2 & 3, s.vertical) {
        (0, 0, _) => offset,
        (_, 3, false) => {
            length = across;
            left
        }
        (_, 0, false) => left,
        (_, 1, false) => right - length,
        (_, _, false) => left + (across - length) / 2,
        (2, _, true) if state.active_columns.is_some() => {
            // Between this column and the next.
            let end = page_sides(at, 2, [s.column; 2]).1;
            let next = page_sides(at, 2, [s.column.saturating_add(1); 2]).0;
            if next > end { (end + next - thickness) / 2 } else { end + gap }
        }
        (2, _, true) | (_, 1, true) => right + gap,
        (_, 2, true) => left + (across - thickness) / 2,
        (_, _, true) => left - gap - thickness,
    };
    let edge = edges_wpu();
    if !s.vertical && x < state.page_width_wpu - edge[1] {
        length = length.min(state.page_width_wpu - edge[1] - x);
    }
    let in_text = s.v_flags & 3 == 2;
    // A rule as high as the page ends where the printer does.
    let printable = state.page_height_wpu - 2 * LINE_EDGE;
    let cut = !s.vertical && thickness > printable && printable > LINE_EDGE;
    let thickness = if cut { printable } else { thickness };
    if let [line] = style.lines.as_mut_slice() {
        line.width = line.width.min(u16::try_from(thickness).unwrap_or(u16::MAX));
    }
    let offset = i32::from(s.v_offset);
    let size = if s.vertical { length } else { thickness };
    let y = match (s.v_flags & 3, s.v_flags >> 2 & 3) {
        (0, 0) => {
            let moved = state.header_margins.map_or(0, |(set_at, now)| now - set_at);
            moved + if cut { offset.clamp(LINE_EDGE, state.page_height_wpu - LINE_EDGE - thickness) } else { offset }
        }
        (2, _) => -thickness,
        (_, 0) => top,
        (_, 1) => bottom - size,
        (_, 2) => top + (bottom - top - size) / 2,
        _ => {
            if s.vertical {
                let y = top.max(LINE_EDGE);
                length = bottom.min(state.page_height_wpu - LINE_EDGE) - y;
                y
            } else {
                top
            }
        }
    };
    let mut rules = Vec::new();
    style_rules(&mut rules, &style, s.vertical, x, y, length.max(1));
    let (w, h) = if s.vertical { (thickness, length) } else { (length, thickness) };
    let space = |i: usize| i32::from(s.space[i]);
    // A row with nothing but the line is as high as the line.
    let mut lm = default_metrics_for(state, at.metrics);
    if !s.vertical {
        // WP counts one unit less than the line is thick: 0, 1, 2, 4, 11, 23 and 59 for lines of 1, 2, 3, 5,
        // 12, 24 and 60 (print, 2027-01-01).
        let (above, below) = (thickness - 1 + space(0), space(1));
        (lm.ascender_wpu, lm.descender_wpu, lm.line_height_wpu) = (above, -below, above + below);
    }
    Placed {
        flow: None,
        // Text runs through a line at a set position.
        exclusion: None,
        layout: LayoutGraphicsBox {
            token_index: at.token,
            kind: GraphicsBoxKind::UserBox,
            wrap: BoxWrapType::NoWrapInFront,
            anchor: if in_text { BoxAnchor::Character } else { BoxAnchor::Page },
            x_wpu: x,
            y_wpu: y,
            width_wpu: w,
            height_wpu: h,
            content_x_wpu: x,
            content_y_wpu: y,
            content_w_wpu: w,
            content_h_wpu: h,
            fill_rect: None,
            fill_pattern: None,
            border_rules: rules,
            caption_lines: Vec::new(),
            content: LayoutBoxContent::TextBox { lines: Vec::new() },
            text_turns: 0,
            layer: 0,
            frame: None,
            turned_caption: None,
            inline_origin: (FIXED_X, 0),
        },
        inline: in_text.then_some((lm, 0)),
    }
}

/// A bar code stands on the baseline like a letter.
fn place_bar_code(digits: &str, at: &Place) -> Placed {
    let (w, h) = (crate::bar_code::width_wpu(digits), crate::bar_code::HEIGHT_WPU);
    let mut lm = default_metrics_for(at.state, at.metrics);
    let more = (h - lm.ascender_wpu).max(0);
    (lm.ascender_wpu, lm.line_height_wpu) = (lm.ascender_wpu + more, lm.line_height_wpu + more);
    Placed {
        flow: None,
        exclusion: None,
        layout: LayoutGraphicsBox {
            token_index: at.token,
            kind: GraphicsBoxKind::Image,
            wrap: BoxWrapType::NoWrapInFront,
            anchor: BoxAnchor::Character,
            x_wpu: 0,
            y_wpu: -h,
            width_wpu: w,
            height_wpu: h,
            content_x_wpu: 0,
            content_y_wpu: -h,
            content_w_wpu: w,
            content_h_wpu: h,
            fill_rect: None,
            fill_pattern: None,
            border_rules: Vec::new(),
            caption_lines: Vec::new(),
            content: LayoutBoxContent::Graphic(crate::bar_code::picture(digits)),
            text_turns: 0,
            layer: 0,
            frame: None,
            turned_caption: None,
            inline_origin: (0, 0),
        },
        inline: Some((lm, w)),
    }
}

/// Left and right limit for a position relative to the page, its margins or its columns.
fn page_sides(at: &Place, h_flags: u8, columns: [u8; 2]) -> (i32, i32) {
    let s = at.state;
    let own = (s.margin_left_wpu, s.page_width_wpu - s.margin_right_wpu);
    let margins = s.box_frame.unwrap_or(own);
    match (h_flags & 3, &s.active_columns) {
        (0, _) => (0, s.page_width_wpu),
        (1, _) => margins,
        (_, Some(def)) if columns[0] > 0 => {
            let all = def.resolve_columns(margins.0, s.page_width_wpu - margins.1, s.page_width_wpu);
            let get = |n: u8| all.get(usize::from(n).saturating_sub(1)).or(all.last()).copied().unwrap_or(own);
            let (first, last) = (get(columns[0]), get(columns[1]));
            (first.0, last.0 + last.1)
        }
        _ => own,
    }
}

fn place_box(s: &BoxSpec, at: &Place) -> Placed {
    let state = at.state;
    let anchor = s.anchor();
    let inline = anchor == BoxAnchor::Character;
    let full_w = s.h_flags >> 2 & 3 == 3 && !inline;
    let full_h = s.v_flags >> 2 & 3 == 3 && anchor == BoxAnchor::Page;
    // A box that belongs to a paragraph stays in the column of the paragraph.
    let (left, right) = if anchor == BoxAnchor::Page {
        page_sides(at, s.h_flags, s.columns)
    } else {
        at.room.unwrap_or_else(|| page_sides(at, 2, [0; 2]))
    };
    let room = (right - left).max(120);

    // Space between the edge of the box and its content, and around the box.
    let empty = crate::native_graphics::Border::default();
    let border = s.border.as_ref().unwrap_or(&empty);
    // A box that fits its height to its content is one line high while it has none.
    let bare = s.height.0 != 0 && s.text_pid == 0 && s.content <= 1 && s.shape.is_none() && s.image_pid == 0;
    let text = (s.text_pid != 0 || bare) && s.content != CONTENT_EQUATION;
    let auto = |given: [u16; 4], value: i32| {
        // Without its flag WP 8.1 does not use the spacing a border style stores.
        if border.exact_spacing || s.border.is_none() {
            given.map(i32::from)
        } else {
            [value; 4]
        }
    };
    // WP 8.1 leaves no space around a box that stands in a line of text, whatever its codes say.
    let outside = if inline { [0; 4] } else { auto(border.outside, AUTO_OUTSIDE_WPU) };
    let mut pad = auto(border.inside, if text { AUTO_INSIDE_WPU } else { 0 });
    for (p, e) in pad.iter_mut().zip(&border.edges) {
        *p += e.as_ref().map_or(0, LineStyle::thickness);
    }
    // The shadow takes its room from the box.
    let shadow = shadow_room(border);
    for (p, s) in pad.iter_mut().zip(shadow) {
        *p += s;
    }
    if s.style == STYLE_EQUATION && border.inside == [0; 4] {
        pad[0] += AUTO_INSIDE_WPU;
        pad[1] += AUTO_INSIDE_WPU;
        // Above and below too, but not if the box has spacing of its own, as those of WP 5.x files do (live probe).
        if !border.exact_spacing {
            pad[2] += AUTO_INSIDE_WPU;
            pad[3] += AUTO_INSIDE_WPU;
        }
    }
    let (pad_w, pad_h) = (pad[0] + pad[1], pad[2] + pad[3]);

    let mut w = if full_w { room } else { i32::from(s.width.1).max(1) };
    if anchor != BoxAnchor::Page {
        w = w.min(room);
    }
    let page_h = (at.page.1 - at.page.0).max(120);
    let mut h = if full_h { page_h } else { i32::from(s.height.1).max(1) };
    // WP cuts a page box to the area of the text if it counts from there or stands in a header (live probe, 7
    // documents, and a header of `698f`).
    if anchor == BoxAnchor::Page && (s.v_flags & 3 == 1 || state.header_margins.is_some()) {
        h = h.min(page_h);
    }
    if anchor == BoxAnchor::Page && s.h_flags & 3 == 1 {
        w = w.min(room.max(1));
    }
    // A box that is fixed to the page is kept inside the edges that the printer reaches.
    let edge = edges_wpu();
    let printable = (state.page_width_wpu - edge[0] - edge[1], state.page_height_wpu - edge[2] - edge[3]);
    let edge_applies = anchor == BoxAnchor::Page && printable.0.min(printable.1) > 2400;
    if edge_applies {
        (w, h) = (w.min(printable.0), h.min(printable.1));
    }
    let auto_w = s.width.0 != 0 && !full_w;
    let auto_h = s.height.0 != 0 && !full_h;
    // Content size, and where it stands inside the box.
    let mut size = None;
    let mut ascent = None;
    let turns = if text { s.text_turns & 3 } else { 0 };
    let mut content = if s.content == CONTENT_EQUATION {
        let (source, style) = (equation_source(at.doc, s), equation_style(at, s));
        // WP keeps the formula it has set, and so its places are used where there is one.
        let kept = at.doc.formula(s);
        let mut eq = match kept {
            Some(items) => crate::equation::layout_formula_wpu(&source, &items, &style, at.metrics),
            None => crate::equation::layout_equation_wpu(&source, &style, at.metrics),
        };
        if let Some([r, g, b, shade]) = s.equation_color {
            eq.set_color(crate::native_graphics::tint([r, g, b], shade));
        }
        w = if auto_w { eq.width_wpu + pad_w } else { w };
        h = if auto_h { eq.height_wpu + pad_h } else { h };
        ascent = Some(eq.baseline_y_wpu + pad[2] + (h - pad_h - eq.height_wpu) / 2);
        LayoutBoxContent::Equation(eq)
    } else if text {
        let tokens = subdocument(at.doc, s.text_pid);
        let sideways = turns & 1 == 1;
        // The text runs along the height of the box when it is turned sideways.
        let along = match (sideways, auto_w, auto_h) {
            (false, false, _) => w - pad_w,
            (false, true, _) => room - pad_w,
            (true, _, false) => h - pad_h,
            (true, _, true) => page_h - pad_h,
        };
        let mut out = box_text(at, tokens, along);
        let used_w = match out.lines.iter().filter(|l| !l.glyphs.is_empty()).map(line_right).max() {
            Some(right) => right.max(120),
            // A box without text does not become narrower (WP's print of a header with such a box).
            None => along,
        };
        let (tw, th) = if sideways { (out.end_y_wpu, used_w) } else { (used_w, out.end_y_wpu) };
        w = if auto_w { tw + pad_w } else { w };
        h = if auto_h { th + pad_h } else { h };
        let along = if sideways { h - pad_h } else { w - pad_w };
        if (auto_w && !sideways) || (auto_h && sideways) {
            // Widths in print are rounded, so a line that just fits needs a little more.
            out = box_text(at, subdocument(at.doc, s.text_pid), along + ROUNDED_OFF_WPU);
        }
        let deep = if sideways { w - pad_w } else { h - pad_h };
        if !(if sideways { auto_w } else { auto_h }) {
            // Lines for which there is no room are not shown, and do not count, but for the first
            // (live WP 8.1).
            let first = out.lines.first().map_or(0, |l| l.y_top_wpu);
            out.lines.retain(|l| l.y_top_wpu == first || l.y_top_wpu + l.line_height_wpu <= deep);
            out.end_y_wpu = out.lines.iter().map(|l| l.y_top_wpu + l.line_height_wpu).max().unwrap_or(0);
        }
        let free = deep - out.end_y_wpu;
        // The place is that in the box as it stands on the page, however the text is turned.
        let place = if sideways { s.content_align & 3 } else { s.content_align >> 2 & 3 };
        let dy = match (place, turns) {
            (2, _) => free / 2,
            (1, 0 | 1) | (0 | 3, 2 | 3) => free,
            _ => 0,
        };
        shift_lines_y(&mut out.lines, dy);
        if let Some(first) = out.lines.first().filter(|_| turns == 0) {
            ascent = Some(pad[2] + first.baseline_y_wpu);
        }
        super::on_page::belong_to(&mut out.lines, s.text_pid);
        LayoutBoxContent::TextBox { lines: out.lines }
    } else {
        match at.doc.graphics_packet(s.image_pid) {
            Some(g) => {
                let (nw, nh) = match s.native_size {
                    (0, _) | (_, 0) => g.decoded().natural_size_wpu(),
                    (nw, nh) => (i32::from(nw), i32::from(nh)),
                };
                let (nw, nh) = (i64::from(nw.max(1)), i64::from(nh.max(1)));
                let fit = |v: i32, num: i64, den: i64| (i64::from(v.max(1)) * num / den).clamp(1, 60_000) as i32;
                match (auto_w, auto_h) {
                    (true, true) => {
                        w = (nw.min(i64::from(room)) as i32 + pad_w).min(room);
                        h = fit(w - pad_w, nh, nw) + pad_h;
                    }
                    (true, false) => w = fit(h - pad_h, nw, nh) + pad_w,
                    (false, true) => h = fit(w - pad_w, nh, nw) + pad_h,
                    _ => {}
                }
                if auto_h {
                    h = h.min(page_h);
                }
                let (iw, ih) = ((w - pad_w).max(1), (h - pad_h).max(1));
                if s.content_align & 0x10 == 0 {
                    let high = fit(iw, nh, nw);
                    size = Some(if high <= ih { (iw, high) } else { (fit(ih, nw, nh), ih) });
                }
                LayoutBoxContent::Graphic(g.changed(s.picture_change()))
            }
            None => LayoutBoxContent::TextBox { lines: Vec::new() },
        }
    };
    (w, h) = (w.clamp(1, 60_000), h.clamp(1, 60_000));

    // The caption.
    let mut caption = Vec::new();
    // Its area on the page, and how far it goes along the side of the box.
    let (mut cap_w, mut cap_h) = (0, 0);
    let side = s.caption_flags & 3;
    let beside = side < 2;
    let cap_turns = s.caption_turns & 3;
    if s.caption_pid != 0 {
        let sideways = cap_turns & 1 == 1;
        let own = if sideways { h } else { w };
        // A length, a share of the side of the box its lines run along, or that side.
        let (kind, width) = (s.caption_width.0 & 3, i32::from(s.caption_width.1));
        let limit = match kind {
            0 if beside != sideways => width,
            0 => width.min(own),
            1 => (i64::from(own) * i64::from(width) / 0xFFFF) as i32,
            _ => own,
        }
        .max(120);
        let mut out = box_text(at, subdocument(at.doc, s.caption_pid), limit);
        if beside && !sideways {
            // What is below the end of the box is not shown.
            out.lines.retain(|l| l.y_top_wpu + l.line_height_wpu <= h || l.y_top_wpu == 0);
            out.end_y_wpu = out.end_y_wpu.min(h);
        }
        // An automatic width is no more than the text needs.
        let used = match kind {
            0 | 1 => limit,
            _ => out.lines.iter().map(line_right).max().unwrap_or(0).clamp(1, limit),
        };
        caption = std::mem::take(&mut out.lines);
        super::on_page::belong_to(&mut caption, s.caption_pid);
        (cap_w, cap_h) = if sideways { (out.end_y_wpu, used) } else { (used, out.end_y_wpu) };
    }
    let outer = s.caption_flags >> 2 & 3 == 0 && s.caption_pid != 0;
    // How far the caption reaches out of the box: left, right, top, bottom.
    let mut reach = [0; 4];
    if outer {
        reach[usize::from(side)] = if beside { cap_w } else { cap_h } + CAPTION_GAP_WPU;
    }

    let (total_w, total_h) = (w + reach[0] + reach[1], h + reach[2] + reach[3]);
    let (dx, dy) = (i32::from(s.h_offset), i32::from(s.v_offset));
    let x = reach[0]
        + if inline {
            outside[0]
        } else {
            match (s.h_flags & 3, s.h_flags >> 2 & 3) {
                (0, 0) => dx,
                (_, 1) => right - total_w + dx,
                // As in `avoid`, seen in WP's print.
                (_, 2) if anchor == BoxAnchor::Paragraph => left + (room - total_w).div_euclid(2) + 1 + dx,
                (_, 2) => left + (room - total_w) / 2 + dx,
                _ => left + dx,
            }
        };
    let y = reach[2]
        + match anchor {
            BoxAnchor::Character => 0,
            BoxAnchor::Paragraph => at.paragraph_top + dy,
            BoxAnchor::Page => match (s.v_flags & 3, s.v_flags >> 2 & 3) {
                // In a header no higher than the top margin of the page where the header was set; on
                // pages with another margin it moves with that (live probe).
                (0, 0) => at.state.header_margins.map_or(dy, |(set_at, now)| dy.max(set_at) + now - set_at),
                (_, 1) => at.page.1 - total_h + dy,
                (_, 2) => at.page.0 + (page_h - total_h) / 2 + dy,
                _ => at.page.0 + dy,
            },
        };

    let (x, y) = if edge_applies && total_w <= printable.0 && total_h <= printable.1 {
        (
            x.clamp(edge[0] + reach[0], edge[0] + printable.0 - total_w + reach[0]),
            y.clamp(edge[2] + reach[2], edge[2] + printable.1 - total_h + reach[2]),
        )
    } else {
        (x, y)
    };

    let inner = (x + pad[0], y + pad[2], (w - pad_w).max(1), (h - pad_h).max(1));
    let (cw, ch) = size.unwrap_or((inner.2, inner.3));
    let gap = |free: i32, align: u8| match align & 3 {
        0 => 0,
        1 => free,
        _ => free / 2,
    };
    let cx = inner.0 + gap(inner.2 - cw, s.content_align);
    let cy = inner.1 + gap(inner.3 - ch, s.content_align >> 2);
    if let LayoutBoxContent::TextBox { lines } = &mut content {
        for (k, l) in lines.iter_mut().enumerate() {
            shift_line_xy(l, cx, cy, k);
        }
    }

    // Beside the box the caption is aligned vertically, else horizontally.
    let align = s.caption_flags >> 4 & 3;
    // The offset is a length, or a share of the side. WP keeps the caption along the side.
    let along = |side: i32, caption: i32| {
        let free = (side - caption).max(0);
        let offset = i32::from(s.caption_offset);
        let place = if s.caption_flags & 0x40 != 0 { (side * offset + 0x4000) >> 15 } else { gap(free, align) + offset };
        place.clamp(0, free)
    };
    let position = s.caption_flags >> 2 & 3;
    let (cap_x, cap_y) = if beside {
        let y = y + along(h, cap_h);
        let x = match (side, position) {
            (0, 0) => x - cap_w - CAPTION_GAP_WPU,
            (0, 1) => x + pad[0],
            (0, _) => x - cap_w / 2,
            (_, 0) => x + w + CAPTION_GAP_WPU,
            (_, 1) => x + w - pad[1] - cap_w,
            _ => x + w - cap_w / 2,
        };
        (x, y)
    } else {
        let y = match (side, position) {
            (2, 0) => y - cap_h - CAPTION_GAP_WPU,
            (2, 1) => y + pad[2],
            (2, _) => y - cap_h / 2,
            (_, 0) => y + h + CAPTION_GAP_WPU,
            (_, 1) => y + h - pad[3] - cap_h,
            _ => y + h - cap_h / 2,
        };
        (x + along(w, cap_w), y)
    };
    for (k, l) in caption.iter_mut().enumerate() {
        shift_line_xy(l, cap_x, cap_y, k);
    }
    // A turned caption is a box of its own with turned text.
    let turned_caption = (cap_turns != 0 && !caption.is_empty()).then(|| {
        let area = LayoutRect { x_wpu: cap_x, y_wpu: cap_y, width_wpu: cap_w, height_wpu: cap_h, rgb: [0xFF; 3] };
        Box::new(LayoutGraphicsBox {
            token_index: at.token,
            wrap: s.wrap_type(),
            anchor,
            layer: s.layer.1,
            content: LayoutBoxContent::TextBox { lines: std::mem::take(&mut caption) },
            text_turns: cap_turns,
            ..super::para_border::painted(area, None, Vec::new())
        })
    });

    let mut rules = Vec::new();
    let area = LayoutRect {
        x_wpu: x + shadow[0],
        y_wpu: y + shadow[2],
        width_wpu: (w - shadow[0] - shadow[1]).max(1),
        height_wpu: (h - shadow[2] - shadow[3]).max(1),
        rgb: [0; 3],
    };
    let round = border.radius > 0 && border.has_lines();
    if !round {
        super::para_border::border_rules(&mut rules, border, &area);
    }
    let wrap = s.wrap_type();
    let frame = frame_box(border, &area, s, round).map(|f| {
        Box::new(LayoutGraphicsBox { token_index: at.token, wrap, anchor, layer: s.layer.1, ..f })
    });

    let through = matches!(wrap, BoxWrapType::NoWrapBehind | BoxWrapType::NoWrapInFront);
    let mut inline_size = None;
    let mut origin = (0, 0);
    if inline {
        let font = default_metrics_for(state, at.metrics);
        let up = match (ascent, s.v_flags >> 2 & 3) {
            (Some(a), 3) => a,
            (None, 3) => h,
            (_, 0) => font.ascender_wpu,
            // The lower edge, or the middle, is on the baseline (live WP 8.1, note 38).
            (_, 1) => h,
            _ => h / 2,
            // WP does nothing with the vertical offset of such a box (live probe, 24 documents).
        } + reach[2] + outside[2];
        let down = total_h + outside[2] + outside[3] - up;
        origin = (0, up - outside[2]);
        let mut lm = font;
        if s.v_flags & 0x20 == 0 {
            lm.ascender_wpu = up.max(0);
            lm.descender_wpu = -down.max(0);
            lm.line_height_wpu = (up.max(0) + down.max(0)).max(120);
        }
        inline_size = Some((lm, (total_w + outside[0] + outside[1]).max(60)));
    }
    let flow = (anchor == BoxAnchor::Paragraph && s.h_flags & 3 != 0).then_some(Flow {
        align: s.h_flags >> 2 & 3,
        offset: dx,
        sides: (left, right),
        reach,
    });
    Placed {
        flow,
        exclusion: (!inline && !through).then_some(BoxExclusion {
            x0_wpu: x - reach[0] - outside[0],
            // The space above a paragraph box counts too, down from the top of its paragraph.
            y0_wpu: if anchor == BoxAnchor::Page {
                y - reach[2] - outside[2]
            } else {
                (y - reach[2] - outside[2]).max(at.paragraph_top.min(y - reach[2]))
            },
            x1_wpu: x + w + reach[1] + outside[1],
            y1_wpu: y + h + reach[3] + outside[3],
            wrap,
        }),
        layout: LayoutGraphicsBox {
            token_index: at.token,
            kind: s.kind(),
            wrap,
            anchor,
            x_wpu: x,
            y_wpu: y,
            width_wpu: w,
            height_wpu: h,
            content_x_wpu: cx,
            content_y_wpu: cy,
            content_w_wpu: cw.max(1),
            content_h_wpu: ch.max(1),
            fill_rect: s.fill.filter(|_| !round).map(|rgb| LayoutRect { rgb, ..area }),
            fill_pattern: s.fill.and(s.fill_pattern),
            border_rules: rules,
            caption_lines: caption,
            content,
            text_turns: turns,
            layer: s.layer.1,
            frame,
            turned_caption,
            inline_origin: origin,
        },
        inline: inline_size,
    }
}

/// Room the shadow of a border takes: left, right, top, bottom.
fn shadow_room(border: &crate::native_graphics::Border) -> [i32; 4] {
    let depth = i32::from(border.shadow.1).min(1200);
    match border.shadow.0 {
        1 => [depth, 0, depth, 0],
        2 => [depth, 0, 0, depth],
        3 => [0, depth, 0, depth],
        4 => [0, depth, depth, 0],
        _ => [0; 4],
    }
}

/// The shadow of a box and, if its corners are round, its fill and its lines, as a picture.
fn frame_box(border: &crate::native_graphics::Border, area: &LayoutRect, s: &BoxSpec, round: bool) -> Option<LayoutGraphicsBox> {
    use crate::graphics::{rounded_rect_polygon_points, VectorGraphic, VectorPrimitive};
    let (corner, depth) = (border.shadow.0, i32::from(border.shadow.1).min(1200));
    let shadow = (1..=4).contains(&corner) && depth > 0;
    if !shadow && !round {
        return None;
    }
    let (w, h) = (area.width_wpu, area.height_wpu);
    let edge = if shadow { depth } else { 0 };
    let rect = |x: i32, y: i32, w: i32, h: i32, radius: i32, fill_rgb, stroke_rgb, stroke_wpu| VectorPrimitive::Rect {
        x, y, w: w.max(1), h: h.max(1), radius_wpu: radius.max(0), fill_rgb, stroke_rgb, stroke_wpu,
    };
    let radius = if round { i32::from(border.radius) } else { 0 };
    let mut primitives = Vec::new();
    if shadow {
        let x = if matches!(corner, 3 | 4) { 2 * edge } else { 0 };
        let y = if matches!(corner, 2 | 3) { 2 * edge } else { 0 };
        primitives.push(rect(x, y, w, h, radius, Some(border.shadow.2), None, 1));
        if s.fill.is_none() {
            // The shadow does not show through the box.
            primitives.push(rect(edge, edge, w, h, radius, Some([0xFF; 3]), None, 1));
        }
    }
    if round {
        match (s.fill, s.fill_pattern) {
            (Some(_), Some(pattern)) => primitives.push(VectorPrimitive::Shaded {
                points: rounded_rect_polygon_points(edge, edge, w, h, radius),
                x: edge,
                y: edge,
                w,
                h,
                pattern,
                raster: pattern.raster((w, h)),
            }),
            (Some(rgb), None) => primitives.push(rect(edge, edge, w, h, radius, Some(rgb), None, 1)),
            _ => {}
        }
        // Round corners need all four sides; the lines are those of the first side there is.
        let style = border.edges.iter().flatten().next()?;
        let mut from_outside = style.thickness();
        for l in &style.lines {
            let t = i32::from(l.width).max(1);
            from_outside -= t;
            let inset = edge + from_outside + t / 2;
            let less = 2 * (from_outside + t / 2);
            primitives.push(rect(inset, inset, w - less, h - less, radius - less / 2, None, Some(l.rgb), t));
            from_outside -= i32::from(l.gap);
        }
    }
    let size = LayoutRect {
        x_wpu: area.x_wpu - edge,
        y_wpu: area.y_wpu - edge,
        width_wpu: w + 2 * edge,
        height_wpu: h + 2 * edge,
        rgb: [0xFF; 3],
    };
    let picture = VectorGraphic {
        width_wpu: size.width_wpu, height_wpu: size.height_wpu, bg_rgb: None, primitives, meta_json: None,
    };
    Some(LayoutGraphicsBox {
        content: LayoutBoxContent::Graphic(picture.into()),
        ..super::para_border::painted(size, None, Vec::new())
    })
}

/// Equations have the document's initial font, whatever font is in use where they stand.
fn equation_style(at: &Place, b: &BoxSpec) -> FontStyle {
    let (family, size) = at.doc.wpd_prefix().and_then(|p| p.initial_layout_face()).unwrap_or_else(|| {
        (at.options.default_font_family.as_str().into(), at.options.default_size_50pt)
    });
    let family = at.doc.equation_face(b).map_or(family, |face| face.as_str().into());
    let size = if b.equation_size > 0 { b.equation_size.into() } else { size };
    FontStyle { family, size_50pt: size.max(50), bold: false, italic: false }
}

/// Source text of an equation box.
fn equation_source(doc: &Document, s: &BoxSpec) -> String {
    if s.text_pid == 0 {
        let bytes = doc.wpd_prefix().and_then(|p| p.graphics_data_bytes(s.equation_pid));
        return bytes.map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    }
    subdocument(doc, s.text_pid)
        .iter()
        .filter_map(|t| if t.is_line_break() { Some('\n') } else { t.to_plain_text() })
        .collect()
}
