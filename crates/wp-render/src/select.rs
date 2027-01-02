//! What the selection covers on the page: text in reverse video, whole table cells, or a part of
//! every line (`docs/re/39-editing-selections.md`).

use crate::renderer::RenderConfig;
use wp_core::layout::{DocumentLayout, LayoutLine, LineBreakKind, PageLayout};
use wp_core::{Document, SelectShape};

pub(crate) struct Selected {
    /// In the order of the text.
    spans: Vec<(usize, usize)>,
    shape: SelectShape,
}

/// A rectangle to draw in reverse video: left, top, right and bottom.
pub(crate) struct Reversed {
    pub(crate) rect: [i32; 4],
    /// The line of the page whose text this is.
    pub(crate) line: Option<usize>,
    /// A whole cell: the lines of the table inside of it are drawn again, in the color of the paper.
    pub(crate) is_cell: bool,
}

impl Selected {
    pub(crate) fn of(doc: &Document, layout: &DocumentLayout, config: &RenderConfig) -> Option<Self> {
        let (a, b) = config.selection?;
        let shape = config.selection_shape;
        let spans = match shape {
            SelectShape::Cells => doc.cells_between(a, b).map(|block| doc.cell_ranges(&block)).unwrap_or_default(),
            _ if a == b => return None,
            _ => shape.ranges(doc, layout, a, b),
        };
        (!spans.is_empty()).then_some(Self { spans, shape })
    }

    /// Whether the letter of token `at` is selected.
    pub(crate) fn holds(&self, at: usize) -> bool {
        let next = self.spans.partition_point(|&(lo, _)| lo <= at);
        next.checked_sub(1).is_some_and(|i| at < self.spans[i].1)
    }

    /// The selected places of `page`.
    pub(crate) fn places(&self, page: &PageLayout) -> Vec<Reversed> {
        let text = |line, rect| Reversed { rect, line: Some(line), is_cell: false };
        match self.shape {
            SelectShape::Cells => {
                let inside = |at: usize| {
                    let next = self.spans.partition_point(|&(lo, _)| lo <= at);
                    next.checked_sub(1).is_some_and(|i| at <= self.spans[i].1)
                };
                page.cells().filter(|&(at, _)| inside(at)).map(|(_, rect)| Reversed { rect, line: None, is_cell: true }).collect()
            }
            SelectShape::Text => {
                let (lo, hi) = self.spans[0];
                let rects = page.selection_rects_wpu(lo, hi).into_iter();
                rects
                    .map(|r| {
                        let line = &page.lines[r.line_index];
                        let right = if goes_on(line, hi) { page.page_width_wpu - line.margin_right_wpu } else { r.x_end_wpu };
                        text(r.line_index, [r.x_start_wpu, r.y_top_wpu, right.max(r.x_end_wpu), r.y_top_wpu + r.line_height_wpu])
                    })
                    .collect()
            }
            SelectShape::Rectangle(left, right) | SelectShape::TabularColumn(left, right) => {
                let (first, last) = (self.spans[0].0, self.spans[self.spans.len() - 1].1);
                let lines = page.lines.iter().enumerate();
                lines
                    .filter(|(_, l)| l.start_token <= last && l.end_token >= first)
                    .filter_map(|(i, l)| {
                        let &(lo, hi) = self.spans.iter().find(|&&(lo, _)| lo >= l.start_token && lo <= l.end_token)?;
                        let (mut x0, mut x1) = (left, right);
                        if lo < hi {
                            x0 = x0.min(page.token_x_wpu_on_line(i, lo));
                            let end = l.glyphs.iter().rfind(|g| g.token_index < hi);
                            x1 = x1.max(end.map_or(x1, |g| g.x_wpu + g.advance_wpu));
                        }
                        Some(text(i, [x0, l.y_top_wpu, x1.max(x0 + 40), l.y_top_wpu + l.line_height_wpu]))
                    })
                    .collect()
            }
        }
    }
}

/// The selection goes on behind the end of `line`: WP then marks the line up to its right margin.
fn goes_on(line: &LayoutLine, hi: usize) -> bool {
    match line.ended_by {
        LineBreakKind::EndOfDocument => false,
        LineBreakKind::SoftReturn | LineBreakKind::SoftPage => hi >= line.end_token,
        _ => hi > line.end_token,
    }
}

#[cfg(test)]
mod tests {
    use crate::{CanvasHit, PageRenderer, RenderConfig};
    use wp_core::{Attribute, Document, Token};

    /// A click on the column of a letter puts the cursor in front of it, and a selection up to there
    /// ends there, at every zoom.
    #[test]
    fn clicks_and_selections_follow_the_letters_at_every_zoom() {
        let mut doc = Document::new();
        for word in "minimum will illicit offices filled with illustrious jigs still".split(' ') {
            doc.insert_str(word);
            doc.insert_token(Token::AttrOn(Attribute::Italic));
            doc.insert_str(" fit ");
            doc.insert_token(Token::AttrOff(Attribute::Italic));
        }
        let renderer = PageRenderer::new();
        for zoom in [50u16, 75, 90, 100, 117, 150, 183, 200] {
            let mut config = RenderConfig { width_px: 2000, height_px: 900, zoom_percent: zoom, ..Default::default() };
            config.show_margin_guides = false;
            let plain = renderer.render_with_metrics(&doc, &config);
            let rect = plain.page_rects[0];
            for line in &plain.document_layout.pages[0].lines {
                let y = rect.y + plain.scale.wpu_to_px(line.y_top_wpu + line.line_height_wpu / 2, config.dpi);
                for (i, g) in line.glyphs.iter().enumerate().skip(1).step_by(5) {
                    config.selection = Some((line.start_token, g.token_index));
                    let view = renderer.render_with_metrics(&doc, &config);
                    // The last black column of the block: the letter begins behind it.
                    let row = rect.y + view.scale.wpu_to_px(line.y_top_wpu, config.dpi);
                    let black = |x: i32| view.buffer.get_pixel(x as u32, row as u32) == [0, 0, 0, 255];
                    // On the page: its edge and shadow are black too.
                    let Some(end) = (rect.x..rect.x + rect.w).rev().find(|&x| black(x)).map(|x| x + 1) else { panic!("no block") };
                    assert_eq!(
                        plain.hit_test_point(end, y, 0),
                        CanvasHit::Document { token_index: g.token_index },
                        "zoom {zoom}, letter {i} {:?} at column {end}",
                        g.ch
                    );
                }
            }
        }
    }
}
