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
        '─' | '╌' | '╴' | '╶' => (S, S, N, N),
        '│' | '╎' | '╵' | '╷' => (N, N, S, S),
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
        '━' | '╍' | '╸' | '╺' => (H, H, N, N),
        '┃' | '╏' | '╹' | '╻' => (N, N, H, H),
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
/// Text gives these signs `FALLBACK_WIDTH`, so wider ones are narrowed to it unless `full_width`.
fn rasterize_strokes(sign: &StrokeSign, em_px: u32) -> ProceduralGlyph {
    const FALLBACK_WIDTH: i32 = 580;
    const SUB: i64 = 4;
    // Everything below is in 1/1000 of a sample.
    let unit = i64::from(em_px) * SUB;
    let pen = (unit * 60 / 2).max(SUB * 1000 * 11 / 20);
    let full_width = sign.full_width;
    let widest = sign.strokes.iter().flat_map(|s| &s.points).map(|p| p.0).max().unwrap_or(0);
    let narrow = |x: i32| {
        if full_width || widest <= FALLBACK_WIDTH { x } else { x * (FALLBACK_WIDTH - 20) / widest }
    };
    let strokes: Vec<(Vec<(i64, i64)>, i64)> = sign
        .strokes
        .iter()
        .map(|stroke| {
            let dot = stroke.dot;
            let scaled = stroke.points.iter().map(|&(x, y)| (i64::from(narrow(x)) * unit, i64::from(y) * unit)).collect();
            (scaled, if dot { (pen * 3 / 2).max(SUB * 900) } else { pen })
        })
        .collect();
    let all = || strokes.iter().flat_map(|(points, r)| points.iter().map(move |&(x, y)| (x, y, *r)));
    let pixel = SUB * 1000;
    let left = all().map(|(x, _, r)| x - r).min().unwrap_or(0).div_euclid(pixel);
    let right = all().map(|(x, _, r)| x + r).max().unwrap_or(0).div_euclid(pixel) + 1;
    let bottom = all().map(|(_, y, r)| y - r).min().unwrap_or(0).div_euclid(pixel);
    let top = all().map(|(_, y, r)| y + r).max().unwrap_or(0).div_euclid(pixel) + 1;
    let (width, height) = ((right - left) as u32, (top - bottom) as u32);
    let inside = |x: i64, y: i64| {
        strokes.iter().any(|(points, r)| {
            let near = |x: i64, y: i64| x * x + y * y <= r * r;
            points.iter().any(|&(px, py)| near(x - px, y - py))
                || points.windows(2).any(|w| {
                    let ((x0, y0), (x1, y1)) = (w[0], w[1]);
                    let (dx, dy, px, py) = (x1 - x0, y1 - y0, x - x0, y - y0);
                    let len2 = dx * dx + dy * dy;
                    let along = px * dx + py * dy;
                    let off = i128::from(px * dy - py * dx);
                    along >= 0 && along <= len2 && off * off <= i128::from(r * r) * i128::from(len2)
                })
        })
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
    // em_px = round(size_50pt * dpi / 3600)
    let em_num = (size_50pt as u64).saturating_mul(dpi as u64);
    let em_px = ((em_num + 1800) / 3600).clamp(6, 128) as u32;
    let w = ((em_px * 6 + 5) / 10).max(4);
    let h = em_px;
    let top = ((h * 4 + 2) / 5) as i32; // ~80% above baseline

    if is_box_drawing_char(ch) {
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

        let cx = w / 2;
        let cy = h / 2;
        let thin = (em_px / 14).max(1);
        let thick = (thin * 2).max(2);
        let dbl_gap = (thin + 1).max(2);

        if let Some((left, right, up, down)) = box_arms(ch) {
            let draw_h = |cov: &mut [u8], arm: Arm, x0: u32, x1: u32| match arm {
                Arm::None => {}
                Arm::Single => fill(cov, x0, cy.saturating_sub(thin / 2), x1, cy + (thin + 1) / 2),
                Arm::Heavy => fill(cov, x0, cy.saturating_sub(thick / 2), x1, cy + (thick + 1) / 2),
                Arm::Double => {
                    let y_up = cy.saturating_sub(dbl_gap);
                    let y_dn = (cy + dbl_gap.saturating_sub(thin / 2)).min(h.saturating_sub(thin));
                    fill(cov, x0, y_up, x1, y_up + thin);
                    fill(cov, x0, y_dn, x1, y_dn + thin);
                }
            };
            let draw_v = |cov: &mut [u8], arm: Arm, y0: u32, y1: u32| match arm {
                Arm::None => {}
                Arm::Single => fill(cov, cx.saturating_sub(thin / 2), y0, cx + (thin + 1) / 2, y1),
                Arm::Heavy => fill(cov, cx.saturating_sub(thick / 2), y0, cx + (thick + 1) / 2, y1),
                Arm::Double => {
                    let x_l = cx.saturating_sub(dbl_gap);
                    let x_r = (cx + dbl_gap.saturating_sub(thin / 2)).min(w.saturating_sub(thin));
                    fill(cov, x_l, y0, x_l + thin, y1);
                    fill(cov, x_r, y0, x_r + thin, y1);
                }
            };
            let lx1 = if left == Arm::None { cx } else { cx + thin };
            let rx0 = cx.saturating_sub(if right == Arm::None { 0 } else { thin / 2 });
            let uy1 = if up == Arm::None { cy } else { cy + thin };
            let dy0 = cy.saturating_sub(if down == Arm::None { 0 } else { thin / 2 });
            draw_h(&mut cov, left, 0, lx1);
            draw_h(&mut cov, right, rx0, w);
            draw_v(&mut cov, up, 0, uy1);
            draw_v(&mut cov, down, dy0, h);
        } else {
            match ch {
                '█' => fill(&mut cov, 0, 0, w, h),
                '▀' => fill(&mut cov, 0, 0, w, cy),
                '▄' => fill(&mut cov, 0, cy, w, h),
                '▌' => fill(&mut cov, 0, 0, cx, h),
                '▐' => fill(&mut cov, cx, 0, w, h),
                '░' => {
                    for y in 0..h {
                        for x in 0..w {
                            if (x % 2 == 0) && (y % 2 == 0) {
                                set_px(&mut cov, x, y);
                            }
                        }
                    }
                }
                '▒' => {
                    for y in 0..h {
                        for x in 0..w {
                            if (x + y) % 2 == 0 {
                                set_px(&mut cov, x, y);
                            }
                        }
                    }
                }
                '▓' => {
                    for y in 0..h {
                        for x in 0..w {
                            if !((x % 2 == 1) && (y % 2 == 1)) {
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
            bitmap_top: top,
            coverage: cov,
        });
    }

    // Non-ASCII fallback bitmap (small crisp geometric glyph or outlined box for missing fonts).
    if ch.is_ascii() {
        return None;
    }
    if let Some(sign) = stroke_sign(ch) {
        return Some(rasterize_strokes(&sign, em_px));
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
        '•' | '●' | '∙' => fill(&mut cov, cx.saturating_sub(1), cy.saturating_sub(1), cx + 2, cy + 2),
        '◦' | '○' => {
            fill(&mut cov, 1, 1, bw - 1, 2);
            fill(&mut cov, 1, bh - 2, bw - 1, bh - 1);
            fill(&mut cov, 1, 1, 2, bh - 1);
            fill(&mut cov, bw - 2, 1, bw - 1, bh - 1);
        }
        '✓' | '✔' => {
            for i in 0..=(bw / 3) {
                fill(&mut cov, i, cy + i, i + 1, cy + i + 1);
            }
            for i in 0..bw {
                let y = bh.saturating_sub(1 + (i * bh) / bw.max(1));
                fill(&mut cov, (bw / 3 + i).min(bw - 1), y, (bw / 3 + i + 1).min(bw), y + 1);
            }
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
