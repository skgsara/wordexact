//! Numbers beside the lines (Format > Line > Numbering). Rules measured in the PostScript of
//! WP 8.1; see `docs/re/35-format-commands.md`.

use super::*;
use crate::codes::{ColumnType, RawVariableFunction};
use crate::line_number::LineNumbering;
use std::ops::Range;

/// Leftmost place the printer of a new document can print at; no number starts further left.
const PRINTER_LEFT_EDGE_WPU: i32 = 348;

/// Line numbering at a place of the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LineNumbers {
    /// The last Line Numbering code while it is on.
    def: Option<Arc<LineNumbering>>,
    method: PageNumberMethod,
    /// The last number set, which a page or a code that turns numbering on starts from.
    start: u32,
    next: u32,
}

impl Default for LineNumbers {
    fn default() -> Self {
        Self { def: None, method: PageNumberMethod::default(), start: 1, next: 1 }
    }
}

pub(super) fn is_code(rv: &RawVariableFunction) -> bool {
    matches!((rv.group, rv.subgroup), (0xD3, 0x12) | (0xD8 | 0xD9 | 0xDB | 0xDC, 0x09))
}

impl LineNumbers {
    pub(super) fn is_on(&self) -> bool {
        self.def.is_some()
    }

    /// Take over a line numbering code. `false` for other codes.
    pub(super) fn read(&mut self, rv: &RawVariableFunction) -> bool {
        if !is_code(rv) {
            return false;
        }
        if let Some(def) = rv.line_numbering() {
            if def.on && self.def.is_none() {
                self.next = self.start;
            }
            self.def = def.on.then(|| Arc::new(def));
        } else if let Some(n) = rv.line_number_set() {
            (self.start, self.next) = (n.into(), n.into());
        } else if let Some(method) = rv.line_number_method() {
            self.method = method;
        } else if let Some(step) = rv.line_number_step() {
            self.next = self.next.saturating_add_signed(step).max(1);
        }
        true
    }
}

/// A page whose lines may get numbers.
pub(super) struct NumberedPage<'a> {
    pub(super) entry: &'a LayoutState,
    /// Line numbering at the end of the page, as the page layout saw the codes.
    pub(super) end: &'a LineNumbers,
    /// How deep the page starts inside text kept for Undo.
    pub(super) undone: usize,
    pub(super) tokens: Range<usize>,
    pub(super) lines: &'a [LayoutLine],
    pub(super) endnote_lines: &'a [LayoutLine],
}

/// Where a line stands.
#[derive(Clone, Default)]
struct Place {
    /// Row code of the table row.
    row: Option<usize>,
    columns: Option<Rc<(ColumnType, Vec<(i32, i32)>)>>,
}

/// What changes at a token.
enum Change {
    Place(Place),
    /// A line numbering code.
    Code(RawVariableFunction),
    /// Margins with the adjustment of Paragraph Format.
    Margin(i32, i32),
}

fn changes(doc: &Document, page: &NumberedPage) -> Vec<(usize, Change)> {
    let tokens = doc.tokens();
    let entry = page.entry;
    let resolve = |def: &ColumnDef, left: i32| {
        let columns = def.resolve_columns(left, entry.margin_right_wpu, entry.page_width_wpu);
        Rc::new((def.col_type, columns))
    };
    let mut place = Place { row: None, columns: entry.active_columns.as_ref().map(|d| resolve(d, entry.margin_left_wpu)) };
    let (mut left, mut right, mut format) = (entry.margin_left_wpu, entry.margin_right_wpu, entry.para_format);
    let mut out = vec![(0, Change::Place(place.clone())), (0, Change::Margin(left + format.left, right + format.right))];
    // A table that goes on from the page before is laid out from its first code on.
    let table = entry.table_resume.as_ref().map(|t| t.table_start_tok);
    let from = table.unwrap_or(page.tokens.start).min(page.tokens.start);
    let mut undone = page.undone;
    for at in from..page.tokens.end.min(tokens.len()) {
        match &*tokens[at].typed() {
            Token::RawFixed { code: 0xF1, payload } if at >= page.tokens.start => match payload.first() {
                Some(0) => undone += 1,
                Some(1) => undone = undone.saturating_sub(1),
                _ => {}
            },
            _ if undone > 0 => {}
            Token::MarginLeft(w) if at >= page.tokens.start => {
                left = w.0 + entry.bound[0];
                out.push((at, Change::Margin(left + format.left, right + format.right)));
            }
            Token::MarginRight(w) if at >= page.tokens.start => {
                right = w.0 + entry.bound[1];
                out.push((at, Change::Margin(left + format.left, right + format.right)));
            }
            Token::RawVariable(rv) => {
                if rv.is_table_row() {
                    place.row = Some(at);
                    out.push((at, Change::Place(place.clone())));
                } else if rv.is_table_off() {
                    place.row = None;
                    out.push((at, Change::Place(place.clone())));
                } else if let Some(def) = rv.column_def_info() {
                    place.columns = def.map(|d| resolve(&d, left));
                    out.push((at, Change::Place(place.clone())));
                } else if at >= page.tokens.start {
                    if is_code(rv) {
                        out.push((at, Change::Code(rv.clone())));
                    } else if format.read(rv) {
                        out.push((at, Change::Margin(left + format.left, right + format.right)));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Margins from tokens on, as distances from the edges of the paper, for marks beside the lines:
/// those of the page, or `None` in columns, which have their own. In table cells they are not the
/// margins of the line.
pub(super) fn margins(doc: &Document, page: &NumberedPage) -> Vec<(usize, Option<(i32, i32)>)> {
    let (mut sides, mut in_columns) = ((0, 0), false);
    let mut out = Vec::new();
    for (at, change) in changes(doc, page) {
        match change {
            Change::Margin(left, right) => sides = (left, right),
            Change::Place(place) => in_columns = place.columns.is_some() && place.row.is_none(),
            Change::Code(_) => continue,
        }
        out.push((at, (!in_columns).then_some(sides)));
    }
    out
}

/// A line that has nothing but codes in it.
pub(super) fn is_blank(line: &LayoutLine, tokens: &TokenBuffer) -> bool {
    line.glyphs.is_empty()
        && !(line.start_token..line.end_token.min(tokens.len())).any(|i| match &tokens[i] {
            Token::Tab => true,
            Token::RawVariable(rv) => rv.group == 0xE0,
            t => !t.is_line_break() && t.to_plain_text().is_some(),
        })
}

/// The numbers beside the lines of a page. `next` gets the numbering the next page starts with.
pub(super) fn number_lines(
    doc: &Document,
    page: &NumberedPage,
    next: &mut LineNumbers,
    (family, size_50pt): (&str, u32),
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> Vec<LayoutLine> {
    let mut now = page.entry.line_numbers.clone();
    if !now.is_on() && *page.end == now {
        *next = now;
        return Vec::new();
    }
    if now.def.as_ref().is_some_and(|d| d.restart_each_page) {
        now.next = now.start;
    }
    let tokens = doc.tokens();
    let changes = changes(doc, page);
    let mut done = 0;
    let (mut place, mut margin) = (Place::default(), page.entry.margin_left_wpu);
    let mut last_row = None;
    let mut out = Vec::new();
    // The endnotes start on the empty line behind the text.
    let notes_top = page.endnote_lines.first().map(|l| l.y_top_wpu);
    let text = page.lines.iter().filter(|l| !(l.glyphs.is_empty() && Some(l.y_top_wpu) == notes_top));
    for (line, is_note) in text.map(|l| (l, false)).chain(page.endnote_lines.iter().map(|l| (l, true))) {
        // Codes in front of the text of a line count for that line.
        let at = if is_note { page.tokens.end } else { line.glyphs.first().map_or(line.end_token, |g| g.token_index) };
        while done < changes.len() && (changes[done].0 < at || done < 2) {
            match &changes[done].1 {
                Change::Place(p) => place = p.clone(),
                Change::Margin(m, _) => margin = *m,
                Change::Code(rv) => {
                    now.read(rv);
                }
            }
            done += 1;
        }
        // One number for a table row, beside the first line of its first cell.
        if place.row.is_some() && place.row == last_row {
            continue;
        }
        last_row = place.row;
        let Some(def) = now.def.clone() else { continue };
        let (mut edge, mut left) = (0, margin);
        if let Some(columns) = place.columns.as_deref().filter(|_| !is_note) {
            let nth = columns.1.iter().rposition(|(x, _)| *x <= line.x_start_wpu.max(line.margin_left_wpu)).unwrap_or(0);
            if nth > 0 {
                if !def.all_columns || !matches!(columns.0, ColumnType::Newspaper | ColumnType::BalancedNewspaper) {
                    continue;
                }
                let before = columns.1[nth - 1];
                left = columns.1[nth].0;
                edge = left - (left - before.0 - before.1) / 2;
            }
        }
        if !def.count_blank_lines && !is_note && is_blank(line, tokens) {
            continue;
        }
        let number = now.next;
        now.next = number.saturating_add(1);
        let first = u32::from(def.first);
        if number < first || !(number - first).is_multiple_of(u32::from(def.interval.max(1))) {
            continue;
        }
        let position = i32::from(def.position_wpu);
        let right = if def.from_margin { left - position } else { edge + position };
        let text = now.method.format_number(number);
        let style = NumberStyle { def: &def, family, size_50pt, entry: page.entry };
        out.push(style.line(doc, &text, right, edge.max(PRINTER_LEFT_EDGE_WPU), line, metrics, options));
    }
    // Codes behind the last line, in front of a page break for instance.
    for (_, change) in &changes[done.min(changes.len())..] {
        if let Change::Code(rv) = change {
            now.read(rv);
        }
    }
    *next = now;
    out
}

struct NumberStyle<'a> {
    def: &'a LineNumbering,
    family: &'a str,
    size_50pt: u32,
    entry: &'a LayoutState,
}

impl NumberStyle<'_> {
    #[allow(clippy::too_many_arguments)]
    fn line(
        &self,
        doc: &Document,
        text: &str,
        right: i32,
        leftmost: i32,
        beside: &LayoutLine,
        metrics: &dyn FontMetricsProvider,
        options: &LayoutOptions,
    ) -> LayoutLine {
        let mut state = self.entry.clone();
        state.base_family = self.family.into();
        state.base_size_50pt = self.size_50pt;
        state.attr_counts = [0; 18];
        state.text_color_rgb = [0; 3];
        state.text_shading_pct = 100;
        state.highlight_rgb = None;
        state.letter_word_spacing = (100, 100);
        state.fixed_line_wpu = 0;
        if let Some(font) = &self.def.font {
            let face = doc.wpd_prefix().and_then(|p| p.packet_by_id(font.face_pid)).and_then(|p| p.layout_face());
            if let Some(face) = face {
                state.base_family = face.into();
            }
            state.base_size_50pt = u32::from(font.size_50pt).max(50);
            state.text_color_rgb = font.rgb;
            state.text_shading_pct = font.shade_pct.min(100);
            for (code, count) in state.attr_counts.iter_mut().enumerate() {
                *count = ((font.attributes >> code) & 1) as u16;
            }
        }
        let items: Vec<PendingItem> =
            text.chars().map(|c| make_char_pending_item(beside.start_token, c, &state, metrics, options, None)).collect();
        let width: i32 = items.iter().map(|i| i.advance_wpu).sum();
        let x = (right - width).max(leftmost);
        let (mut lines, mut y) = (Vec::with_capacity(1), beside.y_top_wpu);
        finalize_line_into(
            &mut lines,
            &mut y,
            self.entry.page_width_wpu,
            items.into(),
            beside.start_token,
            beside.start_token,
            x,
            0,
            Justification::Left,
            65_536,
            LineBreakKind::EndOfDocument,
            default_metrics_for(&state, metrics),
            None,
            &mut None,
        );
        let mut line = lines.remove(0);
        // On the baseline of its line, whatever the size of the number.
        let down = beside.baseline_y_wpu - line.baseline_y_wpu;
        shift_lines_y(std::slice::from_mut(&mut line), down);
        line.y_top_wpu = beside.y_top_wpu;
        line.line_height_wpu = beside.line_height_wpu;
        line
    }
}
