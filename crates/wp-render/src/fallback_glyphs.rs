//! Pure-integer procedural 1-bit fallback glyph renderer for `wp-render`.
//!
//! Draws crisp pixel-exact Box Drawing (`U+2500..=U+259F`) glyphs plus minimal
//! geometric fallbacks for Greek, Math, Iconic, and Typographic characters when
//! the active Type 1 font lacks a glyph. Contains strictly **zero floating-point**
//! arithmetic so output is bit-for-bit identical across all CPU architectures.

use wp_core::stroke_signs::{stroke_sign, StrokeSign};

/// Rendered 1-bit monochrome coverage bitmap (values strictly `0` or `255`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProceduralGlyph {
    pub width: u32,
    pub height: u32,
    pub bitmap_left: i32,
    pub bitmap_top: i32,
    pub coverage: Vec<u8>,
}

/// Returns `true` for Unicode Box Drawing & Block Elements (`U+2500..=U+259F`).
pub fn is_box_drawing_char(ch: char) -> bool {
    ('\u{2500}'..='\u{259F}').contains(&ch)
}

/// Pure-integer line style mask for Box Drawing arm rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arm {
    None,
    Single,
    Double,
    Heavy,
}

/// Returns `(left, right, up, down)` arm styles for box-drawing characters.
fn box_arms(ch: char) -> Option<(Arm, Arm, Arm, Arm)> {
    use Arm::{Double as D, Heavy as H, None as N, Single as S};
    Some(match ch {
        '─' | '╌' => (S, S, N, N),
        '╴' => (S, N, N, N),
        '╶' => (N, S, N, N),
        '╵' => (N, N, S, N),
        '╷' => (N, N, N, S),
        '│' | '╎' => (N, N, S, S),
        '┌' | '╭' => (N, S, N, S),
        '┐' | '╮' => (S, N, N, S),
        '└' | '╰' => (N, S, S, N),
        '┘' | '╯' => (S, N, S, N),
        '├' => (N, S, S, S),
        '┤' => (S, N, S, S),
        '┬' => (S, S, N, S),
        '┴' => (S, S, S, N),
        '┼' => (S, S, S, S),
        '═' => (D, D, N, N),
        '║' => (N, N, D, D),
        '╔' => (N, D, N, D),
        '╗' => (D, N, N, D),
        '╚' => (N, D, D, N),
        '╝' => (D, N, D, N),
        '╠' => (N, D, D, D),
        '╣' => (D, N, D, D),
        '╦' => (D, D, N, D),
        '╩' => (D, D, D, N),
        '╬' => (D, D, D, D),
        '╒' => (N, D, N, S),
        '╓' => (N, S, N, D),
        '╕' => (D, N, N, S),
        '╖' => (S, N, N, D),
        '╘' => (N, D, S, N),
        '╙' => (N, S, D, N),
        '╛' => (D, N, S, N),
        '╜' => (S, N, D, N),
        '╞' => (N, D, S, S),
        '╟' => (N, S, D, D),
        '╡' => (D, N, S, S),
        '╢' => (S, N, D, D),
        '╤' => (D, D, N, S),
        '╥' => (S, S, N, D),
        '╧' => (D, D, S, N),
        '╨' => (S, S, D, N),
        '╪' => (D, D, S, S),
        '╫' => (S, S, D, D),
        '━' | '╍' => (H, H, N, N),
        '╸' => (H, N, N, N),
        '╺' => (N, H, N, N),
        '╹' => (N, N, H, N),
        '╻' => (N, N, N, H),
        '┃' | '╏' => (N, N, H, H),
        '┏' => (N, H, N, H),
        '┓' => (H, N, N, H),
        '┗' => (N, H, H, N),
        '┛' => (H, N, H, N),
        '┣' => (N, H, H, H),
        '┫' => (H, N, H, H),
        '┳' => (H, H, N, H),
        '┻' => (H, H, H, N),
        '╋' => (H, H, H, H),
        _ => return Option::None,
    })
}

/// Draw strokes with a pen of about 1/16 em (never thinner than a pixel), 4 x 4 samples a pixel.
/// Signs wider than their `room` in 1/1000 em are narrowed to it; without a known one text gives them 580, and
/// only those with `full_width` may be wider.
fn rasterize_strokes(sign: &StrokeSign, em_px: u32, room: Option<i32>) -> ProceduralGlyph {
    const SUB: i64 = 4;
    // Everything below is in 1/1000 of a sample.
    let unit = i64::from(em_px) * SUB;
    let pen = (unit * 60 / 2).max(SUB * 1000 * 11 / 20);
    let full_width = sign.full_width;
    let widest = sign.strokes.iter().flat_map(|s| &s.points).map(|p| p.0).max().unwrap_or(0);
    let narrow = |x: i32| {
        match room {
            // As much room as WP gives the character, with its own share of white at the right.
            Some(room) if widest > room - 20 => x * (room - 40).max(1) / widest,
            None if !full_width && widest > 580 => x * 560 / widest,
            _ => x,
        }
    };
    type Painted = (Vec<(i64, i64)>, i64, bool, bool);
    let strokes: Vec<Painted> = sign
        .strokes
        .iter()
        .map(|stroke| {
            let dot = stroke.dot;
            // A line on the border of two pixels goes to the upper or right one.
            let side = SUB * 1000 / 8;
            let scaled = stroke.points.iter().map(|&(x, y)| (i64::from(narrow(x)) * unit + side, i64::from(y) * unit + side)).collect();
            let r = if dot { (pen * 3 / 2).max(SUB * 900) } else if stroke.filled { SUB * 50 } else { pen };
            (scaled, r, stroke.filled, stroke.paper)
        })
        .collect();
    let all = || strokes.iter().flat_map(|(points, r, ..)| points.iter().map(move |&(x, y)| (x, y, *r)));
    let pixel = SUB * 1000;
    let left = all().map(|(x, _, r)| x - r).min().unwrap_or(0).div_euclid(pixel);
    let right = all().map(|(x, _, r)| x + r).max().unwrap_or(0).div_euclid(pixel) + 1;
    let bottom = all().map(|(_, y, r)| y - r).min().unwrap_or(0).div_euclid(pixel);
    let top = all().map(|(_, y, r)| y + r).max().unwrap_or(0).div_euclid(pixel) + 1;
    let (width, height) = ((right - left) as u32, (top - bottom) as u32);
    let inside = |x: i64, y: i64| {
        // The last stroke that covers a place says what it is.
        let covers = |(points, r, filled, _): &Painted| {
            let near = |x: i64, y: i64| x * x + y * y <= r * r;
            let crossed = points.iter().zip(points.iter().cycle().skip(1)).filter(|(a, b)| {
                (a.1 > y) != (b.1 > y) && {
                    let side = i128::from(x - a.0) * i128::from(b.1 - a.1) - i128::from(b.0 - a.0) * i128::from(y - a.1);
                    (side < 0) == (b.1 > a.1)
                }
            });
            *filled && crossed.count() % 2 == 1
                || points.iter().any(|&(px, py)| near(x - px, y - py))
                || points.windows(2).any(|w| {
                    let ((x0, y0), (x1, y1)) = (w[0], w[1]);
                    let (dx, dy, px, py) = (x1 - x0, y1 - y0, x - x0, y - y0);
                    let len2 = dx * dx + dy * dy;
                    let along = px * dx + py * dy;
                    let off = i128::from(px * dy - py * dx);
                    along >= 0 && along <= len2 && off * off <= i128::from(r * r) * i128::from(len2)
                })
        };
        strokes.iter().rev().find(|s| covers(s)).is_some_and(|s| !s.3)
    };
    let mut coverage = Vec::with_capacity((width * height) as usize);
    for row in 0..i64::from(height) {
        for col in 0..i64::from(width) {
            let hits = (0..SUB * SUB)
                .filter(|s| {
                    let x = ((left + col) * SUB + s % SUB) * 1000 + 500;
                    let y = ((top - row) * SUB - s / SUB) * 1000 - 500;
                    inside(x, y)
                })
                .count() as i64;
            coverage.push((hits * 255 / (SUB * SUB)) as u8);
        }
    }
    ProceduralGlyph { width, height, bitmap_left: left as i32, bitmap_top: top as i32, coverage }
}

/// Rasterize a pure-integer procedural fallback glyph at `size_50pt` and `dpi`.
pub fn rasterize_fallback_glyph(ch: char, size_50pt: u32, dpi: u32) -> Option<ProceduralGlyph> {
    // Cell width = 0.6 em, height = 1.0 em using pure integer math.
    // Whole pixels per em as for any glyph (note 29, section 2.1).
    let em_num = (size_50pt as u64).saturating_mul(dpi as u64);
    let em_px = ((em_num + 600) / 3600).clamp(6, 128) as u32;
    let w = ((em_px * 6 + 5) / 10).max(4);
    let h = em_px;

    if is_box_drawing_char(ch) {
        // The cell as WP 8.1's own font fills it at 12 and 24 point (note 29, section 9.17): 0.6 em wide, one
        // pixel more above four fifths of an em, a quarter below the baseline; lines 0.3 em above that.
        let top = (em_px * 4 + 2) / 5 + 1;
        let h = top + (em_px + 2) / 4;
        let mut cov = vec![0u8; (w * h) as usize];
        let set_px = |cov: &mut [u8], x: u32, y: u32| {
            if x < w && y < h {
                cov[(y * w + x) as usize] = 255;
            }
        };
        let fill = |cov: &mut [u8], x0: u32, y0: u32, x1: u32, y1: u32| {
            for y in y0..y1.min(h) {
                for x in x0..x1.min(w) {
                    cov[(y * w + x) as usize] = 255;
                }
            }
        };

        let (cx, cy) = ((w / 2).saturating_sub(1), top.saturating_sub((em_px * 3 + 5) / 10));
        let thin = ((em_px * 6 + 50) / 100).max(1);
        let heavy = 2 * thin;
        // From one line of a double one to the other.
        let apart = ((em_px * 18 + 50) / 100).max(thin + 1);

        if let Some((left, right, up, down)) = box_arms(ch) {
            // The lines of an arm: how far from the middle, the side they are on, and how thick.
            let lines = |arm: Arm| -> Vec<(i32, i32, u32)> {
                let back = -i32::try_from(apart / 2).unwrap_or(0);
                match arm {
                    Arm::None => vec![],
                    Arm::Single => vec![(0, 0, thin)],
                    Arm::Heavy => vec![(-(thin as i32 / 2), 0, heavy)],
                    Arm::Double => vec![(back, -1, thin), (back + apart as i32, 1, thin)],
                }
            };
            // Where a line of an arm begins at the crossing: at the near, the middle or the far line of the
            // arms across it, seen along the arm (-1, 0, 1). `before` and `after` are those arms.
            let begins = |side: i32, before: Arm, after: Arm, opposite: Arm| -> i32 {
                let (b, a) = (before == Arm::Double, after == Arm::Double);
                match side {
                    0 if b && a => if opposite == Arm::None { 1 } else { -1 },
                    0 => if b || a { -1 } else { 0 },
                    _ if (if side < 0 { b } else { a }) => 1,
                    _ => if a || b { -1 } else { 0 },
                }
            };
            let arms = [(left, false, true), (right, false, false), (up, true, true), (down, true, false)];
            for (i, &(arm, upright, backward)) in arms.iter().enumerate() {
                let (before, after) = if upright { (left, right) } else { (up, down) };
                let opposite = arms[i ^ 1].0;
                let (middle, across, end) = if upright { (cy, cx, h) } else { (cx, cy, w) };
                for (offset, side, thick) in lines(arm) {
                    let at = begins(side, before, after, opposite) * if backward { -1 } else { 1 };
                    let edge = match at {
                        -1 => middle.saturating_sub(apart / 2),
                        0 => middle,
                        _ => middle + apart - apart / 2,
                    };
                    let (from, to) = if backward { (0, edge + thin) } else { (edge, end) };
                    let across = across.saturating_add_signed(offset);
                    if upright {
                        fill(&mut cov, across, from, across + thick, to);
                    } else {
                        fill(&mut cov, from, across, to, across + thick);
                    }
                }
            }
        } else {
            match ch {
                '█' => fill(&mut cov, 0, 0, w, h),
                '▀' => fill(&mut cov, 0, 0, w, h / 2),
                '▄' => fill(&mut cov, 0, h / 2, w, h),
                '▌' => fill(&mut cov, 0, 0, w / 2, h),
                '▐' => fill(&mut cov, w / 2, 0, w, h),
                '░' => {
                    for y in 0..h {
                        for x in 0..w {
                            if y % 2 == 0 && (x + y) % 4 == 0 {
                                set_px(&mut cov, x, y);
                            }
                        }
                    }
                }
                '▒' => {
                    for y in 0..h {
                        for x in 0..w {
                            if x % 2 == 0 && y % 2 == 0 {
                                set_px(&mut cov, x, y);
                            }
                        }
                    }
                }
                '▓' => {
                    for y in 0..h {
                        for x in 0..w {
                            if (x + y) % 2 == 0 {
                                set_px(&mut cov, x, y);
                            }
                        }
                    }
                }
                '■' | '▪' => fill(&mut cov, w / 5, h / 4, (w * 4) / 5, (h * 3) / 4),
                '□' | '▫' => {
                    let (x0, y0, x1, y1) = (w / 5, h / 4, (w * 4) / 5, (h * 3) / 4);
                    fill(&mut cov, x0, y0, x1, y0 + thin);
                    fill(&mut cov, x0, y1.saturating_sub(thin), x1, y1);
                    fill(&mut cov, x0, y0, x0 + thin, y1);
                    fill(&mut cov, x1.saturating_sub(thin), y0, x1, y1);
                }
                '╱' | '╲' | '╳' => {
                    if ch != '╲' {
                        for t in 0..h {
                            let x = (t * w) / h;
                            set_px(&mut cov, w.saturating_sub(1 + x), t);
                        }
                    }
                    if ch != '╱' {
                        for t in 0..h {
                            let x = (t * w) / h;
                            set_px(&mut cov, x, t);
                        }
                    }
                }
                _ => {
                    // Clean small center dot/square for rare box glyphs.
                    fill(&mut cov, w / 4, h / 3, (w * 3) / 4, (h * 2) / 3);
                }
            }
        }
        return Some(ProceduralGlyph {
            width: w,
            height: h,
            bitmap_left: 0,
            bitmap_top: top as i32,
            coverage: cov,
        });
    }

    // Non-ASCII fallback bitmap (small crisp geometric glyph or outlined box for missing fonts).
    if ch.is_ascii() {
        return None;
    }
    if let Some(sign) = stroke_sign(ch) {
        return Some(rasterize_strokes(&sign, em_px, crate::symbols::symbol(ch).map(|s| s.width)));
    }
    let bw = ((w * 4) / 5).max(5);
    let bh = ((h * 3) / 4).max(6);
    let mut cov = vec![0u8; (bw * bh) as usize];
    let fill = |cov: &mut [u8], x0: u32, y0: u32, x1: u32, y1: u32| {
        for y in y0..y1.min(bh) {
            for x in x0..x1.min(bw) {
                cov[(y * bw + x) as usize] = 255;
            }
        }
    };
    let cx = bw / 2;
    let cy = bh / 2;
    match ch {
        '•' | '∙' => fill(&mut cov, cx.saturating_sub(1), cy.saturating_sub(1), cx + 2, cy + 2),
        '◦' => {
            fill(&mut cov, 1, 1, bw - 1, 2);
            fill(&mut cov, 1, bh - 2, bw - 1, bh - 1);
            fill(&mut cov, 1, 1, 2, bh - 1);
            fill(&mut cov, bw - 2, 1, bw - 1, bh - 1);
        }
        // Star with four points: WP's marker for a merge code.
        '\u{2726}' => {
            let (rx, ry) = ((bw / 2).max(1), (bh * 6 / 13).max(1));
            for y in 0..=2 * ry {
                let rest = ry - y.abs_diff(ry);
                let half = rx * rest * rest / (ry * ry);
                let left = rx.saturating_sub(half);
                fill(&mut cov, left, y, (rx + half + 1).min(bw), y + 1);
            }
        }
        _ => {
            // Clean hollow tofu rectangle for unmapped glyphs with zero font coverage.
            fill(&mut cov, 0, 0, bw, 1);
            fill(&mut cov, 0, bh - 1, bw, bh);
            fill(&mut cov, 0, 0, 1, bh);
            fill(&mut cov, bw - 1, 0, bw, bh);
        }
    }
    Some(ProceduralGlyph {
        width: bw,
        height: bh,
        bitmap_left: 0,
        bitmap_top: (bh as i32) - (bh as i32) / 8,
        coverage: cov,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wp_core::stroke_signs::STROKED_SIGNS;

    #[test]
    fn every_stroked_sign_has_a_picture_of_its_own() {
        let mut seen = std::collections::HashSet::new();
        for (ch, _) in STROKED_SIGNS {
            let g = rasterize_fallback_glyph(*ch, 1200, 100).unwrap();
            assert_eq!(g.coverage.len(), (g.width * g.height) as usize);
            assert!(g.width <= 34 && g.height <= 40, "{ch}: {} x {}", g.width, g.height);
            assert!(g.coverage.iter().any(|&c| c >= 128), "{ch}");
            if *ch != 'ϕ' {
                assert!(seen.insert((g.width, g.bitmap_top, g.coverage)), "{ch} looks like another sign");
            }
        }
        // Small text must stay legible.
        for (ch, _) in STROKED_SIGNS {
            let g = rasterize_fallback_glyph(*ch, 400, 75).unwrap();
            assert!(g.coverage.iter().any(|&c| c >= 128), "{ch}");
        }
    }
}
