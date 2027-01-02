//! The area of footnotes at the foot of a page: its height, the line above it, and notes that go on
//! on the next page. See docs/re/37-format-commands.md.

use super::boxes::style_rules;
use super::{
    layout_subdocument_lines, shift_lines_y, FontMetricsProvider, LayoutLine, LayoutOptions, LayoutRule, LayoutState,
};
use crate::codes::{FootnoteOptions, Token};
use crate::document::Document;

/// How thick WP's single line above the footnotes is: as its other single lines, in the print of 30 files.
const NOTE_LINE_THICKNESS_WPU: i32 = 16;

/// The line above the notes, for an area that starts at `top`.
pub(super) fn separator_rules(
    doc: &Document,
    options: &FootnoteOptions,
    (left, right): (i32, i32),
    top: i32,
) -> Vec<LayoutRule> {
    let mut rules = Vec::new();
    let (x, length) = options.separator_place.span(options.separator_width_wpu, left, right);
    let y = top + options.space_above_separator_wpu;
    match options.separator_line(doc).filter(|_| length > 0) {
        Some(line) if line == crate::native_graphics::LineStyle::system(0) => rules.push(LayoutRule {
            x0_wpu: x,
            y0_wpu: y,
            // A rule is drawn as long as it is, and its thickness more.
            x1_wpu: x + length - NOTE_LINE_THICKNESS_WPU,
            y1_wpu: y,
            thickness_wpu: NOTE_LINE_THICKNESS_WPU,
            rgb: [0; 3],
            dash: 0,
            part: None,
        }),
        Some(line) => style_rules(&mut rules, &line, false, x, y, length),
        None => {}
    }
    rules
}

/// WP's texts where a note goes on on the next page.
const CONTINUES: &str = "(continued...)";
const CONTINUED: &str = "(...continued)";

/// What writes them, in the font in which the note begins.
pub(super) struct Messages<'a> {
    pub(super) doc: &'a Document,
    pub(super) state: &'a LayoutState,
    pub(super) font: (&'a str, u32),
    pub(super) metrics: &'a dyn FontMetricsProvider,
    pub(super) options: &'a LayoutOptions,
}

impl Messages<'_> {
    fn line(&self, text: &str, first: &LayoutLine) -> Option<LayoutLine> {
        let begins = first.glyphs.iter().find(|g| g.baseline_y_wpu == first.baseline_y_wpu).map(|g| &g.style);
        let font = begins.map_or(self.font, |style| (style.family.as_str(), style.size_50pt));
        let tokens: Vec<Token> = text.chars().map(Token::Char).collect();
        layout_subdocument_lines(
            self.doc,
            &tokens,
            self.state,
            font.0,
            font.1,
            1,
            1,
            0,
            self.metrics,
            self.options,
            &mut false,
            None,
        )
        .into_iter()
        .next()
    }

    /// Put `(continued...)` at the right margin in place of the last line of `head`, which goes to
    /// `tail`, and a line with the number of the note and `(...continued)` in front of that.
    fn add(&self, head: &mut Vec<LayoutLine>, tail: &mut Vec<LayoutLine>) {
        let Some(first) = head.first().cloned() else { return };
        // A page so short that the messages would take the room of every line of the note goes
        // without them; otherwise the note would never end.
        let goes_on = first.glyphs.iter().map(|g| g.ch).collect::<String>().ends_with(CONTINUED);
        if goes_on && head.len() < 3 {
            return;
        }
        if let Some(mut message) = self.line(CONTINUES, &first).filter(|_| head.len() > 1) {
            let mut last = head.remove(head.len() - 1);
            let end = message.glyphs.last().map_or(0, |g| g.x_wpu + g.advance_wpu);
            let by = self.state.page_width_wpu - last.margin_right_wpu - end;
            message.glyphs.iter_mut().for_each(|g| g.x_wpu += by);
            message.x_start_wpu += by;
            let down = last.baseline_y_wpu - message.baseline_y_wpu;
            shift_lines_y(std::slice::from_mut(&mut message), down);
            (message.margin_left_wpu, message.margin_right_wpu) = (last.margin_left_wpu, last.margin_right_wpu);
            (message.y_top_wpu, message.line_height_wpu) = (last.y_top_wpu, last.line_height_wpu);
            head.push(message);
            shift_lines_y(tail, last.line_height_wpu);
            let up = -last.y_top_wpu;
            shift_lines_y(std::slice::from_mut(&mut last), up);
            tail.insert(0, last);
        }
        let Some(mut message) = self.line(CONTINUED, &first) else { return };
        // The raised number the note begins with, and the spaces before it.
        let raised = |g: &&crate::layout::PositionedGlyph| g.baseline_y_wpu < first.baseline_y_wpu;
        let spaces = first.glyphs.iter().take_while(|g| g.is_space && !raised(g)).count();
        let has_number = first.glyphs.get(spaces).is_some_and(|g| raised(&g));
        let number = first.glyphs.iter().enumerate().take_while(|(i, g)| has_number && (*i < spaces || raised(g))).map(|(_, g)| g);
        let mut glyphs: Vec<_> = number.cloned().collect();
        let start = glyphs.last().map_or(first.x_start_wpu, |g| g.x_wpu + g.advance_wpu);
        let by = start - message.glyphs.first().map_or(0, |g| g.x_wpu);
        let down = (first.baseline_y_wpu - first.y_top_wpu) - (message.baseline_y_wpu - message.y_top_wpu);
        for g in &mut glyphs {
            g.baseline_y_wpu -= first.y_top_wpu;
        }
        for mut g in message.glyphs.drain(..) {
            g.x_wpu += by;
            g.baseline_y_wpu += down - message.y_top_wpu;
            glyphs.push(g);
        }
        shift_lines_y(tail, first.line_height_wpu);
        tail.insert(
            0,
            LayoutLine { glyphs, y_top_wpu: 0, baseline_y_wpu: first.baseline_y_wpu - first.y_top_wpu, ..first },
        );
    }
}

/// Space around footnotes.
#[derive(Clone, Copy)]
pub(super) struct NoteSpace {
    /// Between two notes.
    pub(super) between: i32,
    /// Above the first note, with the separator line.
    pub(super) head: i32,
    /// This much of a note that goes on to the next page stays on the first.
    least: i32,
}

impl NoteSpace {
    pub(super) fn of(options: &FootnoteOptions, doc: &Document) -> Self {
        let line = options.separator_line(doc).map_or(0, |l| l.thickness());
        let head = options
            .space_above_separator_wpu
            .saturating_add(options.space_below_separator_wpu)
            .saturating_add(line);
        Self { between: options.space_between_notes_wpu.max(0), head, least: options.keep_together_wpu }
    }
}

/// Height of the footnote area once `notes` are added to one that is `block_h_wpu` tall.
pub(super) fn footnote_block_add(block_h_wpu: i32, notes: &[Vec<LayoutLine>], space: NoteSpace) -> i32 {
    notes.iter().fold(block_h_wpu, |h, note| {
        let top = if h == 0 { space.head } else { h.saturating_add(space.between) };
        top.saturating_add(note_height_wpu(note))
    })
}

pub(super) fn footnote_block_height_wpu(notes: &[Vec<LayoutLine>], space: NoteSpace) -> i32 {
    footnote_block_add(0, notes, space)
}

pub(super) fn note_height_wpu(lines: &[LayoutLine]) -> i32 {
    lines
        .last()
        .map(|l| (l.y_top_wpu + l.line_height_wpu).max(0))
        .unwrap_or(0)
}

/// How many lines of a note must stand on its first page so that the amount to keep together does:
/// those that are wholly in it, and at least one.
pub(super) fn least_lines(note: &[LayoutLine], keep_together_wpu: i32) -> usize {
    note.iter().take_while(|l| l.y_top_wpu + l.line_height_wpu <= keep_together_wpu).count().max(1)
}

/// Cut a note (laid out from y = 0) after the last line that fits in `avail_wpu`. With `force`
/// at least one line is placed. The second part is shifted to start at y = 0 again.
pub(super) fn split_note(
    mut lines: Vec<LayoutLine>,
    avail_wpu: i32,
    min_lines: usize,
    force: bool,
) -> (Vec<LayoutLine>, Vec<LayoutLine>) {
    let mut fitting = lines
        .iter()
        .take_while(|l| l.y_top_wpu + l.line_height_wpu <= avail_wpu)
        .count();
    if force {
        fitting = fitting.max(1);
    } else if fitting < min_lines.min(lines.len()) {
        fitting = 0;
    }
    let mut rest = lines.split_off(fitting.min(lines.len()));
    if let Some(top) = rest.first().map(|l| l.y_top_wpu) {
        shift_lines_y(&mut rest, -top);
    }
    (lines, rest)
}

/// Whether a line referring to the footnotes `new` may stand on a page that already needs
/// `block_h_wpu` for footnotes and has `avail_wpu` left below that line. As in WP 8.1 the first
/// note that does not fit must still get its amount to keep together; later ones may all move on.
pub(super) fn footnotes_allow_line(block_h_wpu: i32, new: &[Vec<LayoutLine>], space: NoteSpace, avail_wpu: i32) -> bool {
    let mut used = block_h_wpu;
    if used > avail_wpu {
        return false;
    }
    for note in new {
        let top = if used == 0 { space.head } else { used + space.between };
        let end = top.saturating_add(note_height_wpu(note));
        if end > avail_wpu {
            let least = &note[..least_lines(note, space.least).min(note.len())];
            return top + note_height_wpu(least) <= avail_wpu;
        }
        used = end;
    }
    true
}

/// Divide footnotes into the part that fits in `avail_wpu` and the part for the next page.
pub(super) fn fit_footnotes(
    notes: Vec<Vec<LayoutLine>>,
    space: NoteSpace,
    avail_wpu: i32,
    force: bool,
    message: Option<&Messages>,
) -> (Vec<Vec<LayoutLine>>, Vec<Vec<LayoutLine>>) {
    let mut placed: Vec<Vec<LayoutLine>> = Vec::new();
    let mut rest: Vec<Vec<LayoutLine>> = Vec::new();
    let mut top = space.head;
    for note in notes {
        if !rest.is_empty() {
            rest.push(note);
            continue;
        }
        let (mut head, mut tail) = split_note(note, avail_wpu - top, 1, force && placed.is_empty());
        if let Some(message) = message.filter(|_| !tail.is_empty()) {
            message.add(&mut head, &mut tail);
        }
        if !head.is_empty() {
            top = top.saturating_add(note_height_wpu(&head)).saturating_add(space.between);
            placed.push(head);
        }
        if !tail.is_empty() {
            rest.push(tail);
        }
    }
    (placed, rest)
}
