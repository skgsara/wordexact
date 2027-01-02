//! Drawings as WP Draw has them: lines, curves, areas, arcs, letters and groups, which can be changed again.
//!
//! How WP Draw stores each was read from drawings made in the live program; see `docs/re/38-graphics.md`.

use crate::chart::isqrt_i64;
use crate::graphics::{decode_wpg2, VectorGraphic, VectorPrimitive};
use serde::{Deserialize, Serialize};

type Rgb = [u8; 3];

/// A shape of a [`VectorScene`]. `dash` is WP's number of the line's pattern, 0 for a whole line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VectorShape {
    Line {
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        stroke_rgb: Rgb,
        stroke_wpu: i32,
        #[serde(default)]
        arrow_end: bool,
        #[serde(default, alias = "dashed", deserialize_with = "dash_number")]
        dash: u8,
    },
    /// Lines from point to point.
    Polyline {
        points: Vec<[i32; 2]>,
        stroke_rgb: Rgb,
        stroke_wpu: i32,
        #[serde(default)]
        dash: u8,
    },
    Rect {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        #[serde(default)]
        radius_wpu: i32,
        fill_rgb: Option<Rgb>,
        stroke_rgb: Option<Rgb>,
        stroke_wpu: i32,
        #[serde(default)]
        dash: u8,
    },
    Ellipse {
        cx: i32,
        cy: i32,
        rx: i32,
        ry: i32,
        fill_rgb: Option<Rgb>,
        stroke_rgb: Option<Rgb>,
        stroke_wpu: i32,
        #[serde(default)]
        dash: u8,
    },
    /// A part of an ellipse, against the clock from `start_deg10` to `end_deg10`; a slice if `pie`.
    Arc {
        cx: i32,
        cy: i32,
        rx: i32,
        ry: i32,
        start_deg10: i32,
        end_deg10: i32,
        #[serde(default)]
        pie: bool,
        #[serde(default)]
        fill_rgb: Option<Rgb>,
        stroke_rgb: Option<Rgb>,
        stroke_wpu: i32,
        #[serde(default)]
        dash: u8,
    },
    Polygon {
        points: Vec<[i32; 2]>,
        fill_rgb: Option<Rgb>,
        stroke_rgb: Option<Rgb>,
        stroke_wpu: i32,
        #[serde(default)]
        dash: u8,
    },
    /// Cubic curves: two control points and the end of each.
    Curve {
        start: [i32; 2],
        segments: Vec<[i32; 6]>,
        #[serde(default)]
        closed: bool,
        #[serde(default)]
        fill_rgb: Option<Rgb>,
        stroke_rgb: Option<Rgb>,
        stroke_wpu: i32,
        #[serde(default)]
        dash: u8,
    },
    Text {
        x: i32,
        y: i32,
        text: String,
        size_50pt: u32,
        rgb: Rgb,
        #[serde(default)]
        bold: bool,
    },
    Group { shapes: Vec<VectorShape> },
}

/// Editable drawing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VectorScene {
    pub width_wpu: i32,
    pub height_wpu: i32,
    #[serde(default)]
    pub bg_rgb: Option<Rgb>,
    pub shapes: Vec<VectorShape>,
}

impl Default for VectorScene {
    fn default() -> Self {
        Self { width_wpu: 3000, height_wpu: 2000, bg_rgb: Some([255, 255, 255]), shapes: Vec::new() }
    }
}

/// WP's number of a pattern, or whether the line was dashed in the files of earlier versions.
fn dash_number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Dash {
        Number(u8),
        Is(bool),
    }
    Ok(match Dash::deserialize(d)? {
        Dash::Number(n) => n,
        Dash::Is(on) => if on { 3 } else { 0 },
    })
}

/// Groups in groups deeper than this are taken apart.
const MOST_NESTED: usize = 16;

/// Left, top, right and bottom.
pub type Area = [i32; 4];

impl VectorShape {
    /// Keep every place and length within what a picture can have, so that nothing computed from them overflows.
    fn keep_within(&mut self, most: i32) {
        let keep = |all: &mut [&mut i32]| all.iter_mut().for_each(|v| **v = (**v).clamp(-most, most));
        let places = |points: &mut [[i32; 2]]| points.iter_mut().flatten().for_each(|v| *v = (*v).clamp(-most, most));
        match self {
            Self::Line { x0, y0, x1, y1, stroke_wpu, .. } => keep(&mut [x0, y0, x1, y1, stroke_wpu]),
            Self::Rect { x, y, w, h, radius_wpu, stroke_wpu, .. } => keep(&mut [x, y, w, h, radius_wpu, stroke_wpu]),
            Self::Ellipse { cx, cy, rx, ry, stroke_wpu, .. } => keep(&mut [cx, cy, rx, ry, stroke_wpu]),
            Self::Arc { cx, cy, rx, ry, start_deg10, end_deg10, stroke_wpu, .. } => {
                keep(&mut [cx, cy, rx, ry, start_deg10, end_deg10, stroke_wpu]);
            }
            Self::Polyline { points, stroke_wpu, .. } | Self::Polygon { points, stroke_wpu, .. } => {
                keep(&mut [stroke_wpu]);
                places(points);
            }
            Self::Curve { start, segments, stroke_wpu, .. } => {
                keep(&mut [stroke_wpu]);
                places(std::slice::from_mut(start));
                segments.iter_mut().flatten().for_each(|v| *v = (*v).clamp(-most, most));
            }
            Self::Text { x, y, size_50pt, .. } => {
                keep(&mut [x, y]);
                *size_50pt = (*size_50pt).min(36_000);
            }
            Self::Group { shapes } => shapes.iter_mut().for_each(|s| s.keep_within(most)),
        }
    }

    /// The area a shape takes, without the width of its line.
    pub fn area(&self) -> Area {
        let around = |points: &mut dyn Iterator<Item = [i32; 2]>| {
            let all = points.fold([i32::MAX, i32::MAX, i32::MIN, i32::MIN], |a, p| [a[0].min(p[0]), a[1].min(p[1]), a[2].max(p[0]), a[3].max(p[1])]);
            if all[0] > all[2] { [0; 4] } else { all }
        };
        match self {
            Self::Line { x0, y0, x1, y1, .. } => [*x0.min(x1), *y0.min(y1), *x0.max(x1), *y0.max(y1)],
            Self::Rect { x, y, w, h, .. } => [*x, *y, x.saturating_add(*w), y.saturating_add(*h)],
            Self::Ellipse { cx, cy, rx, ry, .. } => {
                [cx.saturating_sub(*rx), cy.saturating_sub(*ry), cx.saturating_add(*rx), cy.saturating_add(*ry)]
            }
            Self::Arc { cx, cy, rx, ry, start_deg10, end_deg10, pie, .. } => {
                around(&mut crate::graphics::arc_polygon_points(*cx, *cy, *rx, *ry, *start_deg10, *end_deg10, *pie).into_iter())
            }
            Self::Polygon { points, .. } | Self::Polyline { points, .. } => around(&mut points.iter().copied()),
            Self::Curve { .. } => around(&mut self.outline().into_iter()),
            Self::Text { x, y, text, size_50pt, .. } => {
                let em = (size_50pt / 3) as i32;
                let width = (text.chars().count() as i64 * i64::from(em) * 55 / 100).min(1_000_000) as i32;
                [*x, y.saturating_sub(em * 7 / 10), x.saturating_add(width), y.saturating_add(em * 2 / 10)]
            }
            Self::Group { shapes } => around(&mut shapes.iter().flat_map(|s| {
                let a = s.area();
                [[a[0], a[1]], [a[2], a[3]]]
            })),
        }
    }

    /// Points along the line of a shape.
    pub fn outline(&self) -> Vec<[i32; 2]> {
        match self {
            Self::Curve { start, segments, .. } => {
                let (mut out, mut from) = (vec![*start], *start);
                for s in segments {
                    let to = [s[4], s[5]];
                    out.extend(crate::graphics::subdivide_cubic_bezier(from, [s[0], s[1]], [s[2], s[3]], to, 12));
                    from = to;
                }
                out
            }
            Self::Arc { cx, cy, rx, ry, start_deg10, end_deg10, pie, .. } => {
                crate::graphics::arc_polygon_points(*cx, *cy, *rx, *ry, *start_deg10, *end_deg10, *pie)
            }
            Self::Polygon { points, .. } | Self::Polyline { points, .. } => points.clone(),
            Self::Line { x0, y0, x1, y1, .. } => vec![[*x0, *y0], [*x1, *y1]],
            _ => {
                let [x0, y0, x1, y1] = self.area();
                vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
            }
        }
    }

    /// Carry every point of a shape from one area to another. A text only moves, and grows with the height.
    pub fn fit(&mut self, from: Area, to: Area) {
        let along = |v: i32, i: usize| {
            let (old, new) = (i64::from((from[i + 2] - from[i]).max(1)), i64::from(to[i + 2] - to[i]));
            (i64::from(to[i]) + i64::from(v - from[i]) * new / old) as i32
        };
        let place = |p: &mut [i32; 2]| *p = [along(p[0], 0), along(p[1], 1)];
        let round = |cx: &mut i32, cy: &mut i32, rx: &mut i32, ry: &mut i32| {
            let (a, b) = ([along(*cx - *rx, 0), along(*cy - *ry, 1)], [along(*cx + *rx, 0), along(*cy + *ry, 1)]);
            (*cx, *cy) = ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2);
            (*rx, *ry) = (((b[0] - a[0]) / 2).abs().max(1), ((b[1] - a[1]) / 2).abs().max(1));
        };
        match self {
            Self::Line { x0, y0, x1, y1, .. } => {
                (*x0, *y0, *x1, *y1) = (along(*x0, 0), along(*y0, 1), along(*x1, 0), along(*y1, 1));
            }
            Self::Rect { x, y, w, h, .. } => {
                let (a, b) = ([along(*x, 0), along(*y, 1)], [along(*x + *w, 0), along(*y + *h, 1)]);
                (*x, *y) = (a[0].min(b[0]), a[1].min(b[1]));
                (*w, *h) = ((b[0] - a[0]).abs().max(1), (b[1] - a[1]).abs().max(1));
            }
            Self::Ellipse { cx, cy, rx, ry, .. } | Self::Arc { cx, cy, rx, ry, .. } => round(cx, cy, rx, ry),
            Self::Polygon { points, .. } | Self::Polyline { points, .. } => points.iter_mut().for_each(place),
            Self::Curve { start, segments, .. } => {
                place(start);
                for s in segments {
                    *s = std::array::from_fn(|i| along(s[i], i % 2));
                }
            }
            Self::Text { x, y, size_50pt, .. } => {
                let (x_new, y_new) = (along(*x, 0), along(*y, 1));
                let (old, new) = (i64::from((from[3] - from[1]).max(1)), i64::from((to[3] - to[1]).abs()));
                *size_50pt = (i64::from(*size_50pt) * new / old).clamp(100, 36_000) as u32;
                (*x, *y) = (x_new, y_new);
            }
            Self::Group { shapes } => shapes.iter_mut().for_each(|s| s.fit(from, to)),
        }
    }

    /// Mirror the shape in `area`. Text stays readable and only goes to the other side.
    pub fn flip(&mut self, area: Area, across: bool) {
        let n = usize::from(!across);
        let turn = |v: i32| area[n] + area[n + 2] - v;
        let place = |p: &mut [i32; 2]| p[n] = turn(p[n]);
        match self {
            Self::Line { x0, y0, x1, y1, .. } => {
                if across {
                    (*x0, *x1) = (turn(*x0), turn(*x1));
                } else {
                    (*y0, *y1) = (turn(*y0), turn(*y1));
                }
            }
            Self::Rect { x, y, w, h, .. } => {
                if across { *x = turn(*x + *w) } else { *y = turn(*y + *h) }
            }
            Self::Ellipse { cx, cy, .. } => if across { *cx = turn(*cx) } else { *cy = turn(*cy) },
            Self::Arc { cx, cy, start_deg10, end_deg10, .. } => {
                if across { *cx = turn(*cx) } else { *cy = turn(*cy) }
                let mirror = |a: i32| if across { 1800 - a } else { -a };
                let (from, to) = (mirror(*end_deg10), mirror(*start_deg10));
                let from_new = from.rem_euclid(3600);
                (*start_deg10, *end_deg10) = (from_new, from_new + (to - from));
            }
            Self::Polygon { points, .. } | Self::Polyline { points, .. } => points.iter_mut().for_each(place),
            Self::Curve { start, segments, .. } => {
                place(start);
                for s in segments {
                    for i in (n..6).step_by(2) {
                        s[i] = turn(s[i]);
                    }
                }
            }
            Self::Text { .. } => {
                let a = self.area();
                let shift = turn(a[n + 2]) - a[n];
                if let Self::Text { x, y, .. } = self {
                    if across { *x += shift } else { *y += shift }
                }
            }
            Self::Group { shapes } => shapes.iter_mut().for_each(|s| s.flip(area, across)),
        }
    }

    /// The shape turned against the clock around a point, by tenths of a degree. What has no slanting form of its
    /// own becomes an area or a curve. A text only goes to its new place.
    #[must_use]
    pub fn turned(&self, [cx, cy]: [i32; 2], deg10: i32) -> Self {
        let (sin, cos) = crate::graphics::integer_sin_cos_1024(deg10);
        let place = |[x, y]: [i32; 2]| {
            let (dx, dy) = (i64::from(x - cx), i64::from(y - cy));
            let near = |v: i64| ((v + 512).div_euclid(1024)) as i32;
            [cx + near(dx * i64::from(cos) + dy * i64::from(sin)), cy + near(dy * i64::from(cos) - dx * i64::from(sin))]
        };
        let all = |points: &[[i32; 2]]| points.iter().map(|p| place(*p)).collect::<Vec<_>>();
        let pieces = |segments: &[[i32; 6]]| {
            let one = |s: &[i32; 6]| {
                let [a, b, c] = [[s[0], s[1]], [s[2], s[3]], [s[4], s[5]]].map(place);
                [a[0], a[1], b[0], b[1], c[0], c[1]]
            };
            segments.iter().map(one).collect::<Vec<_>>()
        };
        match self.clone() {
            Self::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, arrow_end, dash } => {
                let ([x0, y0], [x1, y1]) = (place([x0, y0]), place([x1, y1]));
                Self::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, arrow_end, dash }
            }
            Self::Polyline { points, stroke_rgb, stroke_wpu, dash } => Self::Polyline { points: all(&points), stroke_rgb, stroke_wpu, dash },
            Self::Polygon { points, fill_rgb, stroke_rgb, stroke_wpu, dash } => {
                Self::Polygon { points: all(&points), fill_rgb, stroke_rgb, stroke_wpu, dash }
            }
            Self::Rect { x, y, w, h, radius_wpu, fill_rgb, stroke_rgb, stroke_wpu, dash } => {
                let corners = crate::graphics::rounded_rect_polygon_points(x, y, w, h, radius_wpu);
                Self::Polygon { points: all(&corners), fill_rgb, stroke_rgb, stroke_wpu, dash }
            }
            Self::Ellipse { cx: x, cy: y, rx, ry, fill_rgb, stroke_rgb, stroke_wpu, dash } => {
                // Four curves, whose control points lie 0.5523 of the radius away.
                let (kx, ky) = ((i64::from(rx) * 5523 / 10_000) as i32, (i64::from(ry) * 5523 / 10_000) as i32);
                let segments = [
                    [x + rx, y - ky, x + kx, y - ry, x, y - ry],
                    [x - kx, y - ry, x - rx, y - ky, x - rx, y],
                    [x - rx, y + ky, x - kx, y + ry, x, y + ry],
                    [x + kx, y + ry, x + rx, y + ky, x + rx, y],
                ];
                Self::Curve { start: place([x + rx, y]), segments: pieces(&segments), closed: true, fill_rgb, stroke_rgb, stroke_wpu, dash }
            }
            Self::Arc { rx, ry, start_deg10, end_deg10, pie, fill_rgb, stroke_rgb, stroke_wpu, dash, cx: x, cy: y } => {
                if rx == ry {
                    let [x, y] = place([x, y]);
                    let start = (start_deg10 + deg10).rem_euclid(3600);
                    let end_deg10 = start + (end_deg10 - start_deg10);
                    Self::Arc { cx: x, cy: y, rx, ry, start_deg10: start, end_deg10, pie, fill_rgb, stroke_rgb, stroke_wpu, dash }
                } else if pie {
                    Self::Polygon { points: all(&self.outline()), fill_rgb, stroke_rgb, stroke_wpu, dash }
                } else {
                    Self::Polyline { points: all(&self.outline()), stroke_rgb: stroke_rgb.unwrap_or_default(), stroke_wpu, dash }
                }
            }
            Self::Curve { start, segments, closed, fill_rgb, stroke_rgb, stroke_wpu, dash } => {
                Self::Curve { start: place(start), segments: pieces(&segments), closed, fill_rgb, stroke_rgb, stroke_wpu, dash }
            }
            Self::Text { x, y, text, size_50pt, rgb, bold } => {
                let a = self.area();
                let middle = [(a[0] + a[2]) / 2, (a[1] + a[3]) / 2];
                let to = place(middle);
                Self::Text { x: x + to[0] - middle[0], y: y + to[1] - middle[1], text, size_50pt, rgb, bold }
            }
            Self::Group { shapes } => Self::Group { shapes: shapes.iter().map(|s| s.turned([cx, cy], deg10)).collect() },
        }
    }

    /// Change line, fill, width and pattern; a group changes all in it.
    pub fn set_look(&mut self, line: Option<Rgb>, fill: Option<Rgb>, width: i32, pattern: u8) {
        match self {
            Self::Line { stroke_rgb, stroke_wpu, dash, .. } | Self::Polyline { stroke_rgb, stroke_wpu, dash, .. } => {
                (*stroke_rgb, *stroke_wpu, *dash) = (line.unwrap_or(*stroke_rgb), width, pattern);
            }
            Self::Text { rgb, .. } => *rgb = line.unwrap_or(*rgb),
            Self::Curve { closed: false, stroke_rgb, stroke_wpu, dash, .. } | Self::Arc { pie: false, stroke_rgb, stroke_wpu, dash, .. } => {
                (*stroke_rgb, *stroke_wpu, *dash) = (line.or(*stroke_rgb), width, pattern);
            }
            Self::Rect { fill_rgb, stroke_rgb, stroke_wpu, dash, .. } | Self::Ellipse { fill_rgb, stroke_rgb, stroke_wpu, dash, .. }
            | Self::Polygon { fill_rgb, stroke_rgb, stroke_wpu, dash, .. } | Self::Curve { fill_rgb, stroke_rgb, stroke_wpu, dash, .. }
            | Self::Arc { fill_rgb, stroke_rgb, stroke_wpu, dash, .. } => {
                (*fill_rgb, *stroke_rgb, *stroke_wpu, *dash) = (fill, line, width, pattern);
            }
            Self::Group { shapes } => shapes.iter_mut().for_each(|s| s.set_look(line, fill, width, pattern)),
        }
    }

    /// The curve WP Draw puts through points that are clicked: at a point it runs along the way between its two
    /// neighbours, and at an end it bends on as it does between the next two points.
    pub fn curve_through(points: &[[i32; 2]], closed: bool, fill_rgb: Option<Rgb>, stroke_rgb: Option<Rgb>, stroke_wpu: i32, dash: u8) -> Option<Self> {
        if points.len() < 2 {
            return None;
        }
        let last = points.len() - 1;
        let third = |i: usize, n: usize| -> i32 {
            let p = |i: usize| i64::from(points[i][n]);
            let way = if last == 1 {
                2 * (p(1) - p(0))
            } else if i == 0 {
                4 * p(1) - 3 * p(0) - p(2)
            } else if i == last {
                3 * p(last) - 4 * p(last - 1) + p(last - 2)
            } else {
                p(i + 1) - p(i - 1)
            };
            (way / 6) as i32
        };
        let after = |i: usize| [points[i][0] + third(i, 0), points[i][1] + third(i, 1)];
        let before = |i: usize| [points[i][0] - third(i, 0), points[i][1] - third(i, 1)];
        let piece = |i: usize, j: usize| {
            let (a, b) = (after(i), before(j));
            [a[0], a[1], b[0], b[1], points[j][0], points[j][1]]
        };
        let mut segments: Vec<_> = (0..last).map(|i| piece(i, i + 1)).collect();
        if closed {
            segments.push(piece(last, 0));
        }
        Some(Self::Curve { start: points[0], segments, closed, fill_rgb: fill_rgb.filter(|_| closed), stroke_rgb, stroke_wpu, dash })
    }

    /// The pattern of the line.
    pub fn dash(&self) -> u8 {
        match self {
            Self::Line { dash, .. } | Self::Polyline { dash, .. } | Self::Rect { dash, .. } | Self::Ellipse { dash, .. }
            | Self::Arc { dash, .. } | Self::Polygon { dash, .. } | Self::Curve { dash, .. } => *dash,
            Self::Text { .. } | Self::Group { .. } => 0,
        }
    }

    /// What is drawn for the shape itself. Nothing for a group.
    fn primitives(&self) -> Vec<VectorPrimitive> {
        match self.clone() {
            Self::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, arrow_end, .. } => {
                let mut out = vec![VectorPrimitive::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu: stroke_wpu.max(1), dashed: false }];
                if arrow_end {
                    out.push(arrow_head([x0, y0], [x1, y1], stroke_rgb, stroke_wpu));
                }
                out
            }
            Self::Polyline { points, stroke_rgb, stroke_wpu, .. } if points.len() > 1 => {
                vec![VectorPrimitive::Polygon { points, closed: false, fill_rgb: None, stroke_rgb: Some(stroke_rgb), stroke_wpu: stroke_wpu.max(1) }]
            }
            Self::Rect { x, y, w, h, radius_wpu, fill_rgb, stroke_rgb, stroke_wpu, .. } => {
                let (w, h, radius_wpu) = (w.max(1), h.max(1), radius_wpu.max(0));
                vec![VectorPrimitive::Rect { x, y, w, h, radius_wpu, fill_rgb, stroke_rgb, stroke_wpu: stroke_wpu.max(1) }]
            }
            Self::Ellipse { cx, cy, rx, ry, fill_rgb, stroke_rgb, stroke_wpu, .. } => {
                vec![VectorPrimitive::Ellipse { cx, cy, rx: rx.max(1), ry: ry.max(1), fill_rgb, stroke_rgb, stroke_wpu: stroke_wpu.max(1) }]
            }
            Self::Arc { cx, cy, rx, ry, start_deg10, end_deg10, pie, fill_rgb, stroke_rgb, stroke_wpu, .. } => {
                let (rx, ry, stroke_wpu) = (rx.max(1), ry.max(1), stroke_wpu.max(1));
                let fill_rgb = fill_rgb.filter(|_| pie);
                vec![VectorPrimitive::Arc { cx, cy, rx, ry, start_deg10, end_deg10, pie, fill_rgb, stroke_rgb, stroke_wpu }]
            }
            Self::Polygon { points, fill_rgb, stroke_rgb, stroke_wpu, .. } if !points.is_empty() => {
                vec![VectorPrimitive::Polygon { points, closed: true, fill_rgb, stroke_rgb, stroke_wpu: stroke_wpu.max(1) }]
            }
            Self::Curve { start, segments, closed, fill_rgb, stroke_rgb, stroke_wpu, .. } if !segments.is_empty() => {
                vec![VectorPrimitive::PolyCurve { start, segments, closed, fill_rgb, stroke_rgb, stroke_wpu: stroke_wpu.max(1) }]
            }
            Self::Text { x, y, text, size_50pt, rgb, bold } => {
                vec![VectorPrimitive::Text { x, y, text, size_50pt: size_50pt.max(100), rgb, outline_rgb: None, bold }]
            }
            Self::Polyline { .. } | Self::Polygon { .. } | Self::Curve { .. } | Self::Group { .. } => Vec::new(),
        }
    }
}

/// What a WPG 2 picture is made of when nothing is taken apart: the objects with the patterns of their lines, and
/// the groups they stand in.
pub(crate) struct WholePicture {
    pub picture: VectorGraphic,
    /// The pattern of the line of each object.
    pub dashes: Vec<u8>,
    /// First object of a group, and the one behind its last, in the order the groups end.
    pub groups: Vec<(usize, usize)>,
}

/// A writer of shapes, for [`crate::wpg2::encode_shapes`].
pub(crate) trait ShapeWriter {
    fn object(&mut self, p: &VectorPrimitive, dash: u8);
    /// Write what `fill` writes as a group in an area.
    fn group(&mut self, area: Area, fill: &mut dyn FnMut(&mut Self));
}

pub(crate) fn write_shapes<W: ShapeWriter>(w: &mut W, shapes: &[VectorShape], depth: usize) {
    for shape in shapes {
        match shape {
            VectorShape::Group { shapes } if depth < MOST_NESTED => w.group(shape.area(), &mut |w| write_shapes(w, shapes, depth + 1)),
            // Deeper than any program makes them: the shapes stand in the group around it.
            VectorShape::Group { shapes } => write_shapes(w, shapes, depth),
            _ => shape.primitives().iter().enumerate().for_each(|(i, p)| w.object(p, if i == 0 { shape.dash() } else { 0 })),
        }
    }
}

impl VectorScene {
    /// The shapes as a picture, with dashed lines in pieces.
    pub fn to_vector_graphic(&self) -> VectorGraphic {
        decode_wpg2(&self.to_wpg2_bytes()).unwrap_or(VectorGraphic {
            width_wpu: self.width_wpu,
            height_wpu: self.height_wpu,
            bg_rgb: self.bg_rgb,
            primitives: Vec::new(),
            meta_json: None,
        })
    }

    pub fn to_wpg2_bytes(&self) -> Vec<u8> {
        let mut scene = self.clone();
        scene.shapes.iter_mut().for_each(|s| s.keep_within(1_000_000));
        crate::wpg2::encode_shapes(&scene)
    }

    pub fn from_wpg2_bytes(bytes: &[u8]) -> Option<Self> {
        let vg = decode_wpg2(bytes).ok()?;
        // Earlier versions of wordexact kept the shapes in a record of their own.
        if let Some(val) = vg.meta_json.as_deref().and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok()) {
            if val.get("kind")?.as_str()? != "vector_scene" {
                return None;
            }
            let old: Self = serde_json::from_value(val.get("data")?.clone()).ok()?;
            // The numbers of a file can be anything; those of the picture are within its format.
            return Self::from_wpg2_bytes(&old.to_wpg2_bytes());
        }
        let whole = crate::wpg2::decode_whole(bytes)?;
        let mut shapes: Vec<Vec<VectorShape>> = Vec::new();
        for (p, dash) in whole.picture.primitives.iter().zip(&whole.dashes) {
            shapes.push(vec![shape_of(p, *dash)?]);
        }
        // Inner groups end first. A group takes the place of its first object.
        for &(from, to) in &whole.groups {
            let parts: Vec<VectorShape> = shapes.get_mut(from..to)?.iter_mut().flat_map(std::mem::take).collect();
            if !parts.is_empty() {
                shapes[from] = vec![VectorShape::Group { shapes: join_arrows(parts) }];
            }
        }
        let vg = whole.picture;
        Some(Self { width_wpu: vg.width_wpu, height_wpu: vg.height_wpu, bg_rgb: vg.bg_rgb, shapes: join_arrows(shapes.into_iter().flatten().collect()) })
    }
}

/// The shape of an object, if it is one that can be changed: no bitmap and no shaded area.
fn shape_of(p: &VectorPrimitive, dash: u8) -> Option<VectorShape> {
    let mut p = p.clone();
    let mut dash = dash;
    if let VectorPrimitive::Rect { stroke_rgb: None, stroke_wpu, .. } | VectorPrimitive::Ellipse { stroke_rgb: None, stroke_wpu, .. }
    | VectorPrimitive::Arc { stroke_rgb: None, stroke_wpu, .. } | VectorPrimitive::Polygon { stroke_rgb: None, stroke_wpu, .. }
    | VectorPrimitive::PolyCurve { stroke_rgb: None, stroke_wpu, .. } = &mut p
    {
        // The pen of the object before it says nothing about one without a line.
        (*stroke_wpu, dash) = (1, 0);
    }
    Some(match p {
        VectorPrimitive::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, .. } => {
            VectorShape::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, arrow_end: false, dash }
        }
        VectorPrimitive::Rect { x, y, w, h, radius_wpu, fill_rgb, stroke_rgb, stroke_wpu } => {
            VectorShape::Rect { x, y, w, h, radius_wpu, fill_rgb, stroke_rgb, stroke_wpu, dash }
        }
        VectorPrimitive::Ellipse { cx, cy, rx, ry, fill_rgb, stroke_rgb, stroke_wpu } => {
            VectorShape::Ellipse { cx, cy, rx, ry, fill_rgb, stroke_rgb, stroke_wpu, dash }
        }
        VectorPrimitive::Arc { cx, cy, rx, ry, start_deg10, end_deg10, pie, fill_rgb, stroke_rgb, stroke_wpu } => {
            VectorShape::Arc { cx, cy, rx, ry, start_deg10, end_deg10, pie, fill_rgb, stroke_rgb, stroke_wpu, dash }
        }
        VectorPrimitive::Polygon { points, closed: true, fill_rgb, stroke_rgb, stroke_wpu } => {
            VectorShape::Polygon { points, fill_rgb, stroke_rgb, stroke_wpu, dash }
        }
        VectorPrimitive::Polygon { points, stroke_rgb: Some(stroke_rgb), stroke_wpu, .. } => {
            VectorShape::Polyline { points, stroke_rgb, stroke_wpu, dash }
        }
        VectorPrimitive::PolyCurve { start, segments, closed, fill_rgb, stroke_rgb, stroke_wpu } => {
            VectorShape::Curve { start, segments, closed, fill_rgb, stroke_rgb, stroke_wpu, dash }
        }
        // Letters with an outline of their own cannot be kept.
        VectorPrimitive::Text { x, y, text, size_50pt, rgb, bold, outline_rgb: None } => VectorShape::Text { x, y, text, size_50pt, rgb, bold },
        _ => return None,
    })
}

/// A line and the triangle at its end that wordexact drew for an arrow are one shape again.
fn join_arrows(shapes: Vec<VectorShape>) -> Vec<VectorShape> {
    let mut out: Vec<VectorShape> = Vec::with_capacity(shapes.len());
    for shape in shapes {
        if let (Some(VectorShape::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, arrow_end, .. }), VectorShape::Polygon { .. }) = (out.last_mut(), &shape) {
            if shape.primitives() == [arrow_head([*x0, *y0], [*x1, *y1], *stroke_rgb, *stroke_wpu)] {
                *arrow_end = true;
                continue;
            }
        }
        out.push(shape);
    }
    out
}

/// The head of an arrow that ends at `b`.
fn arrow_head(a: [i32; 2], b: [i32; 2], rgb: [u8; 3], stroke_wpu: i32) -> VectorPrimitive {
    let [dx, dy] = [0, 1].map(|i| i64::from(b[i] - a[i]));
    let len = isqrt_i64(dx * dx + dy * dy).max(1);
    let long = (i64::from(stroke_wpu.max(12)) * 6).clamp(80, 220);
    let wide = long * 2 / 3;
    let base = [i64::from(b[0]) - dx * long / len, i64::from(b[1]) - dy * long / len];
    let side = [-dy * wide / (2 * len), dx * wide / (2 * len)];
    let corner = |sign: i64| [(base[0] + sign * side[0]) as i32, (base[1] + sign * side[1]) as i32];
    VectorPrimitive::Polygon {
        points: vec![b, corner(1), corner(-1)],
        closed: true,
        fill_rgb: Some(rgb),
        stroke_rgb: Some(rgb),
        stroke_wpu: 12,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: Option<Rgb> = Some([10, 20, 30]);

    fn every_shape() -> Vec<VectorShape> {
        let points = vec![[100, 200], [900, 1200], [1700, 300], [2500, 1500]];
        let (fill_rgb, stroke_wpu) = (Some([200, 100, 0]), 24);
        vec![
            VectorShape::Line { x0: 5, y0: 6, x1: 700, y1: 800, stroke_rgb: [1, 2, 3], stroke_wpu, arrow_end: true, dash: 4 },
            VectorShape::Polyline { points: points.clone(), stroke_rgb: [9; 3], stroke_wpu, dash: 9 },
            VectorShape::Rect { x: 10, y: 20, w: 600, h: 500, radius_wpu: 80, fill_rgb, stroke_rgb: LINE, stroke_wpu, dash: 2 },
            VectorShape::Ellipse { cx: 900, cy: 800, rx: 300, ry: 200, fill_rgb: None, stroke_rgb: LINE, stroke_wpu, dash: 0 },
            VectorShape::Arc { cx: 900, cy: 800, rx: 300, ry: 200, start_deg10: 2700, end_deg10: 3600, pie: false, fill_rgb: None, stroke_rgb: LINE, stroke_wpu, dash: 1 },
            VectorShape::Polygon { points: points.clone(), fill_rgb, stroke_rgb: None, stroke_wpu: 1, dash: 0 },
            VectorShape::curve_through(&points, false, None, LINE, stroke_wpu, 3).unwrap(),
            VectorShape::curve_through(&points, true, fill_rgb, LINE, stroke_wpu, 0).unwrap(),
            VectorShape::Text { x: 300, y: 900, text: "Label".into(), size_50pt: 1200, rgb: [5, 6, 7], bold: false },
        ]
    }

    fn scene(shapes: Vec<VectorShape>) -> VectorScene {
        VectorScene { width_wpu: 4000, height_wpu: 3000, bg_rgb: None, shapes }
    }

    #[test]
    fn every_shape_comes_back() {
        let first = scene(every_shape());
        assert_eq!(VectorScene::from_wpg2_bytes(&first.to_wpg2_bytes()), Some(first));
    }

    #[test]
    fn groups_come_back_in_their_places() {
        let all = every_shape();
        let inner = VectorShape::Group { shapes: all[..2].to_vec() };
        let outer = VectorShape::Group { shapes: vec![all[2].clone(), inner, all[3].clone()] };
        let first = scene(vec![all[5].clone(), outer.clone(), all[6].clone(), VectorShape::Group { shapes: all[7..].to_vec() }]);
        assert_eq!(VectorScene::from_wpg2_bytes(&first.to_wpg2_bytes()), Some(first.clone()));
        // The same is drawn as without groups.
        let flat = scene(vec![all[5].clone(), all[2].clone(), all[0].clone(), all[1].clone(), all[3].clone(), all[6].clone(), all[7].clone(), all[8].clone()]);
        assert_eq!(first.to_vector_graphic(), flat.to_vector_graphic());
    }

    #[test]
    fn flipping_twice_and_turning_around_leaves_a_shape_as_it_was() {
        for shape in every_shape() {
            for across in [true, false] {
                let mut s = shape.clone();
                let a = s.area();
                s.flip(a, across);
                assert!(s.area().iter().zip(a).all(|(x, y)| (x - y).abs() <= 1), "{shape:?}");
                s.flip(a, across);
                assert_eq!(s, shape);
            }
            let a = shape.area();
            let middle = [(a[0] + a[2]) / 2, (a[1] + a[3]) / 2];
            let back = shape.turned(middle, 900).turned(middle, 2700).area();
            assert!(back.iter().zip(a).all(|(x, y)| (x - y).abs() <= 4), "{shape:?} {back:?} {a:?}");
            if matches!(shape, VectorShape::Text { .. }) {
                continue;
            }
            let quarter = shape.turned(middle, 900).area();
            let (wide, high) = (a[2] - a[0], a[3] - a[1]);
            assert!((quarter[3] - quarter[1] - wide).abs() <= 4 && (quarter[2] - quarter[0] - high).abs() <= 4, "{shape:?}");
        }
    }

    /// The numbers of a curve drawn in live WP 8.1 through four points.
    #[test]
    fn a_curve_runs_as_wp_draws_it() {
        // y goes up in WP's file.
        let points = [[0, -470], [1176, -1412], [2353, 0], [3529, -1176]];
        let Some(VectorShape::Curve { segments, .. }) = VectorShape::curve_through(&points, false, None, LINE, 1, 0) else { panic!() };
        let wps = [[392, -1177, 784, -1491, 1176, -1412], [1568, -1333, 1961, -40, 2353, 0], [2745, 40, 3137, -352, 3529, -1176]];
        for (ours, wp) in segments.iter().flatten().zip(wps.iter().flatten()) {
            assert!((ours - wp).abs() <= 1, "{segments:?}");
        }
    }
}
