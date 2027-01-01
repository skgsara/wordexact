//! Line ends of plain paragraphs, kept from one layout to the next.
//!
//! WP keeps the soft returns of a paragraph in the document, so after an edit that moves the page
//! breaks it only has to count lines. Here a "run" is what the layout made of a stretch of plain
//! characters that it met with an empty line and that a hard return ends: where each line ended,
//! how high it is and where its baseline lies. A later layout that meets the same characters in
//! the same state places the lines without measuring a character.
//!
//! What must stay true:
//! - A run holds only `Token::Char` and its closing `Token::HardReturn`. `KeptLines::edit` drops
//!   a run when an edit touches it and moves the runs behind the edit.
//! - A run is used only with the state it was made in, the same margins, justification and line
//!   spacing, and none of the things around it that change lines: boxes, columns, cells, notes,
//!   borders, hyperlinks, merge codes, kerning (`layout_single_page` asks for all of them before
//!   it starts or uses a run).
//! - Every line of a run starts as a page would start there: the words that the layout carried
//!   over from the line before fit on it (`layout_single_page` gives up a run otherwise). So a
//!   run can be entered at any of its lines, by a page that starts there or by a layout that has
//!   measured the lines before.
//! - Lines placed from a run have no glyphs. A page that holds one must not be shown
//!   (`SinglePageOutcome::sparse`).

use super::*;

/// Lines kept at most. At about 45 lines a page this is far beyond any document that fits in the
/// memory of the program; beyond it everything is forgotten and kept anew.
const MAX_LINES: usize = 1 << 18;
/// States kept at most. A document whose plain paragraphs meet more states than this gains little.
const MAX_KINDS: usize = 64;
/// Line shapes kept at most.
const MAX_SHAPES: usize = 1 << 10;

/// Margins, justification and line spacing of the line that starts a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LineFrame {
    pub(super) left: i32,
    pub(super) right: i32,
    pub(super) just: Justification,
    pub(super) spacing_fp16: u32,
}

/// Height before line spacing, height and baseline below the top of a line.
type Shape = [i32; 3];

/// One line of a run. Token numbers count from the first token of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct KeptLine {
    /// Where the next line starts; behind the hard return for the last line.
    next: u32,
    /// The token the layout looked at when it ended the line, less `next`.
    seen: i16,
    /// The end of the line as `LayoutLine::end_token` has it, less `next`.
    end: i16,
    shape: u16,
}

/// A line of a run as the layout places it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PlacedLine {
    pub(super) seen: usize,
    pub(super) next: usize,
    pub(super) end: usize,
    pub(super) raw_height_wpu: i32,
    pub(super) height_wpu: i32,
    pub(super) baseline_wpu: i32,
    pub(super) last: bool,
}

#[derive(Debug, Clone)]
struct Run {
    start: usize,
    kind: u16,
    lines: Box<[KeptLine]>,
}

impl Run {
    /// The hard return that ends the run.
    fn last(&self) -> usize {
        self.start + self.lines.last().map_or(0, |l| l.next as usize).saturating_sub(1)
    }
}

/// A run while the layout makes it.
#[derive(Debug)]
pub(super) struct NewRun {
    start: usize,
    frame: LineFrame,
    /// `Indents::first_line` when the run started; the only part of the state that plain
    /// characters change.
    first_line: bool,
    lines: Vec<(usize, usize, usize, Shape)>,
}

impl NewRun {
    pub(super) fn new(start: usize, frame: LineFrame, first_line: bool) -> Self {
        Self { start, frame, first_line, lines: Vec::new() }
    }

    /// Take over the line just made. `false` if it is not one that can be kept.
    pub(super) fn add(&mut self, line: &LayoutLine, seen: usize, next: usize, raw_height_wpu: i32, last: bool) -> bool {
        let ended = if last { LineBreakKind::HardReturn } else { LineBreakKind::SoftReturn };
        let plain = line.ended_by == ended && line.tab_ends.is_empty() && line.boxes.is_empty() && line.grown_wpu == 0;
        let forward = next > self.lines.last().map_or(self.start, |l| l.1);
        if !plain || !forward {
            return false;
        }
        let shape = [raw_height_wpu, line.line_height_wpu, line.baseline_y_wpu - line.y_top_wpu];
        self.lines.push((seen, next, line.end_token, shape));
        true
    }

    /// Take over a line placed from another run, which this one goes on with.
    pub(super) fn add_placed(&mut self, l: &PlacedLine) {
        self.lines.push((l.seen, l.next, l.end, [l.raw_height_wpu, l.height_wpu, l.baseline_wpu]));
    }
}

/// The state with the parts set aside that differ from page to page and that no plain character reads.
struct PageBound(u32, PartNumbers, (u32, PartNumbers), Option<usize>);

impl PageBound {
    fn take(state: &mut LayoutState) -> Self {
        Self(
            std::mem::take(&mut state.displayed_page_number),
            std::mem::take(&mut state.part_numbers),
            std::mem::take(&mut state.text_numbers),
            state.forced_page_at.take(),
        )
    }

    fn put_back(self, state: &mut LayoutState) {
        state.displayed_page_number = self.0;
        state.part_numbers = self.1;
        state.text_numbers = self.2;
        state.forced_page_at = self.3;
    }
}

/// The runs of a document, in the order of their first tokens.
#[derive(Debug, Clone, Default)]
pub(super) struct KeptLines {
    runs: Vec<Run>,
    /// States and frames that runs were made in. `LayoutState` without what `PageBound` takes.
    kinds: Vec<(LayoutState, LineFrame)>,
    shapes: Vec<Shape>,
    lines: usize,
}

impl KeptLines {
    /// Number of the state and frame, if runs were made in them. The last ones used come first.
    fn kind_of(&self, state: &mut LayoutState, frame: LineFrame) -> Option<u16> {
        let bound = PageBound::take(state);
        let found = self.kinds.iter().rposition(|(s, f)| *f == frame && s == state);
        bound.put_back(state);
        found.map(|k| k as u16)
    }

    /// The run with a line that starts at `start`, made in `state`: the run, that line and the
    /// number of its lines. `frame` is the frame of the line that starts here.
    pub(super) fn find(&self, start: usize, state: &mut LayoutState, frame: LineFrame) -> Option<(usize, usize, usize)> {
        let at = self.runs.partition_point(|r| r.start <= start).checked_sub(1)?;
        let run = &self.runs[at];
        let (s, f) = self.kinds.get(usize::from(run.kind))?;
        let first = if run.start == start {
            if *f != frame {
                return None;
            }
            0
        } else {
            // A later line: it has the margins, justification and spacing that the state gives
            // to every line but the first of a paragraph.
            let (left, right) = state.line_margins();
            let given = LineFrame { left, right, just: state.justification, spacing_fp16: state.line_spacing_fp16 };
            if state.indents.first_line || given != frame {
                return None;
            }
            let offset = u32::try_from(start - run.start).ok()?;
            run.lines.binary_search_by_key(&offset, |l| l.next).ok().filter(|i| i + 1 < run.lines.len())? + 1
        };
        let bound = PageBound::take(state);
        let first_line = std::mem::replace(&mut state.indents.first_line, s.indents.first_line);
        let same = s == state;
        state.indents.first_line = first_line;
        bound.put_back(state);
        (same && (first > 0 || first_line == s.indents.first_line)).then_some((at, first, run.lines.len()))
    }

    /// Line `i` of the run that `find` gave.
    pub(super) fn line(&self, run: usize, i: usize) -> PlacedLine {
        let run = &self.runs[run];
        let l = run.lines[i];
        let next = run.start + l.next as usize;
        let [raw_height_wpu, height_wpu, baseline_wpu] = self.shapes[usize::from(l.shape)];
        PlacedLine {
            seen: next.wrapping_add_signed(isize::from(l.seen)),
            next,
            end: next.wrapping_add_signed(isize::from(l.end)),
            raw_height_wpu,
            height_wpu,
            baseline_wpu,
            last: i + 1 == run.lines.len(),
        }
    }

    /// Keep a finished run. `state` is the state at its hard return.
    pub(super) fn keep(&mut self, run: NewRun, state: &mut LayoutState) {
        if self.lines + run.lines.len() > MAX_LINES || self.kinds.len() >= MAX_KINDS || self.shapes.len() + run.lines.len() > MAX_SHAPES {
            *self = Self::default();
        }
        let mut lines = Vec::with_capacity(run.lines.len());
        for &(seen, next, end, shape) in &run.lines {
            let shape_at = self.shapes.iter().rposition(|s| *s == shape).unwrap_or_else(|| {
                self.shapes.push(shape);
                self.shapes.len() - 1
            });
            let back = |tok: usize| i16::try_from(tok as i64 - next as i64).ok();
            let (Ok(next), Some(seen), Some(end)) = (u32::try_from(next - run.start), back(seen), back(end)) else {
                return;
            };
            lines.push(KeptLine { next, seen, end, shape: shape_at as u16 });
        }
        let first_line = std::mem::replace(&mut state.indents.first_line, run.first_line);
        let kind = self.kind_of(state, run.frame).unwrap_or_else(|| {
            let bound = PageBound::take(state);
            self.kinds.push((state.clone(), run.frame));
            bound.put_back(state);
            (self.kinds.len() - 1) as u16
        });
        state.indents.first_line = first_line;
        let new = Run { start: run.start, kind, lines: lines.into() };
        self.lines += new.lines.len();
        // Runs that start at a later line of this paragraph are part of the new one.
        let last = new.last();
        let at = self.runs.partition_point(|r| r.start < new.start);
        let behind = self.runs[at..].partition_point(|r| r.start <= last);
        self.lines -= self.runs[at..at + behind].iter().map(|r| r.lines.len()).sum::<usize>();
        self.runs.splice(at..at + behind, [new]);
    }

    /// The tokens from `lo` to `old_end` were replaced, and those behind moved by `delta`.
    pub(super) fn edit(&mut self, lo: usize, old_end: usize, delta: isize) {
        let mut lines = 0;
        self.runs.retain_mut(|r| {
            if r.start > old_end {
                r.start = r.start.wrapping_add_signed(delta);
            } else if r.last() >= lo {
                return false;
            }
            lines += r.lines.len();
            true
        });
        self.lines = lines;
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> (usize, usize) {
        (self.runs.len(), self.lines)
    }
}
