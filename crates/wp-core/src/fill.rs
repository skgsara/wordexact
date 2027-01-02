//! Gradients and patterns behind graphics boxes, as WP 8.1 shows them. See docs/re/23.

use crate::graphics::{integer_sin_cos_1024, DecodedRaster};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GradientShape {
    Linear,
    Radial,
    Rectangular,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FillKind {
    Gradient {
        shape: GradientShape,
        /// 0 for a smooth change of color.
        steps: u16,
        /// Counterclockwise.
        degrees: i16,
        /// Where the foreground color is, from the left and the top in 1/65535.
        center: (u16, u16),
    },
    /// WP's pattern number, from 1.
    Pattern(u8),
}

/// A fill that is not one color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FillPattern {
    pub kind: FillKind,
    pub fg: [u8; 3],
    pub bg: [u8; 3],
}

/// The patterns that are little pictures. WP's are artwork and are not copied: these are drawn by rules of our own,
/// repeat every 16 pixels as WP's do and read as the same thing.
fn picture_dot(number: u8, x: i32, y: i32) -> Option<bool> {
    // Twice the way from the middle of the nearest arch in rows `high` pixels apart, every other row moved by half.
    let arch = |x: i32, y: i32, wide: i32, high: i32| {
        let row = y.div_euclid(high);
        let across = (x + row.rem_euclid(2) * wide / 2).rem_euclid(wide);
        (2 * across + 1 - wide, 2 * y.rem_euclid(high) + 1)
    };
    let round = |(x, y): (i32, i32)| x * x + y * y;
    Some(match number {
        // Bricks on a slope.
        19 => {
            let (rise, fall) = (x + y, x - y);
            rise.rem_euclid(8) == 0 || (fall + 8 * rise.div_euclid(8)).rem_euclid(16) < 2
        }
        // Scales of a fish: round edges that hang down.
        20 => {
            let (across, down) = arch(x, y, 16, 8);
            match across.abs() {
                15 => down < 8,
                13 => (7..11).contains(&down),
                11 => (9..13).contains(&down),
                9 | 7 => (11..15).contains(&down),
                _ => down > 12,
            }
        }
        // Cells of a honeycomb.
        21 => {
            let (x, y) = (x.rem_euclid(16), y.rem_euclid(8));
            match if y < 4 { y } else { 8 - y } {
                0 => (5..11).contains(&x),
                1 => x == 4 || x == 11,
                4 => !(3..13).contains(&x),
                _ => x == 3 || x == 12,
            }
        }
        // Small clouds.
        22 => {
            let (across, down) = arch(x, y, 8, 6);
            match across.abs() {
                7 => down > 4,
                5 => down == 3,
                _ => down == 1,
            }
        }
        // A wire fence: steep wires that are twisted where they cross.
        23 => {
            let (x, y) = (x.rem_euclid(8), y.rem_euclid(16));
            let wire = (if y < 8 { y } else { 15 - y }) / 2;
            x == wire || x == 7 - wire || wire == 3 && (3..5).contains(&x)
        }
        // Woven bands.
        24 => {
            let (rise, fall) = (x + y, x - y);
            let over = (rise.div_euclid(8) + fall.div_euclid(8)).rem_euclid(2) == 0;
            (if over { rise } else { fall }).rem_euclid(4) < 2
        }
        // Balls with a light on them.
        26 => {
            let moved = 8 * y.div_euclid(8).rem_euclid(2);
            let (x, y) = (2 * (x + moved).rem_euclid(16) - 7, 2 * y.rem_euclid(8) - 7);
            round((x, y)) <= 62 && round((x + 3, y + 3)) > 4
        }
        // Waves that are about to break.
        30 => {
            let row = y.div_euclid(8);
            let (x, y) = ((x + 8 * row.rem_euclid(2)).rem_euclid(16), y.rem_euclid(8));
            match x {
                0..=9 => y == 6 - x / 2,
                10 | 11 => y == 1,
                12 => y == 2 || y == 5,
                13 => y == 3 || y == 6,
                _ => y == 7,
            }
        }
        // A wall of round stones.
        31 => {
            let (across, down) = arch(x, y, 16, 8);
            round((across, 16 - down)) > 220
        }
        _ => return None,
    })
}

/// `true` where a pattern has its foreground color. `None` for a number WP does not have.
fn pattern_dot(number: u8, x: i32, y: i32) -> Option<bool> {
    let on = |v: i32, period: i32, width: i32| v.rem_euclid(period) < width;
    let plus = |x: i32, y: i32| {
        let (x, y) = (x.rem_euclid(16), y.rem_euclid(16));
        x < 9 && y < 9 && ((3..6).contains(&x) || (3..6).contains(&y))
    };
    Some(match number {
        1 => on(x + y, 2, 1),
        2 => on(x + 2 * y, 4, 1) && on(y, 1, 1),
        3 => on(y, 2, 1) && on(x + y, 4, 1),
        4 => on(x, 4, 1) || on(y, 4, 1),
        5 => on(x, 8, 1) || on(y, 8, 1),
        6 => on(x + y, 8, 2) || on(x - y, 8, 2),
        7 => on(x + y, 16, 2) || on(x - y, 16, 2),
        8 => on(y, 4, 1),
        9 => on(y, 8, 1),
        10 => on(x, 4, 1),
        11 => on(x, 8, 1),
        12 => on(x + y, 8, 2),
        13 => on(x + y, 16, 2),
        14 => on(x - y, 8, 2),
        15 => on(x - y, 16, 2),
        16 => on(x, 8, 4) != on(y, 8, 4),
        17 => on(x, 16, 8) != on(y, 16, 8),
        18 => on(y, 8, 2) || on(x + 8 * y.div_euclid(8), 16, 2),
        25 => {
            let line = |v: i32| matches!(v.rem_euclid(16), 0 | 2 | 4);
            line(x) || line(y)
        }
        27 => {
            let (x, y) = (x.rem_euclid(8), y.rem_euclid(8));
            x < 7 && y < 7 && !((1..5).contains(&x) && (1..5).contains(&y))
        }
        28 => plus(x, y) || plus(x + 8, y + 8),
        29 => x.rem_euclid(8) > y.rem_euclid(8),
        _ => return picture_dot(number, x, y),
    })
}

/// Percentage of the foreground color in a pattern.
fn pattern_share(number: u8) -> u32 {
    match number {
        1 | 16 | 17 => 50,
        2 | 8 | 10 | 12 | 14 => 25,
        3 | 9 | 11 | 13 | 15 => 13,
        4 | 6 | 29 => 44,
        5 | 7 => 23,
        18 | 25 => 34,
        19 => 23,
        20 => 28,
        21 => 19,
        22 => 29,
        23 => 25,
        24 => 50,
        26 => 37,
        30 => 14,
        27 => 52,
        28 => 35,
        31 => 33,
        _ => 100,
    }
}

fn mix(a: [u8; 3], b: [u8; 3], share_of_b: u32, whole: u32) -> [u8; 3] {
    std::array::from_fn(|i| {
        let sum = u64::from(a[i]) * u64::from(whole - share_of_b) + u64::from(b[i]) * u64::from(share_of_b);
        ((sum + u64::from(whole) / 2) / u64::from(whole)) as u8
    })
}

const ONE: i64 = 1 << 16;

/// Colors of a fill on a grid of pixels.
pub struct FillPainter {
    fill: FillPattern,
    center: (i64, i64),
    /// Direction of the change of color, and the one across it (in 1/1024).
    down: (i64, i64),
    along: (i64, i64),
    /// Longest way from the center: forward and back in both directions, then in any.
    reach: [i64; 4],
    reach2: i64,
}

impl FillPattern {
    /// The color of the fill seen from far away.
    pub fn average(&self) -> [u8; 3] {
        match self.kind {
            FillKind::Gradient { .. } => mix(self.fg, self.bg, 1, 2),
            FillKind::Pattern(n) => mix(self.bg, self.fg, pattern_share(n), 100),
        }
    }

    pub fn painter(self, width: i32, height: i32) -> FillPainter {
        let (w, h) = (i64::from(width.clamp(1, 1 << 15)), i64::from(height.clamp(1, 1 << 15)));
        let (degrees, center) = match self.kind {
            FillKind::Gradient { degrees, center, .. } => (i32::from(degrees), center),
            FillKind::Pattern(_) => (0, (0, 0)),
        };
        let center = (w * i64::from(center.0) / 65535, h * i64::from(center.1) / 65535);
        let (sin, cos) = integer_sin_cos_1024(degrees * 10);
        let (sin, cos) = (i64::from(sin), i64::from(cos));
        let (down, along) = ((sin, cos), (cos, -sin));
        let mut p = FillPainter { fill: self, center, down, along, reach: [1; 4], reach2: 1 };
        for (x, y) in [(0, 0), (w, 0), (0, h), (w, h)] {
            let (x, y) = (x - center.0, y - center.1);
            let (d, a) = (x * down.0 + y * down.1, x * along.0 + y * along.1);
            for (r, v) in p.reach.iter_mut().zip([d, -d, a, -a]) {
                *r = (*r).max(v);
            }
            p.reach2 = p.reach2.max(x * x + y * y);
        }
        p
    }

    /// The fill as a picture, for printing. Patterns get one pixel for 12 WPU, as on the screen.
    pub(crate) fn raster(self, (width_wpu, height_wpu): (i32, i32)) -> DecodedRaster {
        const LONGEST: i32 = 1100;
        let cell = match self.kind {
            FillKind::Gradient { .. } => (width_wpu.max(height_wpu) / 160).max(12),
            FillKind::Pattern(_) => 12,
        };
        let size = |v: i32| (v / cell).clamp(1, LONGEST);
        let (w, h) = (size(width_wpu), size(height_wpu));
        let painter = self.painter(w, h);
        let rgba = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let [r, g, b] = painter.color(x, y);
                [r, g, b, 255]
            })
            .collect();
        DecodedRaster { width: w as u32, height: h as u32, rgba }
    }
}

impl FillPainter {
    pub fn color(&self, x: i32, y: i32) -> [u8; 3] {
        let (shape, steps) = match self.fill.kind {
            FillKind::Pattern(n) => {
                return match pattern_dot(n, x, y) {
                    Some(true) => self.fill.fg,
                    Some(false) => self.fill.bg,
                    None => self.fill.average(),
                }
            }
            FillKind::Gradient { shape, steps, .. } => (shape, steps),
        };
        let (x, y) = (i64::from(x) - self.center.0, i64::from(y) - self.center.1);
        let way = |(dx, dy): (i64, i64), forward: i64, back: i64| {
            let d = x * dx + y * dy;
            if d >= 0 { d * ONE / forward } else { -d * ONE / back }
        };
        let far = match shape {
            GradientShape::Linear => way(self.down, self.reach[0], self.reach[1]),
            GradientShape::Rectangular => way(self.down, self.reach[0], self.reach[1])
                .max(way(self.along, self.reach[2], self.reach[3])),
            GradientShape::Radial => {
                let part = i128::from(x * x + y * y) * i128::from(ONE * ONE) / i128::from(self.reach2);
                (part as u64).isqrt() as i64
            }
        };
        let mut far = far.clamp(0, ONE);
        if steps > 0 {
            // WP draws one more than the number says, from the one color to the other.
            let n = i64::from(steps) + 1;
            far = (far * n / ONE).min(n - 1) * ONE / (n - 1);
        }
        mix(self.fill.fg, self.fill.bg, far as u32, ONE as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(shape: GradientShape, steps: u16, degrees: i16, center: (u16, u16)) -> FillPattern {
        FillPattern {
            kind: FillKind::Gradient { shape, steps, degrees, center },
            fg: [0; 3],
            bg: [255; 3],
        }
    }

    #[test]
    fn gradients_run_from_the_center_to_the_edges() {
        let gray = |f: FillPattern, x, y| f.painter(60, 200).color(x, y)[0];
        let top = gradient(GradientShape::Linear, 0, 0, (0x8000, 0));
        assert_eq!((gray(top, 5, 0), gray(top, 50, 100), gray(top, 0, 200)), (0, 128, 255));
        let quarter = gradient(GradientShape::Linear, 0, 0, (0x8000, 0x4000));
        assert!(gray(quarter, 9, 0) > 250 && gray(quarter, 9, 50) < 5 && gray(quarter, 9, 199) > 250);
        // Turned by 30 degrees counterclockwise, the dark line rises to the right.
        let turned = gradient(GradientShape::Linear, 0, 30, (0x8000, 0x8000));
        assert!(gray(turned, 59, 100 - 17) < 8 && gray(turned, 59, 117) > 30);
        let round = gradient(GradientShape::Radial, 0, 0, (0x8000, 0x8000));
        assert!(gray(round, 30, 100) < 5 && gray(round, 0, 0) > 250 && gray(round, 0, 100) < 80);
        let square = gradient(GradientShape::Rectangular, 0, 0, (0x8000, 0x8000));
        assert!(gray(square, 0, 100) > 245 && gray(square, 30, 0) > 250 && gray(square, 30, 100) < 10);
        let steps = gradient(GradientShape::Linear, 8, 0, (0, 0));
        let shades: std::collections::BTreeSet<u8> = (0..=200).map(|y| gray(steps, 0, y)).collect();
        assert_eq!(shades.len(), 9);
        assert!(shades.contains(&32) && shades.contains(&255));
    }

    #[test]
    fn patterns_have_the_share_of_ink_of_their_tint() {
        for n in 1..=33 {
            let dots = (0..48 * 48).filter(|i| pattern_dot(n, i % 48, i / 48) == Some(true)).count() as i32;
            if pattern_dot(n, 0, 0).is_some() {
                assert!((dots * 100 / (48 * 48) - pattern_share(n) as i32).abs() <= 1, "pattern {n}: {dots}");
            }
        }
        // Any size and center is safe.
        for size in [(0, 0), (1, 1), (i32::MAX, 3)] {
            let f = gradient(GradientShape::Radial, 65535, -30000, (65535, 0));
            f.painter(size.0, size.1).color(i32::MAX, i32::MIN);
            assert!(f.raster(size).width >= 1);
        }
    }
}
