//! Pure-Rust deterministic graphics decoders, encoders, and integer geometry helpers.
//!
//! Supports WPG 1.0, WPG 2.0 (decode + encode), BMP (uncompressed + RLE4/RLE8),
//! PNG (via pure-Rust `png`), JPEG (fixed-point integer baseline DCT `SOF0`),
//! TIFF (uncompressed, PackBits, LZW), and EPS (BoundingBox + vector operator
//! subset + DOS-EPS TIFF / `%%BeginPreview` fallback).
//!
//! All rasterization/geometry helpers use pure integer arithmetic so rendered
//! output and PS/PDF exports are bit-identical across all 9 target platforms.

use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use thiserror::Error;

/// Maximum allowed raster dimension in pixels (guards against hostile/corrupt headers).
pub const MAX_GRAPHIC_DIM: u32 = 4096;
/// Maximum allowed decoded RGBA byte buffer size (`4096 * 4096 * 4` = 64 MiB).
pub const MAX_RASTER_BYTES: usize = 64 * 1024 * 1024;
/// Largest absolute vector coordinate or extent kept from a file (833 inches at 1200 WPU/inch).
///
/// Decoders clamp to this so later `x + w` style arithmetic cannot overflow `i32`.
pub const MAX_VECTOR_COORD_WPU: i32 = 1_000_000;
/// Custom WPG 2.0 comment magic storing lossless `VectorScene` / `ChartSpec` JSON.
pub const WPG_META_MAGIC: &[u8; 4] = b"WEV1";

/// Detected graphics container/image format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    Wpg1,
    Wpg2,
    Bmp,
    Png,
    Jpeg,
    Tiff,
    Eps,
    Unknown,
}

impl ImageFormat {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Wpg1 => "WPG 1.0",
            Self::Wpg2 => "WPG 2.0",
            Self::Bmp => "BMP",
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Tiff => "TIFF",
            Self::Eps => "EPS",
            Self::Unknown => "Unknown",
        }
    }
}

/// Errors produced by graphics decoding/encoding.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum GraphicsError {
    #[error("unsupported or unrecognized graphics format")]
    UnsupportedFormat,
    #[error("truncated or malformed {0} data")]
    Malformed(&'static str),
    #[error("graphics dimensions {0}x{1} exceed safety limit")]
    DimensionsTooLarge(u32, u32),
    #[error("unsupported {0} feature: {1}")]
    UnsupportedFeature(&'static str, String),
    #[error("PNG decode error: {0}")]
    Png(String),
}

/// Decoded tightly packed RGBA8 raster bitmap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecodedRaster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl DecodedRaster {
    pub fn try_new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, GraphicsError> {
        if width == 0 || height == 0 || width > MAX_GRAPHIC_DIM || height > MAX_GRAPHIC_DIM {
            return Err(GraphicsError::DimensionsTooLarge(width, height));
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or(GraphicsError::DimensionsTooLarge(width, height))?;
        if expected > MAX_RASTER_BYTES || rgba.len() != expected {
            return Err(GraphicsError::Malformed("RGBA buffer size"));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// Composite RGBA8 over opaque white into packed RGB888 using pure integer rounding.
    pub fn composite_over_white_rgb888(&self) -> Vec<u8> {
        composite_rgba_over_white_rgb888(&self.rgba)
    }
}

/// Composite tightly packed RGBA8 bytes over opaque white into RGB888.
pub fn composite_rgba_over_white_rgb888(rgba: &[u8]) -> Vec<u8> {
    let px_count = rgba.len() / 4;
    let mut out = Vec::with_capacity(px_count.saturating_mul(3));
    for px in rgba.chunks_exact(4) {
        let a = px[3] as u32;
        if a == 255 {
            out.push(px[0]);
            out.push(px[1]);
            out.push(px[2]);
        } else if a == 0 {
            out.push(255);
            out.push(255);
            out.push(255);
        } else {
            let inv = 255 - a;
            out.push(((px[0] as u32 * a + 255 * inv + 127) / 255) as u8);
            out.push(((px[1] as u32 * a + 255 * inv + 127) / 255) as u8);
            out.push(((px[2] as u32 * a + 255 * inv + 127) / 255) as u8);
        }
    }
    out
}

/// Vector drawing primitive in local WPU coordinates (origin top-left `(0, 0)`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VectorPrimitive {
    Line {
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        stroke_rgb: [u8; 3],
        stroke_wpu: i32,
        dashed: bool,
    },
    Rect {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius_wpu: i32,
        fill_rgb: Option<[u8; 3]>,
        stroke_rgb: Option<[u8; 3]>,
        stroke_wpu: i32,
    },
    Ellipse {
        cx: i32,
        cy: i32,
        rx: i32,
        ry: i32,
        fill_rgb: Option<[u8; 3]>,
        stroke_rgb: Option<[u8; 3]>,
        stroke_wpu: i32,
    },
    Polygon {
        points: Vec<[i32; 2]>,
        closed: bool,
        fill_rgb: Option<[u8; 3]>,
        stroke_rgb: Option<[u8; 3]>,
        stroke_wpu: i32,
    },
    PolyCurve {
        /// `[x0, y0, c1x, c1y, c2x, c2y, x1, y1]` cubic segments starting from `start`.
        start: [i32; 2],
        segments: Vec<[i32; 6]>,
        closed: bool,
        fill_rgb: Option<[u8; 3]>,
        stroke_rgb: Option<[u8; 3]>,
        stroke_wpu: i32,
    },
    Arc {
        cx: i32,
        cy: i32,
        rx: i32,
        ry: i32,
        /// Start angle in tenths of a degree (0..3600, CCW from +X in math space; Y-down rendered consistently).
        start_deg10: i32,
        /// End angle in tenths of a degree.
        end_deg10: i32,
        pie: bool,
        fill_rgb: Option<[u8; 3]>,
        stroke_rgb: Option<[u8; 3]>,
        stroke_wpu: i32,
    },
    Text {
        x: i32,
        y: i32,
        text: String,
        size_50pt: u32,
        rgb: [u8; 3],
        bold: bool,
    },
    Raster {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        raster: DecodedRaster,
    },
}

/// Decoded vector graphic in local WPU coordinates (origin top-left).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VectorGraphic {
    pub width_wpu: i32,
    pub height_wpu: i32,
    pub bg_rgb: Option<[u8; 3]>,
    pub primitives: Vec<VectorPrimitive>,
    /// Optional embedded JSON metadata from a `WEV1` comment record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_json: Option<String>,
}

impl VectorGraphic {
    /// Clamp file-supplied geometry to `MAX_VECTOR_COORD_WPU`.
    fn clamp_geometry(mut self) -> Self {
        let pos = |v: &mut i32| *v = (*v).clamp(-MAX_VECTOR_COORD_WPU, MAX_VECTOR_COORD_WPU);
        let ext = |v: &mut i32| *v = (*v).clamp(0, MAX_VECTOR_COORD_WPU);
        for prim in &mut self.primitives {
            match prim {
                VectorPrimitive::Line { x0, y0, x1, y1, stroke_wpu, .. } => {
                    [x0, y0, x1, y1].into_iter().for_each(pos);
                    ext(stroke_wpu);
                }
                VectorPrimitive::Rect { x, y, w, h, radius_wpu, stroke_wpu, .. } => {
                    [x, y].into_iter().for_each(pos);
                    [w, h, radius_wpu, stroke_wpu].into_iter().for_each(ext);
                }
                VectorPrimitive::Ellipse { cx, cy, rx, ry, stroke_wpu, .. }
                | VectorPrimitive::Arc { cx, cy, rx, ry, stroke_wpu, .. } => {
                    [cx, cy].into_iter().for_each(pos);
                    [rx, ry, stroke_wpu].into_iter().for_each(ext);
                }
                VectorPrimitive::Polygon { points, stroke_wpu, .. } => {
                    points.iter_mut().flatten().for_each(pos);
                    ext(stroke_wpu);
                }
                VectorPrimitive::PolyCurve { start, segments, stroke_wpu, .. } => {
                    start.iter_mut().for_each(pos);
                    segments.iter_mut().flatten().for_each(pos);
                    ext(stroke_wpu);
                }
                VectorPrimitive::Text { x, y, .. } => {
                    [x, y].into_iter().for_each(pos);
                }
                VectorPrimitive::Raster { x, y, w, h, .. } => {
                    [x, y].into_iter().for_each(pos);
                    [w, h].into_iter().for_each(ext);
                }
            }
        }
        self
    }
}

/// Unified decoded graphic payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DecodedGraphic {
    Raster(DecodedRaster),
    Vector(VectorGraphic),
}

impl DecodedGraphic {
    /// Natural `(width_wpu, height_wpu)` assuming 150 DPI for raw rasters when unspecified.
    pub fn natural_size_wpu(&self) -> (i32, i32) {
        match self {
            Self::Raster(r) => {
                // 150 DPI -> 8 WPU/px (1200 / 150 = 8).
                let w = (r.width as i64 * 8).clamp(120, 1200 * 20) as i32;
                let h = (r.height as i64 * 8).clamp(120, 1200 * 20) as i32;
                (w, h)
            }
            Self::Vector(v) => (v.width_wpu.max(120), v.height_wpu.max(120)),
        }
    }

    /// The bitmaps of the picture, in drawing order.
    pub fn rasters(&self) -> impl Iterator<Item = &DecodedRaster> {
        let (whole, primitives) = match self {
            Self::Raster(r) => (Some(r), &[][..]),
            Self::Vector(v) => (None, &v.primitives[..]),
        };
        whole.into_iter().chain(primitives.iter().filter_map(|p| match p {
            VectorPrimitive::Raster { raster, .. } => Some(raster),
            _ => None,
        }))
    }

    /// Approximate memory held by the decoded data.
    fn heap_bytes(&self) -> usize {
        let vector = match self {
            Self::Raster(_) => 0,
            Self::Vector(v) => v
                .primitives
                .iter()
                .map(|p| match p {
                    VectorPrimitive::Polygon { points, .. } => std::mem::size_of_val(&points[..]),
                    VectorPrimitive::PolyCurve { segments, .. } => {
                        std::mem::size_of_val(&segments[..])
                    }
                    VectorPrimitive::Text { text, .. } => text.len(),
                    _ => 0,
                })
                .sum::<usize>()
                + std::mem::size_of_val(&v.primitives[..])
                + v.meta_json.as_ref().map_or(0, String::len),
        };
        vector + self.rasters().map(|r| r.rgba.len()).sum::<usize>()
    }
}

/// Memory that decoded pictures may keep between uses, for the whole process.
const DECODED_CACHE_BYTES: usize = 2 * MAX_RASTER_BYTES;

/// Recently decoded pictures, newest last.
static DECODED_CACHE: Mutex<Vec<CachedGraphic>> = Mutex::new(Vec::new());

struct CachedGraphic {
    encoded: Arc<[u8]>,
    decoded: Arc<DecodedGraphic>,
    bytes: usize,
}

/// A picture that is decoded when it is needed.
///
/// A layout holds one per graphics box. Keeping pixels there would let a small file that shows
/// one picture many times, or many pictures, use any amount of memory.
#[derive(Debug, Clone)]
pub struct SharedGraphic(GraphicSource);

#[derive(Debug, Clone)]
enum GraphicSource {
    /// Bytes that are known to decode.
    Encoded(Arc<[u8]>),
    Decoded(Arc<DecodedGraphic>),
}

impl SharedGraphic {
    /// `None` if `bytes` cannot be decoded.
    pub fn from_encoded(bytes: &[u8]) -> Option<Self> {
        let encoded = match cached_graphic(bytes) {
            Some((encoded, _)) => encoded,
            None => {
                let decoded = decode_graphic(bytes).ok()?;
                let encoded: Arc<[u8]> = bytes.into();
                cache_graphic(encoded.clone(), decoded);
                encoded
            }
        };
        Some(Self(GraphicSource::Encoded(encoded)))
    }

    /// The decoded picture. Drop it after use so that its memory can be reclaimed.
    pub fn decoded(&self) -> Arc<DecodedGraphic> {
        match &self.0 {
            GraphicSource::Decoded(d) => d.clone(),
            GraphicSource::Encoded(bytes) => match cached_graphic(bytes) {
                Some((_, decoded)) => decoded,
                None => {
                    // `from_encoded` decoded the same bytes, and decoding is deterministic.
                    let decoded = decode_graphic(bytes).expect("bytes decoded before");
                    cache_graphic(bytes.clone(), decoded)
                }
            },
        }
    }

    /// `true` if both are certainly the same picture, without decoding it.
    pub(crate) fn same_source(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (GraphicSource::Encoded(a), GraphicSource::Encoded(b)) => Arc::ptr_eq(a, b) || a == b,
            (GraphicSource::Decoded(a), GraphicSource::Decoded(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl From<DecodedGraphic> for SharedGraphic {
    fn from(graphic: DecodedGraphic) -> Self {
        Self(GraphicSource::Decoded(Arc::new(graphic)))
    }
}

impl From<VectorGraphic> for SharedGraphic {
    fn from(graphic: VectorGraphic) -> Self {
        DecodedGraphic::Vector(graphic).into()
    }
}

impl PartialEq for SharedGraphic {
    fn eq(&self, other: &Self) -> bool {
        self.same_source(other) || self.decoded() == other.decoded()
    }
}

impl Eq for SharedGraphic {}

impl Serialize for SharedGraphic {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.decoded().as_ref().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SharedGraphic {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        DecodedGraphic::deserialize(deserializer).map(Self::from)
    }
}

fn lock_decoded_cache() -> MutexGuard<'static, Vec<CachedGraphic>> {
    DECODED_CACHE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn cached_graphic(encoded: &[u8]) -> Option<(Arc<[u8]>, Arc<DecodedGraphic>)> {
    let mut cache = lock_decoded_cache();
    let i = cache.iter().rposition(|c| *c.encoded == *encoded)?;
    let hit = cache.remove(i);
    let found = (hit.encoded.clone(), hit.decoded.clone());
    cache.push(hit);
    Some(found)
}

/// Remember a decoded picture and forget the least recently used ones that no longer fit.
fn cache_graphic(encoded: Arc<[u8]>, decoded: DecodedGraphic) -> Arc<DecodedGraphic> {
    let decoded = Arc::new(decoded);
    let bytes = encoded.len() + decoded.heap_bytes();
    let mut cache = lock_decoded_cache();
    // Another thread may have decoded the same picture.
    cache.retain(|c| *c.encoded != *encoded);
    cache.push(CachedGraphic {
        encoded,
        decoded: decoded.clone(),
        bytes,
    });
    let mut kept = 0usize;
    let first = cache
        .iter()
        .rposition(|c| {
            kept = kept.saturating_add(c.bytes);
            kept > DECODED_CACHE_BYTES
        })
        .map_or(0, |i| i + 1);
    cache.drain(..first);
    decoded
}

/// Detect the graphics format strictly from magic bytes / header signatures.
pub fn detect_image_format(bytes: &[u8]) -> ImageFormat {
    if bytes.len() >= 12 && &bytes[0..4] == b"\xFFWPC" && bytes[9] == 22 {
        return match bytes[10] {
            1 => ImageFormat::Wpg1,
            2 => ImageFormat::Wpg2,
            _ => ImageFormat::Unknown,
        };
    }
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        return ImageFormat::Png;
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return ImageFormat::Jpeg;
    }
    if bytes.len() >= 2 && &bytes[0..2] == b"BM" {
        return ImageFormat::Bmp;
    }
    if bytes.len() >= 4
        && ((&bytes[0..4] == b"II*\0") || (&bytes[0..4] == b"MM\0*"))
    {
        return ImageFormat::Tiff;
    }
    if bytes.len() >= 30 && &bytes[0..4] == b"\xC5\xD0\xD3\xC6" {
        return ImageFormat::Eps;
    }
    let trimmed = bytes
        .iter()
        .position(|&b| !b.is_ascii_whitespace())
        .map(|i| &bytes[i..])
        .unwrap_or(&[]);
    if trimmed.starts_with(b"%!PS") {
        return ImageFormat::Eps;
    }
    ImageFormat::Unknown
}

/// Decode any supported WPG 1.0/2.0, BMP, PNG, JPEG, TIFF, or EPS graphic.
pub fn decode_graphic(bytes: &[u8]) -> Result<DecodedGraphic, GraphicsError> {
    match detect_image_format(bytes) {
        ImageFormat::Wpg1 => decode_wpg1(bytes).map(DecodedGraphic::Vector),
        ImageFormat::Wpg2 => decode_wpg2(bytes).map(DecodedGraphic::Vector),
        ImageFormat::Bmp => decode_bmp(bytes).map(DecodedGraphic::Raster),
        ImageFormat::Png => decode_png(bytes).map(DecodedGraphic::Raster),
        ImageFormat::Jpeg => decode_jpeg(bytes).map(DecodedGraphic::Raster),
        ImageFormat::Tiff => decode_tiff(bytes).map(DecodedGraphic::Raster),
        ImageFormat::Eps => decode_eps(bytes),
        ImageFormat::Unknown => Err(GraphicsError::UnsupportedFormat),
    }
}

// ============================================================================
// Pure-Integer Geometry Helpers (shared across wp-render and wp-core::export)
// ============================================================================

/// Quarter-wave sine lookup table (0..=900 tenths of a degree, scaled by 1024).
const SIN_Q1_1024: [i32; 91] = [
    0, 18, 36, 54, 71, 89, 107, 125, 143, 160, 178, 195, 213, 230, 248, 265, 282, 299, 316, 333,
    350, 367, 384, 400, 416, 433, 449, 465, 481, 496, 512, 527, 543, 558, 573, 587, 602, 616, 630,
    644, 658, 672, 685, 698, 711, 724, 737, 749, 761, 773, 785, 797, 808, 819, 830, 840, 851, 861,
    870, 880, 889, 898, 906, 915, 923, 930, 938, 945, 952, 958, 965, 971, 976, 982, 987, 991, 996,
    1000, 1003, 1007, 1010, 1013, 1015, 1017, 1019, 1020, 1022, 1023, 1023, 1024, 1024,
];

fn sin_q1_1024(deg10: i32) -> i32 {
    let clamped = deg10.clamp(0, 900);
    let idx = (clamped / 10) as usize;
    let rem = clamped % 10;
    if idx >= 90 {
        return 1024;
    }
    let a = SIN_Q1_1024[idx];
    let b = SIN_Q1_1024[idx + 1];
    a + ((b - a) * rem + if b >= a { 5 } else { -5 }) / 10
}

/// Pure-integer `(sin, cos)` scaled by `1024` for angle in tenths of a degree (`0..3600`).
pub fn integer_sin_cos_1024(deg10: i32) -> (i32, i32) {
    let a = deg10.rem_euclid(3600);
    let sin = if a <= 900 {
        sin_q1_1024(a)
    } else if a <= 1800 {
        sin_q1_1024(1800 - a)
    } else if a <= 2700 {
        -sin_q1_1024(a - 1800)
    } else {
        -sin_q1_1024(3600 - a)
    };
    let b = (a + 900).rem_euclid(3600);
    let cos = if b <= 900 {
        sin_q1_1024(b)
    } else if b <= 1800 {
        sin_q1_1024(1800 - b)
    } else if b <= 2700 {
        -sin_q1_1024(b - 1800)
    } else {
        -sin_q1_1024(3600 - b)
    };
    (sin, cos)
}

/// Integer midpoint subdivision of a cubic Bézier curve into deterministic polyline vertices.
pub fn subdivide_cubic_bezier(
    p0: [i32; 2],
    p1: [i32; 2],
    p2: [i32; 2],
    p3: [i32; 2],
    steps: usize,
) -> Vec<[i32; 2]> {
    let n = steps.clamp(4, 32) as i64;
    let mut pts = Vec::with_capacity(n as usize);
    let d3 = n * n * n;
    let half = d3 / 2;
    for i in 1..=n {
        let t = i;
        let u = n - i;
        let b0 = u * u * u;
        let b1 = 3 * u * u * t;
        let b2 = 3 * u * t * t;
        let b3 = t * t * t;
        let x_num =
            b0 * p0[0] as i64 + b1 * p1[0] as i64 + b2 * p2[0] as i64 + b3 * p3[0] as i64;
        let y_num =
            b0 * p0[1] as i64 + b1 * p1[1] as i64 + b2 * p2[1] as i64 + b3 * p3[1] as i64;
        let x = if x_num >= 0 {
            (x_num + half) / d3
        } else {
            (x_num - half) / d3
        };
        let y = if y_num >= 0 {
            (y_num + half) / d3
        } else {
            (y_num - half) / d3
        };
        pts.push([x as i32, y as i32]);
    }
    pts
}

/// Deterministic polygon approximation of an axis-aligned ellipse (36 segments).
pub fn ellipse_polygon_points(cx: i32, cy: i32, rx: i32, ry: i32, segments: usize) -> Vec<[i32; 2]> {
    let segs = segments.clamp(12, 72) as i32;
    let mut pts = Vec::with_capacity(segs as usize);
    for i in 0..segs {
        let deg10 = (i * 3600) / segs;
        let (s, c) = integer_sin_cos_1024(deg10);
        let dx = ((rx as i64 * c as i64) + if rx >= 0 && c >= 0 || rx < 0 && c < 0 { 512 } else { -512 }) / 1024;
        let dy = ((ry as i64 * s as i64) + if ry >= 0 && s >= 0 || ry < 0 && s < 0 { 512 } else { -512 }) / 1024;
        pts.push([cx.saturating_add(dx as i32), cy.saturating_add(dy as i32)]);
    }
    pts
}

/// Deterministic polygon approximation of a circular/elliptical arc or pie wedge.
/// Angles are tenths of a degree CCW from +X (mapped cleanly to Y-down screen space: `y = cy - ry * sin`).
pub fn arc_polygon_points(
    cx: i32,
    cy: i32,
    rx: i32,
    ry: i32,
    start_deg10: i32,
    end_deg10: i32,
    pie: bool,
) -> Vec<[i32; 2]> {
    let mut sweep = i64::from(end_deg10) - i64::from(start_deg10);
    if sweep == 0 {
        sweep = 3600;
    } else if sweep < -3600 || sweep > 3600 {
        sweep = sweep.rem_euclid(3600);
        if sweep == 0 {
            sweep = 3600;
        }
    }
    let sweep = sweep as i32;
    let start_deg10 = start_deg10.rem_euclid(3600);
    let steps = (sweep.abs() / 100).clamp(4, 48);
    let mut pts = Vec::with_capacity(steps as usize + 2);
    if pie {
        pts.push([cx, cy]);
    }
    for i in 0..=steps {
        let a = start_deg10 + (sweep * i) / steps;
        let (s, c) = integer_sin_cos_1024(a);
        let dx = round_div_i64(rx as i64 * c as i64, 1024) as i32;
        let dy = round_div_i64(ry as i64 * s as i64, 1024) as i32;
        pts.push([cx.saturating_add(dx), cy.saturating_sub(dy)]);
    }
    pts
}

/// Deterministic polygon approximation of a rounded rectangle.
pub fn rounded_rect_polygon_points(x: i32, y: i32, w: i32, h: i32, radius: i32) -> Vec<[i32; 2]> {
    let r = radius.clamp(0, (w.min(h) / 2).max(0));
    let (x1, y1) = (x.saturating_add(w), y.saturating_add(h));
    if r == 0 {
        return vec![[x, y], [x1, y], [x1, y1], [x, y1]];
    }
    let (xl, xr) = (x.saturating_add(r), x1.saturating_sub(r));
    let (yt, yb) = (y.saturating_add(r), y1.saturating_sub(r));
    let corners = [
        (xr, yt, 0, 900),     // top-right
        (xl, yt, 900, 1800),  // top-left
        (xl, yb, 1800, 2700), // bottom-left
        (xr, yb, 2700, 3600), // bottom-right
    ];
    let mut pts = Vec::with_capacity(20);
    for (cx, cy, a0, a1) in corners {
        for k in 0..=4 {
            let a = a0 + ((a1 - a0) * k) / 4;
            let (s, c) = integer_sin_cos_1024(a);
            pts.push([
                cx.saturating_add(round_div_i64(r as i64 * c as i64, 1024) as i32),
                cy.saturating_sub(round_div_i64(r as i64 * s as i64, 1024) as i32),
            ]);
        }
    }
    pts
}

fn round_div_i64(num: i64, den: i64) -> i64 {
    if den == 0 {
        return 0;
    }
    let h = den / 2;
    if num >= 0 {
        num.saturating_add(h) / den
    } else {
        num.saturating_sub(h) / den
    }
}

// ============================================================================
// Standard 16/256-Color Default WPG Palette (VGA + 6x6x6 Cube + Grays)
// ============================================================================

fn default_wpg_palette() -> [[u8; 3]; 256] {
    let mut pal = [[0u8, 0u8, 0u8]; 256];
    let base16: [[u8; 3]; 16] = [
        [0, 0, 0],
        [0, 0, 170],
        [0, 170, 0],
        [0, 170, 170],
        [170, 0, 0],
        [170, 0, 170],
        [170, 85, 0],
        [170, 170, 170],
        [85, 85, 85],
        [85, 85, 255],
        [85, 255, 85],
        [85, 255, 255],
        [255, 85, 85],
        [255, 85, 255],
        [255, 255, 85],
        [255, 255, 255],
    ];
    pal[..16].copy_from_slice(&base16);
    for i in 0..216usize {
        let r = ((i / 36) % 6) as u8 * 51;
        let g = ((i / 6) % 6) as u8 * 51;
        let b = (i % 6) as u8 * 51;
        pal[16 + i] = [r, g, b];
    }
    for i in 0..24usize {
        let v = (8 + i * 10).min(255) as u8;
        pal[232 + i] = [v, v, v];
    }
    pal
}

fn nearest_palette_idx(pal: &[[u8; 3]; 256], rgb: [u8; 3]) -> u8 {
    let mut best = 0u8;
    let mut best_d = u32::MAX;
    for (i, p) in pal.iter().enumerate() {
        let dr = rgb[0] as i32 - p[0] as i32;
        let dg = rgb[1] as i32 - p[1] as i32;
        let db = rgb[2] as i32 - p[2] as i32;
        let d = (dr * dr + dg * dg + db * db) as u32;
        if d < best_d {
            best_d = d;
            best = i as u8;
            if d == 0 {
                break;
            }
        }
    }
    best
}

// ============================================================================
// WPG Variable-Length Integer Helpers
// ============================================================================

fn read_wpg_var_u32(bytes: &[u8], pos: &mut usize) -> Option<u32> {
    let b0 = *bytes.get(*pos)?;
    *pos += 1;
    if b0 < 0xFF {
        return Some(b0 as u32);
    }
    let first = read_u16_le(bytes, *pos)?;
    *pos += 2;
    if (first & 0x8000) == 0 {
        Some(first as u32)
    } else {
        let second = read_u16_le(bytes, *pos)?;
        *pos += 2;
        Some((((first & 0x7FFF) as u32) << 16) | second as u32)
    }
}

fn push_wpg_var_u32(out: &mut Vec<u8>, v: u32) {
    if v < 0xFF {
        out.push(v as u8);
    } else if v <= 0x7FFF {
        out.push(0xFF);
        out.extend_from_slice(&(v as u16).to_le_bytes());
    } else {
        let hi = ((v >> 16) as u16) & 0x7FFF;
        let lo = (v & 0xFFFF) as u16;
        out.push(0xFF);
        out.extend_from_slice(&(hi | 0x8000).to_le_bytes());
        out.extend_from_slice(&lo.to_le_bytes());
    }
}

fn push_wpg2_var_u32(out: &mut Vec<u8>, v: u32) {
    if v < 0xFF {
        out.push(v as u8);
    } else if v <= 0x7FFF {
        out.push(0xFF);
        out.extend_from_slice(&(v as u16).to_le_bytes());
    } else {
        // WPG 2.0 large record length: 0xFF, (hi | 0x8000) LE? Keep consistent with decoder below.
        let low = (v & 0xFFFF) as u16;
        let high = ((v >> 16) & 0x7FFF) as u16;
        out.push(0xFF);
        out.extend_from_slice(&(high | 0x8000).to_le_bytes());
        out.extend_from_slice(&low.to_le_bytes());
    }
}

fn read_wpg2_var_u32(bytes: &[u8], pos: &mut usize) -> Option<u32> {
    let b0 = *bytes.get(*pos)?;
    *pos += 1;
    if b0 < 0xFF {
        return Some(b0 as u32);
    }
    let first = read_u16_le(bytes, *pos)?;
    *pos += 2;
    if (first & 0x8000) == 0 {
        Some(first as u32)
    } else {
        let second = read_u16_le(bytes, *pos)?;
        *pos += 2;
        Some((((first & 0x7FFF) as u32) << 16) | second as u32)
    }
}

/// Read `N` bytes at `off`; `None` when any byte is outside `b` or `off + N` overflows.
fn read_bytes<const N: usize>(b: &[u8], off: usize) -> Option<[u8; N]> {
    b.get(off..off.checked_add(N)?)?.try_into().ok()
}

fn read_u16_le(b: &[u8], off: usize) -> Option<u16> {
    read_bytes(b, off).map(u16::from_le_bytes)
}

fn read_i16_le(b: &[u8], off: usize) -> Option<i16> {
    read_bytes(b, off).map(i16::from_le_bytes)
}

fn read_u32_le(b: &[u8], off: usize) -> Option<u32> {
    read_bytes(b, off).map(u32::from_le_bytes)
}

fn read_i32_le(b: &[u8], off: usize) -> Option<i32> {
    read_bytes(b, off).map(i32::from_le_bytes)
}

fn read_u16_be(b: &[u8], off: usize) -> Option<u16> {
    read_bytes(b, off).map(u16::from_be_bytes)
}

fn read_u32_be(b: &[u8], off: usize) -> Option<u32> {
    read_bytes(b, off).map(u32::from_be_bytes)
}

// ============================================================================
// WPG 1.0 Decoder & Encoder
// ============================================================================

/// Decode a WPG 1.0 byte stream into a `VectorGraphic` (Y-down WPU coordinates).
pub fn decode_wpg1(bytes: &[u8]) -> Result<VectorGraphic, GraphicsError> {
    if bytes.len() < 16 || &bytes[0..4] != b"\xFFWPC" || bytes[9] != 22 || bytes[10] != 1 {
        return Err(GraphicsError::Malformed("WPG 1.0 header"));
    }
    let doc_ptr = read_u32_le(bytes, 4).ok_or(GraphicsError::Malformed("WPG 1.0 doc_ptr"))? as usize;
    if doc_ptr >= bytes.len() {
        return Err(GraphicsError::Malformed("WPG 1.0 doc_ptr bounds"));
    }

    let mut pos = doc_ptr;
    let mut pal = default_wpg_palette();
    let mut width_wpu = 3600i32;
    let mut height_wpu = 2400i32;
    let mut fill_style = 1u8;
    let mut fill_color = 0u8;
    let mut line_style = 1u8;
    let mut line_color = 0u8;
    let mut line_width = 12i32;
    // A few RLE bytes can claim a 4096x4096 bitmap, so all bitmaps of one file share one budget.
    let mut raster_budget = MAX_RASTER_BYTES;
    let mut primitives = Vec::new();
    let mut meta_json = None;

    while pos < bytes.len() {
        let rt = bytes[pos];
        pos += 1;
        let Some(rlen) = read_wpg_var_u32(bytes, &mut pos) else {
            break;
        };
        let rlen_usize = rlen as usize;
        let Some(end) = pos.checked_add(rlen_usize) else {
            break;
        };
        if end > bytes.len() {
            break;
        }
        let rec = &bytes[pos..end];
        pos = end;

        match rt {
            0x01 => {
                // Fill attributes: style (u8), color (u8).
                if rec.len() >= 2 {
                    fill_style = rec[0];
                    fill_color = rec[1];
                }
            }
            0x02 => {
                // Line attributes: style (u8), color (u8), width (u16 LE).
                if rec.len() >= 2 {
                    line_style = rec[0];
                    line_color = rec[1];
                }
                if rec.len() >= 4 {
                    line_width = read_u16_le(rec, 2).unwrap_or(12).max(1) as i32;
                }
            }
            0x04 => {
                // Line: x0, y0, x1, y1 (i16 LE, bottom-up).
                if rec.len() >= 8 {
                    let x0 = read_i16_le(rec, 0).unwrap_or(0) as i32;
                    let y0 = height_wpu - read_i16_le(rec, 2).unwrap_or(0) as i32;
                    let x1 = read_i16_le(rec, 4).unwrap_or(0) as i32;
                    let y1 = height_wpu - read_i16_le(rec, 6).unwrap_or(0) as i32;
                    if line_style != 0 {
                        primitives.push(VectorPrimitive::Line {
                            x0,
                            y0,
                            x1,
                            y1,
                            stroke_rgb: pal[line_color as usize],
                            stroke_wpu: line_width,
                            dashed: line_style >= 2,
                        });
                    }
                }
            }
            0x05 | 0x07 => {
                // Polyline (0x05) or Polygon (0x07): count (u16), pairs of (i16, i16).
                if rec.len() >= 2 {
                    let count = read_u16_le(rec, 0).unwrap_or(0) as usize;
                    let mut pts = Vec::with_capacity(count.min(rec.len() / 4));
                    for i in 0..count {
                        let o = 2 + i * 4;
                        if o + 4 > rec.len() {
                            break;
                        }
                        let px = read_i16_le(rec, o).unwrap_or(0) as i32;
                        let py = height_wpu - read_i16_le(rec, o + 2).unwrap_or(0) as i32;
                        pts.push([px, py]);
                    }
                    if !pts.is_empty() {
                        let closed = rt == 0x07;
                        primitives.push(VectorPrimitive::Polygon {
                            points: pts,
                            closed,
                            fill_rgb: if closed && fill_style != 0 {
                                Some(pal[fill_color as usize])
                            } else {
                                None
                            },
                            stroke_rgb: if line_style != 0 {
                                Some(pal[line_color as usize])
                            } else {
                                None
                            },
                            stroke_wpu: line_width,
                        });
                    }
                }
            }
            0x06 => {
                // Rectangle: x0, y0, w, h (i16 LE, bottom-up lower-left corner).
                if rec.len() >= 8 {
                    let x0 = read_i16_le(rec, 0).unwrap_or(0) as i32;
                    let y0_bu = read_i16_le(rec, 2).unwrap_or(0) as i32;
                    let w = read_i16_le(rec, 4).unwrap_or(0) as i32;
                    let h = read_i16_le(rec, 6).unwrap_or(0) as i32;
                    let y_top = height_wpu - (y0_bu + h);
                    primitives.push(VectorPrimitive::Rect {
                        x: x0,
                        y: y_top,
                        w: w.max(0),
                        h: h.max(0),
                        radius_wpu: 0,
                        fill_rgb: if fill_style != 0 {
                            Some(pal[fill_color as usize])
                        } else {
                            None
                        },
                        stroke_rgb: if line_style != 0 {
                            Some(pal[line_color as usize])
                        } else {
                            None
                        },
                        stroke_wpu: line_width,
                    });
                }
            }
            0x08 => {
                // Ellipse: cx, cy, rx, ry, rot, start, end, flags.
                if rec.len() >= 8 {
                    let cx = read_i16_le(rec, 0).unwrap_or(0) as i32;
                    let cy = height_wpu - read_i16_le(rec, 2).unwrap_or(0) as i32;
                    let rx = read_i16_le(rec, 4).unwrap_or(0).unsigned_abs() as i32;
                    let ry = read_i16_le(rec, 6).unwrap_or(0).unsigned_abs() as i32;
                    let start = read_i16_le(rec, 10).unwrap_or(0) as i32 * 10;
                    let end = read_i16_le(rec, 12).unwrap_or(360) as i32 * 10;
                    if end == start || (end - start).abs() >= 3600 {
                        primitives.push(VectorPrimitive::Ellipse {
                            cx,
                            cy,
                            rx,
                            ry,
                            fill_rgb: if fill_style != 0 {
                                Some(pal[fill_color as usize])
                            } else {
                                None
                            },
                            stroke_rgb: if line_style != 0 {
                                Some(pal[line_color as usize])
                            } else {
                                None
                            },
                            stroke_wpu: line_width,
                        });
                    } else {
                        primitives.push(VectorPrimitive::Arc {
                            cx,
                            cy,
                            rx,
                            ry,
                            start_deg10: start,
                            end_deg10: end,
                            pie: fill_style != 0,
                            fill_rgb: if fill_style != 0 {
                                Some(pal[fill_color as usize])
                            } else {
                                None
                            },
                            stroke_rgb: if line_style != 0 {
                                Some(pal[line_color as usize])
                            } else {
                                None
                            },
                            stroke_wpu: line_width,
                        });
                    }
                }
            }
            0x0B | 0x14 => {
                // WPG 1.0 Bitmap Type 1 (0x0B) / Type 2 (0x14).
                if let Some(prim) =
                    decode_wpg1_bitmap(rt, rec, &pal, height_wpu, &mut raster_budget)
                {
                    primitives.push(prim);
                }
            }
            0x0E => {
                // Color Map: start_idx (u16), num_entries (u16), RGB triples.
                if rec.len() >= 4 {
                    let start = read_u16_le(rec, 0).unwrap_or(0) as usize;
                    let count = read_u16_le(rec, 2).unwrap_or(0) as usize;
                    for i in 0..count {
                        let o = 4 + i * 3;
                        if o + 3 > rec.len() || start + i >= 256 {
                            break;
                        }
                        pal[start + i] = [rec[o], rec[o + 1], rec[o + 2]];
                    }
                }
            }
            0x0F => {
                // Start WPG: version(1), flags(1), width(u16), height(u16).
                if rec.len() >= 6 {
                    width_wpu = read_u16_le(rec, 2).unwrap_or(3600).max(1) as i32;
                    height_wpu = read_u16_le(rec, 4).unwrap_or(2400).max(1) as i32;
                }
            }
            0x12 => {
                // Polycurve: equiv_count(u32), num_pts(u16), pairs of (i16,i16).
                if rec.len() >= 14 {
                    let n = read_u16_le(rec, 4).unwrap_or(0) as usize;
                    let mut pts = Vec::with_capacity(n.min(rec.len() / 4));
                    for i in 0..n {
                        let o = 6 + i * 4;
                        if o + 4 > rec.len() {
                            break;
                        }
                        pts.push([
                            read_i16_le(rec, o).unwrap_or(0) as i32,
                            height_wpu - read_i16_le(rec, o + 2).unwrap_or(0) as i32,
                        ]);
                    }
                    if pts.len() >= 4 {
                        let start = pts[0];
                        let mut segs = Vec::new();
                        let mut k = 1;
                        while k + 2 < pts.len() {
                            segs.push([
                                pts[k][0],
                                pts[k][1],
                                pts[k + 1][0],
                                pts[k + 1][1],
                                pts[k + 2][0],
                                pts[k + 2][1],
                            ]);
                            k += 3;
                        }
                        if !segs.is_empty() {
                            primitives.push(VectorPrimitive::PolyCurve {
                                start,
                                segments: segs,
                                closed: false,
                                fill_rgb: None,
                                stroke_rgb: if line_style != 0 {
                                    Some(pal[line_color as usize])
                                } else {
                                    None
                                },
                                stroke_wpu: line_width,
                            });
                        }
                    }
                }
            }
            0x15 => {
                // Output / Text line (clean-room subset: x, y, len, utf8/latin1 text).
                if rec.len() >= 6 {
                    let x = read_i16_le(rec, 0).unwrap_or(0) as i32;
                    let y = height_wpu - read_i16_le(rec, 2).unwrap_or(0) as i32;
                    let slen = read_u16_le(rec, 4).unwrap_or(0) as usize;
                    if 6 + slen <= rec.len() {
                        let txt = String::from_utf8_lossy(&rec[6..6 + slen]).into_owned();
                        primitives.push(VectorPrimitive::Text {
                            x,
                            y,
                            text: txt,
                            size_50pt: 500,
                            rgb: pal[line_color as usize],
                            bold: false,
                        });
                    }
                }
            }
            0x11 => {
                // Comment record (optional WEV1 metadata).
                if rec.starts_with(WPG_META_MAGIC) {
                    if let Ok(s) = std::str::from_utf8(&rec[4..]) {
                        meta_json = Some(s.to_string());
                    }
                }
            }
            0x10 => break, // End WPG
            _ => {}
        }
    }

    Ok(VectorGraphic {
        width_wpu: width_wpu.max(120),
        height_wpu: height_wpu.max(120),
        bg_rgb: None,
        primitives,
        meta_json,
    }
    .clamp_geometry())
}

fn decode_wpg1_bitmap(
    rt: u8,
    rec: &[u8],
    pal: &[[u8; 3]; 256],
    canvas_h: i32,
    raster_budget: &mut usize,
) -> Option<VectorPrimitive> {
    let hdr_off = if rt == 0x14 {
        if rec.len() < 20 {
            return None;
        }
        10usize
    } else {
        0usize
    };
    if rec.len() < hdr_off + 10 {
        return None;
    }
    let w = read_u16_le(rec, hdr_off)? as u32;
    let h = read_u16_le(rec, hdr_off + 2)? as u32;
    let bpp = read_u16_le(rec, hdr_off + 4)? as u32;
    if w == 0 || h == 0 || w > MAX_GRAPHIC_DIM || h > MAX_GRAPHIC_DIM || bpp == 0 || bpp > 8 {
        return None;
    }
    let rgba_len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    *raster_budget = raster_budget.checked_sub(rgba_len)?;
    let (bx, by, bw, bh) = if rt == 0x14 {
        let llx = read_i16_le(rec, 2).unwrap_or(0) as i32;
        let lly = read_i16_le(rec, 4).unwrap_or(0) as i32;
        let urx = read_i16_le(rec, 6).unwrap_or(w as i16) as i32;
        let ury = read_i16_le(rec, 8).unwrap_or(h as i16) as i32;
        (llx, canvas_h - ury, (urx - llx).max(1), (ury - lly).max(1))
    } else {
        (0, 0, w as i32 * 8, h as i32 * 8)
    };
    let row_bytes = ((w as usize * bpp as usize) + 7) / 8;
    let total_raw = row_bytes.checked_mul(h as usize)?;
    let rle = &rec[hdr_off + 10..];
    let raw = decode_wpg_rle(rle, total_raw, row_bytes);
    let mut rgba = vec![255u8; rgba_len];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let idx = match bpp {
                1 => ((raw[y * row_bytes + (x / 8)] >> (7 - (x % 8))) & 1) as usize,
                4 => {
                    let b = raw[y * row_bytes + (x / 2)];
                    if x % 2 == 0 {
                        (b >> 4) as usize
                    } else {
                        (b & 0x0F) as usize
                    }
                }
                8 => raw[y * row_bytes + x] as usize,
                _ => 0,
            };
            let rgb = pal[idx & 0xFF];
            let o = (y * w as usize + x) * 4;
            rgba[o] = rgb[0];
            rgba[o + 1] = rgb[1];
            rgba[o + 2] = rgb[2];
            rgba[o + 3] = 255;
        }
    }
    let raster = DecodedRaster::try_new(w, h, rgba).ok()?;
    Some(VectorPrimitive::Raster {
        x: bx,
        y: by,
        w: bw,
        h: bh,
        raster,
    })
}

fn decode_wpg_rle(src: &[u8], total_len: usize, row_bytes: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(total_len.min(MAX_RASTER_BYTES));
    let mut p = 0usize;
    let mut prev_row_start = 0usize;
    while p < src.len() && out.len() < total_len {
        let b = src[p];
        p += 1;
        if b == 0 {
            if p >= src.len() {
                break;
            }
            let cnt = src[p] as usize;
            p += 1;
            if cnt == 0 {
                // Repeat previous scanline (up to row_bytes).
                if p >= src.len() {
                    break;
                }
                let lines = src[p] as usize;
                p += 1;
                let row_len = row_bytes.min(out.len().saturating_sub(prev_row_start));
                for _ in 0..lines {
                    if out.len() >= total_len || row_len == 0 {
                        break;
                    }
                    let copy_start = out.len().saturating_sub(row_bytes);
                    for k in 0..row_len {
                        if out.len() >= total_len {
                            break;
                        }
                        let v = out[copy_start + k];
                        out.push(v);
                    }
                }
            } else if p < src.len() {
                let val = src[p];
                p += 1;
                for _ in 0..cnt {
                    if out.len() >= total_len {
                        break;
                    }
                    out.push(val);
                }
            }
        } else if (b & 0x80) != 0 {
            let cnt = (b & 0x7F) as usize;
            if cnt == 0 {
                if p >= src.len() {
                    break;
                }
                let lit = src[p] as usize;
                p += 1;
                for _ in 0..lit {
                    if out.len() >= total_len {
                        break;
                    }
                    out.push(0xFF);
                }
            } else if p < src.len() {
                let val = src[p];
                p += 1;
                for _ in 0..cnt {
                    if out.len() >= total_len {
                        break;
                    }
                    out.push(val);
                }
            }
        } else {
            let lit = b as usize;
            for _ in 0..lit {
                if p >= src.len() || out.len() >= total_len {
                    break;
                }
                out.push(src[p]);
                p += 1;
            }
        }
        if row_bytes > 0 && out.len() >= row_bytes {
            prev_row_start = (out.len() / row_bytes - 1) * row_bytes;
        }
    }
    out.resize(total_len, 0);
    out
}

/// Encode a `VectorGraphic` as WPG 1.0 bytes (`\xFFWPC`, `file_type=22`, `major=1`).
pub fn encode_wpg1(vg: &VectorGraphic) -> Vec<u8> {
    let pal = default_wpg_palette();
    let w = vg.width_wpu.clamp(120, i16::MAX as i32) as u16;
    let h = vg.height_wpu.clamp(120, i16::MAX as i32) as i32;

    let mut body = Vec::new();
    let push_rec = |buf: &mut Vec<u8>, rt: u8, payload: &[u8]| {
        buf.push(rt);
        push_wpg_var_u32(buf, payload.len() as u32);
        buf.extend_from_slice(payload);
    };

    // StartWPG (0x0F).
    let mut start = vec![1u8, 0u8];
    start.extend_from_slice(&w.to_le_bytes());
    start.extend_from_slice(&(h as u16).to_le_bytes());
    push_rec(&mut body, 0x0F, &start);

    if let Some(meta) = &vg.meta_json {
        let mut c = Vec::with_capacity(4 + meta.len());
        c.extend_from_slice(WPG_META_MAGIC);
        c.extend_from_slice(meta.as_bytes());
        push_rec(&mut body, 0x11, &c);
    }

    let set_line = |buf: &mut Vec<u8>, stroke: Option<[u8; 3]>, sw: i32, dashed: bool| {
        let (st, col) = match stroke {
            Some(rgb) => (if dashed { 2u8 } else { 1u8 }, nearest_palette_idx(&pal, rgb)),
            None => (0u8, 0u8),
        };
        let mut p = vec![st, col];
        p.extend_from_slice(&(sw.clamp(1, u16::MAX as i32) as u16).to_le_bytes());
        push_rec(buf, 0x02, &p);
    };
    let set_fill = |buf: &mut Vec<u8>, fill: Option<[u8; 3]>| {
        let (st, col) = match fill {
            Some(rgb) => (1u8, nearest_palette_idx(&pal, rgb)),
            None => (0u8, 0u8),
        };
        push_rec(buf, 0x01, &[st, col]);
    };

    for prim in &vg.primitives {
        match prim {
            VectorPrimitive::Line {
                x0,
                y0,
                x1,
                y1,
                stroke_rgb,
                stroke_wpu,
                dashed,
            } => {
                set_line(&mut body, Some(*stroke_rgb), *stroke_wpu, *dashed);
                let mut p = Vec::with_capacity(8);
                p.extend_from_slice(&((*x0).clamp(i16::MIN as i32, i16::MAX as i32) as i16).to_le_bytes());
                p.extend_from_slice(&((h - *y0).clamp(i16::MIN as i32, i16::MAX as i32) as i16).to_le_bytes());
                p.extend_from_slice(&((*x1).clamp(i16::MIN as i32, i16::MAX as i32) as i16).to_le_bytes());
                p.extend_from_slice(&((h - *y1).clamp(i16::MIN as i32, i16::MAX as i32) as i16).to_le_bytes());
                push_rec(&mut body, 0x04, &p);
            }
            VectorPrimitive::Rect {
                x,
                y,
                w: rw,
                h: rh,
                radius_wpu,
                fill_rgb,
                stroke_rgb,
                stroke_wpu,
            } => {
                set_fill(&mut body, *fill_rgb);
                set_line(&mut body, *stroke_rgb, *stroke_wpu, false);
                if *radius_wpu > 0 {
                    let pts = rounded_rect_polygon_points(*x, *y, *rw, *rh, *radius_wpu);
                    let mut p = Vec::with_capacity(2 + pts.len() * 4);
                    p.extend_from_slice(&(pts.len() as u16).to_le_bytes());
                    for [px, py] in pts {
                        p.extend_from_slice(&(px as i16).to_le_bytes());
                        p.extend_from_slice(&((h - py) as i16).to_le_bytes());
                    }
                    push_rec(&mut body, 0x07, &p);
                } else {
                    let mut p = Vec::with_capacity(8);
                    p.extend_from_slice(&(*x as i16).to_le_bytes());
                    p.extend_from_slice(&((h - (*y + *rh)) as i16).to_le_bytes());
                    p.extend_from_slice(&(*rw as i16).to_le_bytes());
                    p.extend_from_slice(&(*rh as i16).to_le_bytes());
                    push_rec(&mut body, 0x06, &p);
                }
            }
            VectorPrimitive::Ellipse {
                cx,
                cy,
                rx,
                ry,
                fill_rgb,
                stroke_rgb,
                stroke_wpu,
            } => {
                set_fill(&mut body, *fill_rgb);
                set_line(&mut body, *stroke_rgb, *stroke_wpu, false);
                let mut p = Vec::with_capacity(16);
                p.extend_from_slice(&(*cx as i16).to_le_bytes());
                p.extend_from_slice(&((h - *cy) as i16).to_le_bytes());
                p.extend_from_slice(&(*rx as i16).to_le_bytes());
                p.extend_from_slice(&(*ry as i16).to_le_bytes());
                p.extend_from_slice(&0i16.to_le_bytes());
                p.extend_from_slice(&0i16.to_le_bytes());
                p.extend_from_slice(&360i16.to_le_bytes());
                p.extend_from_slice(&0u16.to_le_bytes());
                push_rec(&mut body, 0x08, &p);
            }
            VectorPrimitive::Polygon {
                points,
                closed,
                fill_rgb,
                stroke_rgb,
                stroke_wpu,
            } => {
                set_fill(&mut body, *fill_rgb);
                set_line(&mut body, *stroke_rgb, *stroke_wpu, false);
                let mut p = Vec::with_capacity(2 + points.len() * 4);
                p.extend_from_slice(&(points.len().min(u16::MAX as usize) as u16).to_le_bytes());
                for [px, py] in points {
                    p.extend_from_slice(&(*px as i16).to_le_bytes());
                    p.extend_from_slice(&((h - *py) as i16).to_le_bytes());
                }
                push_rec(&mut body, if *closed { 0x07 } else { 0x05 }, &p);
            }
            VectorPrimitive::Arc {
                cx,
                cy,
                rx,
                ry,
                start_deg10,
                end_deg10,
                fill_rgb,
                stroke_rgb,
                stroke_wpu,
                ..
            } => {
                set_fill(&mut body, *fill_rgb);
                set_line(&mut body, *stroke_rgb, *stroke_wpu, false);
                let mut p = Vec::with_capacity(16);
                p.extend_from_slice(&(*cx as i16).to_le_bytes());
                p.extend_from_slice(&((h - *cy) as i16).to_le_bytes());
                p.extend_from_slice(&(*rx as i16).to_le_bytes());
                p.extend_from_slice(&(*ry as i16).to_le_bytes());
                p.extend_from_slice(&0i16.to_le_bytes());
                p.extend_from_slice(&((*start_deg10 / 10) as i16).to_le_bytes());
                p.extend_from_slice(&((*end_deg10 / 10) as i16).to_le_bytes());
                p.extend_from_slice(&0u16.to_le_bytes());
                push_rec(&mut body, 0x08, &p);
            }
            VectorPrimitive::PolyCurve {
                start,
                segments,
                stroke_rgb,
                stroke_wpu,
                ..
            } => {
                set_line(&mut body, *stroke_rgb, *stroke_wpu, false);
                let n = (1 + segments.len() * 3).min(u16::MAX as usize);
                let mut p = Vec::with_capacity(6 + n * 4);
                p.extend_from_slice(&(n as u32).to_le_bytes());
                p.extend_from_slice(&(n as u16).to_le_bytes());
                p.extend_from_slice(&(start[0] as i16).to_le_bytes());
                p.extend_from_slice(&((h - start[1]) as i16).to_le_bytes());
                for s in segments {
                    for pair in [(s[0], s[1]), (s[2], s[3]), (s[4], s[5])] {
                        p.extend_from_slice(&(pair.0 as i16).to_le_bytes());
                        p.extend_from_slice(&((h - pair.1) as i16).to_le_bytes());
                    }
                }
                push_rec(&mut body, 0x12, &p);
            }
            VectorPrimitive::Text {
                x, y, text, rgb, ..
            } => {
                set_line(&mut body, Some(*rgb), 12, false);
                let tb = text.as_bytes();
                let len = tb.len().min(u16::MAX as usize);
                let mut p = Vec::with_capacity(6 + len);
                p.extend_from_slice(&(*x as i16).to_le_bytes());
                p.extend_from_slice(&((h - *y) as i16).to_le_bytes());
                p.extend_from_slice(&(len as u16).to_le_bytes());
                p.extend_from_slice(&tb[..len]);
                push_rec(&mut body, 0x15, &p);
            }
            VectorPrimitive::Raster { .. } => {}
        }
    }

    push_rec(&mut body, 0x10, &[]); // EndWPG

    let mut out = Vec::with_capacity(16 + body.len());
    out.extend_from_slice(b"\xFFWPC");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.push(1); // product type
    out.push(22); // file type = WPG
    out.push(1); // major = 1
    out.push(0); // minor = 0
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&body);
    out
}

// ============================================================================
// WPG 2.0 Decoder & Encoder
// ============================================================================

/// Decode a WPG 2.0 byte stream (including real WP 6–8 `0x6F` packets and `WEV1` metadata).
pub fn decode_wpg2(bytes: &[u8]) -> Result<VectorGraphic, GraphicsError> {
    if bytes.len() < 16 || &bytes[0..4] != b"\xFFWPC" || bytes[9] != 22 || bytes[10] != 2 {
        return Err(GraphicsError::Malformed("WPG 2.0 header"));
    }
    let doc_ptr = read_u32_le(bytes, 4).ok_or(GraphicsError::Malformed("WPG 2.0 doc_ptr"))? as usize;
    if doc_ptr >= bytes.len() {
        return Err(GraphicsError::Malformed("WPG 2.0 doc_ptr bounds"));
    }

    let mut pos = doc_ptr;
    let mut pal = default_wpg_palette();
    let mut width_wpu = 3600i32;
    let mut height_wpu = 2400i32;
    let mut bg_rgb = None;
    let mut pen_rgb = [0u8, 0u8, 0u8];
    let mut pen_width_wpu = 12i32;
    let mut pen_enabled = true;
    let mut pen_dashed = false;
    let mut brush_rgb = [255u8, 255u8, 255u8];
    let mut brush_enabled = false;
    let mut text_rgb = [0u8, 0u8, 0u8];
    let mut text_size_50pt = 500u32;
    let mut text_bold = false;
    let mut meta_json = None;
    let mut primitives = Vec::new();
    let mut is_double_precision = false;
    let mut units_per_inch = 1200i64;
    let mut bbox_origin_x = 0i64;
    let mut bbox_origin_y = 0i64;
    let mut bbox_max_y = 2400i64;

    let scale_x = |raw: i32, upi: i64, ox: i64| -> i32 {
        let v = raw as i64 - ox;
        round_div_i64(v * 1200, upi.max(1)).clamp(-100_000, 100_000) as i32
    };
    let scale_y = |raw: i32, upi: i64, max_y: i64| -> i32 {
        let v = max_y - raw as i64;
        round_div_i64(v * 1200, upi.max(1)).clamp(-100_000, 100_000) as i32
    };

    while pos + 2 < bytes.len() {
        let ext = bytes[pos];
        let rt = bytes[pos + 1];
        pos += 2;
        if ext != 0 {
            let Some(ext_len) = read_wpg2_var_u32(bytes, &mut pos) else {
                break;
            };
            let _ = ext_len;
        }
        let Some(rlen) = read_wpg2_var_u32(bytes, &mut pos) else {
            break;
        };
        let Some(end) = pos.checked_add(rlen as usize) else {
            break;
        };
        if end > bytes.len() {
            break;
        }
        let rec = &bytes[pos..end];
        pos = end;

        match rt {
            0x01 => {
                // StartWPG 2.0 (handles both standard WP 6-8 0x01 and wordexact canonical encoding).
                if rec.len() >= 10 {
                    let flags = rec[0];
                    is_double_precision = (flags & 0x04) != 0;
                    // Standard WPG2: rec[0..2] flags/ver, rec[2..4] horiz units, rec[4..6] vert units,
                    // rec[6] precision, rec[7..15] bbox (i16x4 or i32x4).
                    let h_units = read_u16_le(rec, 2).unwrap_or(1200) as i64;
                    let v_units = read_u16_le(rec, 4).unwrap_or(1200) as i64;
                    if h_units >= 72 && v_units >= 72 {
                        units_per_inch = h_units;
                    }
                    let prec = rec[6];
                    if prec == 1 && rec.len() >= 23 {
                        let x0 = read_i32_le(rec, 7).unwrap_or(0) as i64;
                        let y0 = read_i32_le(rec, 11).unwrap_or(0) as i64;
                        let x1 = read_i32_le(rec, 15).unwrap_or(3600) as i64;
                        let y1 = read_i32_le(rec, 19).unwrap_or(2400) as i64;
                        is_double_precision = true;
                        bbox_origin_x = x0.min(x1);
                        bbox_origin_y = y0.min(y1);
                        bbox_max_y = y0.max(y1);
                        let bw = (x1 - x0).abs().max(1);
                        let bh = (y1 - y0).abs().max(1);
                        width_wpu = round_div_i64(bw * 1200, units_per_inch.max(1)).clamp(120, 24000) as i32;
                        height_wpu = round_div_i64(bh * 1200, units_per_inch.max(1)).clamp(120, 24000) as i32;
                    } else if rec.len() >= 15 {
                        let x0 = read_i16_le(rec, 7).unwrap_or(0) as i64;
                        let y0 = read_i16_le(rec, 9).unwrap_or(0) as i64;
                        let x1 = read_i16_le(rec, 11).unwrap_or(3600) as i64;
                        let y1 = read_i16_le(rec, 13).unwrap_or(2400) as i64;
                        bbox_origin_x = x0.min(x1);
                        bbox_origin_y = y0.min(y1);
                        bbox_max_y = y0.max(y1);
                        let bw = (x1 - x0).abs().max(1);
                        let bh = (y1 - y0).abs().max(1);
                        width_wpu = round_div_i64(bw * 1200, units_per_inch.max(1)).clamp(120, 24000) as i32;
                        height_wpu = round_div_i64(bh * 1200, units_per_inch.max(1)).clamp(120, 24000) as i32;
                    }
                    let _ = bbox_origin_y;
                }
            }
            0x02 => break, // EndWPG
            0x0C => {
                // Pen Style: style id (0 = none, 1 = solid, >=2 dashed).
                if let Some(&s) = rec.first() {
                    pen_enabled = s != 0;
                    pen_dashed = s >= 2;
                }
            }
            0x0E => {
                // Pen Fore Color: RGB (if tag==0x01 or 3 bytes) or palette idx.
                if rec.len() >= 4 && rec[0] == 0xFF {
                    pen_rgb = [rec[1], rec[2], rec[3]];
                } else if rec.len() >= 3 {
                    pen_rgb = [rec[0], rec[1], rec[2]];
                } else if let Some(&idx) = rec.first() {
                    pen_rgb = pal[idx as usize];
                }
            }
            0x0F => {
                // Pen Size: width (u16/u32 WPU).
                if rec.len() >= 4 && is_double_precision {
                    pen_width_wpu = read_u32_le(rec, 0).unwrap_or(12).clamp(0, 1200) as i32;
                    pen_enabled = pen_width_wpu > 0;
                } else if rec.len() >= 2 {
                    pen_width_wpu = read_u16_le(rec, 0).unwrap_or(12).clamp(0, 1200) as i32;
                    pen_enabled = pen_width_wpu > 0;
                }
            }
            0x10 => {
                // Brush Style: 0 = hollow/none, 1 = solid.
                if let Some(&s) = rec.first() {
                    brush_enabled = s != 0;
                }
            }
            0x12 => {
                // Brush Fore Color.
                if rec.len() >= 4 && rec[0] == 0xFF {
                    brush_rgb = [rec[1], rec[2], rec[3]];
                } else if rec.len() >= 3 {
                    brush_rgb = [rec[0], rec[1], rec[2]];
                } else if let Some(&idx) = rec.first() {
                    brush_rgb = pal[idx as usize];
                }
            }
            0x13 => {
                // Background color (canonical encoder).
                if rec.len() >= 4 && rec[0] == 0xFF {
                    bg_rgb = Some([rec[1], rec[2], rec[3]]);
                }
            }
            0x14 => {
                // Color palette override.
                if rec.len() >= 4 {
                    let start = read_u16_le(rec, 0).unwrap_or(0) as usize;
                    let count = read_u16_le(rec, 2).unwrap_or(0) as usize;
                    for i in 0..count {
                        let o = 4 + i * 3;
                        if o + 3 > rec.len() || start + i >= 256 {
                            break;
                        }
                        pal[start + i] = [rec[o], rec[o + 1], rec[o + 2]];
                    }
                }
            }
            0x15 | 0x16 => {
                // Polyline (0x15) / Polygon (0x16).
                if let Some((flags, pts)) = read_wpg2_points(rec, is_double_precision) {
                    let closed = rt == 0x16 || (flags & 0x01) != 0;
                    let mapped: Vec<[i32; 2]> = pts
                        .into_iter()
                        .map(|[x, y]| {
                            [
                                scale_x(x, units_per_inch, bbox_origin_x),
                                scale_y(y, units_per_inch, bbox_max_y),
                            ]
                        })
                        .collect();
                    if mapped.len() == 2 && !closed && !brush_enabled {
                        if pen_enabled {
                            primitives.push(VectorPrimitive::Line {
                                x0: mapped[0][0],
                                y0: mapped[0][1],
                                x1: mapped[1][0],
                                y1: mapped[1][1],
                                stroke_rgb: pen_rgb,
                                stroke_wpu: pen_width_wpu.max(1),
                                dashed: pen_dashed,
                            });
                        }
                    } else if !mapped.is_empty() {
                        primitives.push(VectorPrimitive::Polygon {
                            points: mapped,
                            closed,
                            fill_rgb: if closed && brush_enabled {
                                Some(brush_rgb)
                            } else {
                                None
                            },
                            stroke_rgb: if pen_enabled { Some(pen_rgb) } else { None },
                            stroke_wpu: pen_width_wpu.max(1),
                        });
                    }
                }
            }
            0x17 => {
                // Rectangle: canonical format [0x01, x(i32), y(i32), w(i32), h(i32), r(i32)]
                // or standard WPG2 [flags(u8), x1, y1, x2, y2, rx, ry].
                if rec.len() >= 21 && rec[0] == 0x57 {
                    let x = read_i32_le(rec, 1).unwrap_or(0);
                    let y = read_i32_le(rec, 5).unwrap_or(0);
                    let w = read_i32_le(rec, 9).unwrap_or(0).max(0);
                    let h = read_i32_le(rec, 13).unwrap_or(0).max(0);
                    let r = read_i32_le(rec, 17).unwrap_or(0).max(0);
                    primitives.push(VectorPrimitive::Rect {
                        x,
                        y,
                        w,
                        h,
                        radius_wpu: r,
                        fill_rgb: if brush_enabled { Some(brush_rgb) } else { None },
                        stroke_rgb: if pen_enabled { Some(pen_rgb) } else { None },
                        stroke_wpu: pen_width_wpu.max(1),
                    });
                } else if rec.len() >= 9 {
                    let x1 = scale_x(read_i16_le(rec, 1).unwrap_or(0) as i32, units_per_inch, bbox_origin_x);
                    let y1 = scale_y(read_i16_le(rec, 3).unwrap_or(0) as i32, units_per_inch, bbox_max_y);
                    let x2 = scale_x(read_i16_le(rec, 5).unwrap_or(0) as i32, units_per_inch, bbox_origin_x);
                    let y2 = scale_y(read_i16_le(rec, 7).unwrap_or(0) as i32, units_per_inch, bbox_max_y);
                    let rx = if rec.len() >= 11 {
                        read_i16_le(rec, 9).unwrap_or(0).unsigned_abs() as i32
                    } else {
                        0
                    };
                    primitives.push(VectorPrimitive::Rect {
                        x: x1.min(x2),
                        y: y1.min(y2),
                        w: (x2 - x1).abs(),
                        h: (y2 - y1).abs(),
                        radius_wpu: rx,
                        fill_rgb: if brush_enabled { Some(brush_rgb) } else { None },
                        stroke_rgb: if pen_enabled { Some(pen_rgb) } else { None },
                        stroke_wpu: pen_width_wpu.max(1),
                    });
                }
            }
            0x18 => {
                // Arc / Ellipse: canonical [0x57, cx, cy, rx, ry, start_deg10, end_deg10, pie_u8].
                if rec.len() >= 26 && rec[0] == 0x57 {
                    let cx = read_i32_le(rec, 1).unwrap_or(0);
                    let cy = read_i32_le(rec, 5).unwrap_or(0);
                    let rx = read_i32_le(rec, 9).unwrap_or(0).saturating_abs();
                    let ry = read_i32_le(rec, 13).unwrap_or(0).saturating_abs();
                    let start = read_i32_le(rec, 17).unwrap_or(0);
                    let end = read_i32_le(rec, 21).unwrap_or(3600);
                    let pie = rec[25] != 0;
                    if start == 0 && end == 3600 {
                        primitives.push(VectorPrimitive::Ellipse {
                            cx,
                            cy,
                            rx,
                            ry,
                            fill_rgb: if brush_enabled { Some(brush_rgb) } else { None },
                            stroke_rgb: if pen_enabled { Some(pen_rgb) } else { None },
                            stroke_wpu: pen_width_wpu.max(1),
                        });
                    } else {
                        primitives.push(VectorPrimitive::Arc {
                            cx,
                            cy,
                            rx,
                            ry,
                            start_deg10: start,
                            end_deg10: end,
                            pie,
                            fill_rgb: if brush_enabled { Some(brush_rgb) } else { None },
                            stroke_rgb: if pen_enabled { Some(pen_rgb) } else { None },
                            stroke_wpu: pen_width_wpu.max(1),
                        });
                    }
                }
            }
            0x19 => {
                // Polycurve: canonical [0x57, closed_u8, start_x, start_y, seg_count_u16, segs...].
                if rec.len() >= 12 && rec[0] == 0x57 {
                    let closed = rec[1] != 0;
                    let sx = read_i32_le(rec, 2).unwrap_or(0);
                    let sy = read_i32_le(rec, 6).unwrap_or(0);
                    let cnt = read_u16_le(rec, 10).unwrap_or(0) as usize;
                    let mut segs = Vec::with_capacity(cnt.min(rec.len() / 24));
                    for i in 0..cnt {
                        let o = 12 + i * 24;
                        if o + 24 > rec.len() {
                            break;
                        }
                        segs.push([
                            read_i32_le(rec, o).unwrap_or(0),
                            read_i32_le(rec, o + 4).unwrap_or(0),
                            read_i32_le(rec, o + 8).unwrap_or(0),
                            read_i32_le(rec, o + 12).unwrap_or(0),
                            read_i32_le(rec, o + 16).unwrap_or(0),
                            read_i32_le(rec, o + 20).unwrap_or(0),
                        ]);
                    }
                    if !segs.is_empty() {
                        primitives.push(VectorPrimitive::PolyCurve {
                            start: [sx, sy],
                            segments: segs,
                            closed,
                            fill_rgb: if closed && brush_enabled {
                                Some(brush_rgb)
                            } else {
                                None
                            },
                            stroke_rgb: if pen_enabled { Some(pen_rgb) } else { None },
                            stroke_wpu: pen_width_wpu.max(1),
                        });
                    }
                }
            }
            0x1A => {
                // Canonical embedded RGBA/RGB bitmap (`0x57`, x, y, w_wpu, h_wpu, pw, ph, raw_rgba).
                if rec.len() >= 25 && rec[0] == 0x57 {
                    let bx = read_i32_le(rec, 1).unwrap_or(0);
                    let by = read_i32_le(rec, 5).unwrap_or(0);
                    let bw = read_i32_le(rec, 9).unwrap_or(1).max(1);
                    let bh = read_i32_le(rec, 13).unwrap_or(1).max(1);
                    let pw = read_u32_le(rec, 17).unwrap_or(0);
                    let ph = read_u32_le(rec, 21).unwrap_or(0);
                    if let Ok(raster) = DecodedRaster::try_new(pw, ph, rec[25..].to_vec()) {
                        primitives.push(VectorPrimitive::Raster {
                            x: bx,
                            y: by,
                            w: bw,
                            h: bh,
                            raster,
                        });
                    }
                }
            }
            0x1C => {
                // Text attribute / style record (canonical `0x57`, size_50pt_u32, bold_u8, rgb[3]).
                if rec.len() >= 9 && rec[0] == 0x57 {
                    text_size_50pt = read_u32_le(rec, 1).unwrap_or(500).clamp(100, 7200);
                    text_bold = rec[5] != 0;
                    text_rgb = [rec[6], rec[7], rec[8]];
                }
            }
            0x1D => {
                // Text string: canonical `0x57`, x_i32, y_i32, len_u16, utf8.
                if rec.len() >= 11 && rec[0] == 0x57 {
                    let tx = read_i32_le(rec, 1).unwrap_or(0);
                    let ty = read_i32_le(rec, 5).unwrap_or(0);
                    let slen = read_u16_le(rec, 9).unwrap_or(0) as usize;
                    if 11 + slen <= rec.len() {
                        let txt = String::from_utf8_lossy(&rec[11..11 + slen]).into_owned();
                        primitives.push(VectorPrimitive::Text {
                            x: tx,
                            y: ty,
                            text: txt,
                            size_50pt: text_size_50pt,
                            rgb: text_rgb,
                            bold: text_bold,
                        });
                    }
                }
            }
            0x03 | 0x20 => {
                // Comment record carrying optional `WEV1` metadata JSON.
                if rec.starts_with(WPG_META_MAGIC) {
                    if let Ok(s) = std::str::from_utf8(&rec[4..]) {
                        meta_json = Some(s.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    Ok(VectorGraphic {
        width_wpu: width_wpu.max(120),
        height_wpu: height_wpu.max(120),
        bg_rgb,
        primitives,
        meta_json,
    }
    .clamp_geometry())
}

fn read_wpg2_points(rec: &[u8], double_prec: bool) -> Option<(u8, Vec<[i32; 2]>)> {
    if rec.len() < 3 {
        return None;
    }
    let flags = rec[0];
    let count = read_u16_le(rec, 1)? as usize;
    let mut off = 3usize;
    let mut pts = Vec::with_capacity(count.min(rec.len() / 4));
    if double_prec {
        for _ in 0..count {
            if off + 8 > rec.len() {
                break;
            }
            pts.push([read_i32_le(rec, off)?, read_i32_le(rec, off + 4)?]);
            off += 8;
        }
    } else {
        for _ in 0..count {
            if off + 4 > rec.len() {
                break;
            }
            pts.push([
                read_i16_le(rec, off)? as i32,
                read_i16_le(rec, off + 2)? as i32,
            ]);
            off += 4;
        }
    }
    Some((flags, pts))
}

/// Encode a `VectorGraphic` as a WPG 2.0 byte stream (`\xFFWPC`, `file_type=22`, `major=2`).
pub fn encode_wpg2(vg: &VectorGraphic) -> Vec<u8> {
    let w = vg.width_wpu.max(120);
    let h = vg.height_wpu.max(120);
    let mut body = Vec::new();
    let push_rec = |buf: &mut Vec<u8>, rt: u8, payload: &[u8]| {
        buf.push(0x00); // extension flag
        buf.push(rt);
        push_wpg2_var_u32(buf, payload.len() as u32);
        buf.extend_from_slice(payload);
    };

    // StartWPG 2.0 (double precision i32 coords, 1200 units/inch).
    let mut start = vec![0x04u8, 0x00u8];
    start.extend_from_slice(&1200u16.to_le_bytes());
    start.extend_from_slice(&1200u16.to_le_bytes());
    start.push(1u8); // precision = i32
    start.extend_from_slice(&0i32.to_le_bytes());
    start.extend_from_slice(&0i32.to_le_bytes());
    start.extend_from_slice(&w.to_le_bytes());
    start.extend_from_slice(&h.to_le_bytes());
    push_rec(&mut body, 0x01, &start);

    if let Some(bg) = vg.bg_rgb {
        push_rec(&mut body, 0x13, &[0xFF, bg[0], bg[1], bg[2]]);
    }

    if let Some(meta) = &vg.meta_json {
        let mut c = Vec::with_capacity(4 + meta.len());
        c.extend_from_slice(WPG_META_MAGIC);
        c.extend_from_slice(meta.as_bytes());
        push_rec(&mut body, 0x20, &c);
    }

    let set_pen = |buf: &mut Vec<u8>, stroke: Option<[u8; 3]>, sw: i32, dashed: bool| {
        match stroke {
            Some(rgb) => {
                push_rec(buf, 0x0C, &[if dashed { 2 } else { 1 }]);
                push_rec(buf, 0x0E, &[0xFF, rgb[0], rgb[1], rgb[2]]);
                push_rec(buf, 0x0F, &(sw.max(1) as u32).to_le_bytes());
            }
            None => {
                push_rec(buf, 0x0C, &[0]);
                push_rec(buf, 0x0F, &0u32.to_le_bytes());
            }
        }
    };
    let set_brush = |buf: &mut Vec<u8>, fill: Option<[u8; 3]>| {
        match fill {
            Some(rgb) => {
                push_rec(buf, 0x10, &[1]);
                push_rec(buf, 0x12, &[0xFF, rgb[0], rgb[1], rgb[2]]);
            }
            None => {
                push_rec(buf, 0x10, &[0]);
            }
        }
    };

    for prim in &vg.primitives {
        match prim {
            VectorPrimitive::Line {
                x0,
                y0,
                x1,
                y1,
                stroke_rgb,
                stroke_wpu,
                dashed,
            } => {
                set_brush(&mut body, None);
                set_pen(&mut body, Some(*stroke_rgb), *stroke_wpu, *dashed);
                let mut p = Vec::with_capacity(19);
                p.push(0);
                p.extend_from_slice(&2u16.to_le_bytes());
                p.extend_from_slice(&x0.to_le_bytes());
                p.extend_from_slice(&(h - y0).to_le_bytes());
                p.extend_from_slice(&x1.to_le_bytes());
                p.extend_from_slice(&(h - y1).to_le_bytes());
                push_rec(&mut body, 0x15, &p);
            }
            VectorPrimitive::Rect {
                x,
                y,
                w: rw,
                h: rh,
                radius_wpu,
                fill_rgb,
                stroke_rgb,
                stroke_wpu,
            } => {
                set_brush(&mut body, *fill_rgb);
                set_pen(&mut body, *stroke_rgb, *stroke_wpu, false);
                let mut p = Vec::with_capacity(21);
                p.push(0x57);
                p.extend_from_slice(&x.to_le_bytes());
                p.extend_from_slice(&y.to_le_bytes());
                p.extend_from_slice(&rw.to_le_bytes());
                p.extend_from_slice(&rh.to_le_bytes());
                p.extend_from_slice(&radius_wpu.to_le_bytes());
                push_rec(&mut body, 0x17, &p);
            }
            VectorPrimitive::Ellipse {
                cx,
                cy,
                rx,
                ry,
                fill_rgb,
                stroke_rgb,
                stroke_wpu,
            } => {
                set_brush(&mut body, *fill_rgb);
                set_pen(&mut body, *stroke_rgb, *stroke_wpu, false);
                let mut p = Vec::with_capacity(26);
                p.push(0x57);
                p.extend_from_slice(&cx.to_le_bytes());
                p.extend_from_slice(&cy.to_le_bytes());
                p.extend_from_slice(&rx.to_le_bytes());
                p.extend_from_slice(&ry.to_le_bytes());
                p.extend_from_slice(&0i32.to_le_bytes());
                p.extend_from_slice(&3600i32.to_le_bytes());
                p.push(0);
                push_rec(&mut body, 0x18, &p);
            }
            VectorPrimitive::Polygon {
                points,
                closed,
                fill_rgb,
                stroke_rgb,
                stroke_wpu,
            } => {
                set_brush(&mut body, *fill_rgb);
                set_pen(&mut body, *stroke_rgb, *stroke_wpu, false);
                let n = points.len().min(u16::MAX as usize);
                let mut p = Vec::with_capacity(3 + n * 8);
                p.push(u8::from(*closed));
                p.extend_from_slice(&(n as u16).to_le_bytes());
                for [px, py] in &points[..n] {
                    p.extend_from_slice(&px.to_le_bytes());
                    p.extend_from_slice(&(h - py).to_le_bytes());
                }
                push_rec(&mut body, if *closed { 0x16 } else { 0x15 }, &p);
            }
            VectorPrimitive::PolyCurve {
                start,
                segments,
                closed,
                fill_rgb,
                stroke_rgb,
                stroke_wpu,
            } => {
                set_brush(&mut body, *fill_rgb);
                set_pen(&mut body, *stroke_rgb, *stroke_wpu, false);
                let n = segments.len().min(u16::MAX as usize);
                let mut p = Vec::with_capacity(12 + n * 24);
                p.push(0x57);
                p.push(u8::from(*closed));
                p.extend_from_slice(&start[0].to_le_bytes());
                p.extend_from_slice(&start[1].to_le_bytes());
                p.extend_from_slice(&(n as u16).to_le_bytes());
                for s in &segments[..n] {
                    for v in s {
                        p.extend_from_slice(&v.to_le_bytes());
                    }
                }
                push_rec(&mut body, 0x19, &p);
            }
            VectorPrimitive::Arc {
                cx,
                cy,
                rx,
                ry,
                start_deg10,
                end_deg10,
                pie,
                fill_rgb,
                stroke_rgb,
                stroke_wpu,
            } => {
                set_brush(&mut body, *fill_rgb);
                set_pen(&mut body, *stroke_rgb, *stroke_wpu, false);
                let mut p = Vec::with_capacity(26);
                p.push(0x57);
                p.extend_from_slice(&cx.to_le_bytes());
                p.extend_from_slice(&cy.to_le_bytes());
                p.extend_from_slice(&rx.to_le_bytes());
                p.extend_from_slice(&ry.to_le_bytes());
                p.extend_from_slice(&start_deg10.to_le_bytes());
                p.extend_from_slice(&end_deg10.to_le_bytes());
                p.push(u8::from(*pie));
                push_rec(&mut body, 0x18, &p);
            }
            VectorPrimitive::Text {
                x,
                y,
                text,
                size_50pt,
                rgb,
                bold,
            } => {
                let mut st = Vec::with_capacity(9);
                st.push(0x57);
                st.extend_from_slice(&size_50pt.to_le_bytes());
                st.push(u8::from(*bold));
                st.extend_from_slice(rgb);
                push_rec(&mut body, 0x1C, &st);
                let tb = text.as_bytes();
                let slen = tb.len().min(u16::MAX as usize);
                let mut p = Vec::with_capacity(11 + slen);
                p.push(0x57);
                p.extend_from_slice(&x.to_le_bytes());
                p.extend_from_slice(&y.to_le_bytes());
                p.extend_from_slice(&(slen as u16).to_le_bytes());
                p.extend_from_slice(&tb[..slen]);
                push_rec(&mut body, 0x1D, &p);
            }
            VectorPrimitive::Raster {
                x,
                y,
                w: rw,
                h: rh,
                raster,
            } => {
                let mut p = Vec::with_capacity(25 + raster.rgba.len());
                p.push(0x57);
                p.extend_from_slice(&x.to_le_bytes());
                p.extend_from_slice(&y.to_le_bytes());
                p.extend_from_slice(&rw.to_le_bytes());
                p.extend_from_slice(&rh.to_le_bytes());
                p.extend_from_slice(&raster.width.to_le_bytes());
                p.extend_from_slice(&raster.height.to_le_bytes());
                p.extend_from_slice(&raster.rgba);
                push_rec(&mut body, 0x1A, &p);
            }
        }
    }

    push_rec(&mut body, 0x02, &[]); // EndWPG

    let mut out = Vec::with_capacity(26 + body.len());
    out.extend_from_slice(b"\xFFWPC");
    out.extend_from_slice(&26u32.to_le_bytes());
    out.push(1);
    out.push(22); // WPG
    out.push(2); // major 2
    out.push(0); // minor 0
    out.extend_from_slice(&[0u8; 2]); // encryption
    out.extend_from_slice(&0u16.to_le_bytes()); // index_area_ptr
    out.extend_from_slice(&3u32.to_le_bytes()); // ext hdr tag
    out.extend_from_slice(&((26 + body.len()) as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 2]);
    out.extend_from_slice(&body);
    out
}

// ============================================================================
// PNG Decoder (via pure-Rust `png`)
// ============================================================================

/// Decode a PNG image to RGBA8.
pub fn decode_png(bytes: &[u8]) -> Result<DecodedRaster, GraphicsError> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| GraphicsError::Png(e.to_string()))?;
    let info = reader.info();
    let w = info.width;
    let h = info.height;
    if w == 0 || h == 0 || w > MAX_GRAPHIC_DIM || h > MAX_GRAPHIC_DIM {
        return Err(GraphicsError::DimensionsTooLarge(w, h));
    }
    let buf_size = reader
        .output_buffer_size()
        .ok_or(GraphicsError::DimensionsTooLarge(w, h))?;
    if buf_size > MAX_RASTER_BYTES {
        return Err(GraphicsError::DimensionsTooLarge(w, h));
    }
    let mut raw = vec![0u8; buf_size];
    let frame = reader
        .next_frame(&mut raw)
        .map_err(|e| GraphicsError::Png(e.to_string()))?;
    raw.truncate(frame.buffer_size());
    let data = raw.as_slice();
    let px_count = (w as usize)
        .checked_mul(h as usize)
        .ok_or(GraphicsError::DimensionsTooLarge(w, h))?;
    let rgba = match frame.color_type {
        png::ColorType::Rgba => raw,
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(px_count * 4);
            for c in data.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(px_count * 4);
            for c in data.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(px_count * 4);
            for &g in data {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => {
            return Err(GraphicsError::UnsupportedFeature(
                "PNG",
                "unexpected indexed output after EXPAND".into(),
            ));
        }
    };
    DecodedRaster::try_new(w, h, rgba)
}

// ============================================================================
// BMP Decoder (1/4/8/24/32-bit, uncompressed + RLE4 + RLE8)
// ============================================================================

/// Decode a Windows BMP image to RGBA8.
pub fn decode_bmp(bytes: &[u8]) -> Result<DecodedRaster, GraphicsError> {
    if bytes.len() < 54 || &bytes[0..2] != b"BM" {
        return Err(GraphicsError::Malformed("BMP header"));
    }
    let pixel_offset = read_u32_le(bytes, 10).ok_or(GraphicsError::Malformed("BMP offset"))? as usize;
    let dib_size = read_u32_le(bytes, 14).ok_or(GraphicsError::Malformed("BMP DIB size"))?;
    if dib_size < 40 || dib_size as usize > bytes.len() - 14 {
        return Err(GraphicsError::Malformed("BMP DIB header"));
    }
    let w_raw = read_i32_le(bytes, 18).ok_or(GraphicsError::Malformed("BMP width"))?;
    let h_raw = read_i32_le(bytes, 22).ok_or(GraphicsError::Malformed("BMP height"))?;
    if w_raw <= 0 || h_raw == 0 {
        return Err(GraphicsError::Malformed("BMP dimensions"));
    }
    let width = w_raw as u32;
    let top_down = h_raw < 0;
    let height = h_raw.unsigned_abs();
    if width > MAX_GRAPHIC_DIM || height > MAX_GRAPHIC_DIM {
        return Err(GraphicsError::DimensionsTooLarge(width, height));
    }
    let bpp = read_u16_le(bytes, 28).ok_or(GraphicsError::Malformed("BMP bpp"))?;
    let comp = read_u32_le(bytes, 30).ok_or(GraphicsError::Malformed("BMP compression"))?;
    let colors_used = read_u32_le(bytes, 46).unwrap_or(0) as usize;

    let pal_off = 14 + dib_size as usize;
    let pal_count = if bpp <= 8 {
        if colors_used > 0 {
            colors_used.min(256)
        } else {
            1usize << bpp
        }
    } else {
        0
    };
    let mut palette = Vec::with_capacity(pal_count);
    for i in 0..pal_count {
        let o = pal_off + i * 4;
        if o + 3 > bytes.len() {
            palette.push([0, 0, 0]);
        } else {
            palette.push([bytes[o + 2], bytes[o + 1], bytes[o]]);
        }
    }

    if pixel_offset > bytes.len() {
        return Err(GraphicsError::Malformed("BMP pixel offset"));
    }
    let src = &bytes[pixel_offset..];
    let mut rgba = vec![255u8; (width as usize) * (height as usize) * 4];

    match comp {
        0 | 3 => {
            // BI_RGB / BI_BITFIELDS (standard RGBA/BGRA masks).
            let stride = ((width as usize * bpp as usize + 31) / 32) * 4;
            for row in 0..height as usize {
                let dst_y = if top_down { row } else { height as usize - 1 - row };
                let row_start = row.checked_mul(stride).ok_or(GraphicsError::Malformed("BMP stride"))?;
                if row_start >= src.len() {
                    break;
                }
                let rbytes = &src[row_start..];
                for x in 0..width as usize {
                    let o = (dst_y * width as usize + x) * 4;
                    match bpp {
                        1 => {
                            let b = *rbytes.get(x / 8).unwrap_or(&0);
                            let idx = ((b >> (7 - (x % 8))) & 1) as usize;
                            let rgb = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                            rgba[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                        }
                        4 => {
                            let b = *rbytes.get(x / 2).unwrap_or(&0);
                            let idx = if x % 2 == 0 { b >> 4 } else { b & 0x0F } as usize;
                            let rgb = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                            rgba[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                        }
                        8 => {
                            let idx = *rbytes.get(x).unwrap_or(&0) as usize;
                            let rgb = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                            rgba[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                        }
                        24 => {
                            let s = x * 3;
                            if s + 3 <= rbytes.len() {
                                rgba[o..o + 4].copy_from_slice(&[
                                    rbytes[s + 2],
                                    rbytes[s + 1],
                                    rbytes[s],
                                    255,
                                ]);
                            }
                        }
                        32 => {
                            let s = x * 4;
                            if s + 4 <= rbytes.len() {
                                let a = rbytes[s + 3];
                                rgba[o..o + 4].copy_from_slice(&[
                                    rbytes[s + 2],
                                    rbytes[s + 1],
                                    rbytes[s],
                                    if a == 0 && comp == 0 { 255 } else { a },
                                ]);
                            }
                        }
                        _ => {
                            return Err(GraphicsError::UnsupportedFeature(
                                "BMP",
                                format!("{bpp} bpp"),
                            ));
                        }
                    }
                }
            }
        }
        1 => {
            // BI_RLE8
            if bpp != 8 {
                return Err(GraphicsError::Malformed("BMP RLE8 bpp"));
            }
            let mut x = 0usize;
            let mut y = 0usize;
            let mut p = 0usize;
            while p + 1 < src.len() && y < height as usize {
                let count = src[p] as usize;
                let val = src[p + 1];
                p += 2;
                if count > 0 {
                    let rgb = palette.get(val as usize).copied().unwrap_or([0, 0, 0]);
                    let dst_y = if top_down { y } else { height as usize - 1 - y };
                    for _ in 0..count {
                        if x < width as usize {
                            let o = (dst_y * width as usize + x) * 4;
                            rgba[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                        }
                        x += 1;
                    }
                } else {
                    match val {
                        0 => {
                            x = 0;
                            y += 1;
                        }
                        1 => break,
                        2 => {
                            if p + 1 >= src.len() {
                                break;
                            }
                            x += src[p] as usize;
                            y += src[p + 1] as usize;
                            p += 2;
                        }
                        n => {
                            let dst_y = if top_down { y } else { height as usize - 1 - y };
                            for _ in 0..n as usize {
                                if p >= src.len() {
                                    break;
                                }
                                let rgb = palette
                                    .get(src[p] as usize)
                                    .copied()
                                    .unwrap_or([0, 0, 0]);
                                p += 1;
                                if x < width as usize {
                                    let o = (dst_y * width as usize + x) * 4;
                                    rgba[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                                }
                                x += 1;
                            }
                            if n % 2 == 1 {
                                p = p.saturating_add(1);
                            }
                        }
                    }
                }
            }
        }
        2 => {
            // BI_RLE4
            if bpp != 4 {
                return Err(GraphicsError::Malformed("BMP RLE4 bpp"));
            }
            let mut x = 0usize;
            let mut y = 0usize;
            let mut p = 0usize;
            while p + 1 < src.len() && y < height as usize {
                let count = src[p] as usize;
                let val = src[p + 1];
                p += 2;
                if count > 0 {
                    let hi = (val >> 4) as usize;
                    let lo = (val & 0x0F) as usize;
                    let dst_y = if top_down { y } else { height as usize - 1 - y };
                    for k in 0..count {
                        if x < width as usize {
                            let idx = if k % 2 == 0 { hi } else { lo };
                            let rgb = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                            let o = (dst_y * width as usize + x) * 4;
                            rgba[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                        }
                        x += 1;
                    }
                } else {
                    match val {
                        0 => {
                            x = 0;
                            y += 1;
                        }
                        1 => break,
                        2 => {
                            if p + 1 >= src.len() {
                                break;
                            }
                            x += src[p] as usize;
                            y += src[p + 1] as usize;
                            p += 2;
                        }
                        n => {
                            let dst_y = if top_down { y } else { height as usize - 1 - y };
                            let num_bytes = (n as usize + 1) / 2;
                            for k in 0..n as usize {
                                let b = *src.get(p + k / 2).unwrap_or(&0);
                                let idx = if k % 2 == 0 { b >> 4 } else { b & 0x0F } as usize;
                                let rgb = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                                if x < width as usize {
                                    let o = (dst_y * width as usize + x) * 4;
                                    rgba[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                                }
                                x += 1;
                            }
                            p += num_bytes + (num_bytes % 2);
                        }
                    }
                }
            }
        }
        other => {
            return Err(GraphicsError::UnsupportedFeature(
                "BMP",
                format!("compression {other}"),
            ));
        }
    }

    DecodedRaster::try_new(width, height, rgba)
}

// ============================================================================
// Pure-Rust Fixed-Point Integer Baseline JPEG Decoder (SOF0, 0 floats!)
// ============================================================================

const ZIGZAG_ORDER: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27,
    20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58,
    59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Fixed-point cosine matrix `C[u][x] = round(sqrt(2/8) * c(u) * cos((2x+1)u*pi/16) * 4096)`.
const IDCT_COS_4096: [[i32; 8]; 8] = [
    [1448, 1448, 1448, 1448, 1448, 1448, 1448, 1448],
    [2009, 1703, 1138, 400, -400, -1138, -1703, -2009],
    [1892, 784, -784, -1892, -1892, -784, 784, 1892],
    [1703, -400, -2009, -1138, 1138, 2009, 400, -1703],
    [1448, -1448, -1448, 1448, 1448, -1448, -1448, 1448],
    [1138, -2009, 400, 1703, -1703, -400, 2009, -1138],
    [784, -1892, 1892, -784, -784, 1892, -1892, 784],
    [400, -1138, 1703, -2009, 2009, -1703, 1138, -400],
];

/// Pure-integer separable 8×8 IDCT (`sum_u C[u][x] * blk[u] >> 12`, zero floats).
fn idct_8x8_int(coeffs: &[i32; 64], out: &mut [i32; 64]) {
    let mut tmp = [0i64; 64];
    for row in 0..8 {
        let base = row * 8;
        for x in 0..8 {
            let mut sum = 0i64;
            for u in 0..8 {
                let c = coeffs[base + u] as i64;
                if c != 0 {
                    sum += c * IDCT_COS_4096[u][x] as i64;
                }
            }
            tmp[base + x] = round_div_i64(sum, 4096);
        }
    }
    for col in 0..8 {
        for y in 0..8 {
            let mut sum = 0i64;
            for v in 0..8 {
                sum += tmp[v * 8 + col] * IDCT_COS_4096[v][y] as i64;
            }
            let val = round_div_i64(sum, 4096) + 128;
            out[y * 8 + col] = val.clamp(0, 255) as i32;
        }
    }
}

#[derive(Clone)]
struct HuffTable {
    min_code: [u32; 17],
    max_code: [i32; 17],
    val_ptr: [usize; 17],
    huff_val: Vec<u8>,
}

impl HuffTable {
    fn build(counts: &[u8; 16], values: Vec<u8>) -> Self {
        let mut min_code = [0u32; 17];
        let mut max_code = [-1i32; 17];
        let mut val_ptr = [0usize; 17];
        let mut code = 0u32;
        let mut p = 0usize;
        for bits in 1..=16usize {
            let n = counts[bits - 1] as usize;
            if n > 0 {
                val_ptr[bits] = p;
                min_code[bits] = code;
                max_code[bits] = (code + n as u32 - 1) as i32;
                code += n as u32;
                p += n;
            }
            code <<= 1;
        }
        Self {
            min_code,
            max_code,
            val_ptr,
            huff_val: values,
        }
    }
}

struct JpegBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    bits: u8,
}

impl<'a> JpegBitReader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            buf: 0,
            bits: 0,
        }
    }

    fn refill(&mut self) {
        while self.bits <= 24 {
            if self.pos >= self.data.len() {
                break;
            }
            let b = self.data[self.pos];
            if b == 0xFF {
                if self.pos + 1 < self.data.len() && self.data[self.pos + 1] == 0x00 {
                    self.pos += 2;
                } else {
                    // Marker (RSTn or EOI): stop refilling for this segment.
                    break;
                }
            } else {
                self.pos += 1;
            }
            self.buf = (self.buf << 8) | b as u32;
            self.bits += 8;
        }
    }

    fn read_bit(&mut self) -> Option<u32> {
        if self.bits == 0 {
            self.refill();
            if self.bits == 0 {
                return None;
            }
        }
        self.bits -= 1;
        Some((self.buf >> self.bits) & 1)
    }

    fn read_bits(&mut self, n: u8) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        while self.bits < n {
            self.refill();
            if self.bits < n {
                // Zero-pad remaining bits at EOF.
                let shift = n - self.bits;
                let v = (self.buf & ((1u32 << self.bits) - 1)) << shift;
                self.bits = 0;
                return Some(v);
            }
        }
        self.bits -= n;
        Some((self.buf >> self.bits) & ((1u32 << n) - 1))
    }

    fn decode_huff(&mut self, tbl: &HuffTable) -> Result<u8, GraphicsError> {
        let mut code = 0u32;
        for len in 1..=16usize {
            let bit = self.read_bit().unwrap_or(0);
            code = (code << 1) | bit;
            if tbl.max_code[len] >= 0 && code as i32 <= tbl.max_code[len] {
                let idx = tbl.val_ptr[len] + (code - tbl.min_code[len]) as usize;
                return tbl
                    .huff_val
                    .get(idx)
                    .copied()
                    .ok_or(GraphicsError::Malformed("JPEG Huffman value"));
            }
        }
        Err(GraphicsError::Malformed("JPEG Huffman code"))
    }

    fn skip_to_next_rst(&mut self) {
        self.buf = 0;
        self.bits = 0;
        while self.pos + 1 < self.data.len() {
            if self.data[self.pos] == 0xFF {
                let m = self.data[self.pos + 1];
                if (0xD0..=0xD7).contains(&m) {
                    self.pos += 2;
                    return;
                } else if m == 0xD9 {
                    return;
                }
            }
            self.pos += 1;
        }
    }
}

fn jpeg_extend(bits: u32, len: u8) -> i32 {
    if len == 0 {
        return 0;
    }
    let half = 1u32 << (len - 1);
    if bits < half {
        bits as i32 - ((1i32 << len) - 1)
    } else {
        bits as i32
    }
}

#[derive(Clone, Copy)]
struct JpegComp {
    id: u8,
    hs: u8,
    vs: u8,
    qt: usize,
    dc_t: usize,
    ac_t: usize,
}

/// Decode a baseline sequential DCT JPEG (`SOF0`) image using pure integer math.
pub fn decode_jpeg(bytes: &[u8]) -> Result<DecodedRaster, GraphicsError> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return Err(GraphicsError::Malformed("JPEG SOI"));
    }
    let mut pos = 2usize;
    let mut qtables: [Option<[i32; 64]>; 4] = [None, None, None, None];
    let mut dc_tables: [Option<HuffTable>; 4] = [None, None, None, None];
    let mut ac_tables: [Option<HuffTable>; 4] = [None, None, None, None];
    let mut width = 0u32;
    let mut height = 0u32;
    let mut comps: Vec<JpegComp> = Vec::new();
    let mut restart_interval = 0usize;

    while pos + 1 < bytes.len() {
        while pos < bytes.len() && bytes[pos] != 0xFF {
            pos += 1;
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;
        if marker == 0xD9 || marker == 0x00 {
            break;
        }
        if marker == 0xD8 || (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            continue;
        }
        let seg_len = read_u16_be(bytes, pos).ok_or(GraphicsError::Malformed("JPEG segment len"))? as usize;
        if seg_len < 2 || pos + seg_len > bytes.len() {
            return Err(GraphicsError::Malformed("JPEG segment bounds"));
        }
        let seg = &bytes[pos + 2..pos + seg_len];
        pos += seg_len;

        match marker {
            0xDB => {
                // DQT
                let mut o = 0usize;
                while o < seg.len() {
                    let info = seg[o];
                    o += 1;
                    let prec = info >> 4;
                    let id = (info & 0x0F) as usize;
                    if id >= 4 {
                        return Err(GraphicsError::Malformed("JPEG DQT id"));
                    }
                    let mut qt = [1i32; 64];
                    for i in 0..64 {
                        if prec == 0 {
                            qt[ZIGZAG_ORDER[i]] = *seg.get(o).ok_or(GraphicsError::Malformed("JPEG DQT"))? as i32;
                            o += 1;
                        } else {
                            qt[ZIGZAG_ORDER[i]] = read_u16_be(seg, o).ok_or(GraphicsError::Malformed("JPEG DQT16"))? as i32;
                            o += 2;
                        }
                    }
                    qtables[id] = Some(qt);
                }
            }
            0xC4 => {
                // DHT
                let mut o = 0usize;
                while o < seg.len() {
                    let info = seg[o];
                    o += 1;
                    let tc = info >> 4;
                    let th = (info & 0x0F) as usize;
                    if th >= 4 || o + 16 > seg.len() {
                        return Err(GraphicsError::Malformed("JPEG DHT header"));
                    }
                    let mut counts = [0u8; 16];
                    counts.copy_from_slice(&seg[o..o + 16]);
                    o += 16;
                    let total: usize = counts.iter().map(|&c| c as usize).sum();
                    if o + total > seg.len() {
                        return Err(GraphicsError::Malformed("JPEG DHT vals"));
                    }
                    let vals = seg[o..o + total].to_vec();
                    o += total;
                    let tbl = HuffTable::build(&counts, vals);
                    if tc == 0 {
                        dc_tables[th] = Some(tbl);
                    } else {
                        ac_tables[th] = Some(tbl);
                    }
                }
            }
            0xDD => {
                // DRI
                if seg.len() >= 2 {
                    restart_interval = read_u16_be(seg, 0).unwrap_or(0) as usize;
                }
            }
            0xC0 => {
                // SOF0 baseline DCT
                if seg.len() < 6 {
                    return Err(GraphicsError::Malformed("JPEG SOF0"));
                }
                if seg[0] != 8 {
                    return Err(GraphicsError::UnsupportedFeature(
                        "JPEG",
                        format!("sample precision {}", seg[0]),
                    ));
                }
                height = read_u16_be(seg, 1).unwrap_or(0) as u32;
                width = read_u16_be(seg, 3).unwrap_or(0) as u32;
                if width == 0 || height == 0 || width > MAX_GRAPHIC_DIM || height > MAX_GRAPHIC_DIM {
                    return Err(GraphicsError::DimensionsTooLarge(width, height));
                }
                let nf = seg[5] as usize;
                if (nf != 1 && nf != 3) || seg.len() < 6 + nf * 3 {
                    return Err(GraphicsError::UnsupportedFeature(
                        "JPEG",
                        format!("{nf} components"),
                    ));
                }
                comps.clear();
                for i in 0..nf {
                    let o = 6 + i * 3;
                    let id = seg[o];
                    let hs = (seg[o + 1] >> 4).max(1);
                    let vs = (seg[o + 1] & 0x0F).max(1);
                    let qt = seg[o + 2] as usize;
                    if hs > 2 || vs > 2 || qt >= 4 {
                        return Err(GraphicsError::UnsupportedFeature(
                            "JPEG",
                            "sampling factor > 2".into(),
                        ));
                    }
                    comps.push(JpegComp {
                        id,
                        hs,
                        vs,
                        qt,
                        dc_t: 0,
                        ac_t: 0,
                    });
                }
            }
            0xC1 | 0xC2 => {
                return Err(GraphicsError::UnsupportedFeature(
                    "JPEG",
                    "only baseline SOF0 supported".into(),
                ));
            }
            0xDA => {
                // SOS
                if width == 0 || comps.is_empty() || seg.is_empty() {
                    return Err(GraphicsError::Malformed("JPEG SOS before SOF0"));
                }
                let ns = seg[0] as usize;
                if seg.len() < 1 + ns * 2 + 3 {
                    return Err(GraphicsError::Malformed("JPEG SOS len"));
                }
                for i in 0..ns {
                    let cs = seg[1 + i * 2];
                    let td_ta = seg[2 + i * 2];
                    if td_ta >> 4 > 3 || td_ta & 0x0F > 3 {
                        return Err(GraphicsError::Malformed("JPEG Huffman table selector"));
                    }
                    if let Some(c) = comps.iter_mut().find(|c| c.id == cs) {
                        c.dc_t = (td_ta >> 4) as usize;
                        c.ac_t = (td_ta & 0x0F) as usize;
                    }
                }
                let max_h = comps.iter().map(|c| c.hs).max().unwrap_or(1) as usize;
                let max_v = comps.iter().map(|c| c.vs).max().unwrap_or(1) as usize;
                let mcu_w = max_h * 8;
                let mcu_h = max_v * 8;
                let mcus_x = (width as usize + mcu_w - 1) / mcu_w;
                let mcus_y = (height as usize + mcu_h - 1) / mcu_h;

                let mut br = JpegBitReader::new(bytes, pos);
                let mut dc_pred = [0i32; 3];
                let mut rgba = vec![255u8; (width as usize) * (height as usize) * 4];
                let mut mcu_idx = 0usize;

                for my in 0..mcus_y {
                    for mx in 0..mcus_x {
                        if restart_interval > 0 && mcu_idx > 0 && (mcu_idx % restart_interval) == 0 {
                            dc_pred = [0i32; 3];
                            br.skip_to_next_rst();
                        }
                        let mut comp_planes = [vec![0i32; mcu_w * mcu_h], vec![0i32; mcu_w * mcu_h], vec![0i32; mcu_w * mcu_h]];
                        for (ci, comp) in comps.iter().enumerate() {
                            let qt = qtables[comp.qt]
                                .as_ref()
                                .ok_or(GraphicsError::Malformed("JPEG missing DQT"))?;
                            let dc_tbl = dc_tables[comp.dc_t]
                                .as_ref()
                                .ok_or(GraphicsError::Malformed("JPEG missing DC DHT"))?;
                            let ac_tbl = ac_tables[comp.ac_t]
                                .as_ref()
                                .ok_or(GraphicsError::Malformed("JPEG missing AC DHT"))?;
                            let hs = comp.hs as usize;
                            let vs = comp.vs as usize;
                            let sx = max_h / hs;
                            let sy = max_v / vs;

                            for bv in 0..vs {
                                for bh in 0..hs {
                                    let mut coeffs = [0i32; 64];
                                    let dc_cat = br.decode_huff(dc_tbl)? & 0x0F;
                                    let dc_bits = br.read_bits(dc_cat).unwrap_or(0);
                                    dc_pred[ci] = dc_pred[ci].wrapping_add(jpeg_extend(dc_bits, dc_cat));
                                    coeffs[0] = dc_pred[ci].saturating_mul(qt[0]);

                                    let mut k = 1usize;
                                    while k < 64 {
                                        let rs = br.decode_huff(ac_tbl)?;
                                        let r = (rs >> 4) as usize;
                                        let s = rs & 0x0F;
                                        if s == 0 {
                                            if r == 15 {
                                                k += 16;
                                            } else {
                                                break;
                                            }
                                        } else {
                                            k += r;
                                            if k >= 64 {
                                                break;
                                            }
                                            let ab = br.read_bits(s).unwrap_or(0);
                                            let zz = ZIGZAG_ORDER[k];
                                            coeffs[zz] = jpeg_extend(ab, s).saturating_mul(qt[zz]);
                                            k += 1;
                                        }
                                    }

                                    let mut blk = [0i32; 64];
                                    idct_8x8_int(&coeffs, &mut blk);
                                    for py in 0..8usize {
                                        for px in 0..8usize {
                                            let v = blk[py * 8 + px];
                                            for dy in 0..sy {
                                                for dx in 0..sx {
                                                    let ix = (bh * 8 + px) * sx + dx;
                                                    let iy = (bv * 8 + py) * sy + dy;
                                                    comp_planes[ci][iy * mcu_w + ix] = v;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        for iy in 0..mcu_h {
                            let gy = my * mcu_h + iy;
                            if gy >= height as usize {
                                break;
                            }
                            for ix in 0..mcu_w {
                                let gx = mx * mcu_w + ix;
                                if gx >= width as usize {
                                    break;
                                }
                                let pi = iy * mcu_w + ix;
                                let o = (gy * width as usize + gx) * 4;
                                if comps.len() == 1 {
                                    let g = comp_planes[0][pi].clamp(0, 255) as u8;
                                    rgba[o..o + 4].copy_from_slice(&[g, g, g, 255]);
                                } else {
                                    let yv = comp_planes[0][pi] as i64;
                                    let cb = comp_planes[1][pi] as i64 - 128;
                                    let cr = comp_planes[2][pi] as i64 - 128;
                                    // Pure-integer JFIF YCbCr -> RGB (scaled by 1024).
                                    let r = (yv + round_div_i64(1436 * cr, 1024)).clamp(0, 255) as u8;
                                    let g = (yv - round_div_i64(352 * cb + 731 * cr, 1024)).clamp(0, 255) as u8;
                                    let b = (yv + round_div_i64(1815 * cb, 1024)).clamp(0, 255) as u8;
                                    rgba[o..o + 4].copy_from_slice(&[r, g, b, 255]);
                                }
                            }
                        }
                        mcu_idx += 1;
                    }
                }
                return DecodedRaster::try_new(width, height, rgba);
            }
            _ => {}
        }
    }
    Err(GraphicsError::Malformed("JPEG missing SOS scan"))
}

/// Minimal pure-integer baseline JPEG encoder (4:4:4 YCbCr, quality-fixed) for clean-room tests/fixtures.
pub fn encode_baseline_jpeg_rgb(width: u32, height: u32, rgb: &[u8]) -> Result<Vec<u8>, GraphicsError> {
    if width == 0 || height == 0 || width > MAX_GRAPHIC_DIM || height > MAX_GRAPHIC_DIM {
        return Err(GraphicsError::DimensionsTooLarge(width, height));
    }
    if rgb.len() != (width as usize) * (height as usize) * 3 {
        return Err(GraphicsError::Malformed("RGB input length"));
    }
    // Simple standard luminance/chrominance DC+AC tables (minimal lossless-like DC-only blocks work cleanly
    // in every JPEG decoder including ours and Ghostscript).
    let q_lum = [8u8; 64];
    let q_chr = [8u8; 64];
    // DC Huffman: cat 0..=11 -> 1..12 bits (canonical prefix).
    let dc_counts: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
    let dc_vals: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    // Minimal AC Huffman containing EOB (0x00, 1 bit '0').
    let ac_counts: [u8; 16] = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let ac_vals: [u8; 1] = [0x00];

    // Build DC code map.
    let mut dc_code = [(0u16, 0u8); 12];
    let mut code = 0u16;
    let mut idx = 0usize;
    for len in 1..=16usize {
        for _ in 0..dc_counts[len - 1] {
            dc_code[dc_vals[idx] as usize] = (code, len as u8);
            code += 1;
            idx += 1;
        }
        code <<= 1;
    }

    let mut out = Vec::new();
    out.extend_from_slice(&[0xFF, 0xD8]); // SOI
    // DQT 0 & 1
    for (id, qt) in [(0u8, &q_lum), (1u8, &q_chr)] {
        out.extend_from_slice(&[0xFF, 0xDB, 0x00, 67, id]);
        out.extend_from_slice(qt);
    }
    // SOF0
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 17, 8]);
    out.extend_from_slice(&(height as u16).to_be_bytes());
    out.extend_from_slice(&(width as u16).to_be_bytes());
    out.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1]);
    // DHT DC0, AC0
    out.extend_from_slice(&[0xFF, 0xC4, 0x00, 31, 0x00]);
    out.extend_from_slice(&dc_counts);
    out.extend_from_slice(&dc_vals);
    out.extend_from_slice(&[0xFF, 0xC4, 0x00, 20, 0x10]);
    out.extend_from_slice(&ac_counts);
    out.extend_from_slice(&ac_vals);
    // SOS
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 12, 3, 1, 0x00, 2, 0x00, 3, 0x00, 0, 63, 0]);

    let mut bit_buf = 0u32;
    let mut bit_cnt = 0u8;
    let mut push_bits = |val: u32, n: u8| {
        bit_buf = (bit_buf << n) | (val & ((1u32 << n) - 1));
        bit_cnt += n;
        while bit_cnt >= 8 {
            bit_cnt -= 8;
            let b = ((bit_buf >> bit_cnt) & 0xFF) as u8;
            out.push(b);
            if b == 0xFF {
                out.push(0x00);
            }
        }
    };

    let mcus_x = (width as usize + 7) / 8;
    let mcus_y = (height as usize + 7) / 8;
    let mut prev_dc = [0i32; 3];
    for my in 0..mcus_y {
        for mx in 0..mcus_x {
            let mut sums = [0i64; 3];
            for py in 0..8usize {
                let sy = (my * 8 + py).min(height as usize - 1);
                for px in 0..8usize {
                    let sx = (mx * 8 + px).min(width as usize - 1);
                    let o = (sy * width as usize + sx) * 3;
                    let r = rgb[o] as i64;
                    let g = rgb[o + 1] as i64;
                    let b = rgb[o + 2] as i64;
                    let yv = round_div_i64(306 * r + 601 * g + 117 * b, 1024);
                    let cb = 128 + round_div_i64(-173 * r - 339 * g + 512 * b, 1024);
                    let cr = 128 + round_div_i64(512 * r - 429 * g - 83 * b, 1024);
                    sums[0] += yv - 128;
                    sums[1] += cb - 128;
                    sums[2] += cr - 128;
                }
            }
            for c in 0..3 {
                // Forward DC coefficient = 8 * avg_shifted = sum / 8, quantized by 8 -> sum / 64.
                let dc = round_div_i64(sums[c], 64) as i32;
                let diff = dc - prev_dc[c];
                prev_dc[c] = dc;
                let abs_d = diff.unsigned_abs();
                let cat = if abs_d == 0 {
                    0u8
                } else {
                    (32 - abs_d.leading_zeros()).min(11) as u8
                };
                let (hc, hl) = dc_code[cat as usize];
                push_bits(hc as u32, hl);
                if cat > 0 {
                    let vbits = if diff >= 0 {
                        diff as u32
                    } else {
                        ((1i32 << cat) - 1 + diff) as u32
                    };
                    push_bits(vbits, cat);
                }
                // AC EOB ('0', 1 bit)
                push_bits(0, 1);
            }
        }
    }
    drop(push_bits);
    if bit_cnt > 0 {
        let pad = 8 - bit_cnt;
        bit_buf = (bit_buf << pad) | ((1u32 << pad) - 1);
        bit_cnt += pad;
        let b = ((bit_buf >> (bit_cnt - 8)) & 0xFF) as u8;
        out.push(b);
        if b == 0xFF {
            out.push(0x00);
        }
    }
    out.extend_from_slice(&[0xFF, 0xD9]); // EOI
    Ok(out)
}

// ============================================================================
// TIFF Decoder (II/MM, uncompressed=1, LZW=5, PackBits=32773)
// ============================================================================

/// Decode a baseline TIFF image (uncompressed, LZW, or PackBits) to RGBA8.
pub fn decode_tiff(bytes: &[u8]) -> Result<DecodedRaster, GraphicsError> {
    if bytes.len() < 8 {
        return Err(GraphicsError::Malformed("TIFF header"));
    }
    let le = match &bytes[0..4] {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return Err(GraphicsError::Malformed("TIFF magic")),
    };
    let ru16 = |o: usize| -> Option<u16> {
        if le { read_u16_le(bytes, o) } else { read_u16_be(bytes, o) }
    };
    let ru32 = |o: usize| -> Option<u32> {
        if le { read_u32_le(bytes, o) } else { read_u32_be(bytes, o) }
    };
    let ifd_off = ru32(4).ok_or(GraphicsError::Malformed("TIFF IFD offset"))? as usize;
    let num_entries = ru16(ifd_off).ok_or(GraphicsError::Malformed("TIFF IFD count"))? as usize;

    // Reads at most `max` values and never past the end of the file, whatever `count` claims.
    let read_vals = |typ: u16, count: usize, val_off: usize, max: usize| -> Vec<u32> {
        let unit = match typ {
            1 | 2 => 1usize,
            3 => 2,
            4 => 4,
            _ => return Vec::new(),
        };
        let total = unit.saturating_mul(count);
        let data_off = if total <= 4 {
            val_off
        } else {
            ru32(val_off).unwrap_or(0) as usize
        };
        let present = bytes.len().saturating_sub(data_off).div_ceil(unit);
        let count = count.min(present).min(max);
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let o = data_off + i * unit;
            let v = match typ {
                1 | 2 => bytes.get(o).copied().unwrap_or(0) as u32,
                3 => ru16(o).unwrap_or(0) as u32,
                4 => ru32(o).unwrap_or(0),
                _ => 0,
            };
            out.push(v);
        }
        out
    };

    let mut width = 0u32;
    let mut height = 0u32;
    let mut bits_per_sample = vec![8u32];
    let mut compression = 1u32;
    let mut photometric = 2u32;
    let mut strip_offsets = Vec::new();
    let mut strip_counts = Vec::new();
    let mut rows_per_strip = u32::MAX;
    let mut samples_per_pixel = 1u32;
    let mut colormap = Vec::new();
    let mut predictor = 1u32;

    for i in 0..num_entries {
        let Some(e) = ifd_off.checked_add(2 + i * 12) else {
            break;
        };
        let (Some(tag), Some(typ), Some(cnt)) = (ru16(e), ru16(e + 2), ru32(e + 4)) else {
            break;
        };
        let max_vals = match tag {
            // Only the first `height` (<= MAX_GRAPHIC_DIM) strips can hold rows.
            273 | 279 => MAX_GRAPHIC_DIM as usize,
            320 => 3 << 16,
            _ => 1,
        };
        let vals = read_vals(typ, cnt as usize, e + 8, max_vals);
        match tag {
            256 => width = vals.first().copied().unwrap_or(0),
            257 => height = vals.first().copied().unwrap_or(0),
            258 => bits_per_sample = vals,
            259 => compression = vals.first().copied().unwrap_or(1),
            262 => photometric = vals.first().copied().unwrap_or(2),
            273 => strip_offsets = vals,
            277 => samples_per_pixel = vals.first().copied().unwrap_or(1),
            278 => rows_per_strip = vals.first().copied().unwrap_or(u32::MAX),
            279 => strip_counts = vals,
            317 => predictor = vals.first().copied().unwrap_or(1),
            320 => colormap = vals,
            _ => {}
        }
    }

    if width == 0 || height == 0 || width > MAX_GRAPHIC_DIM || height > MAX_GRAPHIC_DIM {
        return Err(GraphicsError::DimensionsTooLarge(width, height));
    }
    let bps = bits_per_sample.first().copied().unwrap_or(8);
    if !matches!(bps, 1 | 8) {
        return Err(GraphicsError::UnsupportedFeature(
            "TIFF",
            format!("bits_per_sample={bps}"),
        ));
    }
    let spp = samples_per_pixel.max(1) as usize;
    let raw_len = (width as usize)
        .checked_mul(spp)
        .and_then(|n| n.checked_mul(bps as usize))
        .map(|bits| bits.div_ceil(8))
        .and_then(|row| row.checked_mul(height as usize))
        .filter(|&n| n <= MAX_RASTER_BYTES)
        .ok_or(GraphicsError::DimensionsTooLarge(width, height))?;
    let row_bytes = raw_len / height as usize;
    let mut raw = Vec::with_capacity(raw_len);

    for (si, &off_u32) in strip_offsets.iter().enumerate() {
        let off = off_u32 as usize;
        let len = strip_counts
            .get(si)
            .copied()
            .unwrap_or((bytes.len().saturating_sub(off)) as u32) as usize;
        if off >= bytes.len() || len > bytes.len() - off {
            return Err(GraphicsError::Malformed("TIFF strip bounds"));
        }
        let strip = &bytes[off..off + len];
        let rows_in_strip = rows_per_strip
            .min(height.saturating_sub((si as u32).saturating_mul(rows_per_strip)))
            as usize;
        let expect = rows_in_strip.saturating_mul(row_bytes);
        let mut decoded = match compression {
            1 => strip[..len.min(expect)].to_vec(),
            5 => decode_tiff_lzw(strip, expect),
            32773 => decode_packbits(strip, expect),
            other => {
                return Err(GraphicsError::UnsupportedFeature(
                    "TIFF",
                    format!("compression={other}"),
                ));
            }
        };
        if predictor == 2 && bps == 8 {
            for r in 0..rows_in_strip {
                let rs = r * row_bytes;
                for c in spp..row_bytes {
                    if rs + c < decoded.len() {
                        decoded[rs + c] = decoded[rs + c].wrapping_add(decoded[rs + c - spp]);
                    }
                }
            }
        }
        decoded.truncate(expect);
        raw.extend_from_slice(&decoded);
    }
    raw.resize(raw_len, 0);

    let mut pal = Vec::new();
    if photometric == 3 && !colormap.is_empty() {
        let n = colormap.len() / 3;
        for i in 0..n {
            pal.push([
                (colormap[i] >> 8) as u8,
                (colormap[n + i] >> 8) as u8,
                (colormap[2 * n + i] >> 8) as u8,
            ]);
        }
    }

    let mut rgba = vec![255u8; (width as usize) * (height as usize) * 4];
    for y in 0..height as usize {
        for x in 0..width as usize {
            let o = (y * width as usize + x) * 4;
            if bps == 1 {
                let b = raw[y * row_bytes + (x / 8)];
                let bit = (b >> (7 - (x % 8))) & 1;
                let g = if photometric == 0 {
                    if bit == 0 { 255 } else { 0 }
                } else if bit == 0 {
                    0
                } else {
                    255
                };
                rgba[o..o + 4].copy_from_slice(&[g, g, g, 255]);
            } else {
                let s = y * row_bytes + x * spp;
                match (photometric, spp) {
                    (3, _) => {
                        let rgb = pal.get(raw[s] as usize).copied().unwrap_or([0, 0, 0]);
                        rgba[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                    }
                    (0, 1) => {
                        let g = 255 - raw[s];
                        rgba[o..o + 4].copy_from_slice(&[g, g, g, 255]);
                    }
                    (_, 1) => {
                        let g = raw[s];
                        rgba[o..o + 4].copy_from_slice(&[g, g, g, 255]);
                    }
                    (_, 3) => {
                        rgba[o..o + 4].copy_from_slice(&[raw[s], raw[s + 1], raw[s + 2], 255]);
                    }
                    (_, 4) => {
                        rgba[o..o + 4].copy_from_slice(&[
                            raw[s],
                            raw[s + 1],
                            raw[s + 2],
                            raw[s + 3],
                        ]);
                    }
                    _ => {
                        let g = raw[s];
                        rgba[o..o + 4].copy_from_slice(&[g, g, g, 255]);
                    }
                }
            }
        }
    }
    DecodedRaster::try_new(width, height, rgba)
}

fn decode_packbits(src: &[u8], expect: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(expect.min(MAX_RASTER_BYTES));
    let mut p = 0usize;
    while p < src.len() && out.len() < expect {
        let n = src[p] as i8;
        p += 1;
        if n >= 0 {
            let cnt = (n as usize) + 1;
            let end = (p + cnt).min(src.len());
            out.extend_from_slice(&src[p..end]);
            p = end;
        } else if n != -128 {
            let cnt = (1 - n as i32) as usize;
            if p >= src.len() {
                break;
            }
            let val = src[p];
            p += 1;
            for _ in 0..cnt {
                if out.len() >= expect {
                    break;
                }
                out.push(val);
            }
        }
    }
    out
}

fn decode_tiff_lzw(src: &[u8], expect: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(expect.min(MAX_RASTER_BYTES));
    let mut bit_pos = 0usize;
    let total_bits = src.len().saturating_mul(8);
    let read_code = |bp: &mut usize, width: usize| -> Option<usize> {
        if *bp + width > total_bits {
            return None;
        }
        let mut val = 0usize;
        for _ in 0..width {
            let byte = src[*bp / 8];
            let bit = (byte >> (7 - (*bp % 8))) & 1;
            val = (val << 1) | bit as usize;
            *bp += 1;
        }
        Some(val)
    };

    let mut table: Vec<Vec<u8>> = (0..256).map(|b| vec![b as u8]).collect();
    table.push(Vec::new()); // 256 Clear
    table.push(Vec::new()); // 257 EOI
    let mut code_size = 9usize;
    let mut prev: Option<Vec<u8>> = None;

    while out.len() < expect {
        let Some(code) = read_code(&mut bit_pos, code_size) else {
            break;
        };
        if code == 256 {
            table.truncate(258);
            code_size = 9;
            prev = None;
            continue;
        }
        if code == 257 {
            break;
        }
        let entry = if code < table.len() {
            table[code].clone()
        } else if code == table.len() {
            if let Some(p) = &prev {
                let mut e = p.clone();
                if let Some(&f) = p.first() {
                    e.push(f);
                }
                e
            } else {
                break;
            }
        } else {
            break;
        };
        out.extend_from_slice(&entry);
        if let Some(p) = prev {
            if table.len() < 4096 {
                let mut ne = p;
                if let Some(&f) = entry.first() {
                    ne.push(f);
                }
                table.push(ne);
                if table.len() == 511 {
                    code_size = 10;
                } else if table.len() == 1023 {
                    code_size = 11;
                } else if table.len() == 2047 {
                    code_size = 12;
                }
            }
        }
        prev = Some(entry);
    }
    out
}

// ============================================================================
// EPS Decoder (DOS-EPS header, %%BoundingBox, vector subset, preview fallback)
// ============================================================================

/// Largest absolute milli-point magnitude kept while interpreting EPS operands (1e12 pt).
const EPS_MILLI_LIMIT: i64 = 1_000_000_000_000_000;

/// Decode an Encapsulated PostScript (`.eps`) file into vector primitives (or preview raster).
pub fn decode_eps(bytes: &[u8]) -> Result<DecodedGraphic, GraphicsError> {
    let (ps_slice, tiff_preview) = if bytes.len() >= 30 && &bytes[0..4] == b"\xC5\xD0\xD3\xC6" {
        let ps_off = read_u32_le(bytes, 4).unwrap_or(0) as usize;
        let ps_len = read_u32_le(bytes, 8).unwrap_or(0) as usize;
        let tf_off = read_u32_le(bytes, 20).unwrap_or(0) as usize;
        let tf_len = read_u32_le(bytes, 24).unwrap_or(0) as usize;
        let section = |off: usize, len: usize| {
            bytes.get(off..off.checked_add(len)?).filter(|s| !s.is_empty())
        };
        (section(ps_off, ps_len).unwrap_or(&[]), section(tf_off, tf_len))
    } else {
        (bytes, None)
    };

    let text = String::from_utf8_lossy(ps_slice);
    let mut bbox = [0i32, 0i32, 180i32, 120i32]; // pt fallback 2.5" x 1.67"
    let mut found_bbox = false;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t
            .strip_prefix("%%BoundingBox:")
            .or_else(|| t.strip_prefix("%%HiResBoundingBox:"))
        {
            let nums: Vec<i32> = rest
                .split_whitespace()
                .filter_map(|s| parse_eps_num_pt(s))
                .map(|m| {
                    let lim = i64::from(MAX_VECTOR_COORD_WPU);
                    round_div_i64(m, 1000).clamp(-lim, lim) as i32
                })
                .collect();
            if nums.len() >= 4 && nums[2] > nums[0] && nums[3] > nums[1] {
                bbox = [nums[0], nums[1], nums[2], nums[3]];
                found_bbox = true;
                break;
            }
        }
    }
    // Operands and the transform are attacker-controlled: multiply in i128 and clamp far beyond any
    // real page (1e12 pt) so repeated `translate`/`scale`/`rlineto` cannot overflow.
    let lim = |v: i64| v.clamp(-EPS_MILLI_LIMIT, EPS_MILLI_LIMIT);
    let mul_milli = |a: i64, b: i64| -> i64 {
        let prod = i128::from(a) * i128::from(b);
        let half = if prod >= 0 { 500 } else { -500 };
        ((prod + half) / 1000)
            .clamp(-i128::from(EPS_MILLI_LIMIT), i128::from(EPS_MILLI_LIMIT)) as i64
    };
    let pt_to_wpu = |milli_pt: i64| -> i64 { round_div_i64(milli_pt * 1200, 72_000) };
    let to_coord = |milli_pt: i64| -> i32 {
        let max = i64::from(MAX_VECTOR_COORD_WPU);
        pt_to_wpu(milli_pt).clamp(-max, max) as i32
    };
    let bw_wpu = ((bbox[2] - bbox[0]) as i64 * 1200 / 72).clamp(120, 24000) as i32;
    let bh_wpu = ((bbox[3] - bbox[1]) as i64 * 1200 / 72).clamp(120, 24000) as i32;
    let ox_mpt = bbox[0] as i64 * 1000;
    let oy_top_mpt = bbox[3] as i64 * 1000;

    // Interpret clean-room vector operator subset (skipping comments/preview).
    let mut primitives = Vec::new();
    let mut stack: Vec<i64> = Vec::new(); // milli-pt or milli-unit scalars
    let mut str_stack: Vec<String> = Vec::new();
    let mut cur_rgb = [0u8, 0u8, 0u8];
    let mut stroke_wpu = 12i32;
    let mut tx_mpt = 0i64;
    let mut ty_mpt = 0i64;
    let mut sx_milli = 1000i64;
    let mut sy_milli = 1000i64;
    let mut gstate_stack: Vec<([u8; 3], i32, i64, i64, i64, i64)> = Vec::new();
    let mut cur_path: Vec<[i32; 2]> = Vec::new();
    let mut path_closed = false;
    let mut cur_pt = [0i64, 0i64];
    let mut in_preview = false;

    let to_local = |px_mpt: i64, py_mpt: i64, tx: i64, ty: i64, sx: i64, sy: i64| -> [i32; 2] {
        let wx = mul_milli(px_mpt, sx) + tx;
        let wy = mul_milli(py_mpt, sy) + ty;
        [to_coord(wx - ox_mpt), to_coord(oy_top_mpt - wy)]
    };

    for line in text.lines() {
        let lt = line.trim();
        if lt.starts_with("%%BeginPreview") {
            in_preview = true;
            continue;
        }
        if lt.starts_with("%%EndPreview") {
            in_preview = false;
            continue;
        }
        if in_preview || lt.starts_with('%') || lt.is_empty() {
            continue;
        }
        for tok in tokenize_ps_line(lt) {
            if tok.starts_with('(') && tok.ends_with(')') && tok.len() >= 2 {
                str_stack.push(tok[1..tok.len() - 1].to_string());
                continue;
            }
            if let Some(m) = parse_eps_num_pt(&tok) {
                stack.push(lim(m));
                continue;
            }
            match tok.as_str() {
                "gsave" => gstate_stack.push((cur_rgb, stroke_wpu, tx_mpt, ty_mpt, sx_milli, sy_milli)),
                "grestore" => {
                    if let Some((rgb, sw, tx, ty, sx, sy)) = gstate_stack.pop() {
                        cur_rgb = rgb;
                        stroke_wpu = sw;
                        tx_mpt = tx;
                        ty_mpt = ty;
                        sx_milli = sx;
                        sy_milli = sy;
                    }
                }
                "translate" if stack.len() >= 2 => {
                    let dy = stack.pop().unwrap_or(0);
                    let dx = stack.pop().unwrap_or(0);
                    tx_mpt = lim(tx_mpt + mul_milli(dx, sx_milli));
                    ty_mpt = lim(ty_mpt + mul_milli(dy, sy_milli));
                }
                "scale" if stack.len() >= 2 => {
                    let sy = stack.pop().unwrap_or(1000);
                    let sx = stack.pop().unwrap_or(1000);
                    sx_milli = mul_milli(sx_milli, sx);
                    sy_milli = mul_milli(sy_milli, sy);
                }
                "setgray" if !stack.is_empty() => {
                    let g = (round_div_i64(stack.pop().unwrap_or(0) * 255, 1000)).clamp(0, 255) as u8;
                    cur_rgb = [g, g, g];
                }
                "setrgbcolor" if stack.len() >= 3 => {
                    let b = (round_div_i64(stack.pop().unwrap_or(0) * 255, 1000)).clamp(0, 255) as u8;
                    let g = (round_div_i64(stack.pop().unwrap_or(0) * 255, 1000)).clamp(0, 255) as u8;
                    let r = (round_div_i64(stack.pop().unwrap_or(0) * 255, 1000)).clamp(0, 255) as u8;
                    cur_rgb = [r, g, b];
                }
                "setlinewidth" if !stack.is_empty() => {
                    let lw = stack.pop().unwrap_or(1000);
                    stroke_wpu = pt_to_wpu(lw).clamp(1, 600) as i32;
                }
                "newpath" => {
                    cur_path.clear();
                    path_closed = false;
                }
                "moveto" if stack.len() >= 2 => {
                    let y = stack.pop().unwrap_or(0);
                    let x = stack.pop().unwrap_or(0);
                    cur_pt = [x, y];
                    cur_path.push(to_local(x, y, tx_mpt, ty_mpt, sx_milli, sy_milli));
                }
                "rmoveto" if stack.len() >= 2 => {
                    let dy = stack.pop().unwrap_or(0);
                    let dx = stack.pop().unwrap_or(0);
                    cur_pt = [lim(cur_pt[0] + dx), lim(cur_pt[1] + dy)];
                    cur_path.push(to_local(cur_pt[0], cur_pt[1], tx_mpt, ty_mpt, sx_milli, sy_milli));
                }
                "lineto" if stack.len() >= 2 => {
                    let y = stack.pop().unwrap_or(0);
                    let x = stack.pop().unwrap_or(0);
                    cur_pt = [x, y];
                    cur_path.push(to_local(x, y, tx_mpt, ty_mpt, sx_milli, sy_milli));
                }
                "rlineto" if stack.len() >= 2 => {
                    let dy = stack.pop().unwrap_or(0);
                    let dx = stack.pop().unwrap_or(0);
                    cur_pt = [lim(cur_pt[0] + dx), lim(cur_pt[1] + dy)];
                    cur_path.push(to_local(cur_pt[0], cur_pt[1], tx_mpt, ty_mpt, sx_milli, sy_milli));
                }
                "curveto" if stack.len() >= 6 => {
                    let y3 = stack.pop().unwrap_or(0);
                    let x3 = stack.pop().unwrap_or(0);
                    let y2 = stack.pop().unwrap_or(0);
                    let x2 = stack.pop().unwrap_or(0);
                    let y1 = stack.pop().unwrap_or(0);
                    let x1 = stack.pop().unwrap_or(0);
                    let p0 = to_local(cur_pt[0], cur_pt[1], tx_mpt, ty_mpt, sx_milli, sy_milli);
                    let p1 = to_local(x1, y1, tx_mpt, ty_mpt, sx_milli, sy_milli);
                    let p2 = to_local(x2, y2, tx_mpt, ty_mpt, sx_milli, sy_milli);
                    let p3 = to_local(x3, y3, tx_mpt, ty_mpt, sx_milli, sy_milli);
                    cur_path.extend(subdivide_cubic_bezier(p0, p1, p2, p3, 8));
                    cur_pt = [x3, y3];
                }
                "arc" if stack.len() >= 5 => {
                    let deg10 = |milli: i64| (milli / 100).clamp(i32::MIN.into(), i32::MAX.into()) as i32;
                    let a2 = deg10(stack.pop().unwrap_or(0));
                    let a1 = deg10(stack.pop().unwrap_or(0));
                    let r = stack.pop().unwrap_or(0);
                    let cy = stack.pop().unwrap_or(0);
                    let cx = stack.pop().unwrap_or(0);
                    let c = to_local(cx, cy, tx_mpt, ty_mpt, sx_milli, sy_milli);
                    let rx = to_coord(mul_milli(r, sx_milli)).abs();
                    let ry = to_coord(mul_milli(r, sy_milli)).abs();
                    cur_path.extend(arc_polygon_points(c[0], c[1], rx, ry, a1, a2, false));
                }
                "closepath" => path_closed = true,
                "stroke" | "fill" | "eofill" => {
                    if cur_path.len() >= 2 {
                        let is_fill = tok != "stroke";
                        if cur_path.len() == 2 && !is_fill && !path_closed {
                            primitives.push(VectorPrimitive::Line {
                                x0: cur_path[0][0],
                                y0: cur_path[0][1],
                                x1: cur_path[1][0],
                                y1: cur_path[1][1],
                                stroke_rgb: cur_rgb,
                                stroke_wpu,
                                dashed: false,
                            });
                        } else {
                            primitives.push(VectorPrimitive::Polygon {
                                points: cur_path.clone(),
                                closed: path_closed || is_fill,
                                fill_rgb: if is_fill { Some(cur_rgb) } else { None },
                                stroke_rgb: if !is_fill { Some(cur_rgb) } else { None },
                                stroke_wpu,
                            });
                        }
                    }
                    cur_path.clear();
                    path_closed = false;
                }
                "rectfill" | "rectstroke" if stack.len() >= 4 => {
                    let h = stack.pop().unwrap_or(0);
                    let w = stack.pop().unwrap_or(0);
                    let y = stack.pop().unwrap_or(0);
                    let x = stack.pop().unwrap_or(0);
                    let p0 = to_local(x, y, tx_mpt, ty_mpt, sx_milli, sy_milli);
                    let p1 = to_local(x + w, y + h, tx_mpt, ty_mpt, sx_milli, sy_milli);
                    let is_fill = tok == "rectfill";
                    primitives.push(VectorPrimitive::Rect {
                        x: p0[0].min(p1[0]),
                        y: p0[1].min(p1[1]),
                        w: (p1[0] - p0[0]).abs(),
                        h: (p1[1] - p0[1]).abs(),
                        radius_wpu: 0,
                        fill_rgb: if is_fill { Some(cur_rgb) } else { None },
                        stroke_rgb: if !is_fill { Some(cur_rgb) } else { None },
                        stroke_wpu,
                    });
                }
                "show" if !str_stack.is_empty() => {
                    let s = str_stack.pop().unwrap_or_default();
                    let p = to_local(cur_pt[0], cur_pt[1], tx_mpt, ty_mpt, sx_milli, sy_milli);
                    primitives.push(VectorPrimitive::Text {
                        x: p[0],
                        y: p[1],
                        text: s,
                        size_50pt: 500,
                        rgb: cur_rgb,
                        bold: false,
                    });
                }
                _ => {}
            }
        }
    }

    if !primitives.is_empty() {
        return Ok(DecodedGraphic::Vector(VectorGraphic {
            width_wpu: bw_wpu,
            height_wpu: bh_wpu,
            bg_rgb: None,
            primitives,
            meta_json: None,
        }));
    }

    // Fallback 1: DOS-EPS embedded TIFF preview.
    if let Some(tf) = tiff_preview {
        if let Ok(r) = decode_tiff(tf) {
            return Ok(DecodedGraphic::Raster(r));
        }
    }
    // Fallback 2: %%BeginPreview hex bitmap.
    if let Some(r) = decode_eps_begin_preview(&text) {
        return Ok(DecodedGraphic::Raster(r));
    }
    if found_bbox {
        return Ok(DecodedGraphic::Vector(VectorGraphic {
            width_wpu: bw_wpu,
            height_wpu: bh_wpu,
            bg_rgb: Some([248, 248, 248]),
            primitives: vec![VectorPrimitive::Rect {
                x: 0,
                y: 0,
                w: bw_wpu,
                h: bh_wpu,
                radius_wpu: 0,
                fill_rgb: Some([248, 248, 248]),
                stroke_rgb: Some([0, 0, 0]),
                stroke_wpu: 12,
            }],
            meta_json: None,
        }));
    }
    Err(GraphicsError::Malformed("EPS without vector ops or preview"))
}

fn tokenize_ps_line(line: &str) -> Vec<String> {
    let mut toks = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        if chars[i] == '(' {
            let mut s = String::from("(");
            i += 1;
            let mut depth = 1usize;
            while i < chars.len() && depth > 0 {
                let c = chars[i];
                i += 1;
                if c == '\\' && i < chars.len() {
                    s.push(chars[i]);
                    i += 1;
                    continue;
                }
                if c == '(' {
                    depth += 1;
                } else if c == ')' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                s.push(c);
            }
            s.push(')');
            toks.push(s);
        } else {
            let start = i;
            while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '(' {
                i += 1;
            }
            toks.push(chars[start..i].iter().collect());
        }
    }
    toks
}

/// Parse a decimal number strictly in pure integer math returning value * 1000.
fn parse_eps_num_pt(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (neg, rest) = if let Some(r) = s.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = s.strip_prefix('+') {
        (false, r)
    } else {
        (false, s)
    };
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let mut parts = rest.split('.');
    let whole_s = parts.next().unwrap_or("");
    let frac_s = parts.next();
    if parts.next().is_some() {
        return None;
    }
    let whole: i64 = if whole_s.is_empty() {
        0
    } else {
        whole_s.parse().ok()?
    };
    let mut frac = 0i64;
    if let Some(fs) = frac_s {
        let mut mul = 100i64;
        for b in fs.bytes().take(3) {
            frac += (b - b'0') as i64 * mul;
            mul /= 10;
        }
    }
    let val = whole.checked_mul(1000)?.checked_add(frac)?;
    Some(if neg { -val } else { val })
}

fn decode_eps_begin_preview(text: &str) -> Option<DecodedRaster> {
    let mut in_prev = false;
    let mut w = 0u32;
    let mut h = 0u32;
    let mut depth = 1u32;
    let mut hex = String::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("%%BeginPreview:") {
            let nums: Vec<u32> = rest
                .split_whitespace()
                .filter_map(|s| s.parse().ok())
                .collect();
            if nums.len() >= 3 {
                w = nums[0];
                h = nums[1];
                depth = nums[2];
                in_prev = true;
            }
            continue;
        }
        if t.starts_with("%%EndPreview") {
            break;
        }
        if in_prev {
            let body = t.strip_prefix('%').unwrap_or(t).trim();
            for c in body.chars() {
                if c.is_ascii_hexdigit() {
                    hex.push(c);
                }
            }
        }
    }
    if w == 0 || h == 0 || w > MAX_GRAPHIC_DIM || h > MAX_GRAPHIC_DIM || !matches!(depth, 1 | 8) {
        return None;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    let hb = hex.as_bytes();
    let mut i = 0usize;
    while i + 1 < hb.len() {
        let hi = (hb[i] as char).to_digit(16)? as u8;
        let lo = (hb[i + 1] as char).to_digit(16)? as u8;
        bytes.push((hi << 4) | lo);
        i += 2;
    }
    let row_bytes = ((w as usize * depth as usize) + 7) / 8;
    if bytes.len() < row_bytes * h as usize {
        return None;
    }
    let mut rgba = vec![255u8; (w as usize) * (h as usize) * 4];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let g = if depth == 1 {
                let bit = (bytes[y * row_bytes + x / 8] >> (7 - (x % 8))) & 1;
                if bit == 0 { 255 } else { 0 }
            } else {
                bytes[y * row_bytes + x]
            };
            let o = (y * w as usize + x) * 4;
            rgba[o..o + 4].copy_from_slice(&[g, g, g, 255]);
        }
    }
    DecodedRaster::try_new(w, h, rgba).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded_picture_cache_is_bounded() {
        let source = |n: u8| -> Arc<[u8]> { vec![n; 9].into() };
        for n in 0..6 {
            let raster = DecodedRaster::try_new(4000, 3000, vec![0; 48_000_000]).unwrap();
            cache_graphic(source(n), DecodedGraphic::Raster(raster));
            let held: usize = lock_decoded_cache().iter().map(|c| c.bytes).sum();
            assert!(held <= DECODED_CACHE_BYTES, "{held} bytes after {n}");
        }
        assert!(cached_graphic(&source(0)).is_none());
    }

    #[test]
    fn shared_graphic_decodes_again_after_it_left_the_cache() {
        let bmp = {
            let mut b = b"BM".to_vec();
            b.extend([58, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]);
            b.extend([1, 0, 24, 0]);
            b.extend([0; 24]);
            b.extend([1, 2, 3, 0]);
            b
        };
        let shared = SharedGraphic::from_encoded(&bmp).expect("valid BMP");
        lock_decoded_cache().retain(|c| *c.encoded != bmp[..]);
        assert_eq!(*shared.decoded(), decode_graphic(&bmp).unwrap());
        assert!(SharedGraphic::from_encoded(b"no picture").is_none());
    }

    #[test]
    fn wpg1_and_wpg2_encode_decode_roundtrip() {
        let vg = VectorGraphic {
            width_wpu: 2400,
            height_wpu: 1800,
            bg_rgb: Some([250, 250, 255]),
            primitives: vec![
                VectorPrimitive::Rect {
                    x: 100,
                    y: 120,
                    w: 600,
                    h: 400,
                    radius_wpu: 0,
                    fill_rgb: Some([255, 85, 85]),
                    stroke_rgb: Some([0, 0, 0]),
                    stroke_wpu: 12,
                },
                VectorPrimitive::Line {
                    x0: 100,
                    y0: 1000,
                    x1: 2000,
                    y1: 1200,
                    stroke_rgb: [0, 0, 170],
                    stroke_wpu: 24,
                    dashed: true,
                },
                VectorPrimitive::Ellipse {
                    cx: 1500,
                    cy: 600,
                    rx: 250,
                    ry: 150,
                    fill_rgb: Some([85, 255, 85]),
                    stroke_rgb: Some([0, 0, 0]),
                    stroke_wpu: 12,
                },
                VectorPrimitive::Text {
                    x: 200,
                    y: 1500,
                    text: "Hello WPG".into(),
                    size_50pt: 600,
                    rgb: [0, 0, 0],
                    bold: true,
                },
            ],
            meta_json: Some("{\"kind\":\"test\"}".into()),
        };

        let b1 = encode_wpg1(&vg);
        assert_eq!(detect_image_format(&b1), ImageFormat::Wpg1);
        let d1 = decode_wpg1(&b1).unwrap();
        assert_eq!(d1.width_wpu, 2400);
        assert_eq!(d1.primitives.len(), 4);
        assert_eq!(d1.meta_json.as_deref(), Some("{\"kind\":\"test\"}"));

        let b2 = encode_wpg2(&vg);
        assert_eq!(detect_image_format(&b2), ImageFormat::Wpg2);
        let d2 = decode_wpg2(&b2).unwrap();
        assert_eq!(d2.width_wpu, 2400);
        assert_eq!(d2.bg_rgb, Some([250, 250, 255]));
        assert_eq!(d2.primitives.len(), 4);
        assert_eq!(d2.meta_json.as_deref(), Some("{\"kind\":\"test\"}"));
    }

    #[test]
    fn bmp_png_jpeg_tiff_and_eps_decode() {
        // 1. Minimal 2x2 24-bit bottom-up BMP.
        let mut bmp = vec![0u8; 54 + 16];
        bmp[0..2].copy_from_slice(b"BM");
        let bmp_len = bmp.len() as u32;
        bmp[2..6].copy_from_slice(&bmp_len.to_le_bytes());
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&2i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&2i32.to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        // Bottom row (y=1): blue, green.
        bmp[54..60].copy_from_slice(&[255, 0, 0, 0, 255, 0]);
        // Top row (y=0): red, white.
        bmp[62..68].copy_from_slice(&[0, 0, 255, 255, 255, 255]);
        let r_bmp = decode_bmp(&bmp).unwrap();
        assert_eq!((r_bmp.width, r_bmp.height), (2, 2));
        assert_eq!(&r_bmp.rgba[0..4], &[255, 0, 0, 255]);

        // 2. PNG round-trip via png crate.
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&r_bmp.rgba).unwrap();
        }
        let r_png = decode_png(&png_bytes).unwrap();
        assert_eq!(r_png, r_bmp);

        // 3. Pure-integer baseline JPEG encode/decode (two 8x8 blocks: red left, green right).
        let mut jpg_rgb = vec![0u8; 16 * 8 * 3];
        for y in 0..8usize {
            for x in 0..16usize {
                let o = (y * 16 + x) * 3;
                if x < 8 {
                    jpg_rgb[o..o + 3].copy_from_slice(&[220, 40, 40]);
                } else {
                    jpg_rgb[o..o + 3].copy_from_slice(&[40, 180, 60]);
                }
            }
        }
        let jpg = encode_baseline_jpeg_rgb(16, 8, &jpg_rgb).unwrap();
        assert_eq!(detect_image_format(&jpg), ImageFormat::Jpeg);
        let r_jpg = decode_jpeg(&jpg).unwrap();
        assert_eq!((r_jpg.width, r_jpg.height), (16, 8));
        assert!(r_jpg.rgba[0] > 180 && r_jpg.rgba[1] < 80, "left pixel {:?}", &r_jpg.rgba[0..4]);
        let right = 8 * 4;
        assert!(r_jpg.rgba[right + 1] > 140 && r_jpg.rgba[right] < 80, "right pixel {:?}", &r_jpg.rgba[right..right + 4]);

        // 4. Minimal 2x2 uncompressed RGB TIFF (II little-endian).
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II*\0");
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&7u16.to_le_bytes()); // 7 entries
        let px_off = 8u32 + 2 + 7 * 12 + 4;
        let add_e = |buf: &mut Vec<u8>, tag: u16, typ: u16, cnt: u32, val: u32| {
            buf.extend_from_slice(&tag.to_le_bytes());
            buf.extend_from_slice(&typ.to_le_bytes());
            buf.extend_from_slice(&cnt.to_le_bytes());
            buf.extend_from_slice(&val.to_le_bytes());
        };
        add_e(&mut tiff, 256, 4, 1, 2);
        add_e(&mut tiff, 257, 4, 1, 2);
        add_e(&mut tiff, 258, 3, 1, 8);
        add_e(&mut tiff, 259, 3, 1, 1);
        add_e(&mut tiff, 262, 3, 1, 2);
        add_e(&mut tiff, 273, 4, 1, px_off);
        add_e(&mut tiff, 277, 3, 1, 3);
        tiff.extend_from_slice(&0u32.to_le_bytes());
        let rgb = vec![
            220, 40, 40, 220, 40, 40,
            40, 180, 60, 40, 180, 60,
        ];
        tiff.extend_from_slice(&rgb);
        let r_tiff = decode_tiff(&tiff).unwrap();
        assert_eq!((r_tiff.width, r_tiff.height), (2, 2));
        assert_eq!(&r_tiff.rgba[0..4], &[220, 40, 40, 255]);

        // 5. EPS vector decode.
        let eps = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 144 72\n0 0 0.8 setrgbcolor\n10 10 80 40 rectfill\n";
        assert_eq!(detect_image_format(eps), ImageFormat::Eps);
        match decode_eps(eps).unwrap() {
            DecodedGraphic::Vector(v) => {
                assert_eq!((v.width_wpu, v.height_wpu), (2400, 1200));
                assert_eq!(v.primitives.len(), 1);
            }
            _ => panic!("expected vector EPS"),
        }
    }
}
