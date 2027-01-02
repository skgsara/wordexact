//! WPG 2.0 as WordPerfect 6-8 writes it: the picture format inside `0x6F` prefix packets.
//!
//! The older `graphics::decode_wpg2` code path reads the private record numbers of early
//! wordexact versions. See `docs/re/23-native-graphics.md` for the record layouts.

use crate::codes::Token;
use crate::fill::{FillKind, FillPattern, GradientShape};
use crate::graphics::{
    arc_polygon_points, integer_sin_cos_1024, DecodedRaster, VectorGraphic, VectorPrimitive,
    MAX_GRAPHIC_DIM, MAX_RASTER_BYTES, WPG_META_MAGIC,
};

const ONE: i64 = 1 << 16;
/// Most drawing primitives kept from one picture.
const MAX_PRIMITIVES: usize = 200_000;
const MAX_NESTING: usize = 4;

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.at)?;
        self.at += 1;
        Some(v)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes([self.u8()?, self.u8()?]))
    }
    fn i16(&mut self) -> Option<i64> {
        self.u16().map(|v| i64::from(v as i16))
    }
    fn i32(&mut self) -> Option<i64> {
        let lo = u32::from(self.u16()?);
        let hi = u32::from(self.u16()?);
        Some(i64::from((hi << 16 | lo) as i32))
    }
    /// A length: one byte, or `FF` and one or two words.
    fn var(&mut self) -> Option<usize> {
        let v = self.u8()?;
        if v != 0xFF {
            return Some(usize::from(v));
        }
        let w = u32::from(self.u16()?);
        let v = if w & 0x8000 != 0 { (w & 0x7FFF) << 16 | u32::from(self.u16()?) } else { w };
        usize::try_from(v).ok()
    }
}

/// Row-vector transform in 16.16: `x' = x*a + y*c + tx`, `y' = x*b + y*d + ty`.
#[derive(Clone, Copy)]
struct Matrix {
    a: i64,
    b: i64,
    c: i64,
    d: i64,
    tx: i64,
    ty: i64,
}

const IDENTITY: Matrix = Matrix { a: ONE, b: 0, c: 0, d: ONE, tx: 0, ty: 0 };

fn mul(a: i64, b: i64) -> i64 {
    // Factors are at most 48 bits after clamping, so use the wide product.
    let v = (i128::from(a) * i128::from(b)) >> 16;
    v.clamp(-(1 << 46), 1 << 46) as i64
}

impl Matrix {
    fn apply(&self, x: i64, y: i64) -> (i64, i64) {
        (
            mul(x, self.a) + mul(y, self.c) + self.tx,
            mul(x, self.b) + mul(y, self.d) + self.ty,
        )
    }

    /// The transform that applies `self` first and `next` after it.
    fn then(&self, next: &Matrix) -> Matrix {
        let (a, b) = (mul(self.a, next.a) + mul(self.b, next.c), mul(self.a, next.b) + mul(self.b, next.d));
        let (c, d) = (mul(self.c, next.a) + mul(self.d, next.c), mul(self.c, next.b) + mul(self.d, next.d));
        let (tx, ty) = next.apply(self.tx, self.ty);
        Matrix { a, b, c, d, tx, ty }
    }
}

struct Object {
    m: Matrix,
    filled: bool,
    closed: bool,
    framed: bool,
}

#[derive(Clone, Copy)]
struct Pen {
    rgb: [u8; 3],
    width: i64,
    /// Number of a dash style, 0 for a whole line.
    dash: u16,
    /// Shapes of the start and end of open lines: 1 flat, 2 square, 3 round.
    ends: [u8; 2],
}

/// The brush apart from its first color.
#[derive(Clone, Copy, Default)]
struct Brush {
    back: [u8; 3],
    pattern: u8,
    /// Shape, angle and center of a gradient.
    gradient: Option<GradientShape>,
    degrees: i16,
    center: (u16, u16),
}

/// More pieces of a dashed line than this are drawn as a whole line.
const MAX_DASHES: usize = 4000;

struct Decoder {
    /// For an editor: lines with patterns stay whole, and groups are noted.
    whole: Option<Whole>,
    double: bool,
    upi: i64,
    /// Left edge and top edge (largest y) of the picture, 16.16.
    left: i64,
    top: i64,
    pen: Pen,
    brush: [u8; 3],
    brush_look: Brush,
    palette: Vec<[u8; 4]>,
    bitmap: Option<([i64; 4], Matrix)>,
    text_at: Option<(i64, i64, Matrix)>,
    /// That place is the top edge of a block, not a baseline.
    from_top: bool,
    /// Parts of the last objects that are still to come, such as the letters of a text.
    parts_due: usize,
    /// Open groups: records left and transform.
    groups: Vec<(usize, Matrix)>,
    /// Open compound polygon: records left, object, collected subpaths.
    compound: Option<(usize, Object, Vec<Vec<[i32; 2]>>)>,
    raster_bytes: usize,
    out: VectorGraphic,
}

/// Repair a drawing of an early wordexact version. Its start record claimed every object of the
/// drawing, and WP 8.1 does not draw the objects it takes for a part of the start record.
pub(crate) fn repair_start_record(wpg: &mut [u8]) {
    const HEADER_LEN: usize = 26;
    const PIXEL_RECORD: [u8; 9] = [3, 0x39, 0, 5, 6, 3, 0, 0, 1];
    let Some([4, 0x01, parts, 23, rest @ ..]) = wpg.get_mut(HEADER_LEN..) else { return };
    let next = rest.get(23..).and_then(|r| r.strip_prefix(&PIXEL_RECORD)).and_then(<[u8]>::first);
    if next.is_some_and(|&class| class != 3) {
        *parts = 1;
    }
}

/// What is noted for an editor.
#[derive(Default)]
struct Whole {
    dashes: Vec<u8>,
    groups: Vec<(usize, usize)>,
    /// First objects of the open groups.
    open: Vec<usize>,
}

/// Decode a WPG 2.0 file whose records follow at `start`.
pub(crate) fn decode(bytes: &[u8], start: usize) -> VectorGraphic {
    decode_as(bytes, start, None).0
}

/// The objects of a picture as they stand in the file. `None`: no WPG 2.
pub(crate) fn decode_whole(bytes: &[u8]) -> Option<crate::drawing::WholePicture> {
    if !is_native(bytes) {
        return None;
    }
    let start = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    let (picture, whole) = decode_as(bytes, start, Some(Whole::default()));
    let whole = whole?;
    Some(crate::drawing::WholePicture { picture, dashes: whole.dashes, groups: whole.groups })
}

fn decode_as(bytes: &[u8], start: usize, whole: Option<Whole>) -> (VectorGraphic, Option<Whole>) {
    let mut d = Decoder {
        whole,
        double: false,
        upi: 1200,
        left: 0,
        top: 0,
        pen: Pen { rgb: [0; 3], width: 0, dash: 0, ends: [1; 2] },
        brush: [255; 3],
        brush_look: Brush::default(),
        palette: Vec::new(),
        bitmap: None,
        text_at: None,
        from_top: false,
        parts_due: 0,
        groups: Vec::new(),
        compound: None,
        raster_bytes: 0,
        out: VectorGraphic {
            width_wpu: 1200,
            height_wpu: 1200,
            bg_rgb: None,
            primitives: Vec::new(),
            meta_json: None,
        },
    };
    d.records(bytes.get(start..).unwrap_or_default(), 0);
    d.parts_due = 0;
    d.end_groups();
    d.note_dash();
    // A plain rectangle behind everything is the paper.
    let whole = (d.out.width_wpu, d.out.height_wpu);
    if let Some(VectorPrimitive::Rect { x: 0, y: 0, w, h, radius_wpu: 0, fill_rgb: Some(c), stroke_rgb: None, .. }) =
        d.out.primitives.first()
    {
        if (*w, *h) == whole {
            d.out.bg_rgb = Some(*c);
            d.out.primitives.remove(0);
            if let Some(whole) = &mut d.whole {
                whole.dashes.remove(0);
                for (from, to) in &mut whole.groups {
                    (*from, *to) = (from.saturating_sub(1), to.saturating_sub(1));
                }
            }
        }
    }
    (d.out, d.whole)
}

impl Decoder {
    fn records(&mut self, b: &[u8], depth: usize) {
        let mut r = Reader { b, at: 0 };
        while let Some((class, kind)) = r.u8().zip(r.u8()) {
            let Some((parts, len)) = r.var().zip(r.var()) else { return };
            let Some(rec) = r.at.checked_add(len).and_then(|end| b.get(r.at..end)) else { return };
            r.at += len;
            if kind == 0x02 || self.out.primitives.len() >= MAX_PRIMITIVES {
                break;
            }
            // Class 3 states the defaults of a drawing program; WP does not fill with that brush.
            if class != 3 || !matches!(kind, 0x31 | 0x33 | 0x35) {
                self.record(kind, parts, rec, depth);
            }
        }
        self.finish_compound();
    }

    fn record(&mut self, kind: u8, parts: usize, rec: &[u8], depth: usize) {
        let mut r = Reader { b: rec, at: 0 };
        let is_object = matches!(kind, 0x15..=0x21);
        let in_compound = self.compound.is_some();
        let open = self.groups.len();
        match kind {
            0x01 => {
                self.start(&mut r);
            }
            0x0A if rec.starts_with(WPG_META_MAGIC) => {
                self.out.meta_json = std::str::from_utf8(&rec[4..]).ok().map(str::to_owned);
            }
            // Color palette: first index, count, then R G B and transparency of each color.
            0x0C => {
                let (Some(first), Some(_)) = (r.u16(), r.u16()) else { return };
                let first = usize::from(first).min(256);
                for (i, c) in rec[4..].as_chunks::<4>().0.iter().enumerate().take(256 - first) {
                    if self.palette.len() <= first + i {
                        self.palette.resize(first + i + 1, [0; 4]);
                    }
                    self.palette[first + i] = *c;
                }
            }
            0x0E => {
                if let Some((corners, m)) = self.bitmap.take() {
                    self.bitmap_data(rec, corners, m);
                }
            }
            0x0F => {
                if let Some((x, y, m)) = self.text_at.take() {
                    self.text(rec, x, y, &m);
                }
            }
            // Object image inside a capsule: WPG 2.0 records after a zero word, or a WMF. WP 8.1 for
            // Linux leaves the box empty when there is only the WMF, on the screen and in print.
            0x12 if depth < MAX_NESTING && rec.get(2) == Some(&4) && rec.get(3) != Some(&0) => {
                self.records(&rec[2..], depth + 1);
            }
            0x25 => {
                if let Some(c) = rec.first_chunk::<3>() {
                    self.pen.rgb = *c;
                }
            }
            0x29 => self.pen.dash = r.u16().unwrap_or(0),
            0x2D => {
                if let Some(ends) = rec.first_chunk::<2>() {
                    self.pen.ends = *ends;
                }
            }
            0x2F => {
                r.u16();
                if let (Some(degrees), Some(x), Some(y)) = (r.u16(), r.u16(), r.u16()) {
                    (self.brush_look.degrees, self.brush_look.center) = (degrees as i16, (x, y));
                }
            }
            0x33 => {
                if let Some(c) = rec.first_chunk::<3>() {
                    self.brush_look.back = *c;
                }
            }
            0x35 => self.brush_look.pattern = rec.first().copied().unwrap_or(0),
            0x2B => self.pen.width = r.i16().unwrap_or(0) * ONE,
            0x2C => self.pen.width = r.i32().unwrap_or(0),
            // Brush color; or kind, count and colors of a gradient.
            0x31 => {
                let kind = rec.first().copied().unwrap_or(0);
                let (gradient, at) = match kind {
                    0 => (None, 1),
                    4 => (Some(GradientShape::Radial), 3),
                    0x0A => (Some(GradientShape::Rectangular), 3),
                    1 => (Some(GradientShape::Linear), 3),
                    _ => (None, 3),
                };
                if let Some(c) = rec.get(at..at + 3) {
                    self.brush = [c[0], c[1], c[2]];
                }
                self.brush_look.gradient = gradient;
                match rec.get(at + 4..at + 7) {
                    Some(c) if gradient.is_some() => self.brush_look.back = [c[0], c[1], c[2]],
                    _ => self.brush_look.gradient = None,
                }
                if kind != 0 {
                    self.brush_look.pattern = 0;
                }
            }
            0x15..=0x21 => {
                // A damaged record is skipped.
                let _ = self.object(kind, parts, &mut r);
            }
            _ => {}
        }
        // A part of a text, a bitmap or a chart is none of the group around it. Everything else is, pens included.
        if self.parts_due > 0 {
            self.parts_due -= 1;
        } else if in_compound {
            if is_object {
                self.count_down(true, false);
            }
        } else {
            self.count_down(false, self.groups.len() > open);
        }
        if !matches!(kind, 0x1A | 0x20) {
            self.parts_due += parts.min(0xFFFF);
        }
        // The letters of a text belong to its group too.
        if self.parts_due == 0 {
            self.end_groups();
        }
    }

    fn count_down(&mut self, in_compound: bool, opened: bool) {
        if in_compound {
            if let Some((left, ..)) = &mut self.compound {
                *left = left.saturating_sub(1);
                if *left == 0 {
                    self.finish_compound();
                }
            }
            return;
        }
        // A new group counts as one part of the group around it.
        let at = self.groups.len().checked_sub(1 + usize::from(opened));
        if let Some((left, _)) = at.and_then(|i| self.groups.get_mut(i)) {
            *left = left.saturating_sub(1);
        }
    }

    /// Close the groups that have all their parts.
    fn end_groups(&mut self) {
        while self.groups.last().is_some_and(|(left, _)| *left == 0) {
            self.groups.pop();
            let now = self.out.primitives.len();
            if let Some(whole) = &mut self.whole {
                if let Some(from) = whole.open.pop().filter(|from| *from < now) {
                    whole.groups.push((from, now));
                }
            }
        }
    }

    fn start(&mut self, r: &mut Reader) -> Option<()> {
        let upi = i64::from(r.u16()?);
        r.u16()?;
        self.upi = if upi == 0 { 1200 } else { upi };
        self.double = r.u8()? != 0;
        let [x0, y0, x1, y1] = [self.coord(r)?, self.coord(r)?, self.coord(r)?, self.coord(r)?];
        (self.left, self.top) = (x0.min(x1), y0.max(y1));
        let size = |d: i64| (d.abs() * 1200 / (self.upi * ONE)).clamp(1, 24_000) as i32;
        self.out.width_wpu = size(x1 - x0);
        self.out.height_wpu = size(y1 - y0);
        Some(())
    }

    /// One coordinate as 16.16.
    fn coord(&self, r: &mut Reader) -> Option<i64> {
        if self.double { r.i32() } else { Some(r.i16()? * ONE) }
    }

    fn point(&self, r: &mut Reader) -> Option<(i64, i64)> {
        Some((self.coord(r)?, self.coord(r)?))
    }

    /// Page position in WPU from the top left corner.
    fn place(&self, m: &Matrix, (x, y): (i64, i64)) -> [i32; 2] {
        let (x, y) = m.apply(x, y);
        let wpu = |v: i64| {
            let den = i128::from(self.upi * ONE);
            let num = i128::from(v) * 1200;
            ((num + den / 2).div_euclid(den)).clamp(-1_000_000, 1_000_000) as i32
        };
        [wpu(x - self.left), wpu(self.top - y)]
    }

    fn scaled(&self, m: &Matrix, v: i64) -> i32 {
        let len = mul(v, m.a.abs().max(m.b.abs()));
        (len.abs().saturating_mul(1200) / (self.upi * ONE)).clamp(0, 1_000_000) as i32
    }

    /// Flags and transform at the start of every object.
    fn characterization(&self, r: &mut Reader) -> Option<Object> {
        let flags = r.u16()?;
        let has = |bit: u16| flags & bit != 0;
        if has(0x80) {
            r.i32()?;
        }
        if has(0x20) && r.u16()? & 0x8000 != 0 {
            r.u16()?;
        }
        let mut m = IDENTITY;
        if has(0x10) {
            r.i32()?;
        }
        if has(0x18) {
            (m.a, m.d) = (r.i32()?, r.i32()?);
        }
        if has(0x14) {
            (m.c, m.b) = (r.i32()?, r.i32()?);
        }
        if has(0x02) {
            let mut fixed = || {
                let fraction = i64::from(r.u16()?);
                Some(r.i32()? * ONE + fraction)
            };
            (m.tx, m.ty) = (fixed()?, fixed()?);
        }
        if has(0x01) {
            r.i32()?;
            r.i32()?;
        }
        if let Some((_, outer)) = self.groups.last() {
            m = m.then(outer);
        }
        Some(Object { m, filled: has(1 << 13), closed: has(1 << 14), framed: has(1 << 15) })
    }

    fn object(&mut self, kind: u8, parts: usize, r: &mut Reader) -> Option<()> {
        let o = self.characterization(r)?;
        let stroke = o.framed.then_some(self.pen.rgb);
        let fill = o.filled.then_some(self.brush);
        let stroke_wpu = self.scaled(&IDENTITY, self.pen.width).max(1);
        match kind {
            // Polyline, polyspline.
            0x15 | 0x16 => {
                let n = usize::from(r.u16()?);
                let mut points = Vec::with_capacity(n.min(r.b.len() / 4));
                for _ in 0..n {
                    let Some(p) = self.point(r) else { break };
                    points.push(self.place(&o.m, p));
                }
                self.path(points, o.closed || o.filled, fill, stroke, stroke_wpu);
            }
            // Polycurve: control point before, point, control point after.
            0x17 => {
                let n = usize::from(r.u16()?);
                let mut knots = Vec::with_capacity(n.min(r.b.len() / 12));
                for _ in 0..n {
                    let (Some(a), Some(b), Some(c)) = (self.point(r), self.point(r), self.point(r)) else {
                        break;
                    };
                    knots.push([a, b, c].map(|p| self.place(&o.m, p)));
                }
                let start = knots.first()?[1];
                let mut segments: Vec<[i32; 6]> = knots
                    .windows(2)
                    .map(|w| [w[0][2][0], w[0][2][1], w[1][0][0], w[1][0][1], w[1][1][0], w[1][1][1]])
                    .collect();
                let closed = o.closed || o.filled;
                // A closed curve runs back to its first point by the control points of both ends.
                if let (true, [first, .., last]) = (closed, &knots[..]) {
                    if last[1] != first[1] || last[2] != last[1] || first[0] != first[1] {
                        segments.push([last[2][0], last[2][1], first[0][0], first[0][1], first[1][0], first[1][1]]);
                    }
                }
                if let Some((.., paths)) = &mut self.compound {
                    let mut points = vec![start];
                    let mut from = start;
                    for s in &segments {
                        points.extend(crate::graphics::subdivide_cubic_bezier(
                            from, [s[0], s[1]], [s[2], s[3]], [s[4], s[5]], 8,
                        ));
                        from = [s[4], s[5]];
                    }
                    paths.push(points);
                } else {
                    self.push(VectorPrimitive::PolyCurve {
                        start, segments, closed, fill_rgb: fill, stroke_rgb: stroke, stroke_wpu,
                    });
                }
            }
            0x18 => {
                let (a, b) = (self.point(r)?, self.point(r)?);
                let radius = self.coord(r).unwrap_or(0);
                if o.m.b == 0 && o.m.c == 0 && self.compound.is_none() {
                    let (p, q) = (self.place(&o.m, a), self.place(&o.m, b));
                    self.push(VectorPrimitive::Rect {
                        x: p[0].min(q[0]),
                        y: p[1].min(q[1]),
                        w: (p[0] - q[0]).abs(),
                        h: (p[1] - q[1]).abs(),
                        radius_wpu: self.scaled(&o.m, radius),
                        fill_rgb: fill,
                        stroke_rgb: stroke,
                        stroke_wpu,
                    });
                } else {
                    let corners: Vec<[i32; 2]> = if radius > 0 {
                        // Turned: the round corners in the units of the file.
                        let unit = |v: i64| (v / ONE) as i32;
                        let (x, y, w, h) = (unit(a.0.min(b.0)), unit(a.1.min(b.1)), unit((b.0 - a.0).abs()), unit((b.1 - a.1).abs()));
                        let round = crate::graphics::rounded_rect_polygon_points(x, y, w, h, unit(radius));
                        round.into_iter().map(|[x, y]| self.place(&o.m, (i64::from(x) * ONE, i64::from(y) * ONE))).collect()
                    } else {
                        [a, (b.0, a.1), b, (a.0, b.1)].map(|p| self.place(&o.m, p)).to_vec()
                    };
                    self.path(corners, true, fill, stroke, stroke_wpu);
                }
            }
            0x19 => {
                let (c, radii) = (self.point(r)?, self.point(r)?);
                let (from, to) = (self.point(r)?, self.point(r)?);
                let kind = r.u16().unwrap_or(0);
                self.arc(&o, c, radii, from, to, kind, fill, stroke, stroke_wpu);
            }
            0x1A => {
                self.compound = Some((parts, o, Vec::new()));
                if parts == 0 {
                    self.finish_compound();
                }
            }
            0x1B => {
                let (a, b) = (self.point(r)?, self.point(r)?);
                self.bitmap = Some(([a.0, a.1, b.0, b.1], o.m));
            }
            // Text line: flags, position of the baseline, alignment, angle.
            0x1C => {
                r.u16()?;
                let (x, y) = self.point(r)?;
                self.text_at = Some((x, y, o.m));
            }
            0x1D => {
                let (a, b) = (self.point(r)?, self.point(r)?);
                // A block starts at its top edge.
                self.text_at = Some((a.0.min(b.0), a.1.max(b.1), o.m));
                self.from_top = true;
            }
            0x20 if parts > 0 && self.groups.len() < 64 => {
                self.groups.push((parts, o.m));
                if let Some(whole) = &mut self.whole {
                    whole.open.push(self.out.primitives.len());
                }
            }
            _ => {}
        }
        Some(())
    }

    /// Add an object, with its fill and line as WP draws them.
    fn push(&mut self, p: VectorPrimitive) {
        if self.whole.is_some() && self.shading(self.brush).is_none() {
            self.out.primitives.push(p);
            self.note_dash();
        } else {
            self.push_drawn(p);
            self.note_dash();
        }
    }

    /// The pattern of the pen for the objects that have none yet.
    fn note_dash(&mut self) {
        let (now, dash) = (self.out.primitives.len(), u8::try_from(self.pen.dash).unwrap_or(0));
        if let Some(whole) = &mut self.whole {
            whole.dashes.resize(now, dash);
        }
    }

    fn push_drawn(&mut self, mut p: VectorPrimitive) {
        let (mut fill, mut stroke, outline, closed) = match &mut p {
            VectorPrimitive::Rect { x, y, w, h, radius_wpu, fill_rgb, stroke_rgb, .. } => {
                let points = crate::graphics::rounded_rect_polygon_points(*x, *y, *w, *h, *radius_wpu);
                (fill_rgb.take(), stroke_rgb.take(), points, true)
            }
            VectorPrimitive::Ellipse { cx, cy, rx, ry, fill_rgb, stroke_rgb, .. } => {
                let points = arc_polygon_points(*cx, *cy, *rx, *ry, 0, 3600, false);
                (fill_rgb.take(), stroke_rgb.take(), points, true)
            }
            VectorPrimitive::Arc { cx, cy, rx, ry, start_deg10, end_deg10, pie, fill_rgb, stroke_rgb, .. } => {
                let points = arc_polygon_points(*cx, *cy, *rx, *ry, *start_deg10, *end_deg10, *pie);
                (fill_rgb.take(), stroke_rgb.take(), points, *pie)
            }
            VectorPrimitive::Polygon { points, closed, fill_rgb, stroke_rgb, .. } => {
                (fill_rgb.take(), stroke_rgb.take(), points.clone(), *closed)
            }
            VectorPrimitive::PolyCurve { start, segments, closed, fill_rgb, stroke_rgb, .. } => {
                let (mut points, mut from) = (vec![*start], *start);
                for s in segments.iter() {
                    let to = [s[4], s[5]];
                    points.extend(crate::graphics::subdivide_cubic_bezier(from, [s[0], s[1]], [s[2], s[3]], to, 8));
                    from = to;
                }
                (fill_rgb.take(), stroke_rgb.take(), points, *closed)
            }
            VectorPrimitive::Line { x0, y0, x1, y1, stroke_rgb, .. } => {
                (None, Some(*stroke_rgb), vec![[*x0, *y0], [*x1, *y1]], false)
            }
            _ => return self.out.primitives.push(p),
        };
        if let Some(pattern) = fill.and_then(|fg| self.shading(fg)) {
            fill = None;
            self.shade(&outline, pattern);
        }
        // The fill is below the pieces of the line.
        let at = self.out.primitives.len();
        if let Some(rgb) = stroke.filter(|_| self.pen.dash != 0 || !closed && self.pen.ends != [1; 2]) {
            if self.dashes(&outline, closed, rgb) {
                stroke = None;
            }
        }
        if fill.is_none() && stroke.is_none() {
            return;
        }
        match &mut p {
            VectorPrimitive::Rect { fill_rgb, stroke_rgb, .. }
            | VectorPrimitive::Ellipse { fill_rgb, stroke_rgb, .. }
            | VectorPrimitive::Arc { fill_rgb, stroke_rgb, .. }
            | VectorPrimitive::Polygon { fill_rgb, stroke_rgb, .. }
            | VectorPrimitive::PolyCurve { fill_rgb, stroke_rgb, .. } => (*fill_rgb, *stroke_rgb) = (fill, stroke),
            _ => {}
        }
        self.out.primitives.insert(at, p);
    }

    fn shading(&self, fg: [u8; 3]) -> Option<FillPattern> {
        let b = &self.brush_look;
        let kind = match (b.gradient, b.pattern) {
            (Some(shape), _) => FillKind::Gradient { shape, steps: 0, degrees: b.degrees, center: b.center },
            (None, n @ 1..=31) => FillKind::Pattern(n),
            _ => return None,
        };
        Some(FillPattern { kind, fg, bg: b.back })
    }

    fn shade(&mut self, points: &[[i32; 2]], pattern: FillPattern) {
        let range = |i: usize| {
            let v = points.iter().map(|p| p[i]);
            v.clone().min().zip(v.max())
        };
        let (Some((x, x1)), Some((y, y1))) = (range(0), range(1)) else { return };
        let (w, h) = ((x1 - x).max(1), (y1 - y).max(1));
        // The pieces of very many shaded areas would take too much memory; they get one color.
        let left = (MAX_RASTER_BYTES / 4).saturating_sub(self.raster_bytes);
        let raster = (left > 0).then(|| pattern.raster((w, h))).filter(|r| r.rgba.len() <= left);
        let Some(raster) = raster else {
            self.raster_bytes = self.raster_bytes.max(MAX_RASTER_BYTES / 4);
            return self.out.primitives.push(VectorPrimitive::Polygon {
                points: points.to_vec(), closed: true, fill_rgb: Some(pattern.average()), stroke_rgb: None, stroke_wpu: 1,
            });
        };
        self.raster_bytes += raster.rgba.len();
        self.out.primitives.push(VectorPrimitive::Shaded { points: points.to_vec(), x, y, w, h, pattern, raster });
    }

    /// Draw a line in pieces, or with other ends than flat ones. `false`: draw it whole.
    fn dashes(&mut self, points: &[[i32; 2]], closed: bool, rgb: [u8; 3]) -> bool {
        let width = self.scaled(&IDENTITY, self.pen.width).max(1);
        let mut points = points.to_vec();
        points.dedup();
        if points.len() < 2 {
            return false;
        }
        if closed {
            points.push(points[0]);
        } else {
            let last = points.len() - 1;
            for (end, at, from) in [(self.pen.ends[0], 0, 1), (self.pen.ends[1], last, last - 1)] {
                let [x, y] = points[at];
                let (dx, dy) = (i64::from(x - points[from][0]), i64::from(y - points[from][1]));
                let length = ((dx * dx + dy * dy) as u64).isqrt().max(1) as i64;
                match end {
                    2 => {
                        let more = |d: i64| (d * i64::from(width) / (2 * length)) as i32;
                        points[at] = [x + more(dx), y + more(dy)];
                    }
                    3 => self.out.primitives.push(VectorPrimitive::Ellipse {
                        cx: x, cy: y, rx: width / 2, ry: width / 2, fill_rgb: Some(rgb), stroke_rgb: None, stroke_wpu: 1,
                    }),
                    _ => {}
                }
            }
        }
        let pattern = crate::draw_object::dash_pattern(self.pen.dash);
        let line = |a: [i32; 2], b: [i32; 2], dashed| VectorPrimitive::Line {
            x0: a[0], y0: a[1], x1: b[0], y1: b[1], stroke_rgb: rgb, stroke_wpu: width, dashed,
        };
        let pieces = if pattern.is_empty() { None } else { split_dashes(&points, pattern) };
        match pieces {
            Some(pieces) if self.out.primitives.len() + pieces.len() < MAX_PRIMITIVES => {
                self.out.primitives.extend(pieces.into_iter().map(|[a, b]| line(a, b, true)));
            }
            _ if points.len() == 2 => self.out.primitives.push(line(points[0], points[1], false)),
            _ => self.out.primitives.push(VectorPrimitive::Polygon {
                points, closed, fill_rgb: None, stroke_rgb: Some(rgb), stroke_wpu: width,
            }),
        }
        true
    }

    fn path(
        &mut self,
        points: Vec<[i32; 2]>,
        closed: bool,
        fill_rgb: Option<[u8; 3]>,
        stroke_rgb: Option<[u8; 3]>,
        stroke_wpu: i32,
    ) {
        if let Some((.., paths)) = &mut self.compound {
            paths.push(points);
        } else if let ([a, b], false, Some(rgb)) = (&points[..], closed, stroke_rgb) {
            self.push(VectorPrimitive::Line {
                x0: a[0], y0: a[1], x1: b[0], y1: b[1], stroke_rgb: rgb, stroke_wpu, dashed: false,
            });
        } else if points.len() > 1 {
            self.push(VectorPrimitive::Polygon { points, closed, fill_rgb, stroke_rgb, stroke_wpu });
        }
    }

    /// Show the parts of a compound polygon as one outline: each part is joined to the first
    /// point by a line that is passed twice, so holes stay holes.
    fn finish_compound(&mut self) {
        let Some((_, o, paths)) = self.compound.take() else { return };
        let stroke_wpu = self.scaled(&IDENTITY, self.pen.width).max(1);
        if o.filled {
            let mut points: Vec<[i32; 2]> = Vec::new();
            for path in paths.iter().filter(|p| p.len() > 1) {
                points.extend(path);
                points.push(path[0]);
                if let Some(home) = points.first().copied() {
                    points.push(home);
                }
            }
            if !points.is_empty() {
                self.push(VectorPrimitive::Polygon {
                    points, closed: true, fill_rgb: Some(self.brush), stroke_rgb: None, stroke_wpu: 1,
                });
            }
        }
        if o.framed {
            for points in paths {
                self.path(points, o.closed, None, Some(self.pen.rgb), stroke_wpu);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn arc(
        &mut self,
        o: &Object,
        c: (i64, i64),
        radii: (i64, i64),
        from: (i64, i64),
        to: (i64, i64),
        kind: u16,
        fill: Option<[u8; 3]>,
        stroke: Option<[u8; 3]>,
        stroke_wpu: i32,
    ) {
        let whole = from == to;
        let (start, end) = if whole { (0, 3600) } else { (angle(from, radii), angle(to, radii)) };
        // The low bit closes the arc with a chord (WP 8.1 prints), else lines go to the center.
        let pie = !whole && o.closed && kind & 1 == 0;
        let chord = !whole && o.closed && !pie;
        // From the start counterclockwise to the end.
        let end = if end <= start { end + 3600 } else { end };
        if !chord && o.m.b == 0 && o.m.c == 0 && o.m.a > 0 && o.m.d > 0 && self.compound.is_none() {
            let center = self.place(&o.m, c);
            let edge = self.place(&o.m, (c.0 + radii.0, c.1 + radii.1));
            let (rx, ry) = ((edge[0] - center[0]).abs(), (edge[1] - center[1]).abs());
            self.push(if whole {
                VectorPrimitive::Ellipse {
                    cx: center[0], cy: center[1], rx, ry, fill_rgb: fill, stroke_rgb: stroke, stroke_wpu,
                }
            } else {
                VectorPrimitive::Arc {
                    cx: center[0], cy: center[1], rx, ry, start_deg10: start, end_deg10: end, pie,
                    fill_rgb: fill, stroke_rgb: stroke, stroke_wpu,
                }
            });
            return;
        }
        // Turned or mirrored: use an outline. Its y axis points up like the file's.
        let unit = |v: i64| (v / ONE).clamp(-1_000_000, 1_000_000) as i32;
        let points = arc_polygon_points(0, 0, unit(radii.0), unit(radii.1), start, end, pie)
            .into_iter()
            .map(|[x, y]| self.place(&o.m, (c.0 + i64::from(x) * ONE, c.1 - i64::from(y) * ONE)))
            .collect();
        self.path(points, whole || o.closed, fill, stroke, stroke_wpu);
    }

    fn bitmap_data(&mut self, rec: &[u8], [x0, y0, x1, y1]: [i64; 4], m: Matrix) {
        let Some(raster) = bitmap(rec, &self.palette, MAX_RASTER_BYTES - self.raster_bytes) else {
            return;
        };
        self.raster_bytes += raster.rgba.len();
        let (a, b) = (self.place(&m, (x0, y0)), self.place(&m, (x1, y1)));
        self.out.primitives.push(VectorPrimitive::Raster {
            x: a[0].min(b[0]),
            y: a[1].min(b[1]),
            w: (a[0] - b[0]).abs().max(1),
            h: (a[1] - b[1]).abs().max(1),
            raster,
        });
    }

    /// Text is a WP document stream with its own font and size codes.
    fn text(&mut self, rec: &[u8], x: i64, y: i64, m: &Matrix) {
        let Ok(tokens) = crate::wpd::decode_document_area(rec) else { return };
        let mut size_50pt = 600u32;
        let (mut bold, mut text) = (false, String::new());
        // Without a brush WP fills the letters black.
        let (mut pen, mut brush) = ([0u8; 3], [0u8; 3]);
        let mut lines = Vec::new();
        for t in &tokens {
            match &*t.typed() {
                Token::AttrOn(crate::codes::Attribute::Bold) => bold = true,
                // The name of the font, in UTF-16.
                Token::RawVariable(rv) if rv.group == 0xD4 && rv.subgroup == 0x1A => {
                    let name: Vec<u8> = rv.body.iter().copied().filter(|b| b.is_ascii_alphabetic()).collect();
                    let has = |s: &[u8]| name.windows(s.len()).any(|w| w.eq_ignore_ascii_case(s));
                    bold = has(b"bold") || has(b"black") || has(b"heavy");
                }
                Token::RawVariable(rv) if rv.group == 0xD4 && rv.subgroup == 0x1B => {
                    if let Some(s) = rv.font_size_50pt() {
                        size_50pt = u32::from(s).clamp(50, 36_000);
                    }
                }
                Token::RawVariable(rv) if rv.group == 0xE1 && rv.subgroup == 0x0C => {
                    if let Some(c) = rv.body.get(3..6) {
                        pen = [c[0], c[1], c[2]];
                    }
                }
                Token::RawVariable(rv) if rv.group == 0xE1 && rv.subgroup == 0x16 => {
                    if let Some(c) = rv.body.get(4..7) {
                        brush = [c[0], c[1], c[2]];
                    }
                }
                t if t.is_line_break() => lines.push(std::mem::take(&mut text)),
                t => text.extend(t.to_plain_text()),
            }
        }
        lines.push(text);
        let outline_rgb = Some(pen).filter(|&pen| pen != brush);
        let top = std::mem::take(&mut self.from_top);
        let y = if top { y - i64::from(below_top(size_50pt)) * ONE } else { y };
        let [px, mut py] = self.place(m, (x, y));
        for text in lines {
            if !text.is_empty() {
                self.out.primitives.push(VectorPrimitive::Text { x: px, y: py, text, size_50pt, rgb: brush, outline_rgb, bold });
            }
            py = py.saturating_add((size_50pt * 28 / 60) as i32);
        }
    }
}

/// From the top of a block of text to its first baseline, in WPU. Measured in WP's print of a drawing with
/// letters of 12 sizes from 4 to 60 points, all within 2; the height of the block does not matter.
fn below_top(size_50pt: u32) -> i32 {
    (size_50pt.min(100_000) / 3) as i32 * 754 / 1000 + 58
}

/// Cut dashed lines that came whole from older formats into WP's dashes.
pub(crate) fn split_dashed_lines(primitives: &mut Vec<VectorPrimitive>) {
    if !primitives.iter().any(|p| matches!(p, VectorPrimitive::Line { dashed: true, .. })) {
        return;
    }
    let mut out = Vec::with_capacity(primitives.len());
    for p in std::mem::take(primitives) {
        let VectorPrimitive::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, dashed: true } = p else {
            out.push(p);
            continue;
        };
        let pieces = split_dashes(&[[x0, y0], [x1, y1]], crate::draw_object::dash_pattern(3));
        let pieces = pieces.filter(|p| out.len() + p.len() < MAX_PRIMITIVES);
        out.extend(pieces.unwrap_or_else(|| vec![[[x0, y0], [x1, y1]]]).into_iter().map(|[a, b]| {
            VectorPrimitive::Line { x0: a[0], y0: a[1], x1: b[0], y1: b[1], stroke_rgb, stroke_wpu, dashed: true }
        }));
    }
    *primitives = out;
}

/// The pieces of a dashed line. The pattern goes on around corners, as in PostScript.
fn split_dashes(points: &[[i32; 2]], pattern: &[i32]) -> Option<Vec<[[i32; 2]; 2]>> {
    let mut out = Vec::new();
    let (mut at, mut left) = (0, i64::from(pattern[0]));
    for w in points.windows(2) {
        let (dx, dy) = (i64::from(w[1][0] - w[0][0]), i64::from(w[1][1] - w[0][1]));
        let length = ((dx * dx + dy * dy) as u64).isqrt() as i64;
        let point = |d: i64| {
            let part = |v: i64| (v * d + length / 2 * v.signum()) / length.max(1);
            [w[0][0] + part(dx) as i32, w[0][1] + part(dy) as i32]
        };
        let mut done = 0;
        while done < length {
            let step = left.min(length - done);
            if at % 2 == 0 {
                out.push([point(done), point(done + step)]);
                if out.len() > MAX_DASHES {
                    return None;
                }
            }
            done += step;
            left -= step;
            if left == 0 {
                at += 1;
                left = i64::from(pattern[at % pattern.len()]);
            }
        }
    }
    Some(out)
}

/// Angle of a point on an ellipse, in tenths of a degree counterclockwise from the right.
fn angle((x, y): (i64, i64), (rx, ry): (i64, i64)) -> i32 {
    let (x, y) = (i128::from(x) * i128::from(ry.abs().max(1)), i128::from(y) * i128::from(rx.abs().max(1)));
    match (x.signum(), y.signum()) {
        (1, 0) | (0, 0) => return 0,
        (0, 1) => return 900,
        (-1, 0) => return 1800,
        (0, -1) => return 2700,
        _ => {}
    }
    // The distance from the line through the middle says more than the one along it, which hardly changes.
    let off = |a: i32| {
        let (s, c) = integer_sin_cos_1024(a);
        (y * i128::from(c) - x * i128::from(s)).abs()
    };
    let first = match (x > 0, y > 0) {
        (true, true) => 1,
        (false, true) => 901,
        (false, false) => 1801,
        (true, false) => 2701,
    };
    let best = (first..first + 899).map(off).min().unwrap_or(0);
    let alike: Vec<i32> = (first..first + 899).filter(|a| off(*a) == best).collect();
    alike[alike.len() / 2]
}

/// Decode a bitmap data record: width, height, color format, compression, data.
fn bitmap(rec: &[u8], palette: &[[u8; 4]], budget: usize) -> Option<DecodedRaster> {
    let mut r = Reader { b: rec, at: 0 };
    let (w, h) = (usize::from(r.u16()?), usize::from(r.u16()?));
    let (format, compression) = (r.u8()?, r.u8()?);
    if w == 0 || h == 0 || w > MAX_GRAPHIC_DIM as usize || h > MAX_GRAPHIC_DIM as usize || w * h * 4 > budget {
        return None;
    }
    let bits = match format {
        1 => 1,
        2 => 2,
        3 => 4,
        4 => 8,
        8 => 24,
        _ => return None,
    };
    let row = (w * bits).div_ceil(8);
    let mut data = match compression {
        0 => rec[r.at..].iter().copied().take(row * h).collect(),
        1 => unpack_rle(&rec[r.at..], row, h),
        _ => return None,
    };
    data.resize(row * h, 0xFF);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for line in data.chunks_exact(row) {
        if bits == 24 {
            for c in line.as_chunks::<3>().0 {
                rgba.extend([c[0], c[1], c[2], 255]);
            }
            continue;
        }
        for x in 0..w {
            let v = line[x * bits / 8] >> (8 - bits - x * bits % 8) & (0xFFu16 >> (8 - bits)) as u8;
            // Without a palette the values are shades of gray.
            let gray = (u16::from(v) * 255 / ((1u16 << bits) - 1)) as u8;
            let c = palette.get(usize::from(v)).copied().unwrap_or([gray, gray, gray, 0]);
            rgba.extend([c[0], c[1], c[2], 255 - c[3]]);
        }
    }
    DecodedRaster::try_new(w as u32, h as u32, rgba).ok()
}

/// Unpack WPG 2.0 run length encoding.
fn unpack_rle(src: &[u8], row: usize, rows: usize) -> Vec<u8> {
    let total = row * rows;
    let mut out: Vec<u8> = Vec::with_capacity(total);
    let mut size = 1usize;
    let mut xor_rows = Vec::new();
    let mut it = src.iter().copied();
    while out.len() < total {
        let Some(op) = it.next() else { break };
        // Commands with a count byte repeat one more time than it says.
        let mut count = || it.next().map(|n| usize::from(n) + 1);
        match op {
            0x7D => size = count().map_or(1, |n| (n - 1).clamp(1, 8)),
            // The next row holds the differences from the row above.
            0x7E => xor_rows.push(out.len() / row),
            0x7F | 0xFF => {
                let Some(n) = count() else { break };
                out.resize((out.len() + n * size).min(total), if op == 0x7F { 0 } else { 0xFF });
            }
            0xFD => {
                let Some(n) = count() else { break };
                let Some(from) = out.len().checked_sub(size) else { break };
                for i in 0..n * size {
                    out.push(out[from + i]);
                }
            }
            0xFE => {
                let Some(n) = count() else { break };
                apply_xor(&mut out, row, &mut xor_rows);
                let Some(from) = out.len().checked_sub(row) else { break };
                for i in 0..(n * row).min(total - out.len()) {
                    out.push(out[from + i]);
                }
            }
            0x80..=0xFC => {
                let element: Vec<u8> = it.by_ref().take(size).collect();
                for _ in 0..=op - 0x80 {
                    out.extend(&element);
                }
            }
            0..=0x7C => out.extend(it.by_ref().take((usize::from(op) + 1) * size)),
        }
        if xor_rows.first().is_some_and(|r| (r + 1) * row <= out.len()) {
            apply_xor(&mut out, row, &mut xor_rows);
        }
    }
    out.truncate(total);
    out
}

fn apply_xor(out: &mut [u8], row: usize, rows: &mut Vec<usize>) {
    rows.retain(|&r| {
        if (r + 1) * row > out.len() {
            return true;
        }
        for i in r * row..(r + 1) * row {
            if i >= row {
                out[i] ^= out[i - row];
            }
        }
        false
    });
}

fn pack_rle(data: &[u8], row: usize, element: usize) -> Vec<u8> {
    let mut out = vec![0x7D, element as u8];
    let mut previous: Option<&[u8]> = None;
    let mut repeats = 0usize;
    let flush = |out: &mut Vec<u8>, repeats: &mut usize| {
        while *repeats > 0 {
            let n = (*repeats).min(256);
            out.extend([0xFE, (n - 1) as u8]);
            *repeats -= n;
        }
    };
    for line in data.chunks_exact(row) {
        if previous == Some(line) {
            repeats += 1;
            continue;
        }
        flush(&mut out, &mut repeats);
        previous = Some(line);
        let cells: Vec<&[u8]> = line.chunks_exact(element).collect();
        let mut i = 0;
        while i < cells.len() {
            let run = cells[i..].iter().take(125).take_while(|c| **c == cells[i]).count();
            if run > 1 {
                out.push(0x7F + run as u8);
                out.extend(cells[i]);
                i += run;
                continue;
            }
            let len = (1..=(cells.len() - i).min(125))
                .find(|&n| cells.get(i + n).is_some_and(|c| *c == cells[i + n - 1]))
                .map_or((cells.len() - i).min(125), |n| (n - 1).max(1));
            out.push(len as u8 - 1);
            cells[i..i + len].iter().for_each(|c| out.extend(*c));
            i += len;
        }
    }
    flush(&mut out, &mut repeats);
    out
}

struct Writer {
    /// WP's number of the pattern of lines.
    dash: u8,
    out: Vec<u8>,
    height: i32,
    /// Records written that are not part of another one, and how many parts are still to come.
    count: usize,
    due: u8,
}

fn push_words(out: &mut Vec<u8>, values: &[i32]) {
    for &v in values {
        out.extend_from_slice(&(v.clamp(-32_768, 32_767) as i16).to_le_bytes());
    }
}

impl Writer {
    /// The start of a group of `count` records in an area.
    fn open_group(&mut self, count: usize, [x0, y0, x1, y1]: [i32; 4]) {
        self.out.extend([4, 0x20]);
        match u16::try_from(count.min(0x7FFF)).unwrap_or(0) {
            n @ 0..=0xFE => self.out.push(n as u8),
            n => {
                self.out.push(0xFF);
                self.out.extend(n.to_le_bytes());
            }
        }
        let mut group = vec![2, 0x80];
        group.resize(14, 0);
        push_words(&mut group, &[x0, self.height.saturating_sub(y1), x1, self.height.saturating_sub(y0)]);
        self.out.push(group.len() as u8);
        self.out.extend(group);
    }

    fn record(&mut self, class: u8, kind: u8, parts: u8, data: &[u8]) {
        match self.due {
            0 => self.count += 1,
            n => self.due = n - 1,
        }
        self.due += parts;
        self.out.extend([class, kind, parts]);
        match u32::try_from(data.len()).unwrap_or(0) {
            n @ 0..=0xFE => self.out.push(n as u8),
            n @ 0xFF..=0x7FFF => {
                self.out.push(0xFF);
                self.out.extend_from_slice(&(n as u16).to_le_bytes());
            }
            n => {
                self.out.push(0xFF);
                self.out.extend_from_slice(&((n >> 16) as u16 | 0x8000).to_le_bytes());
                self.out.extend_from_slice(&(n as u16).to_le_bytes());
            }
        }
        self.out.extend_from_slice(data);
    }

    /// Pen and brush records, and the object flags that go with them.
    fn style(&mut self, fill: Option<[u8; 3]>, stroke: Option<[u8; 3]>, width: i32, dashed: bool, closed: bool) -> Vec<u8> {
        if let Some([r, g, b]) = fill {
            self.record(4, 0x35, 0, &[0, 0]);
            self.record(4, 0x31, 0, &[0, r, g, b, 0]);
        }
        if let Some([r, g, b]) = stroke {
            self.record(4, 0x25, 0, &[r, g, b, 0]);
            self.record(4, 0x29, 0, &[if dashed { 3 } else { self.dash }, 0]);
            let mut size = Vec::new();
            push_words(&mut size, &[width.max(1); 2]);
            self.record(4, 0x2B, 0, &size);
        }
        let flags = u16::from(fill.is_some()) << 13 | u16::from(closed) << 14 | u16::from(stroke.is_some()) << 15;
        flags.to_le_bytes().to_vec()
    }

    fn points(&self, data: &mut Vec<u8>, points: impl IntoIterator<Item = [i32; 2]>) {
        for [x, y] in points {
            push_words(data, &[x, self.height.saturating_sub(y)]);
        }
    }

    fn arc(&self, data: &mut Vec<u8>, c: [i32; 2], rx: i32, ry: i32, angles: Option<(i32, i32)>, chord: bool) {
        self.points(data, [c]);
        push_words(data, &[rx, ry]);
        let at = |a: i32| {
            let (s, c) = integer_sin_cos_1024(a);
            let part = |r: i32, f: i32| (i64::from(r) * i64::from(f) / 1024) as i32;
            [part(rx, c), part(ry, s)]
        };
        let (from, to) = angles.unwrap_or((0, 0));
        push_words(data, &at(from));
        push_words(data, &at(to));
        data.extend([u8::from(chord), 0]);
    }

    fn primitive(&mut self, p: &VectorPrimitive) {
        match p {
            VectorPrimitive::Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, dashed } => {
                let mut d = self.style(None, Some(*stroke_rgb), *stroke_wpu, *dashed, false);
                push_words(&mut d, &[2]);
                self.points(&mut d, [[*x0, *y0], [*x1, *y1]]);
                self.record(4, 0x15, 0, &d);
            }
            VectorPrimitive::Rect { x, y, w, h, radius_wpu, fill_rgb, stroke_rgb, stroke_wpu } => {
                let mut d = self.style(*fill_rgb, *stroke_rgb, *stroke_wpu, false, true);
                self.points(&mut d, [[*x, y.saturating_add(*h)], [x.saturating_add(*w), *y]]);
                push_words(&mut d, &[*radius_wpu; 2]);
                self.record(4, 0x18, 0, &d);
            }
            VectorPrimitive::Ellipse { cx, cy, rx, ry, fill_rgb, stroke_rgb, stroke_wpu } => {
                let mut d = self.style(*fill_rgb, *stroke_rgb, *stroke_wpu, false, true);
                self.arc(&mut d, [*cx, *cy], *rx, *ry, None, true);
                self.record(4, 0x19, 0, &d);
            }
            VectorPrimitive::Arc { cx, cy, rx, ry, start_deg10, end_deg10, pie, fill_rgb, stroke_rgb, stroke_wpu } => {
                let mut d = self.style(*fill_rgb, *stroke_rgb, *stroke_wpu, false, *pie);
                self.arc(&mut d, [*cx, *cy], *rx, *ry, Some((*start_deg10, *end_deg10)), !*pie);
                self.record(4, 0x19, 0, &d);
            }
            VectorPrimitive::Polygon { points, closed, fill_rgb, stroke_rgb, stroke_wpu } => {
                let mut d = self.style(*fill_rgb, *stroke_rgb, *stroke_wpu, false, *closed);
                let points = &points[..points.len().min(0xFFFF)];
                d.extend_from_slice(&(points.len() as u16).to_le_bytes());
                self.points(&mut d, points.iter().copied());
                self.record(4, 0x15, 0, &d);
            }
            VectorPrimitive::PolyCurve { start, segments, closed, fill_rgb, stroke_rgb, stroke_wpu } => {
                let mut d = self.style(*fill_rgb, *stroke_rgb, *stroke_wpu, false, *closed);
                let segments = &segments[..segments.len().min(0xFFFE)];
                // WP does not write the first point of a closed curve again.
                let back = segments.last().filter(|s| *closed && segments.len() > 1 && [s[4], s[5]] == *start);
                let segments = if back.is_some() { &segments[..segments.len() - 1] } else { segments };
                d.extend_from_slice(&(segments.len() as u16 + 1).to_le_bytes());
                let mut before = back.map_or(*start, |s| [s[2], s[3]]);
                let mut at = *start;
                for s in segments {
                    self.points(&mut d, [before, at, [s[0], s[1]]]);
                    (before, at) = ([s[2], s[3]], [s[4], s[5]]);
                }
                self.points(&mut d, [before, at, back.map_or(at, |s| [s[0], s[1]])]);
                self.record(4, 0x17, 0, &d);
            }
            VectorPrimitive::Text { x, y, text, size_50pt, rgb, outline_rgb, bold } => {
                // A block as WP Draw writes it, which it can edit: moved to its lower left corner, and its size.
                let em = (size_50pt / 3) as i32;
                let high = em * 105 / 100;
                let bottom = self.height.saturating_sub(*y).saturating_add(below_top(*size_50pt) - high);
                // WP Draw takes the color of the letters from the pen and brush.
                self.style(Some(*rgb), Some(*rgb), 1, false, true);
                let mut d = vec![2, 0x80];
                for v in [*x, bottom] {
                    d.extend([0, 0]);
                    d.extend(v.to_le_bytes());
                }
                let width = text.chars().count().min(1000) as i32 * em * 6 / 10;
                push_words(&mut d, &[0, 0, width, high]);
                self.record(4, 0x1D, 1, &d);
                self.record(4, 0x0F, 0, &text_stream(text, *size_50pt, *rgb, outline_rgb.unwrap_or(*rgb), *bold));
            }
            VectorPrimitive::Shaded { points, pattern, .. } => {
                self.primitive(&VectorPrimitive::Polygon {
                    points: points.clone(), closed: true, fill_rgb: Some(pattern.average()), stroke_rgb: None, stroke_wpu: 1,
                });
            }
            VectorPrimitive::Raster { x, y, w, h, raster } => {
                let mut d = vec![0, 0];
                self.points(&mut d, [[*x, y.saturating_add(*h)], [x.saturating_add(*w), *y]]);
                let dpi = |px: u32, wpu: i32| (u64::from(px) * 1200 / wpu.max(1) as u64).clamp(1, 1200) as i32;
                push_words(&mut d, &[dpi(raster.width, *w), dpi(raster.height, *h)]);
                self.record(4, 0x1B, 1, &d);
                // WP has no partly transparent pixels in 24-bit pictures: use white paper.
                let rgb = raster.composite_over_white_rgb888();
                let mut d = Vec::new();
                d.extend_from_slice(&(raster.width as u16).to_le_bytes());
                d.extend_from_slice(&(raster.height as u16).to_le_bytes());
                d.extend([8, 1]);
                d.extend(pack_rle(&rgb, raster.width as usize * 3, 3));
                self.record(4, 0x0E, 0, &d);
            }
        }
    }
}

/// A WP text stream with the font, size and color codes that WPG text records carry.
fn text_stream(text: &str, size_50pt: u32, [r, g, b]: [u8; 3], pen: [u8; 3], bold: bool) -> Vec<u8> {
    let size = (size_50pt.min(0xFFFF) as u16).to_le_bytes();
    let name = if bold { "Helve-WP Bold" } else { "Helve-WP" };
    let mut names: Vec<u8> = name.encode_utf16().chain([0, 0]).flat_map(u16::to_le_bytes).collect();
    names.extend("Type 1".encode_utf16().chain([0, 0]).flat_map(u16::to_le_bytes));
    let descriptor = [
        0x30, 0x00, 0xE4, 0x1B, 0x32, 0x14, 0xBC, 0x07, 0x00, 0x00, 0x16, 0x41, 0x00, 0x00, 0x00, 0x60,
        0x00, 0x14, 0x10, 0x00, 0x00, 0x10,
    ];
    let mut font = vec![0x80, 0x01, 0, 0, 8, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0, 0];
    font.extend(descriptor);
    font.extend_from_slice(&(names.len() as u16).to_le_bytes());
    font.extend(names);
    let mut out = Vec::new();
    let mut code = |group: u8, sub: u8, body: &[u8]| {
        let len = ((body.len() + 7) as u16).to_le_bytes();
        out.extend([group, sub, len[0], len[1]]);
        out.extend_from_slice(body);
        out.extend([len[0], len[1], group]);
    };
    // The pen and brush of the letters, as WP Draw has them for plain text; without them it shows outlines.
    code(0xE1, 0x12, &[0, 4, 0, 1, 0, 1, 0]);
    code(0xE1, 0x0C, &[0, 4, 0, pen[0], pen[1], pen[2], 0]);
    code(0xE1, 0x0E, &[0, 4, 0, 0, 0, 0, 0]);
    code(0xE1, 0x1A, &[0, 2, 0, 0, 0]);
    code(0xE1, 0x16, &[0, 7, 0, 0, r, g, b, 0]);
    code(0xE1, 0x18, &[0, 4, 0, 255, 255, 255, 0]);
    code(0xE1, 0x1B, &[0, 1, 0, 0]);
    code(0xD4, 0x1A, &font);
    code(0xD4, 0x1B, &[
        0x80, 1, 0, 0, 8, 0, size[0], size[1], 0xFF, 0xFF, 0, 0, 0, 0, size[0], size[1], size[0], size[1],
    ]);
    let tokens: Vec<Token> = text.chars().map(Token::Char).collect();
    out.extend(crate::wpd::encode_document_area(&tokens));
    out
}

/// Encode a picture as WPG 2.0 with single-precision coordinates, 1200 units per inch.
pub(crate) fn encode(vg: &VectorGraphic) -> Vec<u8> {
    encode_with(vg, None)
}

/// A picture of a chart, with the settings and the sheet for WP's chart editor before it.
pub(crate) fn encode_chart(vg: &VectorGraphic, records: &[Vec<u8>; 2]) -> Vec<u8> {
    encode_with(vg, Some(records))
}

/// Settings and sheet of the first chart in a WPG 2.0 picture.
pub(crate) fn chart_records(bytes: &[u8]) -> Option<[&[u8]; 2]> {
    if !is_native(bytes) {
        return None;
    }
    let start = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    let mut r = Reader { b: bytes, at: usize::try_from(start).ok()? };
    let mut settings = None;
    while let Some((_, kind)) = r.u8().zip(r.u8()) {
        let (_, len) = r.var().zip(r.var())?;
        let data = bytes.get(r.at..r.at.checked_add(len)?)?;
        r.at += len;
        match (kind, settings) {
            (0x10, _) => settings = Some(data),
            (0x11, Some(settings)) => return Some([settings, data]),
            (0x02, _) => return None,
            _ => {}
        }
    }
    None
}

/// A drawing with its groups.
pub(crate) fn encode_shapes(scene: &crate::drawing::VectorScene) -> Vec<u8> {
    let empty = VectorGraphic {
        width_wpu: scene.width_wpu.max(120),
        height_wpu: scene.height_wpu.max(120),
        bg_rgb: scene.bg_rgb,
        primitives: Vec::new(),
        meta_json: None,
    };
    encode_all(&empty, None, &scene.shapes)
}

impl crate::drawing::ShapeWriter for Writer {
    fn object(&mut self, p: &VectorPrimitive, dash: u8) {
        self.dash = dash;
        self.primitive(p);
        self.dash = 0;
    }

    fn group(&mut self, area: [i32; 4], fill: &mut dyn FnMut(&mut Self)) {
        let (before, outside) = (self.out.len(), self.count);
        self.count = 0;
        fill(self);
        let inside = self.out.split_off(before);
        let count = self.count;
        self.count = outside;
        if count > 0 {
            self.open_group(count, area);
            self.count += 1;
            self.out.extend(inside);
        }
    }
}

fn encode_with(vg: &VectorGraphic, chart: Option<&[Vec<u8>; 2]>) -> Vec<u8> {
    encode_all(vg, chart, &[])
}

fn encode_all(vg: &VectorGraphic, chart: Option<&[Vec<u8>; 2]>, shapes: &[crate::drawing::VectorShape]) -> Vec<u8> {
    let (w, h) = (vg.width_wpu.clamp(1, 32_000), vg.height_wpu.clamp(1, 32_000));
    let mut out = b"\xFFWPC".to_vec();
    out.extend([0x1A, 0, 0, 0, 1, 0x16, 2, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let mut writer = Writer { dash: 0, out, height: h, count: 0, due: 0 };
    let mut start = vec![0xB0, 0x04, 0xB0, 0x04, 0];
    push_words(&mut start, &[0, 0, w, h, 0, 0, w, h]);
    start.extend([0, 0]);
    // One record of class 3 belongs to the start record.
    writer.record(4, 0x01, 1, &start);
    // Without this record WP draws no bitmaps, and fills in black.
    writer.record(3, 0x39, 0, &[6, 3, 0, 0, 1]);
    if let Some(meta) = &vg.meta_json {
        writer.record(0, 0x0A, 0, &[WPG_META_MAGIC, meta.as_bytes()].concat());
    }
    let before = writer.out.len();
    writer.count = 0;
    if let Some(bg) = vg.bg_rgb {
        writer.primitive(&VectorPrimitive::Rect {
            x: 0, y: 0, w, h, radius_wpu: 0, fill_rgb: Some(bg), stroke_rgb: None, stroke_wpu: 1,
        });
    }
    for p in &vg.primitives {
        writer.primitive(p);
    }
    crate::drawing::write_shapes(&mut writer, shapes, 0);
    if let Some([settings, sheet]) = chart {
        // The chart has three parts: its settings, its sheet, and the group of what is drawn.
        let drawn = writer.out.split_off(before);
        let count = writer.count;
        let mut area = vec![0, 0];
        push_words(&mut area, &[0, 0, w, h]);
        writer.record(4, 0x1F, 3, &[&area[..], &[0, 0, 0]].concat());
        writer.record(4, 0x10, 0, settings);
        writer.record(4, 0x11, 0, sheet);
        writer.open_group(count, [0, 0, w, h]);
        writer.out.extend(drawn);
    }
    writer.record(4, 0x02, 0, &[]);
    writer.out
}

/// The picture as WP 8.1 stores it: WPG 2.0. Formats that WP can only read in its import
/// filter are converted; a WPG 2.0 file is kept as it is.
pub(crate) fn to_native(bytes: &[u8]) -> Option<Vec<u8>> {
    if is_native(bytes) {
        return Some(bytes.to_vec());
    }
    Some(match crate::graphics::decode_graphic(bytes).ok()? {
        crate::graphics::DecodedGraphic::Vector(v) => encode(&v),
        crate::graphics::DecodedGraphic::Raster(raster) => {
            let g = crate::graphics::DecodedGraphic::Raster(raster);
            let (width_wpu, height_wpu) = g.natural_size_wpu();
            let crate::graphics::DecodedGraphic::Raster(raster) = g else { return None };
            encode(&VectorGraphic {
                width_wpu,
                height_wpu,
                bg_rgb: None,
                primitives: vec![VectorPrimitive::Raster { x: 0, y: 0, w: width_wpu, h: height_wpu, raster }],
                meta_json: None,
            })
        }
    })
}

/// `true` for WPG 2.0 with genuine record classes (early wordexact versions wrote class 0).
pub(crate) fn is_native(bytes: &[u8]) -> bool {
    bytes.len() > 28
        && bytes.starts_with(b"\xFFWPC")
        && bytes[9..11] == [0x16, 2]
        && u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]])
            .try_into()
            .ok()
            .and_then(|at: usize| bytes.get(at..at.checked_add(2)?))
            == Some(&[4, 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_length_codes() {
        // Three byte elements: a run of 2, then the row twice more, then a row as its difference.
        let red_blue = [0x7D, 3, 0x81, 200, 0, 0, 0xFE, 1, 0x7E, 0x81, 1, 2, 3];
        let rows = unpack_rle(&red_blue, 6, 4);
        assert_eq!(rows[..18], [200, 0, 0].repeat(6));
        assert_eq!(rows[18..], [201, 2, 3].repeat(2));
        // Black, white and a repeated element.
        assert_eq!(unpack_rle(&[0x7F, 1, 0xFF, 0, 0x00, 7, 0xFD, 1], 6, 1), [0, 0, 255, 7, 7, 7]);
        // Data that ends early.
        assert!(unpack_rle(&[0x05, 1], 6, 4).len() <= 24);
    }

    #[test]
    fn packed_pictures_unpack_to_the_same_bytes() {
        let row: Vec<u8> = (0u8..90).map(|i| if i % 30 < 12 { 9 } else { i }).collect();
        let data = [row.repeat(300), vec![1; 90]].concat();
        assert_eq!(unpack_rle(&pack_rle(&data, 90, 3), 90, 301), data);
    }

    /// WP 8.1 for Linux leaves the box of an OLE object empty when its picture is a metafile only.
    #[test]
    fn a_capsule_with_a_metafile_only_is_empty() {
        // A metafile with one rectangle, in a capsule over the whole picture.
        let words = [1, 9, 0x300, 24, 0, 0, 7, 0, 0, 7, 0, 0x41B, 50, 50, 0, 0, 3, 0, 0];
        let wmf: Vec<u8> = words.iter().flat_map(|w: &u16| w.to_le_bytes()).chain([0]).collect();
        assert!(crate::wmf::decode(&wmf).is_some_and(|g| !g.primitives.is_empty()));
        let empty = VectorGraphic { width_wpu: 1000, height_wpu: 800, bg_rgb: None, primitives: vec![], meta_json: None };
        let mut w = Writer { dash: 0, out: encode(&empty), height: 800, count: 0, due: 0 };
        w.out.truncate(w.out.len() - 4);
        let mut corners = vec![0, 0];
        push_words(&mut corners, &[0, 0, 1000, 800]);
        w.record(4, 0x21, 1, &corners);
        w.record(4, 0x12, 0, &[&[0, 0], &wmf[..]].concat());
        w.record(4, 0x02, 0, &[]);
        assert!(crate::graphics::decode_wpg2(&w.out).unwrap().primitives.is_empty());
    }

    /// WP fills with the brush of class 4 records; the class 3 ones are defaults of the program
    /// that made the picture.
    #[test]
    fn default_brush_is_not_used() {
        let rect = VectorPrimitive::Rect {
            x: 0, y: 0, w: 900, h: 600, radius_wpu: 0, fill_rgb: Some([1, 2, 3]), stroke_rgb: None, stroke_wpu: 1,
        };
        let mut picture = encode(&VectorGraphic {
            width_wpu: 1000,
            height_wpu: 800,
            bg_rgb: None,
            primitives: vec![rect],
            meta_json: None,
        });
        let fill = |b: &[u8]| match &crate::graphics::decode_wpg2(b).unwrap().primitives[0] {
            VectorPrimitive::Rect { fill_rgb, .. } | VectorPrimitive::Polygon { fill_rgb, .. } => *fill_rgb,
            p => panic!("{p:?}"),
        };
        assert_eq!(fill(&picture), Some([1, 2, 3]));
        let at = picture.windows(4).position(|w| w == [4, 0x31, 0, 5]).unwrap();
        picture[at] = 3;
        assert_ne!(fill(&picture), Some([1, 2, 3]));
    }
}

#[cfg(test)]
mod review {
    use super::*;

    /// Live WP 8.1 printed letters of these sizes with their baseline this far below the top of their block.
    #[test]
    fn text_stands_where_wp_prints_it() {
        for (size_50pt, want) in [(200, 108), (600, 209), (1000, 309), (1500, 435), (3000, 812)] {
            assert!((below_top(size_50pt) - want).abs() <= 2, "{size_50pt}");
            let text = VectorPrimitive::Text { x: 100, y: 1500, text: "H".into(), size_50pt, rgb: [0; 3], outline_rgb: None, bold: false };
            let vg = VectorGraphic { width_wpu: 3000, height_wpu: 2000, bg_rgb: None, primitives: vec![text.clone()], meta_json: None };
            assert_eq!(crate::graphics::decode_wpg2(&encode(&vg)).unwrap().primitives, [text], "{size_50pt}");
        }
    }
}
