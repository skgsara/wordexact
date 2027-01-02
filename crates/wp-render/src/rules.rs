//! Pixels of borders, table lines and graphics lines, as live WP 8.1 places them
//! (`docs/re/38-graphics.md`).

use wp_core::draw_object::dash_pattern;
use wp_core::{dashes, LayoutRule};

/// How a page is put on the screen.
pub struct Screen<'a> {
    pub x: &'a dyn Fn(i32) -> i32,
    pub y: &'a dyn Fn(i32) -> i32,
    /// A length in pixels, rounded.
    pub len: &'a dyn Fn(i32) -> i32,
}

/// A length in whole pixels, rounded down, by a function that rounds to the nearest.
pub(crate) fn round_down(len: &dyn Fn(i32) -> i32, v: i32) -> i32 {
    let n = len(v);
    n - i32::from(len(v.saturating_mul(1000)) < n.saturating_mul(1000))
}

/// A length in whole pixels, an exact half rounded down.
pub(crate) fn round_half_down(len: &dyn Fn(i32) -> i32, v: i32) -> i32 {
    let n = len(v);
    n - i32::from(len(v.saturating_mul(1000)) == n.saturating_mul(1000) - 500)
}

pub(crate) fn round_up(len: &dyn Fn(i32) -> i32, v: i32) -> i32 {
    let down = round_down(len, v);
    down + i32::from(len(v.saturating_mul(1000)) > down.saturating_mul(1000))
}

/// The rectangles of a rule: left, top, width and height. `thick` are the pixels of a line that
/// stands alone.
pub fn rule_pixels(rule: &LayoutRule, screen: &Screen, thick: i32) -> Vec<[i32; 4]> {
    let level = rule.is_level();
    let t = rule.thickness_wpu;
    let (from, to, across) = if level {
        (rule.x0_wpu.min(rule.x1_wpu), rule.x0_wpu.max(rule.x1_wpu), rule.y0_wpu)
    } else {
        (rule.y0_wpu.min(rule.y1_wpu), rule.y0_wpu.max(rule.y1_wpu), rule.x0_wpu.min(rule.x1_wpu))
    };
    let (along, over) = if level { (screen.x, screen.y) } else { (screen.y, screen.x) };
    let (at, thick, [start, end]) = match rule.part {
        Some(part) if part.in_table => {
            // Every line for itself, rounded down; the lower and right sides count from their edge.
            let floor = |v: i32| round_down(screen.len, v);
            let (own, offset, [first, last]) = (floor(t).max(1), floor(part.offset_wpu), part.insets.map(floor));
            let at = if part.far {
                over(across + t + part.offset_wpu) - offset - own
            } else {
                over(across - part.offset_wpu) + offset
            };
            (at, own, [along(from - part.insets[0]) + first, along(to + t + part.insets[1]) - last])
        }
        Some(part) if part.total_wpu > 0 => {
            // The style as a whole is rounded, and its lines get their share of that, rounded down.
            let total = (screen.len)(part.total_wpu).max(1);
            let share = |v: i32| (i64::from(v) * i64::from(total) / i64::from(part.total_wpu)) as i32;
            let at = if part.far {
                over(across + t + part.offset_wpu) - share(part.offset_wpu + t).max(1)
            } else {
                over(across - part.offset_wpu) + share(part.offset_wpu)
            };
            let [first, last] = part.insets;
            // At the far end a line ends with the line that crosses it there.
            let own = share(t).max(1);
            (at, own, [along(from - first) + share(first), along(to + t + last) - share(last + t).max(own) + own])
        }
        _ => (over(across), thick, [along(from), along(to) + thick]),
    };
    let pattern = dash_pattern(rule.dash.into());
    let pieces = if pattern.is_empty() {
        vec![(start, end)]
    } else {
        // Every line and gap is rounded for itself, halves down; in a thick line none is below 2.
        let least = if thick > 1 { 2 } else { 1 };
        let pixels = |v: i32| round_half_down(screen.len, v).max(least);
        dashes(pattern.iter().map(|&v| pixels(v)), start, end)
    };
    pieces
        .into_iter()
        .map(|(a, b)| if level { [a, at, b - a, thick] } else { [at, a, thick, b - a] })
        .collect()
}

/// The rectangles of a line in the border of a box. `place`: left, top, width and height of the box in WPU;
/// `corner`: its first pixel. The right and lower lines count from the size of the box rounded up, but WP draws
/// nothing right of its width rounded to the nearest. The last pixel of the lower right corner stays free.
pub fn box_rule_pixels(rule: &LayoutRule, place: [i32; 4], corner: [i32; 2], len: &dyn Fn(i32) -> i32) -> Vec<[i32; 4]> {
    let [left, top, width, height] = place;
    let up = |v: i32| round_up(len, v);
    let single = rule.part.is_none();
    let inside = |v: i32, size: i32| match v > size / 2 {
        true if single => up(size) - round_down(len, size - v).max(1),
        true => up(size) - len(size - v),
        false => len(v),
    };
    let screen = Screen { x: &|v| corner[0] + inside(v - left, width), y: &|v| corner[1] + inside(v - top, height), len };
    let end = corner[0] + len(width);
    let last = [corner[0] + up(width) - 1, corner[1] + up(height) - 1];
    let mut out = Vec::new();
    for [x, y, w, h] in rule_pixels(rule, &screen, round_down(len, rule.thickness_wpu).max(1)) {
        let w = w.min(end - x);
        if last[0] < end && x + w > last[0] && y + h > last[1] {
            out.push([x, y, w, h - 1]);
            out.push([x, y + h - 1, w - 1, 1]);
        } else {
            out.push([x, y, w, h]);
        }
    }
    out.retain(|r| r[2] > 0 && r[3] > 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use wp_core::RulePart;

    fn px(v: i32) -> i32 {
        (v + 6).div_euclid(12)
    }

    fn pixels(rule: LayoutRule) -> Vec<[i32; 4]> {
        rule_pixels(&rule, &Screen { x: &px, y: &px, len: &px }, px(rule.thickness_wpu).max(1))
    }

    /// Styles of several lines (width and gap) at 100 %, read from the window of live WP 8.1:
    /// first pixel and thickness of each line.
    #[test]
    fn lines_of_a_style_share_its_pixels() {
        type Lines = &'static [(i32, i32)];
        let seen: [(Lines, Lines); 10] = [
            (&[(16, 16), (16, 0)], &[(0, 1), (2, 1)]),
            (&[(80, 16), (16, 0)], &[(0, 6), (7, 1)]),
            (&[(16, 16), (80, 0)], &[(0, 1), (2, 6)]),
            (&[(16, 16), (16, 16), (16, 0)], &[(0, 1), (2, 1), (5, 1)]),
            (&[(24, 24), (24, 0)], &[(0, 2), (4, 2)]),
            (&[(20, 20), (20, 0)], &[(0, 1), (3, 1)]),
            (&[(12, 30), (40, 10), (12, 0)], &[(0, 1), (3, 3), (7, 1)]),
            (&[(16, 40), (16, 40), (16, 0)], &[(0, 1), (4, 1), (9, 1)]),
            (&[(36, 16), (36, 0)], &[(0, 2), (4, 2)]),
            (&[(160, 16), (20, 0)], &[(0, 13), (14, 1)]),
        ];
        for (lines, want) in seen {
            let total_wpu: i32 = lines.iter().map(|l| l.0 + l.1).sum();
            let mut offset_wpu = 0;
            for (line, want) in lines.iter().zip(want) {
                let part = Some(RulePart { offset_wpu, total_wpu, far: false, in_table: false, insets: [0; 2] });
                let rule = LayoutRule::new(false, 1200, 2400 + offset_wpu, 1200, line.0, [0; 3]);
                let got = pixels(LayoutRule { part, ..rule });
                assert_eq!(got[0][1..], [200 + want.0, got[0][2], want.1], "{lines:?}");
                offset_wpu += line.0 + line.1;
            }
        }
    }

    #[test]
    fn the_far_sides_count_from_their_own_edge() {
        // The double border of a figure box that ends at 3300: lines in the pixels 271 and 274.
        for (x, offset_wpu, want) in [(3284, 0, 274), (3252, 32, 271)] {
            let part = Some(RulePart { offset_wpu, total_wpu: 48, far: true, in_table: false, insets: [0; 2] });
            let rule = LayoutRule { part, ..LayoutRule::new(true, x, 1200, 1200, 16, [0; 3]) };
            assert_eq!(pixels(rule)[0][0], want);
        }
    }

    #[test]
    fn dashes_are_whole_pixels() {
        let runs = |dash: u8, thickness: i32| -> Vec<i32> {
            let rule = LayoutRule { dash, ..LayoutRule::new(false, 1200, 1200, 3000, thickness, [0; 3]) };
            let got = pixels(rule);
            got.windows(2).take(3).flat_map(|w| [w[0][2], w[1][0] - w[0][0] - w[0][2]]).collect()
        };
        assert_eq!(runs(1, 16), [18, 6, 18, 6, 18, 6]);
        assert_eq!(runs(4, 16), [5, 1, 5, 1, 5, 1]);
        assert_eq!(runs(4, 48), [5, 2, 5, 2, 5, 2]);
        assert_eq!(runs(5, 16), [1; 6]);
        assert_eq!(runs(5, 48), [2; 6]);
        assert_eq!(runs(7, 16), [1, 5, 1, 5, 1, 11]);
        assert_eq!(runs(10, 48), [8, 5, 8, 5, 2, 5]);
        assert_eq!(runs(14, 16), [21, 6, 21, 6, 6, 6]);
    }
}
