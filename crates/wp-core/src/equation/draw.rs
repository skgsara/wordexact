//! Drawing a set equation: letters from the fonts, WP's large signs, delimiters and bars as strokes in the
//! room that WP's own take up.

use super::parse::EqChar;
use super::set::{scale, SIZE};
use super::{EqItem, EqLineSegment, LaidOutEquation, SetEquation};
use crate::layout::{FontMetricsProvider, FontStyle, LayoutRule, PositionedGlyph};

const BLACK: [u8; 3] = [0; 3];

struct Pen<'a> {
    metrics: &'a dyn FontMetricsProvider,
    style: &'a FontStyle,
    height: i32,
    out: LaidOutEquation,
}

pub(super) fn draw(set: &SetEquation, style: &FontStyle, metrics: &dyn FontMetricsProvider) -> LaidOutEquation {
    let out = LaidOutEquation {
        width_wpu: set.width.max(120),
        height_wpu: set.height.max(120),
        baseline_y_wpu: set.height - set.baseline,
        glyphs: Vec::new(),
        rules: Vec::new(),
        segments: Vec::new(),
    };
    let mut pen = Pen { metrics, style, height: set.height, out };
    let mut i = 0;
    while let Some(item) = set.items.get(i) {
        i += 1;
        match item.text[..] {
            [EqChar::Wp(7, n)] => {
                // The pieces of one delimiter come one after the other, at the same place across.
                let mut pieces = vec![(n, item)];
                while let Some(next) = set.items.get(i) {
                    match next.text[..] {
                        [EqChar::Wp(7, m)] if next.x == item.x && is_piece(n) && is_piece(m) => pieces.push((m, next)),
                        _ => break,
                    }
                    i += 1;
                }
                pen.large(&pieces);
            }
            _ if item.accent => pen.accent(item),
            _ => pen.text(item),
        }
    }
    pen.out
}

/// How far right and up the items go.
pub(super) fn extent(items: &[EqItem], style: &FontStyle, metrics: &dyn FontMetricsProvider) -> (i32, i32) {
    let pen = Pen { metrics, style, height: 0, out: LaidOutEquation::default() };
    items.iter().fold((0, 0), |(right, top), i| {
        let width: i32 = i.text.iter().map(|&c| pen.advance(c, i)).sum();
        (right.max(i.x + width), top.max(i.y + i.size_y * 220 / 1000))
    })
}

/// Part of a delimiter or root that is put together.
fn is_piece(n: u8) -> bool {
    matches!(n, 14 | 15 | 19 | 20 | 25..=28 | 33..=36 | 41 | 42 | 47 | 48 | 53 | 54 | 59 | 60 | 82..=84
        | 104..=106 | 111..=113 | 118..=120 | 125..=127 | 188..=190 | 195..=197 | 255)
}

/// What a sign of set 7 is, whatever its height.
enum Shape {
    Paren(bool),
    Bracket(bool),
    DoubleBracket(bool),
    Brace(bool),
    Angle(bool),
    Floor(bool),
    Ceiling(bool),
    Line,
    DoubleLine,
    Slash,
    Backslash,
    Root,
}

fn shape(n: u8) -> Option<Shape> {
    Some(match n {
        100..=106 => Shape::Paren(true),
        107..=113 => Shape::Paren(false),
        114..=120 => Shape::Bracket(true),
        121..=127 => Shape::Bracket(false),
        184..=190 => Shape::DoubleBracket(true),
        191..=197 => Shape::DoubleBracket(false),
        21..=28 => Shape::Brace(true),
        29..=36 => Shape::Brace(false),
        128..=131 => Shape::Angle(true),
        132..=135 => Shape::Angle(false),
        37..=42 => Shape::Floor(true),
        43..=48 => Shape::Floor(false),
        49..=54 => Shape::Ceiling(true),
        55..=60 => Shape::Ceiling(false),
        11..=15 => Shape::Line,
        16..=20 => Shape::DoubleLine,
        136..=139 => Shape::Slash,
        140 => Shape::Backslash,
        78..=84 => Shape::Root,
        _ => return None,
    })
}

/// Height of a piece or sign at 12 points, and the width of its ink.
fn measure(n: u8) -> (i32, i32) {
    let small = |first: u8, widths: [i32; 4]| {
        let i = usize::from(n - first);
        (132 + 66 * i as i32, widths[i])
    };
    match n {
        100..=103 => small(100, [40, 38, 40, 42]),
        107..=110 => small(107, [40, 38, 40, 42]),
        104 | 105 | 111 | 112 => (198, 58),
        106 | 113 => (66, 58),
        114..=117 => small(114, [32, 33, 35, 37]),
        121..=124 => small(121, [32, 33, 35, 37]),
        118 | 119 | 125 | 126 => (198, 38),
        120 | 127 => (66, 38),
        184..=187 => small(184, [56, 58, 62, 66]),
        191..=194 => small(191, [56, 58, 62, 66]),
        188 | 189 | 195 | 196 => (198, 66),
        190 | 197 => (66, 66),
        21..=24 => small(21, [44, 52, 60, 62]),
        29..=32 => small(29, [44, 52, 62, 68]),
        25 | 27 | 33 | 35 => (99, 78),
        26 | 34 => (198, 78),
        28 | 36 => (33, 78),
        128..=131 => small(128, [38, 54, 68, 68]),
        132..=135 => small(132, [40, 58, 72, 72]),
        37..=40 => small(37, [35, 38, 41, 45]),
        43..=46 => small(43, [35, 38, 41, 45]),
        49..=52 => small(49, [35, 38, 41, 45]),
        55..=58 => small(55, [35, 38, 41, 45]),
        41 | 47 | 53 | 59 => (264, 38),
        42 | 48 | 54 | 60 => (66, 38),
        11..=14 => small(11, [7; 4]),
        16..=19 => small(16, [32; 4]),
        15 | 20 => (66, if n == 15 { 7 } else { 32 }),
        136..=139 => small(136, [60, 88, 116, 144]),
        140 => (132, 60),
        78 => (158, 105),
        79 => (237, 105),
        80 => (316, 105),
        81 => (395, 105),
        82 => (198, 104),
        83 => (66, 104),
        84 => (158, 178),
        _ => (0, 0),
    }
}

impl Pen<'_> {
    /// Advance of a character of `item`.
    fn advance(&self, c: EqChar, item: &EqItem) -> i32 {
        let style = FontStyle { size_50pt: item.size_y.max(50) as u32, ..self.style.clone() };
        super::set::char_width(self.metrics, &style, c, item.size_y, item.bold, item.italic)
    }

    fn glyph(&mut self, c: char, (x, y): (i32, i32), room: i32, size: i32, bold: bool, italic: bool) {
        let style = FontStyle {
            size_50pt: size.clamp(50, 36_000) as u32,
            bold: self.style.bold || bold,
            italic,
            ..self.style.clone()
        };
        self.out.glyphs.push(positioned(c, &style, x, self.height - y, room));
    }

    /// A line that ends at its two points.
    fn stroke(&mut self, a: (i32, i32), b: (i32, i32), thickness: i32) {
        let t = thickness.max(4);
        let (y0, y1) = (self.height - a.1.max(b.1), self.height - a.1.min(b.1));
        if a.0 == b.0 || a.1 == b.1 {
            // A rule is as much longer than its ends say as it is thick.
            let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
            let (x0, x1, y0, y1) =
                if a.1 == b.1 { (x0, (x1 - t).max(x0), y0 - t / 2, y0 - t / 2) } else { (x0 - t / 2, x0 - t / 2, y0, (y1 - t).max(y0)) };
            let rule = LayoutRule { x0_wpu: x0, y0_wpu: y0, x1_wpu: x1, y1_wpu: y1, thickness_wpu: t, rgb: BLACK, dash: 0, part: None };
            self.out.rules.push(rule);
        } else {
            let (y0_wpu, y1_wpu) = (self.height - a.1, self.height - b.1);
            let line = EqLineSegment { x0_wpu: a.0, y0_wpu, x1_wpu: b.0, y1_wpu, thickness_wpu: t, rgb: BLACK };
            self.out.segments.push(line);
        }
    }

    /// Lines that meet: the upright and level ones reach a little further, to close the corners.
    fn strokes(&mut self, points: &[(i32, i32)], thickness: i32) {
        let more = if points.len() > 2 { thickness.max(4) / 2 } else { 0 };
        for p in points.windows(2) {
            let (mut a, mut b) = (p[0], p[1]);
            if a.0 == b.0 {
                let up = if b.1 > a.1 { more } else { -more };
                (a.1, b.1) = (a.1 - up, b.1 + up);
            } else if a.1 == b.1 {
                let right = if b.0 > a.0 { more } else { -more };
                (a.0, b.0) = (a.0 - right, b.0 + right);
            }
            self.stroke(a, b, thickness);
        }
    }

    fn text(&mut self, item: &EqItem) {
        let mut x = item.x;
        for &c in &item.text {
            let room = self.advance(c, item);
            match c {
                EqChar::Text(c) => self.glyph(c, (x, item.y), room, item.size_y, item.bold, item.italic),
                EqChar::Wp(set, n) => self.sign(set, n, (x, item.y), room, item),
            }
            x += room;
        }
    }

    /// A sign of sets 6 and 8: from a font, or as strokes where no font is sure to have it.
    fn sign(&mut self, set: u8, n: u8, (x, y): (i32, i32), room: i32, item: &EqItem) {
        let at = |v: i32| scale(v, item.size_y, SIZE);
        let t = at(if item.bold { 12 } else { 8 });
        let p = |px: i32, py: i32| (x + at(px), y + at(py));
        let lines: &[&[(i32, i32)]] = match (set, n) {
            (6, 227) => &[&[(32, 60), (108, 60)]],
            (6, 226) => &[&[(28, 60), (104, 60)], &[(68, 24), (68, 96)]],
            (6, 228) => &[&[(32, 44), (108, 44)], &[(32, 76), (108, 76)]],
            (6, 14) => &[&[(24, 32), (100, 32)], &[(24, 60), (100, 60)], &[(24, 88), (100, 88)]],
            (6, 1) => &[&[(12, 12), (108, 12)], &[(12, 72), (108, 72)], &[(60, 28), (60, 116)]],
            (6, 42) => &[&[(20, 84), (100, 84)], &[(20, 36), (100, 36)], &[(60, -4), (60, 72)]],
            (6, 39) => &[&[(22, 34), (90, 102)], &[(22, 102), (90, 34)]],
            (6, 2) => &[&[(94, 94), (22, 58), (94, 22)], &[(20, 4), (96, 4)]],
            (6, 3) => &[&[(22, 94), (94, 58), (22, 22)], &[(20, 4), (96, 4)]],
            (6, 77) => &[&[(74, 96), (10, 50), (74, 4)], &[(112, 96), (48, 50), (112, 4)]],
            (6, 78) => &[&[(10, 96), (74, 50), (10, 4)], &[(48, 96), (112, 50), (48, 4)]],
            (6, 123) => &[&[(74, 96), (10, 50), (74, 4)], &[(108, 96), (44, 50), (108, 4)], &[(142, 96), (78, 50), (142, 4)]],
            (6, 124) => &[&[(10, 96), (74, 50), (10, 4)], &[(44, 96), (108, 50), (44, 4)], &[(78, 96), (142, 50), (78, 4)]],
            (6, 99) => &[&[(10, 34), (110, 34)], &[(10, 66), (110, 66)], &[(42, 4), (78, 96)]],
            (6, 100) => &[&[(10, 20), (110, 20)], &[(10, 50), (110, 50)], &[(10, 80), (110, 80)], &[(36, -6), (84, 106)]],
            (6, 20) => &[&[(10, 60), (84, 60), (84, 24)]],
            (6, 117) => &[&[(108, 100), (88, 72), (50, 54), (12, 50), (50, 46), (88, 28), (108, 0)]],
            (6, 119) => &[&[(12, 100), (32, 72), (70, 54), (108, 50), (70, 46), (32, 28), (12, 0)]],
            (6, 118) => &[&[(108, 112), (88, 88), (50, 74), (12, 70), (50, 66), (88, 52), (108, 28)], &[(12, 4), (108, 4)]],
            (6, 120) => &[&[(12, 112), (32, 88), (70, 74), (108, 70), (70, 66), (32, 52), (12, 28)], &[(12, 4), (108, 4)]],
            (6, 17) => &[&[(28, -40), (28, 150)], &[(52, -40), (52, 150)]],
            (6, 9) => &[&[(40, -40), (40, 150)]],
            (6, 89) => &[&[(10, 2), (110, 2)], &[(60, 2), (60, 104)]],
            (6, 88) => &[&[(10, 104), (110, 104)], &[(60, 2), (60, 104)]],
            (6, 91) => &[&[(12, 0), (12, 104)], &[(12, 52), (90, 52)]],
            (6, 180) => &[&[(12, 0), (12, 104)], &[(12, 40), (108, 40)], &[(12, 64), (108, 64)]],
            (6, 122) => &[&[(6, 130), (60, 0), (114, 130)], &[(28, 78), (92, 78)]],
            (6, 121) => &[&[(20, 130), (100, 130), (100, 0), (20, 0)], &[(28, 66), (100, 66)]],
            (6, 87) => &[&[(6, 124), (60, 20), (114, 124)], &[(6, 2), (114, 2)]],
            (6, 79) => &[&[(104, 110), (14, 0), (110, 0)]],
            (6, 168) => &[&[(112, 120), (14, 0), (146, 0)], &[(52, 46), (74, 26), (80, 0)]],
            (6, 169) => &[&[(146, 110), (14, 50), (146, -10)], &[(94, 90), (104, 50), (94, 10)]],
            (6, 218) => &[&[(14, 110), (14, 0), (122, 0)], &[(14, 44), (58, 44), (58, 0)]],
            (6, 7) => &[&[(14, 130), (106, -10)]],
            (6, 130) => &[&[(108, 96), (12, 96), (12, 6), (108, 6)]],
            (6, 133) => &[&[(12, 96), (108, 96), (108, 6), (12, 6)]],
            (6, 67) => &[&[(108, 96), (60, 96), (30, 86), (14, 64), (14, 38), (30, 16), (60, 6), (108, 6)]],
            (6, 68) => &[&[(12, 96), (60, 96), (90, 86), (106, 64), (106, 38), (90, 16), (60, 6), (12, 6)]],
            (6, 15) | (6, 209) => {
                &[&[(104, 104), (64, 104), (34, 94), (16, 68), (16, 36), (34, 10), (64, 0), (104, 0)], &[(16, 52), (104, 52)]]
            }
            (6, 71) => &[&[(16, 104), (56, 104), (86, 94), (104, 68), (104, 36), (86, 10), (56, 0), (16, 0)], &[(16, 52), (104, 52)]],
            (6, 21) => &[&[(8, 50), (112, 50)], &[(82, 74), (112, 50), (82, 26)]],
            (6, 22) => &[&[(8, 50), (112, 50)], &[(38, 74), (8, 50), (38, 26)]],
            (6, 56) => &[&[(10, 64), (122, 64)], &[(10, 36), (122, 36)], &[(104, 90), (144, 50), (104, 10)]],
            (6, 12) => &[WAVE_MIDDLE],
            (6, 13) => &[WAVE_LOW, WAVE_HIGH],
            (6, 115) => &[WAVE_HIGH, &[(10, 30), (110, 30)]],
            (6, 116) => &[WAVE_TOP, &[(10, 46), (110, 46)], &[(10, 18), (110, 18)]],
            (6, 175 | 176 | 177 | 217) => &[&[(10, 30), (110, 30)], &[(10, 62), (110, 62)]],
            (6, 174) => &[&[(10, 46), (110, 46)], &[(60, 0), (60, 92)]],
            (6, 179) => &[&[(12, 98), (34, 72), (60, 62), (86, 72), (108, 98)], &[(12, 2), (34, 28), (60, 38), (86, 28), (108, 2)]],
            (6, 207) => &[
                &[(12, 98), (34, 72), (60, 62), (86, 72), (108, 98)],
                &[(12, 2), (34, 28), (60, 38), (86, 28), (108, 2)],
                &[(42, -4), (78, 104)],
            ],
            (6, 178) => &[&[(6, 50), (34, 50), (60, 84), (86, 50), (114, 50)], &[(34, 50), (60, 16), (86, 50)]],
            (6, 210) => &[&[(6, 50), (34, 50), (60, 84), (86, 50), (114, 50)], &[(34, 50), (60, 16), (86, 50)], &[(44, -2), (76, 102)]],
            (6, 141) => &[&[(12, 68), (36, 44), (66, 36), (96, 44), (120, 68)]],
            (6, 142) => &[&[(12, 36), (36, 60), (66, 68), (96, 60), (120, 36)]],
            (6, 183) => &[&[(54, 120), (40, 96), (46, 74), (58, 50), (62, 26), (46, 0)]],
            (6, 182) => &[&[(14, 122), (40, 104), (52, 60), (40, 16), (14, -2)], &[(80, 122), (54, 104), (42, 60), (54, 16), (80, -2)]],
            (6, 43) => &[&[(6, 128), (114, 128), (60, 0), (6, 128)]],
            (6, 230) => &[&[(40, 140), (18, 62)]],
            (6, 167) => &[&[
                (10, 128), (46, 128), (46, 110), (26, 88), (20, 56), (34, 20), (74, 0), (114, 20), (128, 56), (122, 88),
                (102, 110), (102, 128), (138, 128),
            ]],
            (8, 11) => &[&[(88, 88), (60, 88), (34, 78), (18, 56), (18, 34), (34, 10), (60, 0), (88, 0)], &[(18, 45), (82, 45)]],
            _ => &[],
        };
        for line in lines {
            let points: Vec<_> = line.iter().map(|q| p(q.0, q.1)).collect();
            self.strokes(&points, t);
        }
        let dot = at(10).max(4);
        let dots: &[(i32, i32)] = match (set, n) {
            (6, 220) => &[(20, 50), (60, 50), (100, 50)],
            (6, 221) => &[(20, 8), (60, 8), (100, 8)],
            (6, 222) => &[(60, 10), (60, 50), (60, 90)],
            (6, 223) => &[(20, 90), (60, 50), (100, 10)],
            (6, 102) => &[(20, 14), (100, 14), (60, 86)],
            (6, 101) => &[(20, 86), (100, 86), (60, 14)],
            (6, 103) => &[(26, 14), (94, 14), (26, 86), (94, 86)],
            (6, 31) => &[(24, 68)],
            (6, 175) => &[(60, 92)],
            (6, 176) => &[(24, 92), (96, 0)],
            (6, 177) => &[(96, 92), (24, 0)],
            (6, 174) => &[(60, 118)],
            _ => &[],
        };
        for d in dots {
            let (cx, cy) = p(d.0, d.1);
            self.stroke((cx - dot, cy), (cx + dot, cy), 2 * dot);
        }
        if (set, n) == (6, 209) {
            self.stroke(p(38, -12), p(82, 116), t);
        }
        if lines.is_empty() && dots.is_empty() {
            let c = match (set, n) {
                (8, 70) => 'ε',
                (8, 71) => 'ϑ',
                (8, 73) => 'ϖ',
                (8, 74) => 'ρ',
                (8, 77) => 'ϕ',
                _ => crate::wp_charsets::wp_extended_char_to_unicode(set, n).unwrap_or(' '),
            };
            let style = FontStyle { italic: false, ..self.style.clone() };
            let own = scale(self.metrics.char_width_em(&style, c), item.size_y, 3000);
            self.glyph(c, (x + (room - own) / 2, y), own, item.size_y, item.bold, item.italic);
        }
    }

    /// Signs over a letter stand at a fixed height over the baseline.
    fn accent(&mut self, item: &EqItem) {
        let Some(&EqChar::Wp(set, n)) = item.text.first() else { return };
        let at = |v: i32| scale(v, item.size_y, SIZE);
        // The middle of the sign, from its left edge.
        let middle = match (set, n) {
            (1, 21) | (6, 47) => 50,
            (6, 224) => 64,
            (6, 225) => 55,
            (1, 14 | 15 | 19 | 22) => 35,
            _ => 34,
        };
        let p = |x: i32, y: i32| (item.x + at(middle + x), item.y + at(y));
        let t = at(8);
        let lines: &[&[(i32, i32)]] = match (set, n) {
            (1, 21) => &[&[(-46, 126), (46, 126)]],
            (1, 3) => &[&[(-26, 106), (0, 134), (26, 106)]],
            (1, 19) => &[&[(-26, 134), (0, 106), (26, 134)]],
            (6, 47) => &[&[(-42, 116), (42, 116)], &[(24, 130), (42, 116), (24, 102)]],
            (6, 225) => &[&[(-46, 116), (46, 116)], &[(28, 130), (46, 116), (28, 102)], &[(-28, 130), (-46, 116), (-28, 102)]],
            (1, 2) => &[&[(-34, 112), (-18, 124), (16, 110), (34, 122)]],
            (1, 6) => &[&[(-12, 106), (16, 136)]],
            (1, 0) => &[&[(12, 106), (-16, 136)]],
            (1, 22) => &[&[(-28, 134), (-16, 114), (0, 108), (16, 114), (28, 134)]],
            (1, 14) => &[&[(0, 138), (12, 133), (17, 121), (12, 109), (0, 104), (-12, 109), (-17, 121), (-12, 133), (0, 138)]],
            _ => &[],
        };
        for line in lines {
            let points: Vec<_> = line.iter().map(|q| p(q.0, q.1)).collect();
            self.strokes(&points, t);
        }
        let dots: &[i32] = match (set, n) {
            (1, 15) => &[0],
            (1, 7) => &[-24, 24],
            (6, 224) => &[-40, 0, 40],
            _ => &[],
        };
        for x in dots {
            self.stroke(p(x - 11, 124), p(x + 11, 124), at(22));
        }
    }

    /// A sign of set 7, or the pieces of one.
    fn large(&mut self, pieces: &[(u8, &EqItem)]) {
        let (n, item) = pieces[0];
        let big = scale(item.size_y, 1, 1);
        let at = |v: i32| scale(v, item.size_y, SIZE);
        match n {
            3 => {
                let y = item.y - 3;
                return self.stroke((item.x, y), (item.x + item.size_x * 111 / SIZE, y), 7);
            }
            // The bar of a root, whose sign has the same height.
            5 | 225..=228 => {
                let up = match n {
                    5 | 228 => 158,
                    225 => 237,
                    226 => 316,
                    _ => 395,
                };
                let y = item.y + at(up) - 4;
                return self.stroke((item.x, y), (item.x + item.size_x * 140 / SIZE, y), 7);
            }
            223 | 224 => {
                let (x, top) = (item.x + 6, item.y + at(158) - 4);
                let right = item.x + 36;
                if n == 223 {
                    self.strokes(&[(right, top), (x, top), (x, item.y)], 7);
                } else {
                    let h = top - item.y;
                    let bend = [(0, 0), (12, 8), (20, 25), (23, 50), (20, 75), (12, 92), (0, 100)];
                    let curve: Vec<_> = bend.iter().map(|b| (x + b.0, item.y + h * b.1 / 100)).collect();
                    self.strokes(&curve, 7);
                    self.stroke((x, top), (right, top), 7);
                }
                return;
            }
            _ => {}
        }
        if let Some(shape) = pieces.iter().find_map(|p| shape(p.0)) {
            let main = pieces.iter().copied().find(|p| measure(p.0).1 > 0).unwrap_or(pieces[0]);
            let bottom = pieces.iter().map(|p| p.1.y).min().unwrap_or(0);
            let top = pieces.iter().filter(|p| p.0 != 255).map(|p| p.1.y + scale(measure(p.0).0, p.1.size_y, SIZE));
            let ceiling = pieces.iter().filter(|p| p.0 == 255).map(|p| p.1.y).max().unwrap_or(0);
            let top = top.max().unwrap_or(bottom).max(ceiling);
            return self.delimiter(&shape, pieces.len() > 1, item.x + 7, measure(main.0).1, bottom, top);
        }
        self.operator(n, item, big);
    }

    fn delimiter(&mut self, shape: &Shape, is_tall: bool, x: i32, w: i32, bottom: i32, top: i32) {
        let h = top - bottom;
        // A curve through points in percent of the sign, read from the left or mirrored.
        let curve = |points: &[(i32, i32)], left: bool| -> Vec<(i32, i32)> {
            let place = |p: &(i32, i32)| (x + if left { w * p.0 / 100 } else { w - w * p.0 / 100 }, bottom + h * p.1 / 100);
            points.iter().map(place).collect()
        };
        let (thin, thick) = if h < 180 { (6, 8) } else { (8, 12) };
        match *shape {
            Shape::Paren(left) => {
                // The bends of tall ones are no longer than 198, with a straight piece between them.
                let bend = (h / 2).min(198);
                let all = [(100, 0), (62, 16), (34, 40), (17, 70), (8, 100)];
                let upper = all.iter().map(|p| (p.0, top - bend * p.1 / 100));
                let lower = all.iter().rev().map(|p| (p.0, bottom + bend * p.1 / 100));
                let across = |v: i32| x + if left { w * v / 100 } else { w - w * v / 100 };
                let points: Vec<_> = upper.chain(lower).map(|p| (across(p.0), p.1)).collect();
                self.strokes(&points, thin);
                // Thicker in the middle.
                self.strokes(&points[2..8], thick);
            }
            Shape::Brace(left) => {
                let end = (1000 / w.max(1)).clamp(8, 22).min(3500 / h.max(1)).max(3);
                let all = [
                    (100, 100), (72, 100 - end / 3), (58, 100 - end), (58, 50 + end), (46, 50 + end / 3), (6, 50),
                    (46, 50 - end / 3), (58, 50 - end), (58, end), (72, end / 3), (100, 0),
                ];
                let points = curve(&all, left);
                self.strokes(&points, thin);
                self.strokes(&points[2..4], thick);
                self.strokes(&points[7..9], thick);
            }
            Shape::Bracket(left) if is_tall => {
                // Put together from pieces it is higher than these. Measured in WP's print.
                let (up, arm) = (x + if left { 3 } else { 33 }, x + if left { 36 } else { -1 });
                let (low, high) = (bottom - 7, top + 40);
                self.strokes(&[(arm, high), (up, high), (up, low), (arm, low)], 7);
            }
            Shape::Bracket(left) => self.strokes(&curve(&[(100, 100), (0, 100), (0, 0), (100, 0)], left), 8),
            Shape::DoubleBracket(left) => {
                self.strokes(&curve(&[(100, 100), (0, 100), (0, 0), (100, 0)], left), 8);
                self.strokes(&curve(&[(45, 100), (45, 0)], left), 8);
            }
            Shape::Angle(left) => self.strokes(&curve(&[(100, 100), (0, 50), (100, 0)], left), thin),
            Shape::Floor(left) => self.strokes(&curve(&[(0, 100), (0, 0), (100, 0)], left), 8),
            Shape::Ceiling(left) => self.strokes(&curve(&[(100, 100), (0, 100), (0, 0)], left), 8),
            Shape::Line => self.stroke((x + 4, bottom), (x + 4, top), 8),
            Shape::DoubleLine => {
                self.stroke((x + 4, bottom), (x + 4, top), 8);
                self.stroke((x + 28, bottom), (x + 28, top), 8);
            }
            Shape::Slash => self.stroke((x, bottom), (x + w, top), 8),
            Shape::Backslash => self.stroke((x, top), (x + w, bottom), 8),
            Shape::Root => {
                // A short rise, the heavy stroke down, and the thin one up to the bar.
                let x = x - 1;
                let low = bottom + 8;
                let knee = bottom + if w > 150 { h * 45 / 100 } else { h * 58 / 100 };
                self.strokes(&[(x, knee - 8), (x + 16, knee)], 7);
                self.stroke((x + 16, knee), (x + 48, low), 14);
                let foot = x + 52;
                if w > 150 {
                    // Put together: straight up, then the lead to the bar.
                    self.strokes(&[(foot, low), (x + 102, bottom + 198.min(h / 2)), (x + 102, top - 4), (x + 172, top - 4)], 7);
                } else {
                    self.stroke((foot, low), (x + 105, top - 4), 7);
                }
            }
        }
    }

    /// The large signs: a sum and an integral from the font, the others as strokes.
    fn operator(&mut self, n: u8, item: &EqItem, size: i32) {
        // Ink width and height at 12 points, for the sign and the figure in it.
        let (w, h) = match n {
            73 => (216, 240),
            74 | 75 => (224, 240),
            76 => (120, 324),
            77 => (120, 324),
            6 => (144, 160),
            7 | 8 => (144, 160),
            9 => (60, 164),
            10 => (64, 164),
            144 | 145 | 147 | 149 | 222 => (168, 240),
            61 | 62 | 146 => (108, 160),
            148 | 150 | 152 | 221 => (116, 160),
            151 | 153 => (172, 240),
            154 | 156 | 158 | 180 | 182 => (156, 160),
            _ => (236, 240),
        };
        let at = |v: i32| scale(v, size, SIZE);
        let (x0, y0, w, h) = (item.x + at(6), item.y, at(w), at(h));
        let p = |px: i32, py: i32| (x0 + w * px / 100, y0 + h * py / 100);
        let (thin, thick) = (at(7), at(if h > at(200) { 20 } else { 13 }));
        match n {
            73 | 6 => {
                self.strokes(&[p(96, 78), p(90, 97), p(8, 97)], thin);
                self.stroke(p(10, 97), p(52, 50), thick);
                self.stroke(p(50, 52), p(4, 4), thin);
                self.stroke(p(4, 5), p(92, 5), thick);
                self.stroke(p(92, 5), p(100, 26), thin);
            }
            74 | 75 | 7 | 8 => {
                let (bar, feet) = if matches!(n, 74 | 7) { (98, 2) } else { (2, 98) };
                self.stroke(p(0, bar), p(100, bar), thin);
                for x in [20, 80] {
                    self.stroke(p(x, 0), p(x, 100), thick);
                    self.stroke(p(x - 20, feet), p(x + 20, feet), thin);
                }
            }
            76 | 77 | 9 | 10 => {
                let points = [(96, 90), (88, 97), (76, 99), (66, 93), (58, 78), (50, 50), (42, 22), (34, 7), (24, 1), (12, 3), (4, 10)];
                let points: Vec<_> = points.iter().map(|q| p(q.0, q.1)).collect();
                self.strokes(&points, thin);
                self.strokes(&points[3..8], at(if h > at(200) { 13 } else { 9 }));
                if matches!(n, 77 | 10) {
                    self.ellipse(p(50, 50), (w * 42 / 100, h * 16 / 100), thin);
                }
            }
            61 | 144 | 146 | 147 => {
                self.cup(p(4, 98), p(96, 0), false, false, thin);
                if matches!(n, 146 | 147) {
                    self.stroke(p(28, 50), p(72, 50), thin);
                    self.stroke(p(50, 34), p(50, 66), thin);
                }
            }
            62 | 145 => self.cup(p(4, 2), p(96, 100), true, false, thin),
            148 | 149 => self.cup(p(4, 98), p(96, 2), false, true, thin),
            221 | 222 => self.cup(p(4, 2), p(96, 98), true, true, thin),
            152 | 153 => self.strokes(&[p(3, 99), p(50, 2), p(97, 99)], thin),
            150 | 151 => self.strokes(&[p(3, 1), p(50, 98), p(97, 1)], thin),
            _ => {
                self.ellipse(p(50, 50), (w / 2 - thin / 2, h / 2 - thin / 2), thin);
                match n {
                    156 | 157 => {
                        self.stroke(p(3, 50), p(97, 50), thin);
                        self.stroke(p(50, 3), p(50, 97), thin);
                    }
                    180 | 181 => self.stroke(p(3, 50), p(97, 50), thin),
                    154 | 155 => {
                        self.stroke(p(17, 17), p(83, 83), thin);
                        self.stroke(p(17, 83), p(83, 17), thin);
                    }
                    182 | 183 => self.stroke(p(17, 17), p(83, 83), thin),
                    _ => self.stroke(p(44, 50), p(56, 50), w * 12 / 100),
                }
            }
        }
    }

    /// Two legs from `a` to `b` (the closed end), round or square.
    fn cup(&mut self, a: (i32, i32), b: (i32, i32), _up: bool, square: bool, t: i32) {
        let (ax, bx, open, closed) = (a.0, b.0, a.1, b.1);
        if square {
            return self.strokes(&[(ax, open), (ax, closed), (bx, closed), (bx, open)], t);
        }
        let (r, middle) = ((bx - ax) / 2, (ax + bx) / 2);
        let bend = closed + if open > closed { r } else { -r };
        let mut points = vec![(ax, open), (ax, bend)];
        for (c, s) in [(92, 38), (71, 71), (38, 92), (0, 100), (-38, 92), (-71, 71), (-92, 38)] {
            points.push((middle - r * c / 100, bend + (closed - bend) * s / 100));
        }
        points.extend([(bx, bend), (bx, open)]);
        self.strokes(&points, t);
    }

    fn ellipse(&mut self, (cx, cy): (i32, i32), (rx, ry): (i32, i32), t: i32) {
        const QUARTER: [(i32, i32); 6] = [(1000, 0), (951, 309), (809, 588), (588, 809), (309, 951), (0, 1000)];
        let turn = |q: usize, (c, s): (i32, i32)| [(c, s), (-s, c), (-c, -s), (s, -c)][q];
        let mut points: Vec<(i32, i32)> = (0..4)
            .flat_map(|q| QUARTER[..5].iter().map(move |&p| turn(q, p)))
            .map(|(c, s)| (cx + rx * c / 1000, cy + ry * s / 1000))
            .collect();
        points.push(points[0]);
        self.strokes(&points, t);
    }
}

const WAVE_LOW: &[(i32, i32)] = &[(10, 24), (28, 40), (46, 38), (74, 24), (92, 22), (110, 38)];
const WAVE_MIDDLE: &[(i32, i32)] = &[(10, 42), (28, 58), (46, 56), (74, 42), (92, 40), (110, 56)];
const WAVE_HIGH: &[(i32, i32)] = &[(10, 60), (28, 76), (46, 74), (74, 60), (92, 58), (110, 74)];
const WAVE_TOP: &[(i32, i32)] = &[(10, 78), (28, 94), (46, 92), (74, 78), (92, 76), (110, 92)];

fn positioned(ch: char, style: &FontStyle, x: i32, baseline: i32, advance: i32) -> PositionedGlyph {
    PositionedGlyph {
        token_index: 0,
        ch,
        x_wpu: x,
        baseline_y_wpu: baseline,
        advance_wpu: advance,
        is_space: ch == ' ',
        style: style.clone(),
        underline: false,
        double_underline: false,
        strikeout: false,
        outline: false,
        shadow: false,
        redline: false,
        reverse_video: false,
        color_rgb: [0, 0, 0],
        highlight_rgb: None,
        run: crate::layout::RunStart::GoesOn,
        underline_offset_wpu: 24,
        underline_thickness_wpu: 12,
        strikeout_offset_wpu: 0,
    }
}

