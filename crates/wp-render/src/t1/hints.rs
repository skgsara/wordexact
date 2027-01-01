//! Scale, alignment zones, standard widths and stems (note 29, sections 2 and 3).
//!
//! Stem work is done in font units; positions are found in pixels and converted back.

use super::fixed::{div, floor, mul, round, round_int, Fx, HALF, ONE};
use super::parse::Private;

/// 0.3516 px: the distance within which a width follows a standard width.
const SNAP: Fx = 23040;

/// Everything that depends on the size only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scale {
    /// Pixels per font unit.
    pub m: Fx,
    /// Font units per pixel.
    pub inv_m: Fx,
    /// Pixels per em; with a synthetic slant the longer em of note 29, section 5.1.
    pub em: Fx,
    pub use_hints: bool,
    pub small: bool,
    pub dense: bool,
    /// Shear of the synthetic italic: pixels of x per font unit of y (0 = upright).
    pub shear: Fx,
}

impl Scale {
    /// `ppem` whole pixels per em, 1..=400.
    pub fn new(ppem: u32, slanted: bool) -> Option<Scale> {
        Self::exact(ppem.checked_mul(1000)?, slanted)
    }

    /// The same for a size that is no whole number of pixels: `em_1000` thousandths of a pixel per em.
    pub fn exact(em_1000: u32, slanted: bool) -> Option<Scale> {
        if em_1000 == 0 || em_1000 > 2_000_000 {
            return None;
        }
        let m = ((65536i64 * em_1000 as i64 + 500_000) / 1_000_000) as Fx;
        if m < 2 {
            return None;
        }
        let mut em = 1000i64 * m as i64;
        let mut shear = 0;
        if slanted {
            // C = round(ppem * 15.2961), in 1/65536 px per unit.
            shear = ((em_1000 as i64 * 152961 + 5_000_000) / 10_000_000) as Fx;
            em += mul((1000i64 * shear as i64).min(i32::MAX as i64) as Fx, 22046) as i64;
        }
        let em = em.min(i32::MAX as i64) as Fx;
        Some(Scale {
            m,
            inv_m: div(ONE, m),
            em,
            use_hints: em >= 4 * ONE,
            small: em > 6 * ONE + HALF && em < 17 * ONE + HALF,
            dense: em < 34 * ONE,
            shear,
        })
    }

    /// Whole pixels per em of a size in 1/50 pt at `dpi` dots per inch: `floor(e + 1/6)`.
    pub fn ppem_for(size_50pt: u32, dpi: u32) -> u32 {
        ((size_50pt as u64 * dpi as u64 + 600) / 3600).min(u32::MAX as u64) as u32
    }

    /// Font units to pixels.
    pub fn dev(&self, v: Fx) -> Fx {
        mul(v, self.m)
    }

    /// Pixels to font units.
    pub fn inv(&self, d: Fx) -> Fx {
        mul(d, self.inv_m)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Zone {
    pub lo: Fx,
    pub hi: Fx,
    pub d_lo: Fx,
    pub d_hi: Fx,
    pub bottom: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Master,
    /// Ratio q and limit L.
    Follower(Fx, Fx),
    /// Too wide to be a master (above 255 px).
    Plain,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WidthTable {
    /// Font width, device width, class; ascending.
    entries: Vec<(Fx, Fx, Class)>,
}

impl Default for Class {
    fn default() -> Self {
        Class::Plain
    }
}

impl WidthTable {
    fn build(std: Option<Fx>, snap: &[Fx], scale: &Scale) -> (WidthTable, Fx) {
        let std_w = std.unwrap_or(0);
        let mut widths: Vec<Fx> = snap.to_vec();
        if std.is_some() {
            widths.push(std_w);
        }
        widths.sort_unstable();
        widths.dedup();
        let std_dev = scale.dev(std_w);
        if widths.is_empty() || std.is_none() {
            return (WidthTable::default(), std_dev);
        }
        if std_dev < ONE + HALF || widths.len() == 1 {
            let class = if std_dev > 255 * ONE { Class::Plain } else { Class::Master };
            let t = WidthTable { entries: vec![(std_w, std_dev, class)] };
            return (t.usable(), std_dev);
        }
        let n = widths.len();
        let dev: Vec<Fx> = widths.iter().map(|&w| scale.dev(w)).collect();
        let mut class: Vec<Option<Class>> = vec![None; n];
        let std_i = widths.iter().position(|&w| w == std_w).unwrap_or(0);
        class[std_i] = Some(Class::Master);
        let classify = |i: usize, g: Fx| -> Class {
            if g > SNAP {
                if dev[i] > 255 * ONE { Class::Plain } else { Class::Master }
            } else {
                let q = div(SNAP, g);
                Class::Follower(q, mul(dev[i], q))
            }
        };
        for i in [0, n - 1] {
            if class[i].is_none() {
                class[i] = Some(classify(i, (dev[i] - std_dev).abs()));
            }
        }
        // Leftmost run of unclassified entries: take the one furthest (font units) from the
        // nearer classified end of the run.
        while let Some(start) = class.iter().position(Option::is_none) {
            let mut end = start;
            while end + 1 < n && class[end + 1].is_none() {
                end += 1;
            }
            let (left, right) = (start - 1, end + 1);
            let mut best = start;
            let mut best_dist = -1i64;
            for i in start..=end {
                let dist = (widths[i] as i64 - widths[left] as i64).min(widths[right] as i64 - widths[i] as i64);
                if dist > best_dist {
                    best_dist = dist;
                    best = i;
                }
            }
            let g = (dev[best] - dev[left]).abs().min((dev[right] - dev[best]).abs());
            class[best] = Some(classify(best, g));
        }
        let entries = (0..n).map(|i| (widths[i], dev[i], class[i].unwrap_or_default())).collect();
        (WidthTable { entries }.usable(), std_dev)
    }

    fn usable(self) -> WidthTable {
        if self.entries.iter().any(|e| e.2 == Class::Master) {
            self
        } else {
            WidthTable::default()
        }
    }

    /// The fitted device width of a stem (note 29, section 2.4).
    pub fn fit(&self, w: Fx, d: Fx) -> Fx {
        let masters: Vec<usize> = (0..self.entries.len()).filter(|&i| self.entries[i].2 == Class::Master).collect();
        if masters.is_empty() {
            return d;
        }
        if masters.iter().any(|&i| self.entries[i].0 == w) {
            return d;
        }
        // Nearest master in font units, the lower one on a tie.
        let mut mi = masters[0];
        for &i in &masters {
            if ((self.entries[i].0 as i64) - w as i64).abs() < ((self.entries[mi].0 as i64) - w as i64).abs() {
                mi = i;
            }
        }
        let (mw, md, _) = self.entries[mi];
        let reach = (mw as i64 - w as i64).abs();
        // Followers next to the master on the side of w, not further from w than the master.
        let mut limit: Option<(Fx, Fx, Fx)> = None; // ratio, L, device width
        let mut i = mi as i64;
        loop {
            i += if w > mw { 1 } else { -1 };
            if i < 0 || i as usize >= self.entries.len() {
                break;
            }
            let (fw, fd, class) = self.entries[i as usize];
            let Class::Follower(q, l) = class else { break };
            if (fw as i64 - w as i64).abs() <= reach && limit.is_none_or(|(bq, _, _)| q < bq) {
                limit = Some((q, l, fd));
            }
        }
        if d > md {
            if d - md <= SNAP {
                return md;
            }
            if let Some((_, l, fd)) = limit {
                if l < d && d - fd <= SNAP {
                    return l;
                }
            }
            d
        } else {
            let l = limit.map(|(_, l, _)| l);
            if md - d <= SNAP {
                return l.map_or(md, |l| l.min(md));
            }
            let t = mul(SNAP, ONE.saturating_add(div(d, md - d)));
            if d < t {
                return l.map_or(t, |l| l.min(t));
            }
            d
        }
    }
}

/// The values of one font at one size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontHints {
    pub scale: Scale,
    /// Across, if the letters of a picture are drawn wider or narrower than they are; else the same.
    pub across: Scale,
    pub zones: Vec<Zone>,
    pub blue_scale: Fx,
    pub blue_shift: Fx,
    pub blue_fuzz: Fx,
    pub table_h: WidthTable,
    pub table_v: WidthTable,
    /// Standard device width S of note 29, section 2.5.
    pub std_width: Fx,
    pub thin: bool,
    /// How far a line may lie from the curve it stands for.
    pub tolerance: Fx,
}

impl FontHints {
    pub fn new(p: &Private, scale: Scale) -> FontHints {
        Self::stretched(p, scale, scale)
    }

    /// `across`: the scale of x, `scale`: that of y.
    pub fn stretched(p: &Private, scale: Scale, across: Scale) -> FontHints {
        let mut zones = Vec::new();
        for (k, pair) in p.blue_values.chunks_exact(2).enumerate() {
            zones.push((pair[0].min(pair[1]), pair[0].max(pair[1]), k == 0));
        }
        for pair in p.other_blues.chunks_exact(2) {
            zones.push((pair[0].min(pair[1]), pair[0].max(pair[1]), true));
        }
        let mut blue_scale = p.blue_scale.unwrap_or(2597);
        let tallest = zones.iter().map(|z| z.1 - z.0).max().unwrap_or(0);
        if tallest > 0 && mul(tallest, blue_scale) >= ONE {
            blue_scale = div(ONE, tallest) - 1;
        }
        let mut zones: Vec<Zone> = zones
            .into_iter()
            .map(|(lo, hi, bottom)| Zone { lo, hi, d_lo: scale.dev(lo), d_hi: scale.dev(hi), bottom })
            .collect();
        let std_hw = p.std_hw.or(p.stroke_width.filter(|w| p.std_hw.is_none() && p.std_vw.is_none() && *w >= 20 * ONE && *w <= 400 * ONE));
        let std_vw = p.std_vw.or(p.stroke_width.filter(|w| p.std_hw.is_none() && p.std_vw.is_none() && *w >= 20 * ONE && *w <= 400 * ONE));
        let (table_h, dh) = WidthTable::build(std_hw, &p.stem_snap_h, &scale);
        let (table_v, dv) = WidthTable::build(std_vw, &p.stem_snap_v, &across);
        // Family zones (note 29, section 2.3): each device value of a zone gives way to the
        // nearest value of the same kind among the family zones of its type, if that is less
        // than a pixel away.
        let mut family: Vec<(Fx, Fx, bool)> = Vec::new();
        for (k, pair) in p.family_blues.chunks_exact(2).enumerate() {
            family.push((scale.dev(pair[0].min(pair[1])), scale.dev(pair[0].max(pair[1])), k == 0));
        }
        for pair in p.family_other_blues.chunks_exact(2) {
            family.push((scale.dev(pair[0].min(pair[1])), scale.dev(pair[0].max(pair[1])), true));
        }
        if !family.is_empty() {
            for z in zones.iter_mut() {
                let (lo, hi) = (z.d_lo, z.d_hi);
                let (mut best_lo, mut best_hi) = (1000 * ONE, 1000 * ONE);
                for f in family.iter().filter(|f| f.2 == z.bottom) {
                    if (f.1 - hi).abs() < best_hi {
                        best_hi = (f.1 - hi).abs();
                        if best_hi < ONE {
                            z.d_hi = f.1;
                        }
                    }
                    if (f.0 - lo).abs() < best_lo {
                        best_lo = (f.0 - lo).abs();
                        if best_lo < ONE {
                            z.d_lo = f.0;
                        }
                    }
                }
            }
            // With a standard horizontal stem below one pixel the upper value of the top zones
            // that come before the first bottom zone goes up to a whole pixel, unless it is
            // within 1/8 px of one or the stem would reach into the pixel below.
            if dh < ONE && scale.use_hints {
                for z in zones.iter_mut().skip(1) {
                    if z.bottom {
                        break;
                    }
                    let d = z.d_hi;
                    let w = if z.d_lo < d { -dh } else { dh };
                    let mid = (d.wrapping_add(w) >> 1).wrapping_add(d >> 1);
                    if mid >> 16 == d >> 16 && (d - round(d)).abs() > 0x2000 {
                        z.d_hi = floor(d) + ONE;
                    }
                }
            }
        }
        if zones.len() > 2 && zones[0].d_hi == 0 {
            for z in zones.iter_mut().filter(|z| z.bottom) {
                let a = z.d_hi.abs();
                if a > ONE && a < ONE + HALF {
                    z.d_hi = (ONE + HALF + 1) * z.d_hi.signum();
                }
            }
        }
        let whole = |d: Fx| round(d).max(ONE);
        let (s, s_whole) = match (std_hw.is_some(), std_vw.is_some()) {
            (true, true) => (((dh as i64 + dv as i64) >> 1) as Fx, ((whole(dh) as i64 + whole(dv) as i64) >> 1) as Fx),
            (true, false) => (dh, whole(dh)),
            (false, true) => (dv, whole(dv)),
            (false, false) => (0, 0),
        };
        FontHints {
            tolerance: super::flatten::tolerance(scale.em),
            scale,
            across,
            zones,
            blue_scale,
            blue_shift: p.blue_shift.unwrap_or(7 * ONE),
            blue_fuzz: p.blue_fuzz.unwrap_or(ONE),
            table_h,
            table_v,
            std_width: s,
            thin: s != 0 && s_whole <= ONE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stem {
    /// Original centre and half width, font units.
    pub c: Fx,
    pub half: Fx,
    /// New centre and drawn half width, font units.
    pub nc: Fx,
    pub nhalf: Fx,
    pub locked: bool,
}

/// The stems of one axis and the mapping they give.
#[derive(Debug, Clone, Default)]
pub struct Axis {
    pub stems: Vec<Stem>,
    /// Edges as (original, new), built before the first point after a hint.
    edges: Vec<(Fx, Fx)>,
    built: bool,
}

/// The hint state of a glyph while its outline is read.
#[derive(Debug, Clone)]
pub struct Hinter<'a> {
    pub fh: &'a FontHints,
    /// Horizontal stems (they move y) and vertical stems (they move x).
    pub h: Axis,
    pub v: Axis,
    /// Step 1 of section 3.6 is allowed (first try of a glyph in small mode).
    pub spread: bool,
    pub replaced: bool,
    /// Step 1 moved a stem.
    pub moved: bool,
}

impl<'a> Hinter<'a> {
    pub fn new(fh: &'a FontHints, spread: bool) -> Hinter<'a> {
        Hinter { fh, h: Axis::default(), v: Axis::default(), spread, replaced: false, moved: false }
    }

    fn enabled(&self) -> bool {
        self.fh.scale.use_hints
    }

    /// Section 3.3: the half width a stem is drawn with.
    fn drawn_half(s: &Scale, half: Fx, d: Fx, f: Fx) -> Fx {
        let r = round(f);
        if r > ONE && d >= r - 20480 && d <= r - 8192 {
            return half;
        }
        let width = if r <= ONE { 57344 } else { f.clamp(r - 20480, r - 8192) };
        s.inv(width) >> 1
    }

    /// Section 3.1: a stem that no zone holds.
    fn free_stem(&self, lo: Fx, hi: Fx, horizontal: bool) -> Stem {
        let fh = self.fh;
        let (s, table) = if horizontal { (&fh.scale, &fh.table_h) } else { (&fh.across, &fh.table_v) };
        let w = hi - lo;
        let half = w >> 1;
        let c = lo + half;
        let d = s.dev(w);
        let f = table.fit(w, d);
        let n = round_int(f).max(1);
        let dc = s.dev(c);
        let centre = if n % 2 == 0 { round(dc) } else { floor(dc) + HALF };
        Stem { c, half, nc: s.inv(centre), nhalf: Self::drawn_half(s, half, d, f), locked: false }
    }

    /// Section 3.2: a horizontal stem with an edge in an alignment zone.
    fn zone_stem(&self, lo: Fx, hi: Fx) -> Option<Stem> {
        let fh = self.fh;
        let s = &fh.scale;
        for fuzz in [0, fh.blue_fuzz] {
            for z in &fh.zones {
                let mut edge = if z.bottom { lo } else { hi };
                if edge < z.lo - fuzz || edge > z.hi + fuzz {
                    continue;
                }
                if (edge - z.lo).abs() <= fh.blue_fuzz {
                    edge = z.lo;
                } else if (edge - z.hi).abs() <= fh.blue_fuzz {
                    edge = z.hi;
                }
                let w = hi - lo;
                let half = w >> 1;
                let c = lo + half;
                let d = s.dev(w);
                let f = fh.table_h.fit(w, d);
                let n = round_int(f).max(1);
                let p = if !z.bottom && round(z.d_lo).abs() < round(mul(fh.blue_scale, z.hi)).abs() {
                    round(z.d_hi)
                } else {
                    let (flat, d_flat) = if z.bottom { (z.hi, z.d_hi) } else { (z.lo, z.d_lo) };
                    let mut p = round(d_flat);
                    let o = (edge - flat).abs();
                    if o != 0 {
                        let mut x = s.dev(o);
                        if o >= fh.blue_shift {
                            let t = (mul(o, fh.blue_scale) - HALF).clamp(-32767, 32767);
                            x -= t;
                        }
                        let step = round(x);
                        p += if z.bottom { -step } else { step };
                    }
                    p
                };
                let half_n = (n as i64 * HALF as i64) as Fx;
                let centre = if z.bottom { p + half_n } else { p - half_n };
                return Some(Stem { c, half, nc: s.inv(centre), nhalf: Self::drawn_half(s, half, d, f), locked: true });
            }
        }
        None
    }

    pub fn add_hstem(&mut self, lo: Fx, hi: Fx) {
        if !self.enabled() {
            return;
        }
        let stem = self.zone_stem(lo, hi).unwrap_or_else(|| self.free_stem(lo, hi, true));
        insert(&mut self.h, stem);
    }

    pub fn add_vstem(&mut self, lo: Fx, hi: Fx) {
        if !self.enabled() {
            return;
        }
        let mut stem = self.free_stem(lo, hi, false);
        if lo == hi {
            // A stem without width stays without width: only its place is fitted (note 29,
            // section 9.9; seen on one glyph of one face at three sizes).
            stem.nhalf = 0;
        }
        insert(&mut self.v, stem);
    }

    /// Section 3.4.
    pub fn add_stem3(&mut self, horizontal: bool, edges: [(Fx, Fx); 3]) {
        if !self.enabled() {
            return;
        }
        let mut stems: Vec<Stem> = edges.iter().map(|&(lo, hi)| self.free_stem(lo, hi, horizontal)).collect();
        stems.sort_by_key(|s| s.c);
        let (g1, g2) = (stems[1].nc - stems[0].nc, stems[2].nc - stems[1].nc);
        let g = if stems[2].c - stems[0].c < stems[2].nc - stems[0].nc { g1.min(g2) } else { g1.max(g2) };
        stems[1].nc = stems[0].nc + g;
        stems[2].nc = stems[1].nc + g;
        for mut s in stems {
            s.locked = true;
            insert(if horizontal { &mut self.h } else { &mut self.v }, s);
        }
    }

    /// Hint replacement: both lists start again.
    pub fn replace(&mut self) {
        self.h = Axis::default();
        self.v = Axis::default();
        self.replaced = true;
    }

    fn build(&mut self, horizontal: bool) {
        let scale = if horizontal { self.fh.scale } else { self.fh.across };
        let spread = self.spread && self.fh.scale.small && !self.replaced;
        let axis = if horizontal { &mut self.h } else { &mut self.v };
        if axis.built {
            return;
        }
        axis.built = true;
        let near = ONE + HALF;
        let one = scale.inv(ONE);
        let stems = &mut axis.stems;
        if spread {
            // Section 3.6, step 1.
            for i in 1..stems.len() {
                let gap = scale.dev(stems[i].nc - stems[i - 1].nc);
                if gap >= near {
                    continue;
                }
                let last = i + 1 == stems.len();
                let room_above = last || scale.dev(stems[i + 1].nc - (stems[i].nc + one)) >= near;
                if !stems[i].locked && room_above {
                    stems[i].nc += one;
                    self.moved = true;
                    continue;
                }
                let first = i == 1;
                let room_below = first || scale.dev((stems[i - 1].nc - one) - stems[i - 2].nc) > near;
                if !stems[i - 1].locked && room_below {
                    stems[i - 1].nc -= one;
                    self.moved = true;
                }
            }
        }
        let mut edges: Vec<(Fx, Fx)> = Vec::with_capacity(stems.len() * 2);
        for s in stems.iter() {
            edges.push((s.c - s.half, s.nc - s.nhalf));
            edges.push((s.c + s.half, s.nc + s.nhalf));
        }
        for i in 1..edges.len() {
            if edges[i].0 < edges[i - 1].0 {
                let mean = (edges[i].0 >> 1) + (edges[i - 1].0 >> 1);
                edges[i - 1].1 += mean - edges[i - 1].0;
                edges[i].1 += mean - edges[i].0;
                edges[i - 1].0 = mean;
                edges[i].0 = mean;
            }
        }
        axis.edges = edges;
    }

    fn map(axis: &Axis, v: Fx) -> Fx {
        let e = &axis.edges;
        let Some(&(first_o, first_n)) = e.first() else { return v };
        if e.len() == 1 || v <= first_o {
            return v + (first_n - first_o);
        }
        let (last_o, last_n) = e[e.len() - 1];
        if v >= last_o {
            return v + (last_n - last_o);
        }
        let mut i = 0;
        while i + 2 < e.len() && v >= e[i + 1].0 {
            i += 1;
        }
        let (o0, n0) = e[i];
        let (o1, n1) = e[i + 1];
        let slope = div(n1 - n0, o1 - o0);
        let delta = v - o0;
        let part = if delta & (HALF - 1) == 0 && delta < 4096 * ONE {
            ((delta >> 15) as i64 * slope as i64 >> 1) as Fx
        } else {
            mul(slope, delta)
        };
        n0 + part
    }

    /// A point of the outline after hinting, still in font units.
    pub fn map_x(&mut self, x: Fx) -> Fx {
        self.build(false);
        Self::map(&self.v, x)
    }

    pub fn map_y(&mut self, y: Fx) -> Fx {
        self.build(true);
        Self::map(&self.h, y)
    }
}

/// Section 3.5: keep the list sorted by original centre.
fn insert(axis: &mut Axis, stem: Stem) {
    axis.built = false;
    let stems = &mut axis.stems;
    if stems.iter().any(|s| s.c == stem.c) {
        return;
    }
    let i = stems.iter().position(|s| s.c > stem.c).unwrap_or(stems.len());
    if i > 0 && stems[i - 1].nc > stem.nc {
        return;
    }
    if i < stems.len() && stems[i].nc < stem.nc {
        return;
    }
    if i < stems.len() && stems[i].nc == stem.nc {
        if stem.locked && !stems[i].locked {
            stems[i] = stem;
            // The replaced stem's place keeps the order of original centres.
        }
        return;
    }
    if i > 0 && stems[i - 1].nc == stem.nc {
        if stems[i - 1].locked && !stem.locked {
            return;
        }
        stems[i - 1] = stem;
        return;
    }
    stems.insert(i, stem);
}
