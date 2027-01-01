//! Closing gaps between spans (note 29, section 4.3).
//!
//! Spans of neighbouring rows, or thin nearly horizontal parts, may not touch although the
//! outline joins them. The columns between are then filled along the outline, and x extrema
//! of the outline that reach past the spans get their columns too.
//!
//! The outline used here is the closed list of vertices and crossings of each contour, the
//! crossings at the positions thin mode moved them to.

use std::collections::BTreeSet;

use super::fixed::{div, floor_int, mul, round_int, Fx, HALF};
use super::flatten::DPt;
use super::scan::Scanned;

/// A point of the closed list: a vertex, or a crossing (with its index).
#[derive(Debug, Clone, Copy)]
struct Node {
    p: DPt,
    /// x before thin mode moved it (the same as `p.0` for a vertex).
    ox: Fx,
    crossing: Option<u32>,
}

/// Height at which the line `a`-`b` crosses the vertical line `x`. The line counts where
/// lo <= x < hi, so a shared point counts once.
fn height(a: DPt, b: DPt, x: Fx) -> Option<Fx> {
    if a.0 == b.0 {
        return None;
    }
    let (lo, hi) = (a.0.min(b.0), a.0.max(b.0));
    if x < lo || x >= hi {
        return None;
    }
    let slope = div(b.1 - a.1, b.0 - a.0);
    Some(a.1.saturating_add(mul(slope, x - a.0)))
}

fn centre(v: i32) -> Fx {
    (((v as i64) << 16) + HALF as i64).clamp(i32::MIN as i64, i32::MAX as i64) as Fx
}

/// The closed lists of all polygons.
fn lists(sc: &Scanned, all_vertices: bool) -> Vec<Vec<Node>> {
    let mut out = Vec::with_capacity(sc.polys.len());
    for (pi, poly) in sc.polys.iter().enumerate() {
        let (start, count) = sc.ranges[pi];
        let mut next = start;
        let end = start + count;
        let mut list = Vec::with_capacity(poly.len() + count as usize);
        let n = poly.len();
        for (i, &v) in poly.iter().enumerate() {
            // From 34 pixels per em a vertex is kept only where the x or y direction changes.
            let turn = || {
                let (a, b) = (poly[(i + n - 1) % n], poly[(i + 1) % n]);
                (v.0 - a.0).signum() != (b.0 - v.0).signum() || (v.1 - a.1).signum() != (b.1 - v.1).signum()
            };
            if all_vertices || turn() {
                list.push(Node { p: v, ox: v.0, crossing: None });
            }
            while next < end && sc.crossings[next as usize].line as usize == i {
                let c = &sc.crossings[next as usize];
                list.push(Node { p: (c.ax, centre(c.row)), ox: c.x, crossing: Some(next) });
                next += 1;
            }
        }
        out.push(list);
    }
    out
}

/// All heights at which any list crosses the vertical line `x`, ascending.
fn column_crossings(lists: &[Vec<Node>], x: Fx) -> Vec<Fx> {
    let mut ys = Vec::new();
    for list in lists {
        let n = list.len();
        for i in 0..n {
            if let Some(y) = height(list[i].p, list[(i + 1) % n].p, x) {
                ys.push(y);
            }
        }
    }
    ys.sort_unstable();
    ys
}

/// The pixel row for column `c` where the outline passes at height `y1`: the middle of the
/// ink between `y1` and the outline on the other side of the same ink.
fn row_for(lists: &[Vec<Node>], c: i32, y1: Fx) -> Option<i32> {
    let ys = column_crossings(lists, centre(c));
    let i = (0..ys.len()).min_by_key(|&i| (ys[i] as i64 - y1 as i64).abs())?;
    let y2 = *ys.get(i ^ 1)?;
    Some(floor_int(((y1 as i64 + y2 as i64) >> 1) as Fx))
}

/// The height at which the list crosses the vertical line `x` between positions `ia` and
/// `ib` (going forward), or else at the nearest place before or after them.
fn height_near(list: &[Node], x: Fx, ia: usize, ib: usize) -> Option<Fx> {
    let n = list.len();
    let span = (ib + n - ia) % n;
    let mut best: Option<(usize, Fx)> = None;
    for i in 0..n {
        let Some(y) = height(list[i].p, list[(i + 1) % n].p, x) else { continue };
        let off = (i + n - ia) % n;
        let dist = if off < span { 0 } else { (off + 1 - span).min(n - off) };
        if best.is_none_or(|(d, _)| dist < d) {
            best = Some((dist, y));
        }
    }
    best.map(|(_, y)| y)
}

/// One run of ink in a row: pixel columns `start..end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub row: i32,
    pub start: i32,
    pub end: i32,
}

/// The spans of a glyph after the gaps are closed, and which of them the outline joins.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Closed {
    pub spans: Vec<Span>,
    /// Pairs of indices into `spans`, smaller first.
    pub links: BTreeSet<(u32, u32)>,
}

impl Closed {
    /// The ink by row, for making a bitmap.
    pub fn rows(&self) -> std::collections::BTreeMap<i32, Vec<(i32, i32)>> {
        let mut out: std::collections::BTreeMap<i32, Vec<(i32, i32)>> = Default::default();
        for s in &self.spans {
            if s.start < s.end {
                out.entry(s.row).or_default().push((s.start, s.end));
            }
        }
        out
    }
}

/// Close the gaps of `sc`: spans grow, and single pixels are added as spans of their own.
pub fn close_gaps(sc: &Scanned, all_vertices: bool) -> Closed {
    let mut extra: BTreeSet<(i32, i32)> = BTreeSet::new();
    // Added pixels with the two crossings whose outline they belong to.
    let added_by: std::cell::RefCell<Vec<(i32, i32, usize, usize)>> = Default::default();
    let lists = lists(sc, all_vertices);
    let total = sc.crossings.len();
    // Where each crossing stands in its list, and its neighbours on the contour.
    let mut pos = vec![0usize; total];
    for list in &lists {
        for (i, node) in list.iter().enumerate() {
            if let Some(c) = node.crossing {
                pos[c as usize] = i;
            }
        }
    }
    let range_of = |i: usize| sc.ranges[sc.crossings[i].contour as usize];
    let next_cross = |i: usize| -> usize {
        let (start, count) = range_of(i);
        (start as usize) + (i - start as usize + 1) % count as usize
    };
    let prev_cross = |i: usize| -> usize {
        let (start, count) = range_of(i);
        (start as usize) + (i - start as usize + count as usize - 1) % count as usize
    };
    // The spans as they grow: a column added beside a span becomes part of it, and later
    // steps see that. Indexed by the left crossing of the span.
    let mut spans: Vec<(i32, i32)> = sc.crossings.iter().map(|c| c.span).collect();
    let sid = |i: usize| if sc.crossings[i].left_end { i } else { sc.crossings[i].partner as usize };

    // Fill the columns c0..c1 along the outline that joins the neighbouring crossings a and b.
    let fill = |a: usize, b: usize, c0: i32, c1: i32, skip_row: Option<i32>,
                    spans: &mut Vec<(i32, i32)>, extra: &mut BTreeSet<(i32, i32)>| {
        let list = &lists[sc.crossings[a].contour as usize];
        let (ia, ib) = if next_cross(a) == b { (pos[a], pos[b]) } else { (pos[b], pos[a]) };
        let covered = |spans: &Vec<(i32, i32)>, extra: &BTreeSet<(i32, i32)>, c: i32, r: i32| -> bool {
            extra.contains(&(c, r))
                || sc.rows.get(&r).is_some_and(|l| l.iter().any(|&i| {
                    let sp = spans[sid(i as usize)];
                    sc.crossings[i as usize].left_end && sp.0 <= c && c < sp.1
                }))
        };
        let mut added: Vec<(i32, i32)> = Vec::new();
        for c in c0..c1 {
            if skip_row.is_some_and(|r| covered(spans, extra, c, r)) {
                continue;
            }
            let Some(y1) = height_near(list, centre(c), ia, ib) else { continue };
            let Some(r) = row_for(&lists, c, y1) else { continue };
            extra.insert((c, r));
            added.push((c, r));
            added_by.borrow_mut().push((c, r, a, b));
        }
        // A column beside the span at either end of the piece becomes part of that span.
        let mut changed = true;
        while changed {
            changed = false;
            for &(c, r) in &added {
                for x in [a, b] {
                    if sc.crossings[x].row != r {
                        continue;
                    }
                    let sp = &mut spans[sid(x)];
                    if c + 1 == sp.0 {
                        sp.0 = c;
                        changed = true;
                    } else if c == sp.1 {
                        sp.1 = c + 1;
                        changed = true;
                    }
                }
            }
        }
    };
    let test = |a: usize, b: usize, spans: &mut Vec<(i32, i32)>, extra: &mut BTreeSet<(i32, i32)>| {
        let (sa, sb) = (spans[sid(a)], spans[sid(b)]);
        if sa.1 < sb.0 {
            fill(a, b, sa.1, sb.0, None, spans, extra);
        } else if sb.1 < sa.0 {
            fill(a, b, sb.1, sa.0, None, spans, extra);
        }
    };

    // Rows from top to bottom, spans from left to right.
    for (&row, in_row) in sc.rows.iter().rev() {
        for pair in in_row.chunks_exact(2) {
            let (l, r) = (pair[0] as usize, pair[1] as usize);
            let down = |i: usize| -> Option<usize> {
                [next_cross(i), prev_cross(i)].into_iter().find(|&j| j != i && sc.crossings[j].row == row - 1)
            };
            match (down(l), down(r)) {
                (None, None) => {}
                (None, Some(rp)) => test(r, rp, &mut spans, &mut extra),
                (Some(lp), None) => test(l, lp, &mut spans, &mut extra),
                (Some(lp), Some(rp)) => {
                    if sc.crossings[lp].left_end && sc.crossings[lp].partner as usize == rp {
                        test(l, lp, &mut spans, &mut extra);
                    } else {
                        test(l, lp, &mut spans, &mut extra);
                        test(r, rp, &mut spans, &mut extra);
                    }
                }
            }
            // The contour joins an end to a crossing further right in the same row.
            for e in [l, r] {
                for nb in [next_cross(e), prev_cross(e)] {
                    let (ce, cn) = (&sc.crossings[e], &sc.crossings[nb]);
                    if nb == e || cn.row != row || cn.ax <= ce.ax {
                        continue;
                    }
                    if ce.left_end && ce.partner as usize == nb {
                        continue;
                    }
                    let (first, second) = (spans[sid(e)], spans[sid(nb)]);
                    if first.1 >= second.0 {
                        continue;
                    }
                    // The side on which the joining outline runs.
                    let list = &lists[ce.contour as usize];
                    let (ia, ib) = if next_cross(e) == nb { (pos[e], pos[nb]) } else { (pos[nb], pos[e]) };
                    let n = list.len();
                    let mut above = 0i32;
                    let mut i = ia;
                    while i != ib {
                        i = (i + 1) % n;
                        if i != ib {
                            above += if list[i].p.1 > centre(row) { 1 } else { -1 };
                        }
                    }
                    let side = if above >= 0 { row + 1 } else { row - 1 };
                    fill(e, nb, first.1, second.0, Some(side), &mut spans, &mut extra);
                }
            }
        }
    }

    // Extrema in x: a vertex with no neighbour further out and at least one further in. The
    // neighbours are taken where they were before thin mode moved the crossings. They are
    // taken against the direction of the contour (found on WP's bitmaps).
    for list in &lists {
        let n = list.len();
        let at: Vec<usize> = (0..n).filter(|&i| list[i].crossing.is_some()).collect();
        let count = at.len();
        if count == 0 {
            continue;
        }
        let before = |p: usize| -> usize { at.iter().rposition(|&a| a <= p).map_or(at[count - 1], |s| at[s]) };
        let after = |p: usize| -> usize { at.iter().position(|&a| a >= p).map_or(at[0], |s| at[s]) };
        for i0 in (0..n).rev() {
            if list[i0].crossing.is_some() {
                continue;
            }
            let prev = list[(i0 + n - 1) % n].ox;
            let cur = list[i0].p;
            let next = list[(i0 + 1) % n].ox;
            let is_min = prev >= cur.0 && next >= cur.0 && (prev > cur.0 || next > cur.0);
            let is_max = prev <= cur.0 && next <= cur.0 && (prev < cur.0 || next < cur.0);
            if !is_min && !is_max {
                continue;
            }
            let (xa, xb) = (list[before(i0)].crossing.unwrap_or(0) as usize, list[after(i0)].crossing.unwrap_or(0) as usize);
            let (sa, sb) = (spans[sid(xa)], spans[sid(xb)]);
            let (c0, c1) = if is_min {
                (round_int(cur.0), sa.0.min(sb.0))
            } else {
                (sa.1.max(sb.1), round_int(cur.0))
            };
            for c in c0..c1 {
                let x = centre(c);
                // The first height on the way back and on the way forward from the extremum.
                let walk = |forward: bool| -> Option<Fx> {
                    let mut p = i0;
                    for _ in 0..n {
                        let to = if forward { (p + 1) % n } else { (p + n - 1) % n };
                        if let Some(y) = height(list[p].p, list[to].p, x) {
                            return Some(y);
                        }
                        p = to;
                    }
                    None
                };
                let (Some(lo), Some(hi)) = (walk(false), walk(true)) else { continue };
                let r = floor_int(((lo as i64 + hi as i64) >> 1) as Fx);
                extra.insert((c, r));
                added_by.borrow_mut().push((c, r, xa, xb));
                for x in [xa, xb] {
                    let sp = &mut spans[sid(x)];
                    if sc.crossings[x].row == r {
                        if c + 1 == sp.0 {
                            sp.0 = c;
                        } else if c == sp.1 {
                            sp.1 = c + 1;
                        }
                    }
                }
            }
        }
    }
    // The result: every span with its final extent, the added pixels that no span took in as
    // spans of their own, and the joins the outline makes.
    let mut out = Closed::default();
    let mut index = vec![u32::MAX; total];
    for (i, c) in sc.crossings.iter().enumerate() {
        if c.left_end {
            index[i] = out.spans.len() as u32;
            out.spans.push(Span { row: c.row, start: spans[i].0, end: spans[i].1 });
        }
    }
    let of = |i: usize| index[sid(i)];
    let link = |a: u32, b: u32, links: &mut BTreeSet<(u32, u32)>| {
        if a != b && a != u32::MAX && b != u32::MAX {
            links.insert((a.min(b), a.max(b)));
        }
    };
    for i in 0..total {
        if range_of(i).1 > 1 {
            link(of(i), of(next_cross(i)), &mut out.links);
        }
    }
    for &(c, r, a, b) in added_by.borrow().iter() {
        let covered = out.spans.iter().position(|s| s.row == r && s.start <= c && c < s.end);
        let id = match covered {
            Some(id) => id as u32,
            None => {
                out.spans.push(Span { row: r, start: c, end: c + 1 });
                out.spans.len() as u32 - 1
            }
        };
        link(id, of(a), &mut out.links);
        link(id, of(b), &mut out.links);
    }
    let _ = extra;
    // Spans of neighbouring rows that touch although the outline never passes from one to the
    // other between two row centres: they are one stroke if the place where they meet is ink.
    {
        let n = out.spans.len();
        for a in 0..n {
            for b in 0..n {
                let (sa, sb) = (out.spans[a], out.spans[b]);
                if sa.row != sb.row + 1 || sa.start >= sa.end || sb.start >= sb.end {
                    continue;
                }
                let key = ((a.min(b)) as u32, (a.max(b)) as u32);
                if out.links.contains(&key) || sa.end < sb.start || sb.end < sa.start {
                    continue;
                }
                // The shared corner, or the middle of the shared edge, in 1/65536 pixel.
                let x = if sa.end == sb.start {
                    (sa.end as i64) << 16
                } else if sb.end == sa.start {
                    (sa.start as i64) << 16
                } else {
                    ((sa.start.max(sb.start) as i64 + sa.end.min(sb.end) as i64) << 16) / 2
                };
                let y = (sa.row as i64) << 16;
                let below = column_crossings(&lists, x as Fx).iter().filter(|&&h| (h as i64) < y).count();
                if below % 2 == 1 {
                    out.links.insert(key);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::t1::fixed::ONE;
    use crate::t1::scan::{scan, Thin};

    fn px(v: i32, sixteenths: i32) -> Fx {
        v * ONE + sixteenths * (ONE / 16)
    }

    #[test]
    fn a_thin_shallow_stroke_gets_one_pixel_in_every_column() {
        // A band 0.25 px high rising 3 px over 12 px: its rows hold one pixel each, far apart.
        let band = vec![(px(0, 0), px(0, 4)), (px(12, 0), px(3, 4)), (px(12, 0), px(3, 8)), (px(0, 0), px(0, 8))];
        let sc = scan(&[band], Thin(None));
        let before: usize = sc.spans().values().map(|s| s.iter().map(|&(a, b)| (b - a) as usize).sum::<usize>()).sum();
        assert!(before <= 4, "{before}");
        let rows = close_gaps(&sc, true).rows();
        for c in 0..12 {
            let n = rows.values().flatten().filter(|&&(a, b)| a <= c && c < b).count();
            assert_eq!(n, 1, "column {c}: {rows:?}");
        }
        // Each column's pixel is in the row its ink passes through.
        for (&r, spans) in &rows {
            for &(a, b) in spans {
                for c in a..b {
                    assert_eq!(r, (c + 2) / 4, "column {c}");
                }
            }
        }
    }

    #[test]
    fn a_tip_beyond_the_spans_is_added() {
        // A triangle pointing right whose tip lies between two row centres.
        let tri = vec![(px(0, 0), px(0, 2)), (px(6, 0), px(1, 0)), (px(0, 0), px(1, 14))];
        let sc = scan(&[tri], Thin(None));
        assert_eq!(sc.spans()[&0], vec![(0, 3)]);
        let rows = close_gaps(&sc, true).rows();
        let reach = |r: i32| rows.get(&r).map_or(0, |s| s.iter().map(|&(_, b)| b).max().unwrap_or(0));
        // Columns up to, but not including, round(x max) = 6.
        assert_eq!(reach(0).max(reach(1)), 6, "{rows:?}");
    }

    #[test]
    fn solid_shapes_stay_as_they_are() {
        let square = vec![(px(1, 4), px(1, 4)), (px(5, 4), px(1, 4)), (px(5, 4), px(5, 4)), (px(1, 4), px(5, 4))];
        let sc = scan(&[square], Thin(None));
        assert_eq!(close_gaps(&sc, true).rows(), sc.spans());
    }
}
