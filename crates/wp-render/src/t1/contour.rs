//! Text with the Outline attribute: a line one pixel thick along the hinted contours.
//!
//! Found from WP 8.1's window (`docs/re/29-glyph-rasterizer.md`, section 6.6). Every point of a contour, also
//! the two between the ends of a curve, is rounded to a whole pixel first. A curve is halved until its pieces are
//! nearly straight, and the ends of the pieces are rounded again.

use super::{fixed::Fx, flatten::DPt, Bitmap};

const HALF: Fx = 1 << 15;

fn whole(v: Fx) -> i64 {
    i64::from(v.saturating_add(HALF) >> 16)
}

/// Append the ends of the lines that replace a curve, as whole pixels.
pub(crate) fn curve(c: [DPt; 4], out: &mut Vec<DPt>) {
    pieces(c.map(|q| [whole(q.0) as i32, whole(q.1) as i32]), |p| out.push((p[0].clamp(-8000, 8000) << 16, p[1].clamp(-8000, 8000) << 16)));
}

/// The ends of the lines that replace a curve between whole pixels; WP draws the curves of pictures with it too.
pub(crate) fn pieces(c: [[i32; 2]; 4], mut put: impl FnMut([i32; 2])) {
    part(c.map(|q| q.map(|v| i64::from(v) << BITS)), 0, &mut put);
}

/// Binary places of the points between.
const BITS: u32 = 24;

/// A piece of a curve is a line when its middle is less than half a pixel, across and up together, from the
/// middle between its ends; else it is halved.
fn part(p: [[i64; 2]; 4], depth: u32, put: &mut impl FnMut([i32; 2])) {
    let mid = |a: [i64; 2], b: [i64; 2]| [(a[0] + b[0]) >> 1, (a[1] + b[1]) >> 1];
    let (ab, bc, cd) = (mid(p[0], p[1]), mid(p[1], p[2]), mid(p[2], p[3]));
    let (abc, bcd) = (mid(ab, bc), mid(bc, cd));
    let (m, straight) = (mid(abc, bcd), mid(p[0], p[3]));
    if depth < 8 && (m[0] - straight[0]).abs() + (m[1] - straight[1]).abs() >= 1 << (BITS - 1) {
        part([p[0], ab, abc, m], depth + 1, put);
        part([m, bcd, cd, p[3]], depth + 1, put);
    } else {
        put(p[3].map(|v| ((v + (1 << (BITS - 1))) >> BITS) as i32));
    }
}

pub(crate) fn draw(polygons: &[Vec<DPt>]) -> Option<Bitmap> {
    let mut dots: Vec<(i32, i32)> = Vec::new();
    let pixel = |p: &DPt| (whole(p.0) as i32, whole(p.1) as i32);
    for polygon in polygons {
        for (i, p) in polygon.iter().enumerate() {
            line(pixel(p), pixel(&polygon[(i + 1) % polygon.len()]), &mut dots);
        }
    }
    let left = dots.iter().map(|d| d.0).min()?;
    let right = dots.iter().map(|d| d.0).max()?;
    let low = dots.iter().map(|d| d.1).min()?;
    let high = dots.iter().map(|d| d.1).max()?;
    let (width, height) = (u32::try_from(right - left + 1).ok()?, u32::try_from(high - low + 1).ok()?);
    if width > 2000 || height > 2000 {
        return None;
    }
    let mut bitmap = Bitmap::blank(left, high + 1, width, height);
    for (x, y) in dots {
        bitmap.set((x - left) as u32, (high - y) as u32);
    }
    Some(bitmap)
}

/// A line of pixels; halves go away from its start.
fn line(a: (i32, i32), b: (i32, i32), out: &mut Vec<(i32, i32)>) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let steps = dx.abs().max(dy.abs()).min(8000);
    let at = |d: i32, i: i32| if steps == 0 { 0 } else { (2 * d.abs() * i + steps) / (2 * steps) * d.signum() };
    out.extend((0..=steps).map(|i| (a.0 + at(dx, i), a.1 + at(dy, i))));
}
