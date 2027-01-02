//! Pictures for other formats: bitmaps as PNG, drawings as a Windows metafile (Word, RTF) or as
//! SVG (HTML). Whole numbers only, so every platform writes the same bytes.

use std::fmt::Write;

use super::{Picture, PictureData};
use crate::graphics::{
    arc_polygon_points, ellipse_polygon_points, rounded_rect_polygon_points, subdivide_cubic_bezier, DecodedGraphic,
    DecodedRaster, VectorGraphic, VectorPrimitive,
};

/// A picture file with its extension.
pub struct File {
    pub extension: &'static str,
    pub bytes: Vec<u8>,
}

/// The picture as a file that Word reads. A drawing becomes a metafile.
pub fn for_word(p: &Picture) -> Option<File> {
    if let PictureData::File(b) = &p.data {
        let extension = match &b[..] {
            [0x89, b'P', b'N', b'G', ..] => "png",
            [0xFF, 0xD8, ..] => "jpeg",
            [0xD7, 0xCD, 0xC6, 0x9A, ..] => "wmf",
            _ => "",
        };
        if !extension.is_empty() {
            return Some(File { extension, bytes: b.to_vec() });
        }
    }
    match &*decoded(p)? {
        DecodedGraphic::Raster(r) => Some(File { extension: "png", bytes: png(r)? }),
        DecodedGraphic::Vector(v) => match only_raster(v) {
            Some(r) => Some(File { extension: "png", bytes: png(r)? }),
            None => Some(File { extension: "wmf", bytes: wmf(v) }),
        },
    }
}

/// The picture as a file for web pages.
pub fn for_web(p: &Picture) -> Option<File> {
    if let PictureData::File(b) = &p.data {
        if b.starts_with(&[0xFF, 0xD8]) {
            return Some(File { extension: "jpg", bytes: b.to_vec() });
        }
    }
    match &*decoded(p)? {
        DecodedGraphic::Raster(r) => Some(File { extension: "png", bytes: png(r)? }),
        DecodedGraphic::Vector(v) => match only_raster(v) {
            Some(r) => Some(File { extension: "png", bytes: png(r)? }),
            None => Some(File { extension: "svg", bytes: svg(v).into_bytes() }),
        },
    }
}

/// A line from margin to margin as a picture, for formats that have none.
pub fn rule(width: i32) -> Picture {
    let line = VectorPrimitive::Line { x0: 0, y0: 8, x1: width, y1: 8, stroke_rgb: [0; 3], stroke_wpu: 16, dashed: false };
    let v = VectorGraphic { width_wpu: width, height_wpu: 16, bg_rgb: None, primitives: vec![line], meta_json: None };
    Picture { data: PictureData::Graphic(v.into()), width, height: 16, in_line: true }
}

fn decoded(p: &Picture) -> Option<std::sync::Arc<DecodedGraphic>> {
    match &p.data {
        PictureData::Graphic(g) => Some(g.decoded()),
        PictureData::File(b) => crate::graphics::decode_graphic(b).ok().map(std::sync::Arc::new),
    }
}

/// WP keeps a bitmap as a drawing with nothing else in it.
fn only_raster(v: &VectorGraphic) -> Option<&DecodedRaster> {
    match &v.primitives[..] {
        [VectorPrimitive::Raster { raster, .. }] => Some(raster),
        _ => None,
    }
}

pub fn png(r: &DecodedRaster) -> Option<Vec<u8>> {
    let opaque = r.rgba.chunks_exact(4).all(|p| p[3] == 255);
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, r.width, r.height);
    e.set_color(if opaque { png::ColorType::Rgb } else { png::ColorType::Rgba });
    e.set_depth(png::BitDepth::Eight);
    let mut w = e.write_header().ok()?;
    if opaque {
        let rgb: Vec<u8> = r.rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        w.write_image_data(&rgb).ok()?;
    } else {
        w.write_image_data(&r.rgba).ok()?;
    }
    w.finish().ok()?;
    Some(out)
}

/// A shape as points with its fill and line.
struct Shape {
    points: Vec<[i32; 2]>,
    closed: bool,
    fill: Option<[u8; 3]>,
    line: Option<[u8; 3]>,
    width: i32,
    dashed: bool,
}

/// `None` if nothing of the picture can be seen.
fn mean_color(r: &DecodedRaster) -> Option<[u8; 3]> {
    let seen = || r.rgba.chunks_exact(4).filter(|p| p[3] > 127);
    let n = seen().count() as u64;
    (n > 0).then(|| [0, 1, 2].map(|i| (seen().map(|p| u64::from(p[i])).sum::<u64>() / n) as u8))
}

fn shape(p: &VectorPrimitive) -> Option<Shape> {
    use VectorPrimitive::*;
    Some(match p {
        Line { x0, y0, x1, y1, stroke_rgb, stroke_wpu, dashed } => Shape {
            points: vec![[*x0, *y0], [*x1, *y1]],
            closed: false,
            fill: None,
            line: Some(*stroke_rgb),
            width: *stroke_wpu,
            dashed: *dashed,
        },
        Rect { x, y, w, h, radius_wpu, fill_rgb, stroke_rgb, stroke_wpu } => Shape {
            points: rounded_rect_polygon_points(*x, *y, *w, *h, *radius_wpu),
            closed: true,
            fill: *fill_rgb,
            line: *stroke_rgb,
            width: *stroke_wpu,
            dashed: false,
        },
        Ellipse { cx, cy, rx, ry, fill_rgb, stroke_rgb, stroke_wpu } => Shape {
            points: ellipse_polygon_points(*cx, *cy, *rx, *ry, 64),
            closed: true,
            fill: *fill_rgb,
            line: *stroke_rgb,
            width: *stroke_wpu,
            dashed: false,
        },
        Polygon { points, closed, fill_rgb, stroke_rgb, stroke_wpu } => Shape {
            points: points.clone(),
            closed: *closed,
            fill: *fill_rgb,
            line: *stroke_rgb,
            width: *stroke_wpu,
            dashed: false,
        },
        PolyCurve { start, segments, closed, fill_rgb, stroke_rgb, stroke_wpu } => {
            let mut points = vec![*start];
            for s in segments {
                let from = *points.last()?;
                points.extend(subdivide_cubic_bezier(from, [s[0], s[1]], [s[2], s[3]], [s[4], s[5]], 16));
            }
            Shape { points, closed: *closed, fill: *fill_rgb, line: *stroke_rgb, width: *stroke_wpu, dashed: false }
        }
        Arc { cx, cy, rx, ry, start_deg10, end_deg10, pie, fill_rgb, stroke_rgb, stroke_wpu } => Shape {
            points: arc_polygon_points(*cx, *cy, *rx, *ry, *start_deg10, *end_deg10, *pie),
            closed: *pie,
            fill: *fill_rgb,
            line: *stroke_rgb,
            width: *stroke_wpu,
            dashed: false,
        },
        // A metafile has no gradients: the area gets the mean of its colors.
        Shaded { points, raster, .. } => Shape {
            points: points.clone(),
            closed: true,
            fill: mean_color(raster),
            line: None,
            width: 0,
            dashed: false,
        },
        Text { .. } | Raster { .. } => return None,
    })
}

// ------------------------------------------------------------------- metafile

struct Meta {
    out: Vec<u8>,
    largest: u32,
}

impl Meta {
    fn record(&mut self, kind: u16, data: &[u8]) {
        let words = (6 + data.len()).div_ceil(2) as u32;
        self.out.extend(words.to_le_bytes());
        self.out.extend(kind.to_le_bytes());
        self.out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            self.out.push(0);
        }
        self.largest = self.largest.max(words);
    }

    fn words(&mut self, kind: u16, w: &[i32]) {
        let data: Vec<u8> = w.iter().flat_map(|v| (v.clamp(&-32_768, &32_767).to_owned() as i16).to_le_bytes()).collect();
        self.record(kind, &data);
    }
}

fn color_words(c: [u8; 3]) -> [i32; 2] {
    [i32::from(i16::from_le_bytes([c[0], c[1]])), i32::from(c[2])]
}

/// A placeable Windows metafile. The unit is the WPU, or a multiple for very large drawings.
pub fn wmf(v: &VectorGraphic) -> Vec<u8> {
    let largest = v.width_wpu.max(v.height_wpu).max(1);
    let scale = (largest / 32_000 + 1).max(1);
    let s = |n: i32| n / scale;
    let (w, h) = (s(v.width_wpu).max(1), s(v.height_wpu).max(1));
    let mut m = Meta { out: Vec::new(), largest: 0 };
    m.words(0x0103, &[8]); // anisotropic units
    m.words(0x020B, &[0, 0]); // window origin
    m.words(0x020C, &[h, w]); // window extent
    m.words(0x0102, &[1]); // transparent background
    m.words(0x0106, &[1]); // alternate filling
    if let Some(c) = v.bg_rgb {
        let [a, b] = color_words(c);
        m.words(0x02FC, &[0, a, b, 0]);
        m.words(0x012D, &[0]);
        m.words(0x02FA, &[5, 0, 0, 0, 0]);
        m.words(0x012D, &[1]);
        m.words(0x041B, &[h, w, 0, 0]);
        m.words(0x01F0, &[0]);
        m.words(0x01F0, &[1]);
    }
    for p in &v.primitives {
        if let Some(shape) = shape(p) {
            let [a, b] = color_words(shape.fill.unwrap_or_default());
            m.words(0x02FC, &[i32::from(shape.fill.is_none()), a, b, 0]);
            let [a, b] = color_words(shape.line.unwrap_or_default());
            let style = if shape.line.is_none() { 5 } else { i32::from(shape.dashed) };
            m.words(0x02FA, &[style, s(shape.width), 0, a, b]);
            m.words(0x012D, &[0]);
            m.words(0x012D, &[1]);
            let points = &shape.points[..shape.points.len().min(16_000)];
            let mut data = vec![points.len() as i32];
            data.extend(points.iter().flat_map(|[x, y]| [s(*x), s(*y)]));
            // Without its end an open line would be closed by a polygon.
            m.words(if shape.closed || shape.fill.is_some() { 0x0324 } else { 0x0325 }, &data);
            m.words(0x01F0, &[0]);
            m.words(0x01F0, &[1]);
            continue;
        }
        match p {
            VectorPrimitive::Text { x, y, text, size_50pt, rgb, bold, .. } => {
                let [a, b] = color_words(*rgb);
                m.words(0x0209, &[a, b]);
                let height = -s(*size_50pt as i32 / 3);
                let mut font: Vec<u8> = [height, 0, 0, 0, if *bold { 700 } else { 400 }]
                    .iter()
                    .flat_map(|v| (*v as i16).to_le_bytes())
                    .collect();
                font.extend([0, 0, 0, 0, 0, 0, 0, 0x12]);
                font.extend(b"Times New Roman\0");
                m.record(0x02FB, &font);
                m.words(0x012D, &[0]);
                m.words(0x012E, &[0x18]); // the point is on the base line
                let letters: Vec<u8> = text.chars().map(|c| u8::try_from(c as u32).unwrap_or(b'?')).take(2000).collect();
                let mut data = (letters.len() as u16).to_le_bytes().to_vec();
                data.extend_from_slice(&letters);
                if letters.len() % 2 == 1 {
                    data.push(0);
                }
                data.extend((s(*y) as i16).to_le_bytes());
                data.extend((s(*x) as i16).to_le_bytes());
                m.record(0x0521, &data);
                m.words(0x01F0, &[0]);
            }
            VectorPrimitive::Raster { x, y, w, h, raster } => {
                let (width, height) = (raster.width as usize, raster.height as usize);
                let mut data = 0x00CC_0020u32.to_le_bytes().to_vec();
                data.extend([0u8; 2]);
                let sizes = [height as i32, width as i32, 0, 0, s(*h), s(*w), s(*y), s(*x)];
                data.extend(sizes.iter().flat_map(|v| (*v as i16).to_le_bytes()));
                data.extend(40u32.to_le_bytes());
                data.extend((width as i32).to_le_bytes());
                data.extend((height as i32).to_le_bytes());
                data.extend([1, 0, 24, 0]);
                data.extend([0u8; 24]);
                let rgb = raster.composite_over_white_rgb888();
                for row in rgb.chunks_exact(width * 3).rev() {
                    data.extend(row.chunks_exact(3).flat_map(|p| [p[2], p[1], p[0]]));
                    data.extend(std::iter::repeat_n(0, (4 - width * 3 % 4) % 4));
                }
                m.record(0x0F43, &data);
            }
            _ => {}
        }
    }
    m.record(0, &[]);
    let mut out = vec![0xD7, 0xCD, 0xC6, 0x9A, 0, 0];
    out.extend([0i16, 0, w as i16, h as i16].iter().flat_map(|v| v.to_le_bytes()));
    out.extend(((1200 / scale) as u16).to_le_bytes());
    out.extend([0u8; 4]);
    let sum = out.chunks_exact(2).fold(0u16, |s, b| s ^ u16::from_le_bytes([b[0], b[1]]));
    out.extend(sum.to_le_bytes());
    out.extend([1, 0, 9, 0, 0, 3]);
    out.extend((9 + m.out.len() as u32 / 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(m.largest.to_le_bytes());
    out.extend([0u8; 2]);
    out.extend(m.out);
    out
}

// ------------------------------------------------------------------------ SVG

pub fn svg(v: &VectorGraphic) -> String {
    let (w, h) = (v.width_wpu.max(1), v.height_wpu.max(1));
    let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\">\n");
    let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    if let Some(c) = v.bg_rgb {
        let _ = writeln!(out, "<rect width=\"{w}\" height=\"{h}\" fill=\"{}\"/>", hex(c));
    }
    for p in &v.primitives {
        if let Some(s) = shape(p) {
            let points: Vec<String> = s.points.iter().map(|[x, y]| format!("{x},{y}")).collect();
            let name = if s.closed || s.fill.is_some() { "polygon" } else { "polyline" };
            let fill = s.fill.map_or("none".into(), hex);
            let _ = write!(out, "<{name} points=\"{}\" fill=\"{fill}\"", points.join(" "));
            if let Some(c) = s.line {
                let _ = write!(out, " stroke=\"{}\" stroke-width=\"{}\"", hex(c), s.width.max(1));
                if s.dashed {
                    out.push_str(" stroke-dasharray=\"60 40\"");
                }
            }
            out.push_str("/>\n");
        } else if let VectorPrimitive::Text { x, y, text, size_50pt, rgb, bold, .. } = p {
            let weight = if *bold { " font-weight=\"bold\"" } else { "" };
            let _ = writeln!(
                out,
                "<text x=\"{x}\" y=\"{y}\" font-size=\"{}\" font-family=\"serif\" fill=\"{}\"{weight}>{}</text>",
                size_50pt / 3,
                hex(*rgb),
                super::xml::escape(text)
            );
        } else if let VectorPrimitive::Raster { x, y, w, h, raster } = p {
            if let Some(b) = png(raster) {
                let _ = writeln!(
                    out,
                    "<image x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" href=\"data:image/png;base64,{}\"/>",
                    base64(&b)
                );
            }
        }
    }
    out.push_str("</svg>\n");
    out
}

pub fn base64(b: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(char::from(LETTERS[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn from_base64(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut n, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        n = n << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits & 255) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_metafile_reads_back() {
        let v = VectorGraphic {
            width_wpu: 2400,
            height_wpu: 1200,
            bg_rgb: None,
            primitives: vec![
                VectorPrimitive::Polygon {
                    points: vec![[0, 0], [2400, 0], [0, 1200]],
                    closed: true,
                    fill_rgb: Some([255, 0, 0]),
                    stroke_rgb: Some([0, 0, 255]),
                    stroke_wpu: 12,
                },
                VectorPrimitive::Text { x: 100, y: 600, text: "Abc".into(), size_50pt: 600, rgb: [0; 3], outline_rgb: None, bold: true },
            ],
            meta_json: None,
        };
        let DecodedGraphic::Vector(back) = crate::graphics::decode_graphic(&wmf(&v)).unwrap() else { panic!() };
        assert_eq!((back.width_wpu, back.height_wpu), (2400, 1200));
        assert!(back.primitives.iter().any(|p| matches!(p, VectorPrimitive::Polygon { fill_rgb: Some([255, 0, 0]), .. })));
        assert!(back.primitives.iter().any(|p| matches!(p, VectorPrimitive::Text { text, bold: true, .. } if text == "Abc")));
        assert!(svg(&v).contains("<polygon points=\"0,0 2400,0 0,1200\" fill=\"#ff0000\""));
    }

    #[test]
    fn base64_both_ways() {
        for s in ["", "f", "fo", "foo", "foob"] {
            assert_eq!(from_base64(&base64(s.as_bytes())), s.as_bytes());
        }
        assert_eq!(base64(b"foob"), "Zm9vYg==");
    }
}
