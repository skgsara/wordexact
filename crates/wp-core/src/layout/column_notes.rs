//! Footnotes of newspaper columns, balanced or not. WP 8.1 puts them below the text of their own column,
//! as wide as the column, all at the foot of the row of columns. See `docs/re/27-line-breaking.md`.

use super::{
    fit_footnotes, footnote_block_add, footnote_block_height_wpu, separator_rules, shift_lines_y, BlockNotes, LayoutLine,
    LayoutRule, Messages, NoteSpace, PageFit, RegionLayoutOutput,
};
use crate::codes::NoteKind;
use std::ops::Range;

/// Notes placed below columns.
#[derive(Default)]
pub(super) struct ColumnNotes {
    pub(super) lines: Vec<LayoutLine>,
    pub(super) rules: Vec<LayoutRule>,
    /// What did not fit and goes on on the next page.
    pub(super) rest: Vec<Vec<LayoutLine>>,
    /// Lines, rules and lower ends of the notes in the row that is being filled, column by column.
    row: Vec<(Range<usize>, Range<usize>, i32)>,
}

impl ColumnNotes {
    pub(super) fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.rest.is_empty()
    }

    /// Move the notes of the row of columns to its foot.
    pub(super) fn finish_row(&mut self, bottom_wpu: i32) {
        for (lines, rules, end_y) in self.row.drain(..) {
            let by = (bottom_wpu - end_y).max(0);
            shift_lines_y(&mut self.lines[lines], by);
            for rule in &mut self.rules[rules] {
                rule.y0_wpu += by;
                rule.y1_wpu += by;
            }
        }
    }

    /// Fill the column at `x` with `fill`, leaving room for the notes referred to in it, and place
    /// those below the text.
    pub(super) fn fill(
        &mut self,
        (x, width): (i32, i32),
        fit: PageFit,
        notes: &BlockNotes,
        fill: impl Fn(PageFit) -> RegionLayoutOutput,
    ) -> RegionLayoutOutput {
        let options = &notes.page_state.footnote_options;
        let space = NoteSpace::of(options, notes.doc);
        // The leading adjustment of the last line of text may reach into the notes.
        let bottom = fit.bottom_wpu() + notes.page_state.leading_wpu.max(0);
        let mut out = fill(fit);
        let mut found = notes.in_column(&out.lines, (x, width));
        let needed = footnote_block_height_wpu(&found, space);
        if needed > 0 && out.end_y_wpu.saturating_add(needed) > bottom {
            // A line whose notes do not fit goes to the next column; others make room for the notes.
            let mut block = 0;
            let mut limit = bottom;
            for line in &out.lines {
                let new = notes.in_column(std::slice::from_ref(line), (x, width));
                let with_new = footnote_block_add(block, &new, space);
                if !new.is_empty() && line.y_top_wpu + line.line_height_wpu + with_new > bottom {
                    limit = line.y_top_wpu;
                    break;
                }
                block = with_new;
            }
            let limit = limit.min(bottom - block);
            let less = fill(PageFit { footnotes_h_wpu: (fit.max_y_wpu - limit).max(0), ..fit });
            if !less.lines.is_empty() {
                found = notes.in_column(&less.lines, (x, width));
                out = less;
            }
        }
        if found.is_empty() {
            return out;
        }
        let messages = Messages {
            doc: notes.doc,
            state: &notes.page_state,
            font: (notes.initial_font_family, notes.initial_size_50pt),
            metrics: notes.metrics,
            options: notes.options,
        };
        let messages = Some(&messages).filter(|_| options.continued_message);
        let (placed, rest) = fit_footnotes(found, space, bottom - out.end_y_wpu, false, messages);
        self.rest.extend(rest);
        if placed.is_empty() {
            return out;
        }
        let text_end = (out.end_y_wpu - notes.page_state.leading_wpu.max(0)).max(0);
        let (first_line, first_rule) = (self.lines.len(), self.rules.len());
        self.rules.extend(separator_rules(notes.doc, options, (x, x + width), text_end));
        let mut y = text_end + space.head;
        for mut lines in placed {
            let height = super::note_height_wpu(&lines);
            shift_lines_y(&mut lines, y);
            self.lines.append(&mut lines);
            y = y.saturating_add(height).saturating_add(space.between);
        }
        out.end_y_wpu = y - space.between;
        if !options.below_text {
            self.row.push((first_line..self.lines.len(), first_rule..self.rules.len(), out.end_y_wpu));
        }
        out
    }
}

impl BlockNotes<'_> {
    /// The footnotes referred to on `lines`, laid out to stand below a column.
    pub(super) fn in_column(&self, lines: &[LayoutLine], column: (i32, i32)) -> Vec<Vec<LayoutLine>> {
        self.on_lines(lines)
            .into_iter()
            .filter(|n| n.kind == NoteKind::Footnote)
            .map(|n| self.footnote_lines(n, &mut false, Some(column)))
            .filter(|l| !l.is_empty())
            .collect()
    }
}
