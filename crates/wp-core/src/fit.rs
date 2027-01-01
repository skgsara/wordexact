//! Format > Make It Fit: shrink or stretch a document to a number of pages.
//!
//! Seen in live WP 8.1 (docs/re/32-format-menu-codes.md): for 70 short lines that filled two
//! pages and were to fill one, WP wrote a font size code (`0xD4 0x1B`, 12 pt to 9.7 pt) and a
//! line spacing code (`0xD3 0x01`, 1 to 0.8086) at the start of the document. Both values are
//! the old ones times the same factor. How WP arrives at its factor is not known; wordexact
//! takes the factor nearest to 1 that gives the wanted number of pages in its own layout.

use crate::codes::{RawVariableFunction, Token};
use crate::document::Document;
use crate::units::Wpu;

/// The "Items to Adjust" of WP's Make It Fit dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FitItems {
    pub left_margin: bool,
    pub right_margin: bool,
    pub top_margin: bool,
    pub bottom_margin: bool,
    pub font_size: bool,
    pub line_spacing: bool,
}

impl Default for FitItems {
    /// As WP's dialog opens: font size and line spacing.
    fn default() -> Self {
        Self {
            left_margin: false,
            right_margin: false,
            top_margin: false,
            bottom_margin: false,
            font_size: true,
            line_spacing: true,
        }
    }
}

/// Why a document was not fitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitError {
    NothingToAdjust,
    /// No factor between a half and two gives the wanted number of pages.
    OutOfRange,
}

/// Smallest and largest factor tried, in thousandths.
const FACTORS: (u32, u32) = (500, 2000);
/// A margin is not made smaller than a quarter of an inch.
const MIN_MARGIN_WPU: i32 = 300;

fn scaled(value: u32, permille: u32) -> u32 {
    ((u64::from(value) * u64::from(permille) + 500) / 1000) as u32
}

impl Document {
    /// This document with the adjusted items times `permille / 1000`, set at its start.
    /// `size_50pt` and `spacing_fp16` are the font size and line spacing in force there.
    pub fn fitted(&self, permille: u32, items: &FitItems, size_50pt: u32, spacing_fp16: u32) -> Document {
        let mut doc = self.clone();
        doc.apply_fit(permille, items, size_50pt, spacing_fp16);
        doc
    }

    /// [`Self::fitted`] in place.
    pub fn apply_fit(&mut self, permille: u32, items: &FitItems, size_50pt: u32, spacing_fp16: u32) {
        let doc = self;
        let back = doc.cursor();
        let before = doc.tokens().len();
        let page = *doc.page();
        doc.set_cursor(doc.min_cursor());
        if items.font_size {
            doc.insert_font_size(scaled(size_50pt, permille).max(50));
        }
        if items.line_spacing {
            let fp16 = scaled(spacing_fp16, permille).max(0x2000);
            doc.insert_token(Token::RawVariable(RawVariableFunction::line_spacing(fp16)));
        }
        let margin = |m: Wpu| Wpu((scaled(m.0.max(0) as u32, permille) as i32).max(MIN_MARGIN_WPU.min(m.0)));
        for (wanted, token) in [
            (items.left_margin, Token::MarginLeft(margin(page.margin_left))),
            (items.right_margin, Token::MarginRight(margin(page.margin_right))),
            (items.top_margin, Token::MarginTop(margin(page.margin_top))),
            (items.bottom_margin, Token::MarginBottom(margin(page.margin_bottom))),
        ] {
            if wanted {
                doc.insert_margin(token);
            }
        }
        let added = doc.tokens().len().saturating_sub(before);
        doc.set_cursor(back + added);
    }
}

/// The document fitted to `desired` pages, and the factor in thousandths that did it.
/// `pages` lays a document out and counts its pages. A document that has the wanted number of
/// pages already comes back unchanged with the factor 1000.
pub fn make_it_fit(
    doc: &Document,
    desired: usize,
    items: &FitItems,
    size_50pt: u32,
    spacing_fp16: u32,
    pages: &dyn Fn(&Document) -> usize,
) -> Result<(Document, u32), FitError> {
    let now = pages(doc);
    if now == desired {
        return Ok((doc.clone(), 1000));
    }
    let margins = items.left_margin || items.right_margin || items.top_margin || items.bottom_margin;
    if !(items.font_size || items.line_spacing || margins) {
        return Err(FitError::NothingToAdjust);
    }
    let count = |permille: u32| pages(&doc.fitted(permille, items, size_50pt, spacing_fp16));
    // The number of pages grows with the factor. `good` has the wanted number (or is on the
    // right side of it), `bad` is nearer to 1 and has not.
    let (mut good, mut bad, fits): (u32, u32, &dyn Fn(usize) -> bool) = if now > desired {
        (FACTORS.0, 1000, &|n| n <= desired)
    } else {
        (FACTORS.1, 1000, &|n| n >= desired)
    };
    if !fits(count(good)) {
        return Err(FitError::OutOfRange);
    }
    while good.abs_diff(bad) > 1 {
        let mid = (good + bad) / 2;
        if fits(count(mid)) {
            good = mid;
        } else {
            bad = mid;
        }
    }
    Ok((doc.fitted(good, items, size_50pt, spacing_fp16), good))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{layout_document_pages, FallbackMetrics, LayoutOptions};

    fn pages(doc: &Document) -> usize {
        layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default()).pages.len()
    }

    fn lines(n: usize) -> Document {
        let mut doc = Document::new();
        for i in 0..n {
            doc.insert_str(&format!("Line {i} of the text that is to be fitted.\n"));
        }
        doc
    }

    #[test]
    fn two_pages_are_fitted_to_one_with_a_smaller_font_and_spacing_at_the_start() {
        let doc = lines(70);
        assert_eq!(pages(&doc), 2);
        let (fitted, permille) = make_it_fit(&doc, 1, &FitItems::default(), 600, 0x1_0000, &pages).unwrap();
        assert_eq!(pages(&fitted), 1);
        assert!((500..1000).contains(&permille));
        // One step nearer to 1 no longer fits: the factor is the nearest one.
        assert_eq!(pages(&doc.fitted(permille + 1, &FitItems::default(), 600, 0x1_0000)), 2);
        // A font size code and a line spacing code stand in front of the text.
        let first_text = fitted.tokens().iter().position(|t| *t == Token::Char('L')).unwrap();
        let codes: Vec<(u8, u8)> = fitted
            .tokens()
            .iter()
            .take(first_text)
            .filter_map(|t| match t {
                Token::RawVariable(rv) if matches!((rv.group, rv.subgroup), (0xD4, 0x1B) | (0xD3, 0x01)) => Some((rv.group, rv.subgroup)),
                _ => None,
            })
            .collect();
        assert_eq!(codes, [(0xD4, 0x1B), (0xD3, 0x01)]);
        assert_eq!(fitted.plain_text(), doc.plain_text());
        assert_eq!(fitted.cursor(), doc.cursor() + 2);
    }

    #[test]
    fn one_page_is_stretched_to_two_and_margins_alone_can_do_it() {
        let doc = lines(40);
        assert_eq!(pages(&doc), 1);
        let (fitted, permille) = make_it_fit(&doc, 2, &FitItems::default(), 600, 0x1_0000, &pages).unwrap();
        assert_eq!(pages(&fitted), 2);
        assert!(permille > 1000);
        let margins = FitItems { top_margin: true, bottom_margin: true, font_size: false, line_spacing: false, ..FitItems::default() };
        let (fitted, _) = make_it_fit(&doc, 2, &margins, 600, 0x1_0000, &pages).unwrap();
        assert_eq!(pages(&fitted), 2);
        assert!(fitted.tokens().iter().any(|t| matches!(&*t.typed(), Token::MarginTop(m) if m.0 > 1200)));
    }

    #[test]
    fn what_cannot_be_done_is_refused() {
        let doc = lines(70);
        let none = FitItems { font_size: false, line_spacing: false, ..FitItems::default() };
        assert_eq!(make_it_fit(&doc, 1, &none, 600, 0x1_0000, &pages).unwrap_err(), FitError::NothingToAdjust);
        let big = lines(400);
        assert_eq!(make_it_fit(&big, 1, &FitItems::default(), 600, 0x1_0000, &pages).unwrap_err(), FitError::OutOfRange);
        assert_eq!(make_it_fit(&doc, 2, &none, 600, 0x1_0000, &pages).unwrap().1, 1000);
    }
}
