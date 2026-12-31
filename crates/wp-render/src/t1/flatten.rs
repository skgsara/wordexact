//! Curves to straight lines (note 29, section 4.1). All points are device pixels, fixed point.

use super::fixed::{Fx, ONE};

/// A point in pixels.
pub type DPt = (Fx, Fx);

/// The flatness tolerance T for an em of `em` pixels.
pub fn tolerance(em: Fx) -> Fx {
    const LOW: Fx = 49152; // 0.75 px
    if em <= 8 * ONE {
        LOW
    } else if em >= 50 * ONE {
        ONE + ONE / 2
    } else {
        // 0.75 + (em - 8) / 56, the factor as 19173961 / 2^30.
        LOW + (((em - 8 * ONE) as i64 * 19173961 + (1 << 29)) >> 30) as Fx
    }
}

fn mid(a: DPt, b: DPt) -> DPt {
    (((a.0 as i64 + b.0 as i64) >> 1) as Fx, ((a.1 as i64 + b.1 as i64) >> 1) as Fx)
}

fn halves(c: [DPt; 4]) -> ([DPt; 4], [DPt; 4]) {
    let ab = mid(c[0], c[1]);
    let bc = mid(c[1], c[2]);
    let cd = mid(c[2], c[3]);
    let abc = mid(ab, bc);
    let bcd = mid(bc, cd);
    let m = mid(abc, bcd);
    ([c[0], ab, abc, m], [m, bcd, cd, c[3]])
}

/// Append the line ends that replace the curve `c` (its start point is not appended).
pub fn flatten(c: [DPt; 4], tol: Fx, out: &mut Vec<DPt>) {
    flatten_at(c, tol, out, 0);
}

fn flatten_at(c: [DPt; 4], tol: Fx, out: &mut Vec<DPt>, depth: u32) {
    let min_x = c.iter().map(|p| p.0).min().unwrap_or(0);
    let max_x = c.iter().map(|p| p.0).max().unwrap_or(0);
    let min_y = c.iter().map(|p| p.1).min().unwrap_or(0);
    let max_y = c.iter().map(|p| p.1).max().unwrap_or(0);
    let big = 127i64 * ONE as i64;
    if depth < 16 && (max_x as i64 - min_x as i64 >= big || max_y as i64 - min_y as i64 >= big) {
        let (a, b) = halves(c);
        flatten_at(a, tol, out, depth + 1);
        flatten_at(b, tol, out, depth + 1);
        return;
    }
    // 8 fraction bits relative to the lower left corner.
    let small = |p: DPt| -> DPt { ((p.0 - min_x) >> 8, (p.1 - min_y) >> 8) };
    let t = (tol >> 8).max(8);
    let mut stack: Vec<[DPt; 4]> = Vec::with_capacity(6);
    stack.push([small(c[0]), small(c[1]), small(c[2]), small(c[3])]);
    while let Some(piece) = stack.pop() {
        let flat = |a: Fx, b: Fx, d: Fx, e: Fx| -> bool {
            let (d1, d2, d3) = (b - a, d - a, e - a);
            (d3 - 3 * d1).abs() < t && (d3 - (d2 + (d2 >> 1))).abs() < t
        };
        let is_flat = flat(piece[0].0, piece[1].0, piece[2].0, piece[3].0)
            && flat(piece[0].1, piece[1].1, piece[2].1, piece[3].1);
        if is_flat || stack.len() + 2 > 6 {
            if stack.is_empty() {
                out.push(c[3]);
            } else {
                out.push(((piece[3].0 << 8) + min_x, (piece[3].1 << 8) + min_y));
            }
        } else {
            let (a, b) = halves(piece);
            stack.push(b);
            stack.push(a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerance_grows_between_8_and_50_pixels_per_em() {
        assert_eq!(tolerance(4 * ONE), 49152);
        assert_eq!(tolerance(8 * ONE), 49152);
        assert_eq!(tolerance(50 * ONE), 98304);
        assert_eq!(tolerance(200 * ONE), 98304);
        // 0.75 + 21/56 = 1.125
        assert_eq!(tolerance(29 * ONE), 73728);
    }

    #[test]
    fn a_straight_curve_is_one_line_and_ends_exactly() {
        let c = [(0, 0), (ONE, ONE), (2 * ONE, 2 * ONE), (3 * ONE + 5, 3 * ONE + 7)];
        let mut out = Vec::new();
        flatten(c, tolerance(12 * ONE), &mut out);
        assert_eq!(out, vec![(3 * ONE + 5, 3 * ONE + 7)]);
    }

    #[test]
    fn a_quarter_circle_is_split_and_ends_exactly() {
        let r = 20 * ONE;
        let k = 11 * ONE; // about 0.5523 r
        let c = [(r, 0), (r, k), (k, r), (0, r)];
        let mut out = Vec::new();
        flatten(c, tolerance(40 * ONE), &mut out);
        assert!(out.len() >= 2 && out.len() <= 8, "{}", out.len());
        assert_eq!(*out.last().unwrap(), (0, r));
        // Every point lies near the circle.
        for &(x, y) in &out {
            let d2 = (x as i64 * x as i64 + y as i64 * y as i64) >> 16;
            let rr = (r as i64 * r as i64) >> 16;
            assert!((d2 - rr).abs() < rr / 10);
        }
    }
}
