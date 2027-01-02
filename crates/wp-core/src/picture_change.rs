//! What a graphics box does to its picture: turn, mirror, scale, move, and change its colors, as the
//! image tools of WP 8.1 do. The order and the amounts were read from WP's PostScript
//! (docs/re/38-graphics.md).

use crate::graphics::{
    arc_polygon_points, integer_sin_cos_1024, rounded_rect_polygon_points, DecodedGraphic, DecodedRaster,
    VectorGraphic, VectorPrimitive,
};

/// 1.0 in the numbers of a [`PictureChange`].
pub const ONE: i32 = 1 << 16;
pub const DEFAULT_THRESHOLD: u8 = 127;
/// Most pixels of a turned picture.
const MAX_TURNED_PIXELS: i64 = 16 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureChange {
    /// Scale and distance in parts of the size of the picture, to the right and up.
    pub scale: (i32, i32),
    pub shift: (i32, i32),
    /// Degrees counterclockwise.
    pub turn: i32,
    pub flip: (bool, bool),
    pub invert: bool,
    /// Black and white: what is darker than this becomes black.
    pub monochrome: Option<u8>,
    /// From -1 (black) to 1 (white).
    pub brightness: i32,
    /// From -1 (gray) to 1.
    pub contrast: i32,
    /// 0 as it is, 1 no fill, 2 white.
    pub fill: u8,
    /// Whether the picture's own paper is shown.
    pub background: bool,
}

impl Default for PictureChange {
    fn default() -> Self {
        Self {
            scale: (ONE, ONE),
            shift: (0, 0),
            turn: 0,
            flip: (false, false),
            invert: false,
            monochrome: None,
            brightness: 0,
            contrast: 0,
            fill: 0,
            background: true,
        }
    }
}

/// Column by column: `x' = a x + c y + e`, `y' = b x + d y + f`, with `a` to `d` in 1/65536.
struct Affine {
    a: i64,
    b: i64,
    c: i64,
    d: i64,
    e: i64,
    f: i64,
    /// Width of lines in 1/65536.
    line: i64,
}

fn divide(v: i64, by: i64) -> i64 {
    (v + by / 2).div_euclid(by)
}

impl Affine {
    fn apply(&self, [x, y]: [i32; 2]) -> [i32; 2] {
        let (x, y) = (i64::from(x), i64::from(y));
        let at = |p: i64, q: i64, r: i64| {
            divide(p * x + q * y + r, i64::from(ONE)).clamp(-1_000_000, 1_000_000) as i32
        };
        [at(self.a, self.c, self.e), at(self.b, self.d, self.f)]
    }

    /// Where a point comes from, in 1/65536.
    fn back(&self, x: i64, y: i64) -> Option<(i64, i64)> {
        let det = i128::from(self.a * self.d) - i128::from(self.b * self.c);
        if det == 0 {
            return None;
        }
        let (x, y) = (i128::from(x * i64::from(ONE) - self.e), i128::from(y * i64::from(ONE) - self.f));
        let wide = |v: i128| (v * i128::from(ONE) / det).clamp(i64::MIN.into(), i64::MAX.into()) as i64;
        Some((
            wide(x * i128::from(self.d) - y * i128::from(self.c)),
            wide(y * i128::from(self.a) - x * i128::from(self.b)),
        ))
    }

    fn straight(&self) -> bool {
        self.b == 0 && self.c == 0
    }

    fn width(&self, v: i32) -> i32 {
        divide(i64::from(v) * self.line, i64::from(ONE)).clamp(1, 100_000) as i32
    }
}

impl PictureChange {
    fn moves(&self) -> bool {
        let none = Self::default();
        (self.scale, self.shift, self.turn, self.flip) != (none.scale, none.shift, none.turn, none.flip)
    }

    /// WP turns the picture around its middle after scaling it, then mirrors it, then moves it.
    fn affine(&self, w: i32, h: i32) -> Affine {
        // Tenths of a degree; y goes down here.
        let (sin, cos) = integer_sin_cos_1024((i64::from(self.turn) * 10 / i64::from(ONE)) as i32);
        let (sin, cos) = (i64::from(sin), i64::from(cos));
        let limit = |v: i32| i64::from(v.clamp(-10 * ONE, 10 * ONE));
        let (sx, sy) = (limit(self.scale.0), limit(self.scale.1));
        let fx = if self.flip.0 { -1 } else { 1 };
        let fy = if self.flip.1 { -1 } else { 1 };
        let (a, c) = (cos * sx / 1024 * fx, sin * sy / 1024 * fx);
        let (b, d) = (-sin * sx / 1024 * fy, cos * sy / 1024 * fy);
        let (w, h) = (i64::from(w), i64::from(h));
        let one = i64::from(ONE);
        Affine {
            a,
            b,
            c,
            d,
            e: w * one / 2 + w * limit(self.shift.0) - (a * w + c * h) / 2,
            f: h * one / 2 - h * limit(self.shift.1) - (b * w + d * h) / 2,
            line: (sx.abs() + sy.abs()) / 2,
        }
    }

    /// A color as WP prints it.
    pub fn color(&self, rgb: [u8; 3]) -> [u8; 3] {
        let one = i64::from(ONE);
        let mut out = rgb.map(|v| {
            let v = i64::from(v);
            let k = i64::from(self.brightness).clamp(-one, one);
            let v = if k >= 0 { 255 - (255 - v) * (one - k) / one } else { v * (one + k) / one };
            let k = i64::from(self.contrast).clamp(-one, one);
            let v = match (k >= 0, v < 128) {
                (true, true) => v * (one - k) / one,
                (true, false) => 255 - (255 - v) * (one - k) / one,
                (false, true) => v + (127 - v) * -k / one,
                (false, false) => v - (v - 128) * -k / one,
            };
            v.clamp(0, 255) as u8
        });
        if let Some(least) = self.monochrome {
            let gray = (u32::from(out[0]) * 30 + u32::from(out[1]) * 59 + u32::from(out[2]) * 11) / 100;
            out = [if gray > u32::from(least) { 255 } else { 0 }; 3];
        }
        if self.invert {
            out = out.map(|v| 255 - v);
        }
        out
    }

    fn fill_color(&self, rgb: Option<[u8; 3]>) -> Option<[u8; 3]> {
        match self.fill {
            1 => None,
            2 => rgb.map(|_| [255; 3]),
            _ => rgb.map(|c| self.color(c)),
        }
    }

    fn raster_colors(&self, r: &DecodedRaster) -> DecodedRaster {
        let mut r = r.clone();
        for p in r.rgba.as_chunks_mut::<4>().0 {
            let [x, y, z] = self.color([p[0], p[1], p[2]]);
            *p = [x, y, z, p[3]];
        }
        r
    }

    /// The changed picture, in the area of the old one. Parts that leave it are for the box to cut off.
    pub fn apply(&self, g: &DecodedGraphic) -> DecodedGraphic {
        let moves = self.moves();
        let mut v = match g {
            DecodedGraphic::Raster(r) if !moves => return DecodedGraphic::Raster(self.raster_colors(r)),
            DecodedGraphic::Raster(r) => {
                let (w, h) = g.natural_size_wpu();
                VectorGraphic {
                    width_wpu: w,
                    height_wpu: h,
                    bg_rgb: None,
                    primitives: vec![VectorPrimitive::Raster { x: 0, y: 0, w, h, raster: r.clone() }],
                    meta_json: None,
                }
            }
            DecodedGraphic::Vector(v) => v.clone(),
        };
        v.bg_rgb = v.bg_rgb.filter(|_| self.background && self.fill != 1).map(|c| self.color(c));
        let m = self.affine(v.width_wpu, v.height_wpu);
        if let (true, Some(bg)) = (moves, v.bg_rgb.take()) {
            let (w, h) = (v.width_wpu, v.height_wpu);
            let points = [[0, 0], [w, 0], [w, h], [0, h]].map(|p| m.apply(p)).to_vec();
            v.primitives.iter_mut().for_each(|p| self.primitive(p, &m, moves));
            let paper = VectorPrimitive::Polygon {
                points, closed: true, fill_rgb: Some(bg), stroke_rgb: None, stroke_wpu: 1,
            };
            v.primitives.insert(0, paper);
        } else {
            v.primitives.iter_mut().for_each(|p| self.primitive(p, &m, moves));
        }
        DecodedGraphic::Vector(v)
    }

    fn primitive(&self, p: &mut VectorPrimitive, m: &Affine, moves: bool) {
        match p {
            VectorPrimitive::Rect { fill_rgb, stroke_rgb, .. }
            | VectorPrimitive::Ellipse { fill_rgb, stroke_rgb, .. }
            | VectorPrimitive::Polygon { fill_rgb, stroke_rgb, .. }
            | VectorPrimitive::PolyCurve { fill_rgb, stroke_rgb, .. }
            | VectorPrimitive::Arc { fill_rgb, stroke_rgb, .. } => {
                *fill_rgb = self.fill_color(*fill_rgb);
                *stroke_rgb = stroke_rgb.map(|c| self.color(c));
            }
            VectorPrimitive::Line { stroke_rgb: rgb, .. } => *rgb = self.color(*rgb),
            VectorPrimitive::Text { rgb, outline_rgb, .. } => {
                *rgb = self.color(*rgb);
                *outline_rgb = outline_rgb.map(|c| self.color(c));
            }
            VectorPrimitive::Raster { raster, .. } => *raster = self.raster_colors(raster),
            VectorPrimitive::Shaded { pattern, raster, .. } => {
                if self.fill != 0 {
                    (pattern.fg, pattern.bg) = ([255; 3], [255; 3]);
                    raster.rgba.fill(255);
                } else {
                    (pattern.fg, pattern.bg) = (self.color(pattern.fg), self.color(pattern.bg));
                    *raster = self.raster_colors(raster);
                }
            }
        }
        if !moves {
            return;
        }
        let polygon = |points: Vec<[i32; 2]>, closed, fill_rgb, stroke_rgb, stroke_wpu: i32| VectorPrimitive::Polygon {
            points: points.into_iter().map(|p| m.apply(p)).collect(),
            closed,
            fill_rgb,
            stroke_rgb,
            stroke_wpu: m.width(stroke_wpu),
        };
        let scaled = |v: i32, by: i64| divide(i64::from(v) * by.abs(), i64::from(ONE)) as i32;
        // The corners of an upright area.
        let area = |x: i32, y: i32, w: i32, h: i32| {
            let all = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].map(|p| m.apply(p));
            let least = |i: usize| all.iter().map(|p| p[i]).min().unwrap_or(0);
            let most = |i: usize| all.iter().map(|p| p[i]).max().unwrap_or(0);
            (least(0), least(1), (most(0) - least(0)).max(1), (most(1) - least(1)).max(1))
        };
        let new = match std::mem::replace(p, VectorPrimitive::Text {
            x: 0, y: 0, text: String::new(), size_50pt: 1, rgb: [0; 3], outline_rgb: None, bold: false,
        }) {
            VectorPrimitive::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, dashed } => {
                let (a, b) = (m.apply([x0, y0]), m.apply([x1, y1]));
                VectorPrimitive::Line {
                    x0: a[0], y0: a[1], x1: b[0], y1: b[1], stroke_rgb, stroke_wpu: m.width(stroke_wpu), dashed,
                }
            }
            VectorPrimitive::Rect { x, y, w, h, radius_wpu, fill_rgb, stroke_rgb, stroke_wpu } => {
                if m.straight() {
                    let (x, y, w, h) = area(x, y, w, h);
                    let radius_wpu = m.width(radius_wpu).min(if radius_wpu == 0 { 0 } else { i32::MAX });
                    VectorPrimitive::Rect {
                        x, y, w, h, radius_wpu, fill_rgb, stroke_rgb, stroke_wpu: m.width(stroke_wpu),
                    }
                } else {
                    polygon(rounded_rect_polygon_points(x, y, w, h, radius_wpu), true, fill_rgb, stroke_rgb, stroke_wpu)
                }
            }
            VectorPrimitive::Ellipse { cx, cy, rx, ry, fill_rgb, stroke_rgb, stroke_wpu } => {
                if m.straight() {
                    let [cx, cy] = m.apply([cx, cy]);
                    VectorPrimitive::Ellipse {
                        cx, cy, rx: scaled(rx, m.a), ry: scaled(ry, m.d), fill_rgb, stroke_rgb,
                        stroke_wpu: m.width(stroke_wpu),
                    }
                } else {
                    polygon(arc_polygon_points(cx, cy, rx, ry, 0, 3600, false), true, fill_rgb, stroke_rgb, stroke_wpu)
                }
            }
            VectorPrimitive::Arc { cx, cy, rx, ry, start_deg10, end_deg10, pie, fill_rgb, stroke_rgb, stroke_wpu } => {
                let points = arc_polygon_points(cx, cy, rx, ry, start_deg10, end_deg10, pie);
                polygon(points, pie, fill_rgb, stroke_rgb, stroke_wpu)
            }
            VectorPrimitive::Polygon { points, closed, fill_rgb, stroke_rgb, stroke_wpu } => {
                polygon(points, closed, fill_rgb, stroke_rgb, stroke_wpu)
            }
            VectorPrimitive::PolyCurve { start, segments, closed, fill_rgb, stroke_rgb, stroke_wpu } => {
                let segments = segments.into_iter().map(|s| {
                    let [a, b, c] = [[s[0], s[1]], [s[2], s[3]], [s[4], s[5]]].map(|p| m.apply(p));
                    [a[0], a[1], b[0], b[1], c[0], c[1]]
                });
                VectorPrimitive::PolyCurve {
                    start: m.apply(start), segments: segments.collect(), closed, fill_rgb, stroke_rgb,
                    stroke_wpu: m.width(stroke_wpu),
                }
            }
            // Letters stay upright.
            VectorPrimitive::Text { x, y, text, size_50pt, rgb, outline_rgb, bold } => {
                let [x, y] = m.apply([x, y]);
                let size_50pt = (i64::from(size_50pt) * m.line / i64::from(ONE)).clamp(50, 36_000) as u32;
                VectorPrimitive::Text { x, y, text, size_50pt, rgb, outline_rgb, bold }
            }
            VectorPrimitive::Raster { x, y, w, h, raster } => {
                let to = area(x, y, w, h);
                let raster = turned_raster(&raster, (x, y, w, h), to, m);
                VectorPrimitive::Raster { x: to.0, y: to.1, w: to.2, h: to.3, raster }
            }
            VectorPrimitive::Shaded { points, x, y, w, h, pattern, raster } => {
                let (x, y, w, h) = area(x, y, w, h);
                let points = points.into_iter().map(|p| m.apply(p)).collect();
                VectorPrimitive::Shaded { points, x, y, w, h, pattern, raster }
            }
        };
        *p = new;
    }
}

/// The pixels of a picture that stood in `from` for the area `to` around its new place.
fn turned_raster(
    r: &DecodedRaster,
    from: (i32, i32, i32, i32),
    to: (i32, i32, i32, i32),
    m: &Affine,
) -> DecodedRaster {
    // As many pixels as before, also along the other side after a quarter turn.
    let most = i64::from(r.width.max(r.height));
    let (w, h) = if m.straight() {
        (i64::from(r.width), i64::from(r.height))
    } else {
        let long = i64::from(to.2.max(to.3));
        let (w, h) = ((i64::from(to.2) * most / long).max(1), (i64::from(to.3) * most / long).max(1));
        // A long thin picture that stands aslant would need very many, nearly all of them empty.
        let limit = (i64::from(r.width) * i64::from(r.height) * 3).clamp(1 << 20, MAX_TURNED_PIXELS);
        let less = if w * h > limit { ((w * h / limit) as u64).isqrt() as i64 + 1 } else { 1 };
        ((w / less).max(1), (h / less).max(1))
    };
    let mut rgba = vec![0; (w * h * 4) as usize];
    for (i, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (px, py) = (i as i64 % w, i as i64 / w);
        // The middle of the pixel.
        let x = i64::from(to.0) * 2 * w + (2 * px + 1) * i64::from(to.2);
        let y = i64::from(to.1) * 2 * h + (2 * py + 1) * i64::from(to.3);
        let Some((sx, sy)) = m.back(x.div_euclid(2 * w), y.div_euclid(2 * h)) else { break };
        // Of a picture made nearly nothing, a place may come from very far away.
        let far = 1i64 << 40;
        let column = (sx.clamp(-far, far) - i64::from(from.0) * i64::from(ONE)) * i64::from(r.width);
        let row = (sy.clamp(-far, far) - i64::from(from.1) * i64::from(ONE)) * i64::from(r.height);
        let column = column.div_euclid(i64::from(from.2.max(1)) * i64::from(ONE));
        let row = row.div_euclid(i64::from(from.3.max(1)) * i64::from(ONE));
        if (0..i64::from(r.width)).contains(&column) && (0..i64::from(r.height)).contains(&row) {
            let at = ((row * i64::from(r.width) + column) * 4) as usize;
            pixel.copy_from_slice(&r.rgba[at..at + 4]);
        }
    }
    DecodedRaster { width: w as u32, height: h as u32, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gray levels that WP 8.1 printed for a picture of 18 steps with these settings.
    #[test]
    fn colors_change_as_in_wps_print() {
        let steps = [0, 16, 48, 96, 127, 144, 192, 240, 255];
        let show = |c: PictureChange| steps.map(|v| c.color([v; 3])[0]);
        let none = PictureChange::default();
        assert_eq!(show(PictureChange { contrast: ONE / 2, ..none }), [0, 8, 24, 48, 63, 200, 224, 248, 255]);
        assert_eq!(show(PictureChange { contrast: -ONE / 2, ..none }), [63, 71, 87, 111, 127, 136, 160, 184, 192]);
        assert_eq!(show(PictureChange { brightness: ONE / 2, ..none }), [128, 136, 152, 176, 191, 200, 224, 248, 255]);
        assert_eq!(show(PictureChange { brightness: -ONE / 2, ..none }), [0, 8, 24, 48, 63, 72, 96, 120, 127]);
        // WP has 208 where 207 stands.
        let both = PictureChange { contrast: ONE / 2, brightness: ONE / 4, ..none };
        assert_eq!(show(both), [32, 38, 50, 196, 207, 214, 232, 250, 255]);
        let black = PictureChange { monochrome: Some(60), ..none };
        assert_eq!(show(black), [0, 0, 0, 255, 255, 255, 255, 255, 255]);
    }

    #[test]
    fn a_picture_turns_around_its_middle() {
        let line = VectorPrimitive::Line {
            x0: 0, y0: 0, x1: 200, y1: 100, stroke_rgb: [0; 3], stroke_wpu: 10, dashed: false,
        };
        let pixels = DecodedRaster { width: 2, height: 1, rgba: vec![1, 1, 1, 255, 2, 2, 2, 255] };
        let g = DecodedGraphic::Vector(VectorGraphic {
            width_wpu: 200,
            height_wpu: 100,
            bg_rgb: None,
            primitives: vec![line, VectorPrimitive::Raster { x: 0, y: 0, w: 200, h: 100, raster: pixels }],
            meta_json: None,
        });
        let run = |c: PictureChange| {
            let DecodedGraphic::Vector(v) = c.apply(&g) else { panic!() };
            let [VectorPrimitive::Line { x0, y0, x1, y1, .. }, VectorPrimitive::Raster { x, y, w, h, raster }] =
                &v.primitives[..]
            else {
                panic!()
            };
            ([*x0, *y0, *x1, *y1], [*x, *y, *w, *h], raster.rgba.as_chunks::<4>().0.iter().map(|p| p[0]).collect::<Vec<_>>())
        };
        let none = PictureChange::default();
        let quarter = PictureChange { turn: 90 * ONE, ..none };
        assert_eq!(run(quarter), ([50, 150, 150, -50], [50, -50, 100, 200], vec![2, 1]));
        let mirrored = PictureChange { flip: (true, false), ..none };
        assert_eq!(run(mirrored), ([200, 0, 0, 100], [0, 0, 200, 100], vec![2, 1]));
        let moved = PictureChange { shift: (ONE / 4, ONE / 2), scale: (2 * ONE, ONE), ..none };
        assert_eq!(run(moved).0, [-50, -50, 350, 50]);
    }
}
