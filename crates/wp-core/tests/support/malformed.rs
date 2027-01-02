//! Seeds and a deterministic mutator for the malformed-input tests of `wp-core` and `wp-render`.

use wp_core::{
    encode_baseline_jpeg_rgb, encode_wpg1, encode_wpg2, encrypt_wpd_bytes, export_html, export_rtf,
    wrap_ole2_wpd_stream, Attribute, DecodedRaster, Document, Token, VectorGraphic,
    VectorPrimitive,
};

/// Small xorshift generator so every platform replays the same cases.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) % n.max(1) as u64) as usize
    }
}

const NUMBERS: [&[u8]; 6] = [b"99999999999999", b"-9223372036854775", b"0", b"65535", b"4096", b"-1"];

/// Apply 1..=8 byte edits: overwrite, boundary values, truncate, duplicate, delete, replace a number.
pub fn mutate(seed: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut b = seed.to_vec();
    for _ in 0..=rng.below(8) {
        if b.is_empty() {
            break;
        }
        // Headers decide sizes and offsets, so half of the edits land in the first 128 bytes.
        let span = if rng.below(2) == 0 { b.len().min(128) } else { b.len() };
        let i = rng.below(span);
        match rng.below(10) {
            0..=2 => b[i] = rng.below(256) as u8,
            3 => b[i] = [0, 0xFF, 0x7F, 0x80][rng.below(4)],
            4 | 5 => {
                let v = [u32::MAX, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF, 4096][rng.below(5)];
                for (k, x) in v.to_le_bytes().into_iter().take(1 << rng.below(3)).enumerate() {
                    if let Some(slot) = b.get_mut(i + k) {
                        *slot = x;
                    }
                }
            }
            6 => b.truncate(i),
            7 => {
                let end = (i + 1 + rng.below(48)).min(b.len());
                let copy = b[i..end].repeat(1 + rng.below(8));
                b.splice(i..i, copy);
            }
            8 => {
                let end = (i + 1 + rng.below(24)).min(b.len());
                b.drain(i..end);
            }
            _ => {
                let digits = b[i..].iter().position(u8::is_ascii_digit).map(|p| p + i);
                if let Some(s) = digits {
                    let len = b[s..].iter().take_while(|c| c.is_ascii_digit()).count();
                    b.splice(s..s + len, NUMBERS[rng.below(NUMBERS.len())].iter().copied());
                }
            }
        }
    }
    if b.starts_with(b"\x89PNG") && rng.below(4) > 0 {
        repair_png_checksums(&mut b);
    }
    b
}

/// Without this nearly every PNG mutation would stop at the chunk checksum.
fn repair_png_checksums(b: &mut [u8]) {
    let mut pos = 8usize;
    while let Some(len) = b.get(pos..pos + 4) {
        let len = u32::from_be_bytes(len.try_into().unwrap()) as usize;
        let Some(crc_at) = pos.checked_add(8 + len).filter(|&e| e + 4 <= b.len()) else {
            return;
        };
        let mut crc = u32::MAX;
        for &byte in &b[pos + 4..crc_at] {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
        }
        b[crc_at..crc_at + 4].copy_from_slice(&(!crc).to_be_bytes());
        pos = crc_at + 4;
    }
}

fn rgb_pattern(w: usize, h: usize) -> Vec<u8> {
    (0..w * h)
        .flat_map(|i| [(i * 7) as u8, (i * 13 / w) as u8, (i ^ (i >> 3)) as u8])
        .collect()
}

pub fn bmp(bpp: u16, compression: u32, w: i32, h: i32, pixels: &[u8]) -> Vec<u8> {
    let colors = if bpp <= 8 { 1u32 << bpp } else { 0 };
    let offset = 54 + colors * 4;
    let mut b = b"BM".to_vec();
    b.extend((offset + pixels.len() as u32).to_le_bytes());
    b.extend([0; 4]);
    b.extend(offset.to_le_bytes());
    b.extend(40u32.to_le_bytes());
    b.extend(w.to_le_bytes());
    b.extend(h.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(bpp.to_le_bytes());
    b.extend(compression.to_le_bytes());
    b.extend([0; 20]);
    b.extend((0..colors).flat_map(|i| [i as u8, (i * 3) as u8, 255 - i as u8, 0]));
    b.extend(pixels);
    b
}

/// Little-endian TIFF with `tags` as `(tag, type, count, value)`; pixel data starts at offset 8.
pub fn tiff(pixels: &[u8], tags: &[(u16, u16, u32, u32)]) -> Vec<u8> {
    let mut b = b"II*\0".to_vec();
    b.extend((8 + pixels.len() as u32).to_le_bytes());
    b.extend(pixels);
    b.extend((tags.len() as u16).to_le_bytes());
    for &(tag, typ, count, value) in tags {
        b.extend(tag.to_le_bytes());
        b.extend(typ.to_le_bytes());
        b.extend(count.to_le_bytes());
        b.extend(value.to_le_bytes());
    }
    b.extend([0; 4]);
    b
}

fn tiff_image(w: u32, h: u32, spp: u32, photometric: u32, compression: u32, data: &[u8]) -> Vec<u8> {
    tiff(
        data,
        &[
            (256, 4, 1, w),
            (257, 4, 1, h),
            (258, 3, 1, 8),
            (259, 3, 1, compression),
            (262, 3, 1, photometric),
            (273, 4, 1, 8),
            (277, 3, 1, spp),
            (278, 4, 1, h),
            (279, 4, 1, data.len() as u32),
            (317, 3, 1, 1),
        ],
    )
}

fn png(color: png::ColorType, w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(color);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().unwrap();
    writer.write_image_data(data).unwrap();
    writer.finish().unwrap();
    out
}

pub fn vector_scene() -> VectorGraphic {
    let (fill_rgb, stroke_rgb) = (Some([200, 30, 30]), Some([0, 0, 90]));
    let raster = DecodedRaster::try_new(4, 2, vec![128; 32]).unwrap();
    VectorGraphic {
        width_wpu: 2400,
        height_wpu: 1800,
        bg_rgb: Some([250, 250, 255]),
        primitives: vec![
            VectorPrimitive::Line {
                x0: 10, y0: 20, x1: 2000, y1: 900, stroke_rgb: [0; 3], stroke_wpu: 24, dashed: true,
            },
            VectorPrimitive::Rect {
                x: 100, y: 120, w: 600, h: 400, radius_wpu: 60, fill_rgb, stroke_rgb, stroke_wpu: 12,
            },
            VectorPrimitive::Ellipse {
                cx: 1500, cy: 600, rx: 250, ry: 150, fill_rgb, stroke_rgb, stroke_wpu: 12,
            },
            VectorPrimitive::Arc {
                cx: 900, cy: 900, rx: 300, ry: 200, start_deg10: 300, end_deg10: 1900, pie: true,
                fill_rgb, stroke_rgb, stroke_wpu: 12,
            },
            VectorPrimitive::Polygon {
                points: vec![[0, 0], [500, 90], [300, 700]], closed: true, fill_rgb, stroke_rgb,
                stroke_wpu: 20,
            },
            VectorPrimitive::PolyCurve {
                start: [50, 60], segments: vec![[100, 0, 200, 300, 400, 400]], closed: true, fill_rgb,
                stroke_rgb, stroke_wpu: 12,
            },
            VectorPrimitive::Text {
                x: 200, y: 1500, text: "Hello WPG".into(), size_50pt: 600, rgb: [0; 3], outline_rgb: None, bold: true,
            },
            VectorPrimitive::Raster { x: 1200, y: 1200, w: 400, h: 200, raster },
        ],
        meta_json: Some("{\"kind\":\"test\"}".into()),
    }
}

/// WPG 1.0 file whose records are `(type, body)`.
pub fn wpg1(records: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut b = b"\xFFWPC\x10\0\0\0\x01\x16\x01\0\0\0\0\0".to_vec();
    b.extend([0x0F, 6, 1, 0, 0x60, 9, 8, 7]);
    for (rt, body) in records {
        assert!(body.len() < 0xFF);
        b.extend([*rt, body.len() as u8]);
        b.extend(body);
    }
    b.extend([0x10, 0]);
    b
}

/// Body of a WPG 1.0 type 1 bitmap record.
pub fn wpg1_bitmap_body(w: u16, h: u16, bpp: u16, rle: &[u8]) -> Vec<u8> {
    let mut b: Vec<u8> = [w, h, bpp, 75, 75].into_iter().flat_map(u16::to_le_bytes).collect();
    b.extend(rle);
    b
}

pub fn image_seeds() -> Vec<(&'static str, Vec<u8>)> {
    let rgb = rgb_pattern(16, 12);
    let gray = &rgb[..16 * 12];
    let rgba: Vec<u8> = rgb.chunks(3).flat_map(|p| [p[0], p[1], p[2], p[1]]).collect();
    let packbits: Vec<u8> = rgb.chunks(48).flat_map(|r| [&[47u8][..], r].concat()).collect();
    // LZW codes (9 bits each): Clear, 7, 7, 258, EOI.
    let lzw = [0x80, 0x01, 0xC0, 0xF0, 0x28, 0x08];
    let eps: &[u8] = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 144 72\n%%BeginPreview: 8 2 1 1\n% FF00\n\
        %%EndPreview\ngsave 0 0 0.8 setrgbcolor 2 setlinewidth 1.5 2 scale 3 4 translate\n\
        10 10 80 40 rectfill 1 1 5 5 rectstroke\nnewpath 10 10 moveto 5 6 rmoveto 20 30 lineto 4 4 rlineto\n\
        1 2 3 4 5 6 curveto 30 30 9 0 270 arc closepath fill (te(x)t) show grestore 0.5 setgray\n";
    let tiny_tiff = tiff_image(16, 12, 3, 2, 1, &rgb);
    let mut dos_eps = b"\xC5\xD0\xD3\xC6".to_vec();
    let ps: &[u8] = b"%!PS\n%%BoundingBox: 0 0 9 9\n";
    for v in [30, ps.len() as u32, 0, 0, 30 + ps.len() as u32, tiny_tiff.len() as u32] {
        dos_eps.extend(v.to_le_bytes());
    }
    dos_eps.extend([0xFF, 0xFF]);
    dos_eps.extend(ps);
    dos_eps.extend(&tiny_tiff);
    let wpg1_bitmap = wpg1(&[
        (0x0E, vec![0, 0, 2, 0, 9, 8, 7, 6, 5, 4]),
        (0x0B, wpg1_bitmap_body(16, 8, 4, &[0x88, 0x21, 0, 0, 3, 0x04, 1, 2, 3, 4, 0, 9, 0x77, 0x80, 5])),
        (0x12, [vec![0; 4], vec![4, 0], (0..16).collect()].concat()),
        (0x05, vec![2, 0, 1, 0, 1, 0, 200, 0, 200, 0]),
    ]);
    vec![
        ("wpg1", encode_wpg1(&vector_scene())),
        ("wpg1-bitmap", wpg1_bitmap),
        ("wpg2", encode_wpg2(&vector_scene())),
        ("png-rgb", png(png::ColorType::Rgb, 16, 12, &rgb)),
        ("png-gray", png(png::ColorType::Grayscale, 16, 12, gray)),
        ("bmp24", bmp(24, 0, 16, 12, &rgb)),
        ("bmp4", bmp(4, 0, 16, -12, &rgb[..96])),
        ("bmp-rle8", bmp(8, 1, 16, 12, &[4, 9, 0, 3, 1, 2, 3, 0, 0, 0, 0, 2, 2, 1, 5, 7, 0, 1])),
        ("bmp-rle4", bmp(4, 2, 16, 12, &[5, 0x12, 0, 5, 0x12, 0x34, 0x50, 0, 0, 0, 0, 2, 1, 1, 3, 0x77, 0, 1])),
        ("jpeg", encode_baseline_jpeg_rgb(16, 12, &rgb).unwrap()),
        ("tiff-raw", tiny_tiff),
        ("tiff-rgba", tiff_image(16, 12, 4, 2, 1, &rgba)),
        ("tiff-packbits", tiff_image(16, 12, 3, 2, 32773, &packbits)),
        ("tiff-lzw", tiff_image(4, 1, 1, 1, 5, &lzw)),
        ("eps", eps.to_vec()),
        ("eps-dos", dos_eps),
    ]
}

/// OLE2 v3 container holding `data` as an unnamed small stream: sector 0 = FAT, 1 = directory,
/// 2 = mini-FAT, 3.. = mini-stream.
pub fn ole2_with_mini_stream(data: &[u8]) -> Vec<u8> {
    const END: u32 = 0xFFFF_FFFE;
    let chain = |b: &mut Vec<u8>, first: usize, count: usize| {
        for i in 1..=count {
            let next = if i == count { END } else { (first + i) as u32 };
            b.extend(next.to_le_bytes());
        }
    };
    let minis = data.len().div_ceil(64);
    let sectors = minis.div_ceil(8);
    assert!(minis <= 128 && sectors + 3 <= 128);

    let mut b = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1".to_vec();
    b.resize(76, 0);
    b[30] = 9;
    b[32] = 6;
    for (at, v) in [(44, 1), (48, 1), (56, 4096), (60, 2), (64, 1), (68, END), (76, 0u32)] {
        b.resize(b.len().max(at + 4), 0);
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    b.resize(512, 0xFF);

    b.extend(0xFFFF_FFFDu32.to_le_bytes());
    b.extend(END.to_le_bytes());
    b.extend(END.to_le_bytes());
    chain(&mut b, 3, sectors);
    b.resize(1024, 0xFF);

    for (name, kind, start, size) in [("Root Entry", 5, 3, minis * 64), ("Doc", 2, 0, data.len())] {
        let mut e = vec![0u8; 128];
        for (i, u) in name.encode_utf16().enumerate() {
            e[i * 2..i * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        e[64] = (name.len() * 2 + 2) as u8;
        e[66] = kind;
        e[116..120].copy_from_slice(&(start as u32).to_le_bytes());
        e[120..124].copy_from_slice(&(size as u32).to_le_bytes());
        b.extend(e);
    }
    b.resize(1536, 0);

    chain(&mut b, 0, minis);
    b.resize(2048, 0xFF);
    b.extend(data);
    b.resize(2048 + sectors * 512, 0);
    b
}

pub fn document_seeds() -> Vec<(&'static str, Vec<u8>)> {
    let mut doc = Document::new();
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_str("Title \u{e9}\u{4e2d}");
    doc.toggle_attribute(Attribute::Bold);
    doc.insert_font_face("Helvetica", Some(700));
    doc.insert_text_color(9, 8, 7);
    let cell = |c| vec![Token::Char(c)];
    doc.insert_table(2, 2, None, &[cell('A'), cell('B'), cell('C'), cell('D')], None);
    let wpd = doc.to_wpd_bytes();

    let ole2 = wrap_ole2_wpd_stream(&wpd);
    let ole2_mini = ole2_with_mini_stream(&wpd);

    let mut wp5 = b"\xFFWPC\x10\0\0\0\x01\x0A\0\x01\0\0\0\0".to_vec();
    wp5.extend(b"Hi\xC3\x0Cbold\xC4\x0C\x0D\xC0\x21\x01\xC0\x0A");
    wp5.extend([0xD0, 1, 12, 0, 0, 0, 0, 0, 0xB0, 4, 0xB0, 4, 12, 0, 1, 0xD0]);
    wp5.extend([0xC1, 0, 1, 2, 3, 4, 5, 6, 0xC1, b'x']);

    let html = b"<html><title>T</title><meta name=author content='A'><h1 style='color:#010203'>H</h1>\
        <p style=\"font-size:12.5pt;font-family:Arial;text-align:center\">a &lt; b &#65; &#x42;</p><ol><li>1</ol>\
        <table><tr><td colspan=2>x<td rowspan=\"3\">y</td></tr><tr><td>z</td></tr></table>\
        <a href=http://x/>l</a><script>1<2</script> tail";
    let rtf = b"{\\rtf1\\ansi{\\fonttbl{\\f0 Times;}{\\f1 Arial;}}{\\colortbl;\\red9\\green8\\blue7;}\
        {\\info{\\title T}}\\paperw12240\\paperh15840\\margl1440\\sl360 {\\header h}\\pard\\qc\\f1\\fs24\\cf1 \
        \\b Hello\\b0\\u8364?\\'e9\\par\\trowd\\cellx2000 a\\cell b\\cell\\row\\pard {\\*\\x y} end\\par}";
    vec![
        ("ole2", ole2),
        ("ole2-mini", ole2_mini),
        ("wp5", encrypt_wpd_bytes(&wp5, "KEY").unwrap()),
        ("wp5-plain", wp5),
        ("wp42", b"\x9DHi\x9E\x0AOK\xC3ab\xC3\x83c\x94u\x95\xA9\xAA\x0C".to_vec()),
        ("rtf", rtf.to_vec()),
        ("rtf-export", export_rtf(&doc)),
        ("html", html.to_vec()),
        ("html-export", export_html(&doc)),
    ]
}
