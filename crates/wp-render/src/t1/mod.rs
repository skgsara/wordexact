//! WordPerfect 8.1's glyph rasterizer for Type 1 fonts, written from the description in
//! `docs/re/29-glyph-rasterizer.md`. Integers only: 16.16 fixed point on `i32`/`i64`.
//!
//! `rasterize` turns one glyph of a parsed font into a 1-bit bitmap at a whole number of
//! pixels per em. `tests/wp_glyphs.rs` compares the result with bitmaps made by WP itself.

pub mod charstring;
pub(crate) mod contour;
pub mod eexec;
pub mod fill;
pub mod fixed;
pub mod flatten;
pub mod hints;
pub mod parse;
pub mod synth;

use std::collections::BTreeMap;

use charstring::{Event, Program, Pt};
use fixed::{div, floor, mul, round, round_int, Fx, HALF, ONE};
use flatten::DPt;
use hints::{FontHints, Hinter, Scale};
pub use parse::Font;

/// A 1-bit glyph bitmap. Column `left + c`, row `top - 1 - r` (y up, row 0 just above the
/// baseline) is the pixel at column c of bitmap row r; rows are stored top first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Bitmap {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    /// `stride()` bytes per row, most significant bit first.
    pub bits: Vec<u8>,
}

impl Bitmap {
    pub fn blank(left: i32, top: i32, width: u32, height: u32) -> Bitmap {
        let stride = width.div_ceil(8) as usize;
        Bitmap { left, top, width, height, bits: vec![0; stride * height as usize] }
    }

    pub fn stride(&self) -> usize {
        self.width.div_ceil(8) as usize
    }

    pub fn get(&self, col: u32, row: u32) -> bool {
        if col >= self.width || row >= self.height {
            return false;
        }
        let i = row as usize * self.stride() + (col >> 3) as usize;
        self.bits.get(i).is_some_and(|b| b & (0x80 >> (col & 7)) != 0)
    }

    pub fn set(&mut self, col: u32, row: u32) {
        if col >= self.width || row >= self.height {
            return;
        }
        let i = row as usize * self.stride() + (col >> 3) as usize;
        if let Some(b) = self.bits.get_mut(i) {
            *b |= 0x80 >> (col & 7);
        }
    }

    fn from_rows(rows: &BTreeMap<i32, fill::Spans>) -> Bitmap {
        let mut min_c = i32::MAX;
        let mut max_c = i32::MIN;
        for spans in rows.values() {
            for &(a, b) in spans {
                min_c = min_c.min(a);
                max_c = max_c.max(b);
            }
        }
        let (Some((&min_r, _)), Some((&max_r, _))) = (rows.first_key_value(), rows.last_key_value()) else {
            return Bitmap::default();
        };
        if min_c >= max_c {
            return Bitmap::default();
        }
        let width = (max_c as i64 - min_c as i64).clamp(0, 16384) as u32;
        let height = (max_r as i64 - min_r as i64 + 1).clamp(0, 16384) as u32;
        let mut bm = Bitmap::blank(min_c, max_r.saturating_add(1), width, height);
        for (&r, spans) in rows {
            let row = (max_r as i64 - r as i64) as u32;
            for &(a, b) in spans {
                for c in a..b {
                    bm.set((c as i64 - min_c as i64) as u32, row);
                }
            }
        }
        bm
    }

    /// The union of two bitmaps, the second moved by whole pixels.
    pub(crate) fn union(&self, other: &Bitmap, dx: i32, dy: i32) -> Bitmap {
        if other.width == 0 || other.height == 0 {
            return self.clone();
        }
        let (ol, ot) = (other.left.saturating_add(dx), other.top.saturating_add(dy));
        if self.width == 0 || self.height == 0 {
            let mut o = other.clone();
            o.left = ol;
            o.top = ot;
            return o;
        }
        let left = self.left.min(ol);
        let top = self.top.max(ot);
        let right = (self.left as i64 + self.width as i64).max(ol as i64 + other.width as i64);
        let bottom = (self.top as i64 - self.height as i64).min(ot as i64 - other.height as i64);
        let mut out = Bitmap::blank(left, top, (right - left as i64).clamp(0, 16384) as u32, (top as i64 - bottom).clamp(0, 16384) as u32);
        for (bm, l, t) in [(self, self.left, self.top), (other, ol, ot)] {
            for r in 0..bm.height {
                for c in 0..bm.width {
                    if bm.get(c, r) {
                        out.set((l as i64 - left as i64) as u32 + c, (top as i64 - t as i64) as u32 + r);
                    }
                }
            }
        }
        out
    }

    /// Hexadecimal text of every row, for comparison with the reference.
    pub fn hex_rows(&self) -> Vec<String> {
        let stride = self.stride();
        (0..self.height as usize)
            .map(|r| self.bits[r * stride..(r + 1) * stride].iter().map(|b| format!("{b:02X}")).collect())
            .collect()
    }
}

/// The outline of a glyph in device pixels: closed polygons.
struct Outline<'a> {
    hinter: Hinter<'a>,
    tol: Fx,
    contours: Vec<Vec<DPt>>,
    open: Vec<DPt>,
    /// Last point in hinted font units and unhinted font units.
    last: Pt,
    last_raw: Pt,
    /// For the Outline attribute: points are whole pixels and curves go the way of `contour`.
    is_line: bool,
}

impl Outline<'_> {
    fn hinted(&mut self, p: Pt) -> Pt {
        Pt { x: self.hinter.map_x(p.x), y: self.hinter.map_y(p.y) }
    }

    fn device(&self, p: Pt) -> DPt {
        let s = &self.hinter.fh.scale;
        let mut x = self.hinter.fh.across.dev(p.x);
        if s.shear != 0 {
            x = x.saturating_add(mul(p.y, s.shear));
        }
        (x, s.dev(p.y))
    }

    fn finish(&mut self) {
        if !self.open.is_empty() {
            self.contours.push(std::mem::take(&mut self.open));
        }
    }

    fn line_to(&mut self, h: Pt) {
        let d = self.device(h);
        self.open.push(d);
        self.last = h;
    }

    fn curve_to(&mut self, a: Pt, b: Pt, c: Pt) {
        let p0 = self.device(self.last);
        let pts = [p0, self.device(a), self.device(b), self.device(c)];
        if self.is_line {
            contour::curve(pts, &mut self.open);
        } else {
            flatten::flatten(pts, self.tol, &mut self.open);
        }
        self.last = c;
    }

    /// Note 29, section 3.7.
    fn flex(&mut self, reference: Pt, points: [Pt; 6], height: Fx) {
        let fh = self.hinter.fh;
        let r0 = reference;
        let m0 = points[2];
        let r = self.hinted(reference);
        let mut p: Vec<Pt> = points.iter().map(|&q| self.hinted(q)).collect();
        let e = p[5];
        let get = |q: Pt, k: bool| if k { q.y } else { q.x };
        let set = |q: &mut Pt, k: bool, v: Fx| if k { q.y = v } else { q.x = v };
        // k: true = y is the axis of the bump.
        let k = (r.y - p[2].y).abs() > (r.x - p[2].x).abs();
        let s = if k { fh.scale } else { fh.across };
        let (ek, mk) = (get(e, k), get(p[2], k));
        if ek != mk {
            let t = div(get(r, k) - ek, mk - ek).abs();
            let bump = s.dev(round(get(m0, k) - get(r0, k))).abs();
            if (bump as i64) * 100 < height as i64 {
                p[2] = r;
                for i in [0, 1, 3, 4] {
                    let v = get(p[i], k);
                    set(&mut p[i], k, ek + mul(v - ek, t));
                }
            }
        }
        let (rk, mk) = (get(r, k), get(p[2], k));
        if (mk - rk).abs() > 66 {
            let mut q = round(s.dev(round(mk - rk)));
            if q.abs() < ONE {
                q = if mk - rk < 0 { -ONE } else { ONE };
            }
            let mut y = s.dev(rk) - HALF + q;
            if y & 0xFFFF != 0 {
                y = 2 * floor(y) + ONE - y;
            }
            y += HALF;
            let shift = s.inv(y) - mk;
            for i in [1, 2, 3] {
                let v = get(p[i], k);
                set(&mut p[i], k, v + shift);
            }
        }
        if e.x == p[2].x || e.y == p[2].y {
            self.line_to(e);
        } else {
            self.curve_to(p[0], p[1], p[2]);
            self.curve_to(p[3], p[4], p[5]);
        }
        self.last_raw = points[5];
    }
}

/// Run the events of a glyph through the hints. `None` asks for a second try without step 1
/// of section 3.6 (a hint replacement came after that step had moved a stem).
fn outline(prog: &Program, fh: &FontHints, spread: bool, is_line: bool) -> Option<Vec<Vec<DPt>>> {
    let mut o = Outline {
        hinter: Hinter::new(fh, spread),
        tol: fh.tolerance,
        contours: Vec::new(),
        open: Vec::new(),
        last: Pt::default(),
        last_raw: Pt::default(),
        is_line,
    };
    for ev in &prog.events {
        match *ev {
            Event::HStem(lo, hi) => o.hinter.add_hstem(lo, hi),
            Event::VStem(lo, hi) => o.hinter.add_vstem(lo, hi),
            Event::HStem3(e) => o.hinter.add_stem3(true, e),
            Event::VStem3(e) => o.hinter.add_stem3(false, e),
            Event::Replace => {
                if o.hinter.moved {
                    return None;
                }
                o.hinter.replace();
            }
            Event::Move(p) => {
                o.finish();
                let h = o.hinted(p);
                o.line_to(h);
                o.last_raw = p;
            }
            Event::Line(p) => {
                let h = o.hinted(p);
                o.line_to(h);
                o.last_raw = p;
            }
            Event::Curve(a, b, c) => {
                let (ha, hb, hc) = (o.hinted(a), o.hinted(b), o.hinted(c));
                o.curve_to(ha, hb, hc);
                o.last_raw = c;
            }
            Event::Flex { reference, points, height } => o.flex(reference, points, height),
            Event::Close => o.finish(),
        }
    }
    o.finish();
    Some(o.contours)
}

/// A font at one size: the size-dependent values are worked out once.
pub struct SizedFont<'a> {
    pub font: &'a Font,
    pub hints: FontHints,
    /// Run the clean-up of small sizes (note 29, section 4.4).
    pub clean: bool,
}

impl<'a> SizedFont<'a> {
    /// `ppem` whole pixels per em; `slanted` = synthetic italic. `None` outside 1..=400.
    pub fn new(font: &'a Font, ppem: u32, slanted: bool) -> Option<SizedFont<'a>> {
        if ppem > MAX_PPEM {
            return None;
        }
        Some(Self::at(font, Scale::new(ppem, slanted)?))
    }

    /// At a scale that need not be a whole number of pixels per em.
    pub fn at(font: &'a Font, scale: Scale) -> SizedFont<'a> {
        SizedFont { font, hints: FontHints::new(&font.private, scale), clean: true }
    }

    /// Letters of a picture, `across` and `up` thousandths of a pixel per em. What depends on the size as a
    /// whole goes by the larger of the two (note 29, section 9.16).
    pub fn stretched(font: &'a Font, across: u32, up: u32) -> Option<SizedFont<'a>> {
        if across.max(up) > MAX_PPEM * 1000 {
            return None;
        }
        let larger = Scale::exact(across.max(up), false)?;
        let at = |em: u32| Scale::exact(em, false).map(|s| Scale { m: s.m, inv_m: s.inv_m, ..larger });
        let hints = FontHints::stretched(&font.private, at(up)?, at(across)?);
        Some(SizedFont { font, hints, clean: true })
    }

    fn simple(&self, prog: &Program) -> Bitmap {
        let contours = self.polygons_of(prog, false).unwrap_or_default();
        let mode = fill::Mode {
            all_vertices: self.hints.scale.dense,
            thin: self.hints.thin.then_some(self.hints.std_width),
            clean: self.hints.scale.small && self.clean,
        };
        Bitmap::from_rows(&fill::fill(&contours, mode))
    }

    /// The hinted outline of a simple glyph as closed polygons in pixels (for study and tests).
    pub fn polygons(&self, glyph: &str) -> Option<Vec<Vec<DPt>>> {
        self.polygons_of(&charstring::interpret(self.font, glyph)?, false)
    }

    fn polygons_of(&self, prog: &Program, is_line: bool) -> Option<Vec<Vec<DPt>>> {
        outline(prog, &self.hints, true, is_line).or_else(|| outline(prog, &self.hints, false, is_line))
    }

    /// The glyph as a line along its contours (the Outline attribute).
    pub fn contour(&self, glyph: &str) -> Option<Bitmap> {
        let prog = charstring::interpret(self.font, glyph)?;
        self.composed(&prog, |p| self.polygons_of(p, true).and_then(|c| contour::draw(&c)).unwrap_or_default())
    }

    /// The bitmap of the glyph called `glyph`; `None` when the font has no such glyph.
    pub fn rasterize(&self, glyph: &str) -> Option<Bitmap> {
        let prog = charstring::interpret(self.font, glyph)?;
        self.composed(&prog, |p| self.simple(p))
    }

    /// An accented letter is two glyphs; `draw` draws one.
    fn composed(&self, prog: &Program, draw: impl Fn(&Program) -> Bitmap) -> Option<Bitmap> {
        let Some(seac) = prog.seac else { return Some(draw(prog)) };
        // Section 3.8: base and accent on their own, the accent moved by whole pixels.
        let base = Font::standard_name(seac.base).and_then(|n| charstring::interpret(self.font, n));
        let accent = Font::standard_name(seac.accent).and_then(|n| charstring::interpret(self.font, n));
        let (mx, m) = (self.hints.across.m, self.hints.scale.m);
        let base_bm = base.filter(|p| p.seac.is_none()).map(|p| draw(&p)).unwrap_or_default();
        let accent_bm = accent.filter(|p| p.seac.is_none()).map(|p| draw(&p)).unwrap_or_default();
        let dx = round_int(mul(seac.adx.saturating_sub(seac.asb).saturating_add(prog.sbx), mx));
        let dy = round_int(mul(seac.ady, m));
        Some(base_bm.union(&accent_bm, dx, dy))
    }

    /// Advance width of the glyph in font units (fixed point).
    pub fn advance(&self, glyph: &str) -> Option<Fx> {
        charstring::interpret(self.font, glyph).map(|p| p.wx)
    }
}

/// Above this many pixels per em WP 8.1 uses another path (note 29, section 7).
pub const MAX_PPEM: u32 = 400;

/// One glyph of `font` at `ppem` pixels per em.
pub fn rasterize(font: &Font, glyph: &str, ppem: u32, slanted: bool) -> Option<Bitmap> {
    SizedFont::new(font, ppem, slanted)?.rasterize(glyph)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundled_fonts::FACES;

    fn bundled(i: usize) -> Font {
        Font::parse(FACES[i].pfb).expect("bundled font parses")
    }

    #[test]
    fn every_bundled_font_parses_with_its_private_values() {
        for (i, face) in FACES.iter().enumerate() {
            let font = Font::parse(face.pfb).unwrap_or_else(|| panic!("face {i} does not parse"));
            assert!(!font.font_name.is_empty(), "face {i}");
            let p = &font.private;
            assert!(p.blue_values.len() >= 4 && p.blue_values.len() % 2 == 0, "face {i}: {:?}", p.blue_values);
            assert!(p.std_hw.is_some() && p.std_vw.is_some(), "face {i}");
            assert_eq!(p.len_iv, 4, "face {i}");
            assert!(font.subrs.len() >= 4, "face {i}: {} subrs", font.subrs.len());
            for name in ["space", "A", "g", "at", "quoteright"] {
                assert!(font.charstrings.contains_key(name), "face {i} lacks {name}");
            }
        }
        // Termes: baseline zone first, standard stems of a text face.
        let termes = bundled(0);
        assert_eq!(termes.font_name, "TeXGyreTermes-Regular");
        assert!(termes.private.blue_values[0] < 0 && termes.private.blue_values[1] == 0);
        assert!(termes.private.std_vw.unwrap() > termes.private.std_hw.unwrap());
    }

    #[test]
    fn every_charstring_of_the_bundled_fonts_runs() {
        for (i, face) in FACES.iter().enumerate() {
            let font = Font::parse(face.pfb).unwrap();
            for name in font.charstrings.keys() {
                let prog = charstring::interpret(&font, name).unwrap_or_else(|| panic!("face {i} glyph {name}"));
                assert!(prog.wx >= 0, "face {i} glyph {name}: wx {}", prog.wx);
            }
        }
        // Courier's width is 600 for every glyph; an H is drawn with straight lines only.
        let cursor = bundled(8);
        assert_eq!(charstring::interpret(&cursor, "space").unwrap().wx, 600 * ONE);
        let heros = bundled(4);
        let h = charstring::interpret(&heros, "H").unwrap();
        assert!(h.events.iter().any(|e| matches!(e, Event::VStem(..) | Event::VStem3(..))));
        assert!(h.events.iter().filter(|e| matches!(e, Event::Line(_))).count() >= 10);
        assert!(!h.events.iter().any(|e| matches!(e, Event::Curve(..))));
        let o = charstring::interpret(&heros, "o").unwrap();
        assert!(o.events.iter().filter(|e| matches!(e, Event::Curve(..))).count() >= 8);
        assert_eq!(o.events.iter().filter(|e| matches!(e, Event::Close)).count(), 2);
    }

    #[test]
    fn pixels_per_em_follow_the_one_sixth_rule() {
        // e = 12.8056 gives 12, e = 12.8333 gives 13 (note 29, section 2.1).
        assert_eq!(Scale::ppem_for(461, 100), 12);
        assert_eq!(Scale::ppem_for(462, 100), 13);
        assert_eq!(Scale::ppem_for(600, 300), 50);
        let s = Scale::new(12, false).unwrap();
        assert_eq!(s.m, 786);
        assert!(s.small && s.dense && s.use_hints);
        let s = Scale::new(33, false).unwrap();
        assert!(!s.small && s.dense);
        assert!(!Scale::new(50, false).unwrap().dense);
        // The slanted em is longer: 33 pixels per em already count as more than 34.
        assert!(!Scale::new(33, true).unwrap().dense);
        assert!(!Scale::new(3, false).unwrap().use_hints);
    }

    #[test]
    fn a_sans_serif_capital_i_is_a_rectangle_of_whole_pixels() {
        let heros = bundled(4);
        for ppem in [12u32, 16, 25, 33, 50, 100] {
            let bm = rasterize(&heros, "I", ppem, false).unwrap();
            assert!(bm.width >= 1 && bm.height >= 8, "{ppem}: {bm:?}");
            // Sits on the baseline, and every row has the same ink.
            assert_eq!(bm.top, bm.height as i32, "{ppem}");
            let rows = bm.hex_rows();
            assert!(rows.iter().all(|r| r == &rows[0]), "{ppem}: {rows:?}");
            for c in 0..bm.width {
                assert!(bm.get(c, 0), "{ppem}: column {c}");
            }
            // Cap height 729 units, rounded to whole pixels by the alignment zone.
            let cap = (729 * ppem as i32 + 500) / 1000;
            assert!((bm.height as i32 - cap).abs() <= 1, "{ppem}: height {} for cap {cap}", bm.height);
        }
    }

    #[test]
    fn round_letters_keep_their_counter_and_touch_the_baseline() {
        for face in [0usize, 4, 8] {
            let font = bundled(face);
            for ppem in [12u32, 25, 50] {
                let bm = rasterize(&font, "o", ppem, false).unwrap();
                assert!(bm.width >= 4 && bm.height >= 4, "face {face} {ppem}");
                // White in the middle, ink in the middle of the left and right sides.
                let (cx, cy) = (bm.width / 2, bm.height / 2);
                assert!(!bm.get(cx, cy), "face {face} {ppem}: counter filled");
                assert!((0..cx).any(|c| bm.get(c, cy)) && (cx..bm.width).any(|c| bm.get(c, cy)));
                // The bottom is at or just below the baseline (overshoot of at most a pixel).
                let bottom = bm.top - bm.height as i32;
                assert!((-1..=0).contains(&bottom), "face {face} {ppem}: bottom {bottom}");
                // No row and no column is empty: the outline is closed.
                for r in 0..bm.height {
                    assert!((0..bm.width).any(|c| bm.get(c, r)), "face {face} {ppem}: row {r}");
                }
            }
        }
    }

    /// One number for all ASCII glyphs of the three bundled regular faces at sizes of every mode.
    /// It is the same on every platform; a change means the bitmaps changed.
    #[test]
    fn bitmaps_of_the_bundled_fonts_are_pinned() {
        let mut text = String::new();
        for face in [0usize, 4, 8] {
            let font = bundled(face);
            for ppem in [5u32, 12, 14, 16, 25, 33, 50, 120] {
                let sized = SizedFont::new(&font, ppem, false).unwrap();
                for code in 33u8..=126 {
                    let name = parse::wp_latin_glyph_name(code).unwrap();
                    let bm = sized.rasterize(name).unwrap();
                    text.push_str(&format!("{face} {ppem} {code} {} {} {}\n", bm.left, bm.top, bm.hex_rows().join("/")));
                }
            }
        }
        // A slanted face too.
        let font = bundled(0);
        let sized = SizedFont::new(&font, 16, true).unwrap();
        for name in ["H", "o", "g"] {
            let bm = sized.rasterize(name).unwrap();
            text.push_str(&format!("slanted {name} {} {} {}\n", bm.left, bm.top, bm.hex_rows().join("/")));
        }
        assert_eq!(wp_core::sha256_hex(text.as_bytes()), "89d65b64cecd6edf25103815e5b95dae3b59210f3a6414e0715f9ecf03c547ab");
    }

    #[test]
    fn small_sizes_are_cleaned_up() {
        // With the clean-up off, small sizes keep corner pixels; large sizes never differ.
        let font = bundled(0);
        let count = |ppem: u32, clean: bool| -> u32 {
            let mut sized = SizedFont::new(&font, ppem, false).unwrap();
            sized.clean = clean;
            (33u8..=126)
                .map(|code| {
                    let bm = sized.rasterize(parse::wp_latin_glyph_name(code).unwrap()).unwrap();
                    bm.bits.iter().map(|b| b.count_ones()).sum::<u32>()
                })
                .sum()
        };
        assert_ne!(count(14, true), count(14, false));
        assert_eq!(count(25, true), count(25, false));
    }

    #[test]
    fn a_stem_without_width_keeps_no_width() {
        // Its place is fitted like that of a one-pixel stem, but nothing is drawn wider.
        let font = bundled(4);
        for ppem in [14u32, 25, 35] {
            let scale = Scale::new(ppem, false).unwrap();
            let fh = FontHints::new(&font.private, scale);
            let mut h = Hinter::new(&fh, true);
            let x = fixed::from_int(412);
            h.add_vstem(x, x);
            let at = scale.dev(h.map_x(x));
            let want = floor(scale.dev(x)) + HALF;
            assert!((at - want).abs() <= 64, "{ppem}: {at} for {want}");
        }
    }

    #[test]
    fn glyphs_without_ink_and_missing_glyphs() {
        let font = bundled(0);
        let space = rasterize(&font, "space", 50, false).unwrap();
        assert_eq!((space.width, space.height), (0, 0));
        assert!(rasterize(&font, "no-such-glyph", 50, false).is_none());
        assert!(rasterize(&font, "A", 0, false).is_none());
        assert!(rasterize(&font, "A", MAX_PPEM + 1, false).is_none());
    }

    #[test]
    fn a_synthetic_slant_leans_to_the_right() {
        let heros = bundled(4);
        let upright = rasterize(&heros, "I", 50, false).unwrap();
        let slanted = rasterize(&heros, "I", 50, true).unwrap();
        assert_eq!(slanted.height, upright.height);
        assert!(slanted.width > upright.width);
        let first = |bm: &Bitmap, row: u32| (0..bm.width).find(|&c| bm.get(c, row)).unwrap() as i32 + bm.left;
        // The top row starts further right than the bottom row; the foot stays where it was.
        assert!(first(&slanted, 0) > first(&slanted, slanted.height - 1) + 4);
        assert_eq!(first(&slanted, slanted.height - 1), first(&upright, upright.height - 1));
    }
}
