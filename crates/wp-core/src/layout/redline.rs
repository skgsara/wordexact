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

/// Whether a line has redlined text.
pub(super) fn has_redline(line: &LayoutLine) -> bool {
    line.glyphs.iter().any(|g| g.redline)
}

/// Where the redline attribute changes in `range`, and whether it is on from there.
pub(super) fn switches(doc: &Document, range: std::ops::Range<usize>, entry: &LayoutState) -> Vec<(usize, bool)> {
    let mut depth = entry.attr_counts[usize::from(Attribute::Redline.to_wpd_code())];
    let mut out = vec![(0, depth > 0)];
    for at in range.start..range.end.min(doc.tokens().len()) {
        match &doc.tokens()[at] {
            Token::AttrOn(Attribute::Redline) => depth += 1,
            Token::AttrOff(Attribute::Redline) => depth = depth.saturating_sub(1),
            _ => continue,
        }
        out.push((at, depth > 0));
    }
    out
}

impl Marker<'_> {
    /// One mark for each baseline and margin that has redlined text. `margins` gives the margins in force at
    /// a line, as distances from the edges of the paper.
    pub(super) fn marks<'l>(
        &self,
        lines: impl Iterator<Item = &'l LayoutLine>,
        redlined: impl Fn(&LayoutLine) -> bool,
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
        for line in lines.filter(|l| redlined(l)) {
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
