//! Reader for Windows metafiles (WMF), alone or inside a WPG 2.0 capsule, where WP keeps the
//! pictures of OLE objects. Covers what such pictures use: lines, polygons, rectangles, ellipses,
//! text and bitmaps. Clipping, raster operations and turned text are not followed.

use crate::graphics::{decode_bmp, integer_sin_cos_1024, VectorGraphic, VectorPrimitive};

const PLACEABLE: [u8; 4] = [0xD7, 0xCD, 0xC6, 0x9A];
const MAX_PRIMITIVES: usize = 20_000;
const MAX_OBJECTS: usize = 4096;
const MAX_SAVED: usize = 64;
/// Decoded pixels kept for one picture.
const MAX_RASTER_BYTES: usize = 64 << 20;

#[derive(Clone, Copy)]
struct Pen {
    rgb: [u8; 3],
    width: i32,
    dashed: bool,
}

#[derive(Clone, Copy)]
struct Font {
    height: i32,
    bold: bool,
}

#[derive(Clone, Copy)]
enum Object {
    Pen(Option<Pen>),
    Brush(Option<[u8; 3]>),
    Font(Font),
    Other,
}

/// What `SaveDC` keeps.
#[derive(Clone)]
struct State {
    origin: (i32, i32),
    extent: (i32, i32),
    pen: Option<Pen>,
    brush: Option<[u8; 3]>,
    font: Font,
    text_rgb: [u8; 3],
    align: u16,
    at: (i32, i32),
}

struct Player {
    /// The area the picture fills, in WPU: left, top, width, height.
    area: [i32; 4],
    state: State,
    saved: Vec<State>,
    objects: Vec<Option<Object>>,
    raster_bytes: usize,
    out: Vec<VectorPrimitive>,
}

fn word(b: &[u8], i: usize) -> Option<i32> {
    let at = i * 2;
    b.get(at..at + 2).map(|w| i32::from(i16::from_le_bytes([w[0], w[1]])))
}

fn color(b: &[u8], i: usize) -> Option<[u8; 3]> {
    b.get(i * 2..i * 2 + 3).map(|c| [c[0], c[1], c[2]])
}

/// Bounds in the placeable header, units per inch, and the records after both headers.
fn parts(bytes: &[u8]) -> Option<(Option<([i32; 4], i32)>, &[u8])> {
    let (placed, rest) = if bytes.starts_with(&PLACEABLE) {
        let head = bytes.get(..22)?;
        let bounds = [word(head, 3)?, word(head, 4)?, word(head, 5)?, word(head, 6)?];
        (Some((bounds, word(head, 7)?)), &bytes[22..])
    } else {
        (None, bytes)
    };
    let header = rest.get(..18)?;
    let ok = matches!(word(header, 0)?, 1 | 2) && word(header, 1)? == 9 && matches!(word(header, 2)?, 0x100 | 0x300);
    ok.then_some((placed, &rest[18..]))
}

pub(crate) fn is_wmf(bytes: &[u8]) -> bool {
    parts(bytes).is_some()
}

/// Function number and parameters of each record.
fn records(mut b: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        let size = u32::from_le_bytes(*b.first_chunk()?) as usize;
        let function = u16::from_le_bytes([*b.get(4)?, *b.get(5)?]);
        let bytes = size.checked_mul(2).filter(|&n| n >= 6 && function != 0)?;
        let record = b.get(6..bytes)?;
        b = &b[bytes..];
        Some((function, record))
    })
}

/// Decode a metafile that stands alone. Without a stated size it gets 4 inches of width at most.
pub(crate) fn decode(bytes: &[u8]) -> Option<VectorGraphic> {
    let (placed, body) = parts(bytes)?;
    let (width_wpu, height_wpu) = match placed {
        Some((b, per_inch)) if per_inch > 0 => {
            let wpu = |d: i32| (i64::from(d.abs()) * 1200 / i64::from(per_inch)).clamp(1, 24_000) as i32;
            (wpu(b[2] - b[0]), wpu(b[3] - b[1]))
        }
        _ => {
            let extent = records(body).find(|(f, _)| *f == 0x20C);
            let (h, w) = extent.and_then(|(_, r)| Some((word(r, 0)?, word(r, 1)?))).unwrap_or((1, 1));
            let (w, h) = (i64::from(w).abs().max(1), i64::from(h).abs().max(1));
            let longest = w.max(h);
            ((w * 4800 / longest).max(1) as i32, (h * 4800 / longest).max(1) as i32)
        }
    };
    let primitives = play(bytes, [0, 0, width_wpu, height_wpu]);
    Some(VectorGraphic { width_wpu, height_wpu, bg_rgb: None, primitives, meta_json: None })
}

/// Play a metafile into an area given as left, top, width and height in WPU.
pub(crate) fn play(bytes: &[u8], area: [i32; 4]) -> Vec<VectorPrimitive> {
    let Some((placed, body)) = parts(bytes) else { return Vec::new() };
    let bounds = placed.map_or([0, 0, 1, 1], |(b, _)| b);
    let mut p = Player {
        area,
        state: State {
            origin: (bounds[0], bounds[1]),
            extent: (bounds[2] - bounds[0], bounds[3] - bounds[1]),
            pen: Some(Pen { rgb: [0; 3], width: 0, dashed: false }),
            brush: Some([255; 3]),
            font: Font { height: 12, bold: false },
            text_rgb: [0; 3],
            align: 0,
            at: (0, 0),
        },
        saved: Vec::new(),
        objects: Vec::new(),
        raster_bytes: 0,
        out: Vec::new(),
    };
    for (function, r) in records(body) {
        if p.out.len() >= MAX_PRIMITIVES {
            break;
        }
        // A damaged record is skipped.
        let _ = p.record(function, r);
    }
    p.out
}

impl Player {
    fn place(&self, x: i32, y: i32) -> [i32; 2] {
        let scale = |v: i32, origin: i32, extent: i32, start: i32, size: i32| {
            let extent = i64::from(if extent == 0 { 1 } else { extent });
            let v = (i64::from(v) - i64::from(origin)) * i64::from(size);
            (i64::from(start) + (v * 2 + extent).div_euclid(extent * 2)).clamp(-1_000_000, 1_000_000) as i32
        };
        let (s, a) = (&self.state, self.area);
        [
            scale(x, s.origin.0, s.extent.0, a[0], a[2]),
            scale(y, s.origin.1, s.extent.1, a[1], a[3]),
        ]
    }

    /// Length in WPU of a horizontal or vertical distance.
    fn length(&self, v: i32, vertical: bool) -> i32 {
        let (extent, size) = if vertical {
            (self.state.extent.1, self.area[3])
        } else {
            (self.state.extent.0, self.area[2])
        };
        let len = i64::from(v).abs() * i64::from(size) / i64::from(extent).abs().max(1);
        len.min(1_000_000) as i32
    }

    fn pen(&self) -> (Option<[u8; 3]>, i32, bool) {
        match self.state.pen {
            Some(pen) => (Some(pen.rgb), self.length(pen.width, false).max(4), pen.dashed),
            None => (None, 4, false),
        }
    }

    fn create(&mut self, object: Object) {
        match self.objects.iter().position(Option::is_none) {
            Some(free) => self.objects[free] = Some(object),
            None if self.objects.len() < MAX_OBJECTS => self.objects.push(Some(object)),
            None => {}
        }
    }

    /// Pixel rectangle as left, top, width, height in WPU.
    fn rect(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> [i32; 4] {
        let (a, b) = (self.place(x0, y0), self.place(x1, y1));
        [a[0].min(b[0]), a[1].min(b[1]), (a[0] - b[0]).abs(), (a[1] - b[1]).abs()]
    }

    fn record(&mut self, function: u16, r: &[u8]) -> Option<()> {
        let w = |i: usize| word(r, i);
        match function {
            0x001E if self.saved.len() < MAX_SAVED => self.saved.push(self.state.clone()),
            0x0127 => {
                let n = w(0)?;
                // Negative: that many back; positive: the state with that number.
                let keep = if n < 0 { self.saved.len() as i32 + n } else { n - 1 };
                let keep = usize::try_from(keep).ok()?;
                self.state = self.saved.get(keep)?.clone();
                self.saved.truncate(keep);
            }
            0x020B => self.state.origin = (w(1)?, w(0)?),
            0x020C => {
                let extent = (w(1)?, w(0)?);
                if extent.0 != 0 && extent.1 != 0 {
                    self.state.extent = extent;
                }
            }
            0x0209 => self.state.text_rgb = color(r, 0)?,
            0x012E => self.state.align = w(0)? as u16,
            0x012D => match self.objects.get(w(0)? as usize).copied().flatten()? {
                Object::Pen(pen) => self.state.pen = pen,
                Object::Brush(brush) => self.state.brush = brush,
                Object::Font(font) => self.state.font = font,
                Object::Other => {}
            },
            0x01F0 => *self.objects.get_mut(w(0)? as usize)? = None,
            0x02FA => {
                let style = w(0)? & 15;
                let pen = Pen { rgb: color(r, 3)?, width: w(1)?, dashed: matches!(style, 1..=4) };
                self.create(Object::Pen((style != 5).then_some(pen)));
            }
            0x02FC => {
                let rgb = color(r, 1)?;
                self.create(Object::Brush((w(0)? != 1).then_some(rgb)));
            }
            0x02FB => {
                let height = w(0)?;
                // A positive height includes the room above the letters.
                let height = if height > 0 { height * 9 / 10 } else { -height };
                self.create(Object::Font(Font { height, bold: w(4)? >= 600 }));
            }
            // Pattern brushes, palettes, regions and bitmaps also take a number.
            0x0142 | 0x01F9 => self.create(Object::Brush(Some([192; 3]))),
            0x00F7 | 0x06FF | 0x0436 | 0x02FD | 0x06FE | 0x00F8 => self.create(Object::Other),
            0x0214 => self.state.at = (w(1)?, w(0)?),
            0x0213 => {
                let to = (w(1)?, w(0)?);
                let from = std::mem::replace(&mut self.state.at, to);
                let (a, b) = (self.place(from.0, from.1), self.place(to.0, to.1));
                if let (Some(stroke_rgb), stroke_wpu, dashed) = self.pen() {
                    self.out.push(VectorPrimitive::Line {
                        x0: a[0], y0: a[1], x1: b[0], y1: b[1], stroke_rgb, stroke_wpu, dashed,
                    });
                }
            }
            0x0324 | 0x0325 => {
                let count = usize::try_from(w(0)?).ok()?;
                self.polygon(r, 1, count, function == 0x0324)?;
            }
            0x0538 => {
                let parts = usize::try_from(w(0)?).ok()?;
                let mut at = 1 + parts;
                for i in 0..parts {
                    let count = usize::try_from(w(1 + i)?).ok()?;
                    self.polygon(r, at, count, true)?;
                    at += count * 2;
                }
            }
            0x041B | 0x061C => {
                let i = if function == 0x061C { 2 } else { 0 };
                let [x, y, width, height] = self.rect(w(i + 3)?, w(i + 2)?, w(i + 1)?, w(i)?);
                let radius_wpu = if i == 2 { self.length(w(1)?, false) / 2 } else { 0 };
                let (stroke_rgb, stroke_wpu, _) = self.pen();
                self.out.push(VectorPrimitive::Rect {
                    x, y, w: width, h: height, radius_wpu, fill_rgb: self.state.brush, stroke_rgb, stroke_wpu,
                });
            }
            0x0418 => {
                let [x, y, width, height] = self.rect(w(3)?, w(2)?, w(1)?, w(0)?);
                let (stroke_rgb, stroke_wpu, _) = self.pen();
                self.out.push(VectorPrimitive::Ellipse {
                    cx: x + width / 2,
                    cy: y + height / 2,
                    rx: width / 2,
                    ry: height / 2,
                    fill_rgb: self.state.brush,
                    stroke_rgb,
                    stroke_wpu,
                });
            }
            0x0817 | 0x081A | 0x0830 => {
                let [x, y, width, height] = self.rect(w(7)?, w(6)?, w(5)?, w(4)?);
                let (cx, cy) = (x + width / 2, y + height / 2);
                let (rx, ry) = (width / 2, height / 2);
                let angle = |p: [i32; 2]| direction(p[0] - cx, cy - p[1], rx, ry);
                let start = angle(self.place(w(3)?, w(2)?));
                let end = angle(self.place(w(1)?, w(0)?));
                let (stroke_rgb, stroke_wpu, _) = self.pen();
                let pie = function == 0x081A;
                self.out.push(VectorPrimitive::Arc {
                    cx, cy, rx, ry,
                    start_deg10: start,
                    end_deg10: if end <= start { end + 3600 } else { end },
                    pie,
                    fill_rgb: self.state.brush.filter(|_| function != 0x0817),
                    stroke_rgb,
                    stroke_wpu,
                });
            }
            0x061D => {
                let rop = u32::from_le_bytes(*r.first_chunk()?);
                let fill = match rop >> 16 {
                    0x42 => [0; 3],
                    0xFF => [255; 3],
                    0xF0 => self.state.brush?,
                    _ => return None,
                };
                let (height, width, y, x) = (w(2)?, w(3)?, w(4)?, w(5)?);
                let [x, y, width, height] = self.rect(x, y, x.checked_add(width)?, y.checked_add(height)?);
                self.out.push(VectorPrimitive::Rect {
                    x, y, w: width.max(4), h: height.max(4), radius_wpu: 0,
                    fill_rgb: Some(fill), stroke_rgb: None, stroke_wpu: 0,
                });
            }
            0x0521 => {
                let count = usize::try_from(w(0)?).ok()?;
                let text = r.get(2..2 + count)?;
                let at = 1 + count.div_ceil(2);
                self.text(text, (w(at + 1)?, w(at)?), &[]);
            }
            0x0A32 => {
                let (y, x, count, options) = (w(0)?, w(1)?, usize::try_from(w(2)?).ok()?, w(3)?);
                let start = 4 + if options & 6 != 0 { 4 } else { 0 };
                let text = r.get(start * 2..start * 2 + count)?;
                let dx: Vec<i32> = (0..count).map_while(|i| w(start + count.div_ceil(2) + i)).collect();
                self.text(text, (x, y), if dx.len() == count { &dx } else { &[] });
            }
            0x0F43 => self.bitmap(r.get(22..)?, [w(10)?, w(9)?, w(8)?, w(7)?])?,
            0x0B41 => self.bitmap(r.get(20..)?, [w(9)?, w(8)?, w(7)?, w(6)?])?,
            0x0940 => self.bitmap(r.get(16..)?, [w(7)?, w(6)?, w(5)?, w(4)?])?,
            _ => {}
        }
        Some(())
    }

    /// Points from word `at`, x before y.
    fn polygon(&mut self, r: &[u8], at: usize, count: usize, closed: bool) -> Option<()> {
        let points: Vec<[i32; 2]> = (0..count)
            .map_while(|i| Some(self.place(word(r, at + i * 2)?, word(r, at + i * 2 + 1)?)))
            .collect();
        let (stroke_rgb, stroke_wpu, dashed) = self.pen();
        if points.len() != count || count < 2 {
            return None;
        }
        let fill_rgb = self.state.brush.filter(|_| closed);
        match (&points[..], stroke_rgb) {
            (&[a, b], Some(stroke_rgb)) => self.out.push(VectorPrimitive::Line {
                x0: a[0], y0: a[1], x1: b[0], y1: b[1], stroke_rgb, stroke_wpu, dashed,
            }),
            _ if fill_rgb.is_some() || stroke_rgb.is_some() => {
                self.out.push(VectorPrimitive::Polygon { points, closed, fill_rgb, stroke_rgb, stroke_wpu });
            }
            _ => {}
        }
        Some(())
    }

    /// Text at its reference point. `dx` are the widths of the characters, so that every word
    /// stands where the metafile has it, whatever font is used here.
    fn text(&mut self, text: &[u8], (x, y): (i32, i32), dx: &[i32]) {
        let align = self.state.align;
        let follows = align & 1 != 0;
        let (x, y) = if follows { self.state.at } else { (x, y) };
        let height = self.state.font.height;
        let sign = if self.state.extent.0 < 0 { -1 } else { 1 };
        // Half of the height is a usual width when none are given.
        let width = |i: usize| dx.get(i).copied().unwrap_or(height * sign / 2);
        let total: i32 = (0..text.len()).map(width).fold(0, i32::saturating_add);
        let start = match align & 6 {
            2 => x.saturating_sub(total),
            6 => x.saturating_sub(total / 2),
            _ => x,
        };
        if follows {
            self.state.at.0 = x.saturating_add(total);
        }
        let em = self.length(height, true);
        let baseline = self.place(x, y)[1]
            + match align & 24 {
                24 => 0,
                8 => -em / 5,
                _ => em * 9 / 10,
            };
        // 1 pt is 50/3 WPU, and sizes are in 1/50 pt.
        let size_50pt = (em * 3).clamp(50, 36_000) as u32;
        let mut at = start;
        let mut word_start = start;
        let mut current = String::new();
        for (i, &c) in text.iter().enumerate() {
            if c <= b' ' {
                self.word(std::mem::take(&mut current), word_start, y, baseline, size_50pt);
            } else {
                if current.is_empty() {
                    word_start = at;
                }
                current.push(crate::convert::cp1252_to_char(c));
            }
            at = at.saturating_add(width(i));
        }
        self.word(current, word_start, y, baseline, size_50pt);
    }

    fn word(&mut self, text: String, x: i32, y: i32, baseline: i32, size_50pt: u32) {
        if !text.is_empty() {
            let x = self.place(x, y)[0];
            let (rgb, bold) = (self.state.text_rgb, self.state.font.bold);
            self.out.push(VectorPrimitive::Text { x, y: baseline, text, size_50pt, rgb, bold });
        }
    }

    /// A bitmap without a file header, at left, top, width and height.
    fn bitmap(&mut self, dib: &[u8], [x, y, width, height]: [i32; 4]) -> Option<()> {
        let int = |at: usize| Some(u32::from_le_bytes(*dib.get(at..)?.first_chunk()?));
        let (header, bits, used) = (int(0)?, u32::from(u16::from_le_bytes(*dib.get(14..)?.first_chunk()?)), int(32)?);
        let colors = match (bits, used) {
            (1..=8, 0) => 1 << bits,
            (_, used) => used.min(256),
        };
        let masks = if int(16)? == 3 && header == 40 { 12 } else { 0 };
        let mut file = b"BM".to_vec();
        file.extend([0; 8]);
        file.extend((14 + header.checked_add(colors * 4 + masks)?).to_le_bytes());
        file.extend(dib);
        let raster = decode_bmp(&file).ok()?;
        self.raster_bytes += raster.rgba.len();
        if self.raster_bytes > MAX_RASTER_BYTES {
            return None;
        }
        let [x, y, w, h] = self.rect(x, y, x.checked_add(width)?, y.checked_add(height)?);
        self.out.push(VectorPrimitive::Raster { x, y, w: w.max(1), h: h.max(1), raster });
        Some(())
    }
}

/// Direction of a point from the center of an ellipse, in tenths of a degree counterclockwise.
fn direction(x: i32, y: i32, rx: i32, ry: i32) -> i32 {
    let (x, y) = (i64::from(x) * i64::from(ry.max(1)), i64::from(y) * i64::from(rx.max(1)));
    (0..3600)
        .max_by_key(|&a| {
            let (s, c) = integer_sin_cos_1024(a);
            i128::from(x) * i128::from(c) + i128::from(y) * i128::from(s)
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(out: &mut Vec<u8>, function: u16, words: &[i16]) {
        out.extend((3 + words.len() as u32).to_le_bytes());
        out.extend(function.to_le_bytes());
        out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
    }

    fn sample(placeable: bool) -> Vec<u8> {
        let mut b = Vec::new();
        if placeable {
            b.extend(PLACEABLE);
            for w in [0i16, 0, 0, 200, 100, 100, 0, 0, 0] {
                b.extend(w.to_le_bytes());
            }
        }
        for w in [1i16, 9, 0x300, 0, 0, 0, 0, 0, 0] {
            b.extend(w.to_le_bytes());
        }
        rec(&mut b, 0x20B, &[0, 0]);
        rec(&mut b, 0x20C, &[100, 200]);
        rec(&mut b, 0x2FC, &[0, 0x00FF, 0, 0]);
        rec(&mut b, 0x2FB, &[-12, 0, 0, 0, 700, 0, 0, 0, 0]);
        rec(&mut b, 0x12D, &[0]);
        rec(&mut b, 0x12D, &[1]);
        rec(&mut b, 0x41B, &[60, 110, 10, 10]);
        rec(&mut b, 0x12E, &[24]);
        // "a bc" with character widths of 10, 5, 10, 10.
        rec(&mut b, 0xA32, &[80, 20, 4, 0, i16::from_le_bytes(*b"a "), i16::from_le_bytes(*b"bc"), 10, 5, 10, 10]);
        rec(&mut b, 0x1E, &[]);
        rec(&mut b, 0x1F0, &[0]);
        rec(&mut b, 0x2FA, &[5, 0, 0, 0, 0]);
        rec(&mut b, 0x12D, &[0]);
        rec(&mut b, 0x127, &[-1]);
        rec(&mut b, 0x214, &[0, 0]);
        rec(&mut b, 0x213, &[100, 200]);
        rec(&mut b, 0, &[]);
        b
    }

    #[test]
    fn plays_shapes_and_words_in_their_places() {
        let g = decode(&sample(true)).unwrap();
        assert_eq!((g.width_wpu, g.height_wpu), (2400, 1200));
        let VectorPrimitive::Rect { x, y, w, h, fill_rgb, .. } = g.primitives[0] else { panic!() };
        assert_eq!((x, y, w, h, fill_rgb), (120, 120, 1200, 600, Some([255, 0, 0])));
        let words: Vec<_> = g.primitives[1..3]
            .iter()
            .map(|p| match p {
                VectorPrimitive::Text { x, y, text, size_50pt, bold: true, .. } => (*x, *y, text.as_str(), *size_50pt),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(words, [(240, 960, "a", 432), (420, 960, "bc", 432)]);
        // The pen without a line was chosen inside SaveDC only.
        assert!(matches!(g.primitives[3], VectorPrimitive::Line { x1: 2400, y1: 1200, .. }));
        assert_eq!(play(&sample(false), [100, 0, 200, 100]).len(), 4);
        assert!(is_wmf(&sample(false)) && !is_wmf(b"BM"));
    }

    #[test]
    fn damaged_metafiles_do_no_harm() {
        let good = sample(true);
        for cut in 0..good.len() {
            let _ = decode(&good[..cut]);
        }
        for i in 0..good.len() {
            for v in [0, 0x7F, 0x80, 0xFF] {
                let mut bad = good.clone();
                bad[i] = v;
                let _ = decode(&bad);
            }
        }
    }
}
