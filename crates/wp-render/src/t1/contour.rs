//! Text with the Outline attribute: a line one pixel thick along the hinted contours.
//!
//! Found from WP 8.1's window (`docs/re/29-glyph-rasterizer.md`, section 6.6). Single stems come out
//! exactly; where the pen stands between two pixels, lines can be one column off.

use super::{flatten::DPt, Bitmap};

/// Pixel that a contour point falls in: one column right of the nearest column border, and the row it
/// lies in, counted up from the baseline.
fn pixel(p: &DPt) -> (i32, i32) {
    let half = 1 << 15;
    ((p.0.saturating_add(half) >> 16) + 1, p.1 >> 16)
}

pub(crate) fn draw(polygons: &[Vec<DPt>]) -> Option<Bitmap> {
    let mut dots: Vec<(i32, i32)> = Vec::new();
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

fn line(a: (i32, i32), b: (i32, i32), out: &mut Vec<(i32, i32)>) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let steps = dx.abs().max(dy.abs()).min(4000);
    let at = |d: i32, i: i32| if steps == 0 { 0 } else { (2 * d * i + steps).div_euclid(2 * steps) };
    out.extend((0..=steps).map(|i| (a.0 + at(dx, i), a.1 + at(dy, i))));
}
