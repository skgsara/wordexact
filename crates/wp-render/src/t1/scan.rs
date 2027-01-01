//! Closed polygons to pixel spans (note 29, section 4.2).
//!
//! x to the right, y up. Pixel (c, r) covers c..c+1, r..r+1; its centre is at (c+1/2, r+1/2).

use std::collections::BTreeMap;

use super::fixed::{div, floor_int, mul, round_int, Fx, HALF, ONE};
use super::flatten::DPt;

/// Where an outline line passes the centre line of a pixel row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crossing {
    pub row: i32,
    /// Where the line passes the centre of the row.
    pub x: Fx,
    /// The same after thin mode has moved it; this is the position the spans and the closing
    /// of gaps work with.
    pub ax: Fx,
    /// dx/dy of the line.
    pub k: Fx,
    /// Contour and line that made it; crossings are kept in the order of the contour.
    pub contour: u32,
    pub line: u32,
    /// The pixel columns `start..end` of the span this crossing bounds, and the other end.
    pub span: (i32, i32),
    pub partner: u32,
    pub left_end: bool,
}

/// Ink of one row: `start..end` pixel columns, in order.
pub type Spans = Vec<(i32, i32)>;

/// Thin mode of note 29, section 2.5: `None` when off, else the standard device width S.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thin(pub Option<Fx>);

fn thin_shift(k: Fx, s: Fx) -> Fx {
    let a = k.unsigned_abs();
    let base: Fx = if a < 8629 {
        4096
    } else if a < 85408 {
        19195
    } else if a < 158218 {
        23988
    } else if a < 497795 {
        28454
    } else {
        32768
    };
    if s > ONE {
        mul(base, 2 * s - ONE).min(ONE)
    } else {
        base
    }
}

/// The result of scan conversion: the polygons as used, every crossing in contour order, and
/// per row the crossings from left to right.
#[derive(Debug, Clone, Default)]
pub struct Scanned {
    pub polys: Vec<Vec<DPt>>,
    pub crossings: Vec<Crossing>,
    /// First crossing and count of each polygon in `crossings`.
    pub ranges: Vec<(u32, u32)>,
    pub rows: BTreeMap<i32, Vec<u32>>,
}

impl Scanned {
    /// The spans of every row.
    pub fn spans(&self) -> BTreeMap<i32, Spans> {
        let mut out: BTreeMap<i32, Spans> = BTreeMap::new();
        for (&r, list) in &self.rows {
            let spans: Spans = list
                .iter()
                .map(|&i| &self.crossings[i as usize])
                .filter(|c| c.left_end)
                .map(|c| c.span)
                .collect();
            if !spans.is_empty() {
                out.insert(r, spans);
            }
        }
        out
    }
}

/// Scan-convert closed polygons.
pub fn scan(contours: &[Vec<DPt>], thin: Thin) -> Scanned {
    let mut sc = Scanned::default();
    for contour in contours {
        // Closed: the last point joins the first. Fewer than 3 lines: dropped.
        let mut pts: Vec<DPt> = contour.clone();
        if pts.len() > 1 && pts.first() == pts.last() {
            pts.pop();
        }
        if pts.len() < 3 {
            continue;
        }
        // A vertex exactly on a pixel centre is raised by 1/65536.
        for p in pts.iter_mut() {
            if p.1 & 0xFFFF == HALF {
                p.1 += 1;
            }
        }
        let ci = sc.polys.len() as u32;
        let start = sc.crossings.len() as u32;
        let n = pts.len();
        for i in 0..n {
            let (x0, y0) = pts[i];
            let (x1, y1) = pts[(i + 1) % n];
            if y0 == y1 {
                continue;
            }
            let k = div(x1 - x0, y1 - y0);
            let (lo, hi) = (y0.min(y1), y0.max(y1));
            // Rows r with lo < r + 1/2 < hi.
            let first = ((lo as i64 - HALF as i64) >> 16) as i32 + 1;
            let last = ((hi as i64 + HALF as i64 - 1) >> 16) as i32 - 1;
            if first > last {
                continue;
            }
            // From the start point of the line towards its end.
            let up = y1 > y0;
            let mut x: Fx = 0;
            for step in 0..=(last - first) {
                let r = if up { first + step } else { last - step };
                x = if step == 0 {
                    let centre = ((r as i64) << 16) + HALF as i64;
                    x0.saturating_add(mul(k, (centre - y0 as i64) as Fx))
                } else if up {
                    x.saturating_add(k)
                } else {
                    x.saturating_sub(k)
                };
                sc.crossings.push(Crossing { row: r, x, ax: x, k, contour: ci, line: i as u32, span: (0, 0), partner: 0, left_end: false });
            }
        }
        sc.ranges.push((start, sc.crossings.len() as u32 - start));
        sc.polys.push(pts);
    }
    for (i, c) in sc.crossings.iter().enumerate() {
        sc.rows.entry(c.row).or_default().push(i as u32);
    }
    let crossings = &mut sc.crossings;
    for list in sc.rows.values_mut() {
        list.sort_by_key(|&i| crossings[i as usize].x);
        for pair in list.chunks_exact(2) {
            let (li, ri) = (pair[0] as usize, pair[1] as usize);
            let (mut left, mut right) = (crossings[li].x, crossings[ri].x);
            if let Thin(Some(s)) = thin {
                let (l0, r0) = (left, right);
                left = left.saturating_add(thin_shift(crossings[li].k, s));
                right = right.saturating_sub(thin_shift(crossings[ri].k, s));
                if left >= right {
                    left = ((l0 as i64 + r0 as i64) >> 1) as Fx;
                    right = left + 1;
                }
            }
            crossings[li].ax = left;
            crossings[ri].ax = right;
            let (a, b) = (round_int(left), round_int(right));
            let span = if a < b {
                (a, b)
            } else {
                let c = floor_int(((left as i64 + right as i64) >> 1) as Fx);
                (c, c + 1)
            };
            crossings[li].span = span;
            crossings[li].partner = ri as u32;
            crossings[li].left_end = true;
            crossings[ri].span = span;
            crossings[ri].partner = li as u32;
        }
    }
    sc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: Fx, y0: Fx, x1: Fx, y1: Fx) -> Vec<DPt> {
        vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    #[test]
    fn a_rectangle_fills_the_pixels_whose_centres_it_holds() {
        let rows = scan(&[rect(ONE / 4, ONE / 4, 3 * ONE + ONE / 4, 2 * ONE + ONE / 4)], Thin(None)).spans();
        // Centres 0.5 and 1.5 lie inside in y; columns round(0.25)=0 .. round(3.25)=3.
        assert_eq!(rows.keys().copied().collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(rows[&0], vec![(0, 3)]);
    }

    #[test]
    fn a_sliver_still_gives_one_pixel() {
        let rows = scan(&[rect(ONE + 100, 0, ONE + 200, ONE)], Thin(None)).spans();
        assert_eq!(rows[&0], vec![(1, 2)]);
    }

    #[test]
    fn a_vertex_on_a_pixel_centre_counts_as_just_above() {
        // The triangle's lowest point is exactly on the centre of row 0: no crossing there.
        let tri = vec![(0, HALF), (4 * ONE, 3 * ONE), (0, 3 * ONE)];
        let rows = scan(&[tri], Thin(None)).spans();
        assert!(!rows.contains_key(&0));
        assert!(rows.contains_key(&1));
    }

    #[test]
    fn thin_mode_moves_both_edges_inwards() {
        // Vertical edges: 1/16 px each. 0.45..2.55 -> 0.5125..2.4875: columns 1..2.
        let r = rect(29491, 0, 167117, ONE);
        assert_eq!(scan(&[r.clone()], Thin(None)).spans()[&0], vec![(0, 3)]);
        assert_eq!(scan(&[r], Thin(Some(ONE))).spans()[&0], vec![(1, 2)]);
    }

    #[test]
    fn two_lines_or_fewer_are_dropped() {
        assert!(scan(&[vec![(0, 0), (5 * ONE, 5 * ONE)]], Thin(None)).spans().is_empty());
    }
}
