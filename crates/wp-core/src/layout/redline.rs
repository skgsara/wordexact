//! Marks in the margin beside redlined text (File > Document > Redline Method). Places measured in
//! the PostScript of WP 8.1, see docs/re/35-format-commands.md.

use super::*;
use crate::prefs::RedlineMethod;

/// Distance of the mark from the margin, on the side of the paper's edge.
const FROM_MARGIN_WPU: i32 = 240;

/// The marks for the lines of one page: the side they stand at and how they look.
pub(super) struct Marker<'a> {
    pub(super) doc: &'a Document,
    pub(super) page_number: u32,
    pub(super) entry: &'a LayoutState,
    pub(super) font: (&'a str, u32),
    pub(super) metrics: &'a dyn FontMetricsProvider,
    pub(super) options: &'a LayoutOptions,
}

impl Marker<'_> {
    /// One mark for each baseline and margin that has redlined text. `margins` gives the margins in force at
    /// a line, as distances from the edges of the paper.
    pub(super) fn marks<'l>(
        &self,
        lines: impl Iterator<Item = &'l LayoutLine>,
        margins: impl Fn(&LayoutLine) -> (i32, i32),
    ) -> Vec<LayoutLine> {
        let (method, mark) = self.doc.redline_method();
        let left = match method {
            RedlineMethod::PrinterDependent => return Vec::new(),
            RedlineMethod::MarkLeftMargin => true,
            RedlineMethod::MarkRightMargin => false,
            RedlineMethod::MarkAlternatingMargins => self.page_number.is_multiple_of(2),
        };
        let mut out: Vec<LayoutLine> = Vec::new();
        for line in lines.filter(|l| l.glyphs.iter().any(|g| g.redline)) {
            let (from_left, from_right) = margins(line);
            let x = if left { from_left - FROM_MARGIN_WPU } else { self.entry.page_width_wpu - from_right + FROM_MARGIN_WPU };
            if !out.iter().any(|m| (m.baseline_y_wpu, m.x_start_wpu) == (line.baseline_y_wpu, x)) {
                out.extend(self.mark(mark, x, line));
            }
        }
        out
    }

    fn mark(&self, mark: char, x: i32, line: &LayoutLine) -> Option<LayoutLine> {
        let mut lines = layout_subdocument_lines(
            self.doc,
            &[Token::Char(mark)],
            self.entry,
            self.font.0,
            self.font.1,
            1,
            1,
            0,
            self.metrics,
            self.options,
            &mut false,
            None,
        );
        let mut out = lines.drain(..).next()?;
        let glyph = out.glyphs.first_mut()?;
        (glyph.x_wpu, glyph.token_index) = (x, line.start_token);
        let down = line.baseline_y_wpu - out.baseline_y_wpu;
        shift_lines_y(std::slice::from_mut(&mut out), down);
        (out.start_token, out.end_token, out.x_start_wpu) = (line.start_token, line.start_token, x);
        (out.y_top_wpu, out.line_height_wpu) = (line.y_top_wpu, line.line_height_wpu);
        Some(out)
    }
}
