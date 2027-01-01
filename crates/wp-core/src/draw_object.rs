//! WP 8.1's draw objects: the lines, polygons, rectangles, ellipses and arrows of Insert > Shape.
//!
//! Each is a graphics box of the style "Draw Object" with a WPG 2 picture, and the code of the box
//! holds the description of the shape a second time, so that its colors, line and ends can be
//! changed afterwards. All of it was read from files of live WP 8.1: docs/re/38-graphics.md.

use crate::fill::{FillKind, FillPattern, GradientShape};
use crate::codes::Token;
use crate::document::Document;
use crate::native_graphics::{BoxSpec, CONTENT_IMAGE, STYLE_DRAW_OBJECT};

/// Empty edge of the picture around the shape.
const EDGE: i32 = 30;
/// Width of the thinnest line of WP's list. Shapes drawn as an area are this much larger than the
/// way of the mouse.
pub const THIN_LINE: u16 = 12;
/// The line widths of WP's list.
pub const LINE_WIDTHS: [u16; 10] = [12, 24, 48, 60, 72, 84, 96, 120, 132, 144];
/// Most corners of a new polyline or polygon: the code of a box and a record of its picture have sizes of
/// 16 bits.
pub const MAX_CORNERS: usize = 4000;
/// The colors of a new shape.
pub const NEW_FILL: [u8; 3] = [0, 0x9E, 0x9E];
/// Distance of a shadow, and its color, when one is switched on.
pub const SHADOW_WPU: u16 = 120;
pub const SHADOW_RGB: [u8; 3] = [0x80; 3];

/// Lengths of lines and gaps of WP's dash styles 1 to 14, in WPU (measured in WP's print). They are
/// the same for every line width. Style 0 is a whole line.
const DASHES: [&[i32]; 15] = [
    &[],
    &[218, 73],
    &[145, 73],
    &[73, 73],
    &[64, 16],
    &[18, 18],
    &[18, 55],
    &[18, 55, 18, 55, 18, 127],
    &[164, 55, 18, 55],
    &[145, 36, 18, 36, 18, 36],
    &[91, 55, 91, 55, 18, 55],
    &[91, 36, 91, 36, 18, 36, 18, 36],
    &[182, 73, 73, 73],
    &[182, 36, 55, 36, 55, 36],
    &[255, 73, 255, 73, 73, 73],
];

/// The dash style `number`: empty for a whole line.
pub fn dash_pattern(number: u16) -> &'static [i32] {
    DASHES.get(usize::from(number)).copied().unwrap_or_default()
}

pub const DASH_STYLES: u8 = DASHES.len() as u8;

/// Kinds of shapes, with WP's numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKind {
    Line = 0,
    Polyline = 2,
    Rectangle = 3,
    Ellipse = 4,
    Arrow = 5,
    Polygon = 6,
    Circle = 7,
    RoundedRectangle = 8,
}

impl ShapeKind {
    /// In the order of WP's menu.
    pub const ALL: [Self; 8] = [
        Self::Line, Self::Polyline, Self::Polygon, Self::Rectangle, Self::RoundedRectangle, Self::Circle,
        Self::Ellipse, Self::Arrow,
    ];

    fn from_number(n: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|k| *k as u8 == n)
    }

    /// The name of WP's menu.
    pub fn name(self) -> &'static str {
        match self {
            Self::Line => "Draw Line",
            Self::Polyline => "Polyline",
            Self::Rectangle => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Arrow => "Arrow",
            Self::Polygon => "Polygon",
            Self::Circle => "Circle",
            Self::RoundedRectangle => "Rounded Rectangle",
        }
    }

    /// Drawn by clicking at every corner, and not by one way of the mouse.
    pub fn has_corners(self) -> bool {
        matches!(self, Self::Polyline | Self::Polygon)
    }

    /// A line and not an area: it has ends and no fill.
    pub fn is_open(self) -> bool {
        matches!(self, Self::Line | Self::Polyline)
    }
}

/// The look of the end of a line, with WP's numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnd {
    #[default]
    Flat = 1,
    Square = 2,
    Round = 3,
    Arrow = 4,
}

impl LineEnd {
    /// In the order of WP's list.
    pub const ALL: [Self; 4] = [Self::Flat, Self::Round, Self::Square, Self::Arrow];

    fn from_number(n: u8) -> Self {
        Self::ALL.into_iter().find(|e| *e as u8 == n).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShapeLine {
    pub width: u16,
    /// 0 a whole line, else one of WP's dash styles.
    pub dash: u8,
    pub rgb: [u8; 3],
}

/// A fill: both colors, and the pattern or gradient they are used in. Without one the area has the
/// first color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShapeFill {
    pub fg: [u8; 3],
    pub bg: [u8; 3],
    pub kind: Option<FillKind>,
}

/// Where the shadow falls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShadowSide {
    TopLeft = 1,
    BottomLeft = 2,
    BottomRight = 3,
    TopRight = 4,
}

impl ShadowSide {
    /// In the order of WP's list.
    pub const ALL: [Self; 4] = [Self::TopLeft, Self::BottomLeft, Self::BottomRight, Self::TopRight];

    fn left(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }

    fn top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShapeShadow {
    pub side: ShadowSide,
    pub dx: u16,
    pub dy: u16,
    pub rgb: [u8; 3],
}

/// A shape, without its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawObject {
    pub kind: ShapeKind,
    /// Corners of a line, polyline or polygon from the lower left of its area; y goes up. Other
    /// shapes have none: they follow from the size.
    pub points: Vec<[i32; 2]>,
    /// Size of the area of the shape, one unit more than its corners are apart.
    pub size: (u16, u16),
    pub ends: [LineEnd; 2],
    /// `None`: no line.
    pub line: Option<ShapeLine>,
    /// `None`: nothing but the line.
    pub fill: Option<ShapeFill>,
    pub shadow: Option<ShapeShadow>,
}

fn word(v: i32) -> u16 {
    v.clamp(0, 0x7FFF) as u16
}

/// A new shape, and where it was drawn.
#[derive(Debug, Clone)]
pub struct Drawn {
    pub object: DrawObject,
    /// Upper left corner of the box on the page.
    pub corner: [i32; 2],
    /// Left and right are exchanged in the box.
    pub mirrored: bool,
}

impl Drawn {
    /// The box of the shape. `margin_top` is where the place of a box is counted from.
    pub fn into_box(self, margin_top: i32, layer: u16) -> BoxSpec {
        let mut b = BoxSpec::system(STYLE_DRAW_OBJECT);
        b.general |= 0x10;
        (b.h_flags, b.v_flags) = (0, 1);
        let clamp = |v: i32| v.clamp(-32_768, 32_767) as i16;
        (b.h_offset, b.v_offset) = (clamp(self.corner[0]), clamp(self.corner[1] - margin_top));
        b.layer = (LAYER_IN_FRONT, layer);
        if self.mirrored {
            b.image_flags |= 0x80;
        }
        b.set_shape(self.object);
        b
    }
}

/// What the picture of a shape takes besides the area of the shape.
struct Frame {
    width: i32,
    height: i32,
    /// Lower left corner of the area of the shape in the picture.
    x: i32,
    y: i32,
}

/// The head of an arrow at the end of a line, and where the line goes on behind it.
struct Head {
    points: [[i32; 2]; 4],
    back: [i32; 2],
}

fn scaled(v: i64, by: i64, whole: i64) -> i64 {
    let n = v * by * 2 + whole * v.signum() * by.signum();
    n / (whole * 2)
}

/// Head of an arrow with its tip at `tip`, on a line that comes from `from`. Measured in files of
/// WP for lines 12, 60 and 96 wide.
fn arrow_head(tip: [i32; 2], from: [i32; 2], width: i32) -> Head {
    let (dx, dy) = (i64::from(from[0] - tip[0]), i64::from(from[1] - tip[1]));
    // 256 times the length of the line.
    let length = ((dx * dx + dy * dy) as u64 * 65_536).isqrt().max(1) as i64;
    let w = i64::from(width);
    // Quarter units along the line from the tip, and beside it.
    let at = |along: i64, beside: i64| {
        let near = |v: i64| (v * 128 + length).div_euclid(length * 2) as i32;
        [tip[0] + near(along * dx - beside * dy), tip[1] + near(along * dy + beside * dx)]
    };
    let (long, notch, half) = (4 * 108 + 9 * w, 4 * 84 + 7 * w, 4 * 36 + 3 * w);
    // The line begins one unit inside of the head.
    Head { points: [tip, at(long, -half), at(notch, 0), at(long, half)], back: at(notch - 4, 0) }
}

impl DrawObject {
    fn new(kind: ShapeKind, points: Vec<[i32; 2]>, size: (i32, i32)) -> Self {
        let fill = ShapeFill { fg: NEW_FILL, bg: [0xFF; 3], kind: None };
        Self {
            kind,
            points,
            size: (word(size.0), word(size.1)),
            ends: [LineEnd::Flat; 2],
            line: Some(ShapeLine { width: THIN_LINE, dash: 0, rgb: [0; 3] }),
            fill: (!kind.is_open()).then_some(fill),
            shadow: None,
        }
    }

    /// A new shape drawn through `corners` (WPU on the page, y goes down): all corners of a polyline
    /// or polygon, or where the mouse was pressed and let go.
    pub fn drawn(kind: ShapeKind, corners: &[[i32; 2]]) -> Option<Drawn> {
        let (&first, &last) = (corners.first()?, corners.last()?);
        if !(2..=MAX_CORNERS).contains(&corners.len()) {
            return None;
        }
        let corners = if kind.has_corners() { corners.to_vec() } else { vec![first, last] };
        let least = |i: usize| corners.iter().map(|c| c[i]).min().unwrap_or(0);
        let most = |i: usize| corners.iter().map(|c| c[i]).max().unwrap_or(0);
        let (mut left, mut top, mut w, mut h) = (least(0), least(1), most(0) - least(0), most(1) - least(1));
        if w == 0 && h == 0 || w > 0x7000 || h > 0x7000 {
            return None;
        }
        if kind == ShapeKind::Circle {
            let side = w.max(h);
            // It grows away from where the mouse was pressed.
            left = if last[0] < first[0] { first[0] - side } else { first[0] };
            top = if last[1] < first[1] { first[1] - side } else { first[1] };
            (w, h) = (side, side);
        }
        let object = if kind.is_open() || kind == ShapeKind::Polygon {
            let points = corners.iter().map(|c| [c[0] - left, top + h - c[1]]).collect();
            Self::new(kind, points, (w + 1, h + 1))
        } else {
            let more = i32::from(THIN_LINE);
            Self::new(kind, Vec::new(), (w + more, h + more))
        };
        // An arrow points to where the mouse was pressed.
        let mirrored = kind == ShapeKind::Arrow && last[0] < first[0];
        Some(Drawn { object, corner: [left - EDGE, top - EDGE], mirrored })
    }

    /// Corners of the arrow in an area. It points to the left; its box mirrors it if need be.
    fn arrow_points((w, h): (i32, i32)) -> Vec<[i32; 2]> {
        let (neck, shaft) = (w / 4, h / 4);
        vec![[0, h / 2], [neck, 0], [neck, shaft], [w, shaft], [w, h - shaft], [neck, h - shaft], [neck, h]]
    }

    fn is_area(&self) -> bool {
        matches!(
            self.kind,
            ShapeKind::Rectangle | ShapeKind::RoundedRectangle | ShapeKind::Circle | ShapeKind::Ellipse
        )
    }

    /// The heads of the line's ends, in the coordinates of `points`.
    fn heads(&self) -> [Option<Head>; 2] {
        let n = self.points.len();
        let width = self.line.map_or(0, |l| i32::from(l.width));
        let head = |end: LineEnd, tip: usize, from: usize| {
            (end == LineEnd::Arrow && self.kind.is_open()).then(|| arrow_head(self.points[tip], self.points[from], width))
        };
        if n < 2 {
            return [None, None];
        }
        [head(self.ends[0], 0, 1), head(self.ends[1], n - 1, n - 2)]
    }

    fn frame(&self) -> Frame {
        let (w, h) = (i32::from(self.size.0), i32::from(self.size.1));
        let width = i32::from(self.line.map_or(THIN_LINE, |l| l.width));
        // How far the shape reaches out of its area: left, bottom, right, top.
        let mut out = [0i32; 4];
        if self.is_area() {
            // The line lies on the edge.
            out = [(width + 1) / 2; 4];
        }
        for p in self.heads().iter().flatten().flat_map(|h| h.points) {
            out = [out[0].max(-p[0]), out[1].max(-p[1]), out[2].max(p[0] - w + 1), out[3].max(p[1] - h + 1)];
        }
        if let Some(s) = &self.shadow {
            let (dx, dy) = (i32::from(s.dx), i32::from(s.dy));
            out[if s.side.left() { 0 } else { 2 }] += dx;
            out[if s.side.top() { 3 } else { 1 }] += dy;
        }
        let one = i32::from(self.is_area() || self.kind == ShapeKind::Arrow);
        Frame {
            width: w + out[0] + out[2] + one + 2 * EDGE,
            height: h + out[1] + out[3] + one + 2 * EDGE,
            x: EDGE + out[0],
            y: EDGE + out[1],
        }
    }

    /// Width and height of the picture.
    pub fn picture_size(&self) -> (u16, u16) {
        let f = self.frame();
        (word(f.width), word(f.height))
    }

    /// From the corner of the box to that of the shape's area: the left and the upper edge.
    pub fn place_in_picture(&self) -> [i32; 2] {
        let f = self.frame();
        [f.x, f.height - f.y - i32::from(self.size.1)]
    }

    /// The picture as a WPG 2.0 file, record for record as WP 8.1 writes it.
    pub fn to_wpg(&self) -> Vec<u8> {
        let f = self.frame();
        let mut w = Wpg(b"\xFFWPC\x1A\0\0\0\x01\x16\x02\0\0\0\0\0\x03\0\0\0\0\0\0\0\0\0".to_vec());
        let mut start = vec![0xB0, 4, 0xB0, 4, 0];
        words(&mut start, &[0, 0, f.width, f.height, EDGE, EDGE, f.width - EDGE, f.height - EDGE]);
        start.extend([0, 0, 0]);
        w.record(4, 0x01, 3, &start);
        w.record(3, 0x35, 0, &[0, 0]);
        w.record(3, 0x31, 0, &[0, 0xFF, 0xFF, 0xFF, 0]);
        w.record(3, 0x33, 0, &[0, 0, 0, 0]);
        if let Some(s) = &self.shadow {
            let rgb = s.rgb;
            w.record(4, 0x31, 0, &[0, rgb[0], rgb[1], rgb[2], 0]);
            self.pen(&mut w, self.line.map(|l| ShapeLine { rgb, dash: 0, ..l }));
            let dx = if s.side.left() { -i32::from(s.dx) } else { i32::from(s.dx) };
            let dy = if s.side.top() { i32::from(s.dy) } else { -i32::from(s.dy) };
            self.figure(&mut w, [f.x + dx, f.y + dy], self.line.is_some(), !self.kind.is_open(), true);
        }
        self.pen(&mut w, self.line);
        if let Some(fill) = &self.fill {
            w.brush(fill);
        }
        self.figure(&mut w, [f.x, f.y], self.line.is_some(), self.fill.is_some(), false);
        w.record(4, 0x02, 0, &[]);
        w.0
    }

    fn pen(&self, w: &mut Wpg, line: Option<ShapeLine>) {
        let Some(l) = line else { return };
        w.width(l.width);
        if l.dash != 0 {
            w.record(4, 0x29, 0, &[l.dash, 0]);
        }
        let [r, g, b] = l.rgb;
        w.record(4, 0x25, 0, &[r, g, b, 0]);
    }

    fn figure(&self, w: &mut Wpg, [x, y]: [i32; 2], framed: bool, filled: bool, shadow: bool) {
        let (width, height) = (i32::from(self.size.0), i32::from(self.size.1));
        let flags = |closed: bool| u8::from(framed) << 7 | u8::from(closed) << 6 | u8::from(filled) << 5;
        if !matches!(self.kind, ShapeKind::RoundedRectangle | ShapeKind::Circle | ShapeKind::Ellipse) {
            w.record(4, 0x2E, 0, &[2]);
        }
        match self.kind {
            ShapeKind::Rectangle | ShapeKind::RoundedRectangle | ShapeKind::Circle => {
                let radius = match self.kind {
                    ShapeKind::Rectangle => 0,
                    ShapeKind::Circle => height / 2,
                    _ => width.min(height) / 4,
                };
                let mut d = vec![0, flags(shadow)];
                words(&mut d, &[x, y, x + width, y + height, radius, radius]);
                w.record(4, 0x18, 0, &d);
            }
            ShapeKind::Ellipse => {
                let (rx, ry) = (width / 2, height / 2);
                let mut d = vec![0, flags(shadow)];
                words(&mut d, &[x + rx, y + ry, rx, ry, -rx, -ry, -rx, -ry, 0]);
                w.record(4, 0x19, 0, &d);
            }
            _ => {
                let open = self.kind.is_open();
                let mut points = match self.kind {
                    ShapeKind::Arrow => Self::arrow_points((width, height)),
                    _ => self.points.clone(),
                };
                let n = points.len();
                if n < 2 {
                    return;
                }
                if open && self.ends != [LineEnd::Flat; 2] {
                    let [r, g, b] = self.line.map_or([0; 3], |l| l.rgb);
                    w.record(4, 0x31, 0, &[0, r, g, b, 0]);
                    w.width(0);
                    let heads = self.heads();
                    for (head, at) in heads.iter().zip([0, n - 1]) {
                        let Some(head) = head else { continue };
                        let mut d = vec![0, 0x60, 5, 0];
                        for p in head.points.iter().chain([&head.points[0]]) {
                            words(&mut d, &[p[0] + x, p[1] + y]);
                        }
                        w.record(4, 0x15, 0, &d);
                        points[at] = head.back;
                    }
                    let end = |e: LineEnd| if e == LineEnd::Arrow { 1 } else { e as u8 };
                    w.record(4, 0x2D, 0, &[end(self.ends[0]), end(self.ends[1])]);
                    w.width(self.line.map_or(0, |l| l.width));
                }
                let mut d = vec![0, flags(!open) | u8::from(!open) << 4];
                d.extend((points.len().min(0xFFFF) as u16).to_le_bytes());
                for p in &points {
                    words(&mut d, &[p[0] + x, p[1] + y]);
                }
                w.record(4, 0x15, 0, &d);
            }
        }
    }

    /// Read the section of a box code that describes a shape.
    pub fn from_description(b: &[u8]) -> Option<Self> {
        let mut r = Fields(b);
        let flags = r.word()?;
        let has = |bit: u16| flags & bit != 0;
        let kind = ShapeKind::from_number(if has(0x8000) { r.byte()? } else { return None })?;
        let mut o = Self::new(kind, Vec::new(), (1, 1));
        (o.line, o.fill) = (None, None);
        if has(0x4000) {
            return None;
        }
        if has(0x2000) {
            for _ in 0..r.word()? {
                o.points.push([i32::from(r.word()?), i32::from(r.word()?)]);
            }
        }
        if has(0x1000) {
            let n = usize::from(r.word()?);
            o.fill = Some(read_fill(r.take(n)?)?);
        }
        if has(0x0800) {
            o.ends = [LineEnd::from_number(r.byte()?), LineEnd::from_number(r.byte()?)];
        }
        if has(0x0400) || flags & 0x019F != 0 {
            return None;
        }
        if has(0x0200) {
            o.line = Some(ShapeLine { width: r.word()?, dash: r.byte()?, rgb: r.color()? });
        }
        if has(0x0040) {
            let n = r.byte()?;
            let side = ShadowSide::ALL.into_iter().find(|s| *s as u8 == n)?;
            o.shadow = Some(ShapeShadow { side, dx: r.word()?, dy: r.word()?, rgb: r.color()? });
        }
        if has(0x0020) {
            o.size = (r.word()?, r.word()?);
        }
        let corners = o.kind.is_open() || o.kind == ShapeKind::Polygon;
        (!corners || o.points.len() > 1).then_some(o)
    }

    /// The section [`from_description`](Self::from_description) reads.
    pub fn description(&self) -> Vec<u8> {
        let mut flags = 0x8020u16;
        let mut out = vec![self.kind as u8];
        if !self.points.is_empty() {
            flags |= 0x2000;
            out.extend((self.points.len().min(0xFFFF) as u16).to_le_bytes());
            self.points.iter().for_each(|p| words(&mut out, p));
        }
        if let Some(f) = &self.fill {
            flags |= 0x1000;
            let mut d = vec![0, 0xC0];
            for [r, g, b] in [f.fg, f.bg] {
                d.extend([r, g, b, 0]);
            }
            match f.kind {
                Some(FillKind::Gradient { shape, steps, degrees, center }) => {
                    d.extend([1, shape_number(shape)]);
                    d.extend(steps.to_le_bytes());
                    d.extend([0, 0]);
                    d.extend(degrees.to_le_bytes());
                    d.extend(center.0.to_le_bytes());
                    d.extend(center.1.to_le_bytes());
                }
                Some(FillKind::Pattern(n)) => d.extend([0, 0, n]),
                None => d.extend([0, 0, 0]),
            }
            out.extend((d.len() as u16).to_le_bytes());
            out.extend(d);
        }
        if self.kind.is_open() && self.ends != [LineEnd::Flat; 2] {
            flags |= 0x0800;
            out.extend(self.ends.map(|e| e as u8));
        }
        if let Some(l) = &self.line {
            flags |= 0x0200;
            out.extend(l.width.to_le_bytes());
            out.extend([l.dash, l.rgb[0], l.rgb[1], l.rgb[2], 0]);
        }
        if let Some(s) = &self.shadow {
            flags |= 0x0040;
            out.push(s.side as u8);
            out.extend(s.dx.to_le_bytes());
            out.extend(s.dy.to_le_bytes());
            out.extend([s.rgb[0], s.rgb[1], s.rgb[2], 0]);
        }
        let f = self.frame();
        let size = [i32::from(self.size.0), i32::from(self.size.1)];
        words(&mut out, &[size[0], size[1], f.x - EDGE, f.y - EDGE, f.width, f.height]);
        [flags.to_le_bytes().to_vec(), out].concat()
    }

    /// The same shape for an area `width` by `height`.
    pub fn resized(&self, width: i32, height: i32) -> Self {
        let mut o = self.clone();
        let (old_w, old_h) = (i32::from(self.size.0), i32::from(self.size.1));
        let new = (word(width.max(1)), word(height.max(1)));
        let part = |v: i32, new: u16, old: i32| {
            scaled(i64::from(v), i64::from(new - 1), i64::from((old - 1).max(1))) as i32
        };
        for p in &mut o.points {
            *p = [part(p[0], new.0, old_w), part(p[1], new.1, old_h)];
        }
        o.size = new;
        o
    }
}

/// First byte of the layer field of a box: behind the text, or in front of it.
pub const LAYER_BEHIND: u8 = 2;
pub const LAYER_IN_FRONT: u8 = 3;

fn shape_number(s: GradientShape) -> u8 {
    match s {
        GradientShape::Linear => 0,
        GradientShape::Radial => 1,
        GradientShape::Rectangular => 2,
    }
}

fn read_fill(b: &[u8]) -> Option<ShapeFill> {
    let mut r = Fields(b);
    r.word()?;
    let (fg, bg) = (r.color()?, r.color()?);
    let kind = match (r.byte()?, r.byte()?) {
        (1, shape) => {
            let steps = r.word()?;
            r.word()?;
            Some(FillKind::Gradient {
                shape: match shape {
                    1 => GradientShape::Radial,
                    2 => GradientShape::Rectangular,
                    _ => GradientShape::Linear,
                },
                steps,
                degrees: r.word()? as i16,
                center: (r.word()?, r.word()?),
            })
        }
        _ => r.byte().filter(|n| *n != 0).map(FillKind::Pattern),
    };
    Some(ShapeFill { fg, bg, kind })
}

impl ShapeFill {
    pub fn pattern(&self) -> Option<FillPattern> {
        Some(FillPattern { kind: self.kind?, fg: self.fg, bg: self.bg })
    }
}

struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (d, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(d)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|d| d[0])
    }
    fn word(&mut self) -> Option<u16> {
        self.take(2).map(|d| u16::from_le_bytes([d[0], d[1]]))
    }
    fn color(&mut self) -> Option<[u8; 3]> {
        self.take(4).map(|d| [d[0], d[1], d[2]])
    }
}

fn words(out: &mut Vec<u8>, values: &[i32]) {
    values.iter().for_each(|v| out.extend((*v).clamp(-32_768, 32_767).to_le_bytes()[..2].iter()));
}

struct Wpg(Vec<u8>);

impl Wpg {
    fn record(&mut self, class: u8, kind: u8, parts: u8, data: &[u8]) {
        self.0.extend([class, kind, parts]);
        match data.len() {
            n @ 0..=0xFE => self.0.push(n as u8),
            n @ 0xFF..=0x7FFF => {
                self.0.push(0xFF);
                self.0.extend((n as u16).to_le_bytes());
            }
            n => {
                self.0.push(0xFF);
                self.0.extend(((n >> 16) as u16 | 0x8000).to_le_bytes());
                self.0.extend((n as u16).to_le_bytes());
            }
        }
        self.0.extend(data);
    }

    fn width(&mut self, width: u16) {
        let mut d = Vec::new();
        words(&mut d, &[i32::from(width); 2]);
        self.record(4, 0x2B, 0, &d);
    }

    fn brush(&mut self, f: &ShapeFill) {
        let ([r, g, b], [x, y, z]) = (f.fg, f.bg);
        let Some(FillKind::Gradient { shape, degrees, center, .. }) = f.kind else {
            self.record(4, 0x31, 0, &[0, r, g, b, 0]);
            self.record(4, 0x33, 0, &[x, y, z, 0]);
            let number = if let Some(FillKind::Pattern(n)) = f.kind { n } else { 0 };
            return self.record(4, 0x35, 0, &[number, 0]);
        };
        let mut d = vec![0, 0];
        d.extend(degrees.to_le_bytes());
        d.extend(center.0.to_le_bytes());
        d.extend(center.1.to_le_bytes());
        d.push(0x40);
        self.record(4, 0x2F, 0, &d);
        let kind = match shape {
            GradientShape::Linear => 1,
            GradientShape::Radial => 4,
            GradientShape::Rectangular => 0x0A,
        };
        self.record(4, 0x31, 0, &[kind, 2, 0, r, g, b, 0, x, y, z, 0, 2, 0]);
    }
}

impl BoxSpec {
    /// Give the box this shape. Its picture packet is made when the code is written.
    pub fn set_shape(&mut self, shape: DrawObject) {
        self.native_size = shape.picture_size();
        (self.width, self.height) = ((0, self.native_size.0), (0, self.native_size.1));
        self.content = CONTENT_IMAGE;
        self.shape = Some(Box::new(shape));
    }

    /// Change the look of the shape in the box. The corner of the shape stays where it is.
    pub fn change_shape(&mut self, change: impl FnOnce(&mut DrawObject)) {
        let Some(old) = self.shape.take() else { return };
        let mut new = (*old).clone();
        change(&mut new);
        if new == *old {
            self.shape = Some(old);
            return;
        }
        let (from, to) = (old.place_in_picture(), new.place_in_picture());
        // A box that was resized shows its shape stretched: that is the shape from now on.
        let stretched = (i64::from(self.width.1), i64::from(self.height.1));
        let native = old.picture_size();
        if self.width.0 == 0 && self.height.0 == 0 && stretched != (i64::from(native.0), i64::from(native.1)) {
            let more = (i64::from(native.0) - i64::from(old.size.0), i64::from(native.1) - i64::from(old.size.1));
            new = new.resized((stretched.0 - more.0).max(1) as i32, (stretched.1 - more.1).max(1) as i32);
        }
        let clamp = |v: i32| v.clamp(-32_768, 32_767) as i16;
        if self.h_flags >> 2 & 3 == 0 {
            self.h_offset = clamp(i32::from(self.h_offset) + from[0] - to[0]);
        }
        if self.v_flags >> 2 & 3 == 0 {
            self.v_offset = clamp(i32::from(self.v_offset) + from[1] - to[1]);
        }
        self.set_shape(new);
    }
}

impl Document {
    /// Top margin in force at the cursor: page boxes are placed from there.
    pub fn top_margin_at_cursor(&self) -> i32 {
        let own = self.tokens().iter().take(self.cursor()).filter_map(|t| match &*t.typed() {
            Token::MarginTop(w) => Some(w.0),
            _ => None,
        });
        own.last().unwrap_or(self.page().margin_top.0)
    }

    /// The layer above all boxes of the document.
    pub fn next_layer(&self) -> u16 {
        let all = crate::native_graphics::graphics_codes(self.tokens().iter());
        let layers = all.into_iter().filter_map(|i| self.box_at(i)).map(|b| b.layer.1);
        layers.max().unwrap_or(0).saturating_add(1)
    }

    /// Put a shape on the page of the cursor. `corners` are as for [`DrawObject::drawn`]. Returns the
    /// place of its code.
    pub fn insert_shape(&mut self, kind: ShapeKind, corners: &[[i32; 2]]) -> Option<usize> {
        let drawn = DrawObject::drawn(kind, corners)?;
        let spec = drawn.into_box(self.top_margin_at_cursor(), self.next_layer());
        self.insert_box_spec(spec, None, &[]);
        Some(self.cursor().saturating_sub(1))
    }
}

/// How a box changes its place among the boxes that lie over each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerMove {
    Front,
    Back,
    Forward,
    Backward,
}

impl Document {
    /// Move the box at `at` among the layers. Returns whether a box changed its layer.
    pub fn move_layer(&mut self, at: usize, to: LayerMove) -> bool {
        let all = crate::native_graphics::graphics_codes(self.tokens().iter());
        let mut order: Vec<(usize, u16)> =
            all.into_iter().filter_map(|i| Some((i, self.box_at(i)?.layer.1))).collect();
        // Boxes of one layer lie over each other in the order of the text.
        order.sort_by_key(|b| b.1);
        let Some(from) = order.iter().position(|b| b.0 == at) else { return false };
        let to = match to {
            LayerMove::Front => order.len() - 1,
            LayerMove::Back => 0,
            LayerMove::Forward => (from + 1).min(order.len() - 1),
            LayerMove::Backward => from.saturating_sub(1),
        };
        if to == from {
            return false;
        }
        let moved = order.remove(from);
        order.insert(to, moved);
        let mut least = 0;
        for (i, old) in order {
            // Only the numbers that have to change do.
            let layer = if old > least && i != at { old } else { least + 1 };
            least = layer;
            if layer != old {
                self.change_box(i, |b| {
                    b.layer = (if b.layer.0 == 0 && b.wrap & 0x0F != 6 { LAYER_IN_FRONT } else { b.layer.0.max(LAYER_BEHIND) }, layer);
                });
            }
        }
        true
    }

    /// Mirror the content of the box at `at` from left to right, or upside down.
    pub fn mirror_box(&mut self, at: usize, upside_down: bool) -> bool {
        self.change_box(at, |b| b.image_flags ^= if upside_down { 0x40 } else { 0x80 })
    }
}
