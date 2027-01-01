//! Small pictures in dialogs: line styles, borders and pages (docs/re/42-menu-gate.md).

use fltk::draw;
use fltk::enums::Color;
use wp_core::native_graphics::{Border, LineStyle};

/// WPU for one pixel of a picture.
const SCALE: i32 = 0x10;

/// The lines of a style with their place and width in pixels, and the width of all of them.
fn stripes(style: &LineStyle) -> (Vec<(i32, i32, Color)>, i32) {
    let mut at = 0;
    let mut out = Vec::new();
    let n = style.lines.len();
    for (i, l) in style.lines.iter().enumerate() {
        let width = (i32::from(l.width) / SCALE).clamp(1, 12);
        out.push((at, width, Color::from_rgb(l.rgb[0], l.rgb[1], l.rgb[2])));
        at += width + if i + 1 < n { (i32::from(l.gap) / SCALE).clamp(0, 6) } else { 0 };
    }
    (out, at)
}

/// A line of `length` pixels from (x, y), its thickness down or to the right. Returns the thickness.
pub fn line(x: i32, y: i32, length: i32, vertical: bool, style: &LineStyle, color: Option<Color>) -> i32 {
    let (stripes, thickness) = stripes(style);
    let dashed = style.lines.iter().any(|l| l.dash != 0);
    for (at, width, own) in stripes {
        draw::set_draw_color(color.unwrap_or(own));
        let step = if dashed { 6 } else { length.max(1) };
        for from in (0..length).step_by(step as usize) {
            let long = if dashed { 4.min(length - from) } else { length };
            if vertical {
                draw::draw_rectf(x + at, y + from, width, long);
            } else {
                draw::draw_rectf(x + from, y + at, long, width);
            }
        }
    }
    thickness
}

/// A border around a rectangle, on its inner side.
pub fn border(x: i32, y: i32, w: i32, h: i32, b: &Border, color: Option<Color>) {
    let thick = |i: usize| b.edges[i].as_ref().map_or(0, |e| stripes(e).1);
    if b.shadow.0 != 0 {
        let c = b.shadow.2;
        draw::set_draw_color(Color::from_rgb(c[0], c[1], c[2]));
        let d = (i32::from(b.shadow.1) / 24).clamp(2, 6);
        // 1 to 4: upper left, lower left, lower right, upper right.
        let (dx, dy) = (if b.shadow.0 <= 2 { -d } else { d }, if matches!(b.shadow.0, 1 | 4) { -d } else { d });
        draw::draw_rectf(if dx < 0 { x - d } else { x + w }, y + dy, d, h);
        draw::draw_rectf(x + dx, if dy < 0 { y - d } else { y + h }, w, d);
    }
    for (i, edge) in b.edges.iter().enumerate() {
        let Some(edge) = edge else { continue };
        match i {
            0 => line(x, y, h, true, edge, color),
            1 => line(x + w - thick(1), y, h, true, edge, color),
            2 => line(x, y, w, false, edge, color),
            _ => line(x, y + h - thick(3), w, false, edge, color),
        };
    }
}
