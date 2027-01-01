//! Guidelines of tables and columns: gray lines where the document has none, for the window only
//! (docs/re/39-editing-selections.md, section 6).

use wp_core::layout::{LayoutRule, PageLayout};

/// View > Guidelines, apart from the margins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guides {
    pub table: bool,
    pub columns: bool,
    pub header_footer: bool,
}

impl Default for Guides {
    fn default() -> Self {
        Self { table: true, columns: true, header_footer: true }
    }
}

/// A rule stands within this distance of the side of its cell.
const NEAR_WPU: i32 = 60;

/// Whether a line of the document covers the side from `a` to `b`.
fn is_drawn(rules: &[LayoutRule], a: [i32; 2], b: [i32; 2]) -> bool {
    let along = usize::from(a[0] == b[0]);
    let across = 1 - along;
    rules.iter().any(|r| {
        let (p, q) = ([r.x0_wpu, r.y0_wpu], [r.x1_wpu, r.y1_wpu]);
        p[across] == q[across]
            && p[along] != q[along]
            && (p[across] - a[across]).abs() <= NEAR_WPU
            && p[along].min(q[along]) <= a[along] + NEAR_WPU
            && p[along].max(q[along]) >= b[along] - NEAR_WPU
    })
}

/// The lines to draw on `page`, each from one point to another. With `gridlines` every cell gets
/// its sides, whether the document has lines there or not.
pub(crate) fn lines(page: &PageLayout, guides: Guides, gridlines: bool) -> Vec<([i32; 2], [i32; 2])> {
    let mut out = Vec::new();
    let sides = |[x0, y0, x1, y1]: [i32; 4]| {
        [([x0, y0], [x1, y0]), ([x0, y1], [x1, y1]), ([x0, y0], [x0, y1]), ([x1, y0], [x1, y1])]
    };
    if guides.table || gridlines {
        for (_, rect) in page.cells() {
            out.extend(sides(rect).into_iter().filter(|&(a, b)| gridlines || !is_drawn(&page.table_rules, a, b)));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The boxes around the columns of `page`. Their right side is the last pixel column of the text.
pub(crate) fn columns(page: &PageLayout, guides: Guides) -> &[[i32; 4]] {
    if guides.columns { &page.column_frames } else { &[] }
}
