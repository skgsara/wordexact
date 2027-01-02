//! Setting an equation: where WP 8.1 puts every character, measured from the formulas it keeps in packets
//! `64` and from its PostScript (`docs/re/38-graphics.md`).
//!
//! The numbers here are for 12-point text (an em of 200 WPU) and grow with the size, except for 11 that WP
//! takes away below every line of text. Heights count up from the baseline.

use super::parse::{Align, Cell, Delimiter, EqChar, EqNode, GridKind};
use super::EqItem;
use crate::layout::{FontMetricsProvider, FontStyle};

/// Size of a 12-point font in fiftieths of a point.
pub(super) const SIZE: i32 = 600;
/// Free room around an equation.
pub(super) const MARGIN: i32 = 22;

/// Something set, from its left edge and its baseline.
#[derive(Debug, Clone, Default)]
pub(super) struct Set {
    pub width: i32,
    pub ascent: i32,
    pub descent: i32,
    pub items: Vec<EqItem>,
}

impl Set {
    fn height(&self) -> i32 {
        self.ascent + self.descent
    }

    fn put(&mut self, other: Set, dx: i32, dy: i32) {
        self.items.extend(other.items.into_iter().map(|mut i| {
            i.x += dx;
            i.y += dy;
            i
        }));
    }
}

/// What holds for the text being set.
#[derive(Debug, Clone, Copy)]
struct Look {
    /// Font size of the equation in fiftieths of a point.
    base: i32,
    /// How many scripts it is inside.
    depth: u8,
    bold: bool,
    italic: Option<bool>,
}

impl Look {
    /// Scripts have two thirds of the size, scripts of scripts a half.
    fn size(self) -> i32 {
        match self.depth {
            0 => self.base,
            1 => scale(self.base, 2, 3),
            _ => scale(self.base, 1, 2),
        }
    }

    fn deeper(self) -> Self {
        Self { depth: (self.depth + 1).min(2), ..self }
    }

    /// A measure of full-size text at this size.
    fn part(self, wpu: i32) -> i32 {
        scale(wpu, self.size(), SIZE)
    }

    /// A measure that is the same inside scripts.
    fn whole(self, wpu: i32) -> i32 {
        wpu * self.base / SIZE
    }

    /// Between lines: with what is added to their heights, the same part of the size everywhere.
    fn gap(self) -> i32 {
        scale(self.size(), 1, 18) - self.whole(22)
    }

    fn text_height(self) -> (i32, i32) {
        let em = self.size();
        (scale(em, 220, 1000) + self.whole(22), scale(em, 90, 1000) - 11)
    }
}

/// `v * n / d`, rounded.
pub(super) fn scale(v: i32, n: i32, d: i32) -> i32 {
    let (p, d) = (i64::from(v) * i64::from(n) * 2, i64::from(d));
    ((p + d * p.signum()) / (2 * d)).clamp(-100_000_000, 100_000_000) as i32
}

/// Largest width and height of anything in an equation.
const WIDEST: i32 = 1_000_000;
const HIGHEST: i32 = 200_000;
const MOST_ITEMS: usize = 100_000;

pub(super) struct Setter<'a> {
    metrics: &'a dyn FontMetricsProvider,
    style: FontStyle,
    /// Size of the text set last: the delimiters around it take their width from it.
    last: i32,
    /// Something was larger than the limits; nothing is set from there on.
    too_large: bool,
}

/// Advance of WP's own signs at 12 points, for those that are not 120: set 6, then the Greek of set 8.
const WIDTH_6: &[(u8, i32)] = &[
    (1, 121), (9, 80), (17, 80), (20, 93), (31, 50), (35, 133), (36, 67), (39, 113), (44, 96), (48, 67), (49, 67), (51, 133), (52, 160),
    (56, 153), (91, 100), (92, 100), (123, 153), (124, 153), (141, 133), (142, 133), (167, 150), (168, 160), (169, 160),
    (182, 93), (183, 100), (218, 133), (230, 66),
];
const WIDTH_8: &[(u8, i32)] = &[
    (0, 145), (1, 142), (2, 132), (3, 142), (6, 121), (7, 128), (8, 164), (9, 133), (10, 132), (11, 104), (12, 129),
    (13, 118), (14, 150), (15, 142), (16, 141), (17, 116), (18, 72), (19, 90), (20, 148), (21, 107), (22, 141),
    (23, 132), (24, 174), (25, 98), (26, 148), (27, 126), (28, 161), (29, 120), (30, 141), (31, 133), (32, 144),
    (33, 143), (34, 117), (35, 136), (36, 163), (37, 136), (39, 115), (40, 121), (41, 118), (42, 140), (43, 126),
    (44, 176), (45, 135), (46, 139), (47, 124), (48, 183), (49, 157), (50, 173), (51, 169), (70, 118), (71, 138),
    (73, 169), (74, 133), (77, 153),
];

/// A large sign at full size: bottom below and top above the baseline, width, and the room behind it.
pub(super) struct LargeSign {
    below: i32,
    above: i32,
    pub width: i32,
    after: i32,
}

pub(super) fn large_sign(n: u8) -> LargeSign {
    let tall = |width: i32, after| LargeSign { below: 55, above: 165, width, after };
    let plain = |width| LargeSign { below: 0, above: 0, width, after: 0 };
    match n {
        73 => tall(220, 55),
        74 | 75 => tall(225, 56),
        144 | 145 | 147 => tall(172, 43),
        149 | 222 => tall(173, 43),
        151 | 153 => tall(180, 45),
        155 | 157 | 159 | 181 | 183 => tall(242, 61),
        76 => LargeSign { below: 132, above: 198, width: 125, after: 0 },
        77 => LargeSign { below: 132, above: 198, width: 127, after: 0 },
        6 => plain(148),
        7 | 8 => plain(152),
        9 | 10 => plain(65),
        61 | 62 | 146 => plain(116),
        148 | 150 | 152 | 221 => plain(122),
        154 | 156 | 158 | 180 | 182 => plain(164),
        21 | 29 => plain(48),
        37 | 43 | 49 | 55 => plain(39),
        128 => plain(44),
        132 => plain(47),
        184 | 191 => plain(62),
        100 | 107 => plain(46),
        114 | 121 => plain(37),
        136 | 140 => plain(68),
        _ => plain(100),
    }
}

/// One kind of delimiter: number of its smallest sign in set 7 on the left and on the right, and the width
/// it takes up, for the heights 132, 198, 264 and 330 and for one put together from pieces.
pub(super) struct Sides {
    pub left: u8,
    pub right: u8,
    left_width: [i32; 5],
    right_width: [i32; 5],
}

pub(super) fn sides(d: Delimiter) -> Sides {
    let same = |n, w| Sides { left: n, right: n, left_width: w, right_width: w };
    let pair = |left, right, w| Sides { left, right, left_width: w, right_width: w };
    match d {
        Delimiter::Paren => pair(100, 107, [46, 43, 45, 47, 111]),
        Delimiter::Bracket => pair(114, 121, [37, 38, 40, 42, 43]),
        Delimiter::DoubleBracket => pair(184, 191, [62, 64, 67, 70, 73]),
        Delimiter::Brace => {
            Sides { left: 21, right: 29, left_width: [48, 56, 64, 63, 54], right_width: [48, 56, 64, 73, 79] }
        }
        Delimiter::Angle => {
            Sides { left: 128, right: 132, left_width: [44, 62, 75, 75, 75], right_width: [47, 65, 79, 79, 79] }
        }
        Delimiter::Floor => Sides { left: 37, right: 43, left_width: [39, 42, 45, 49, 41], right_width: [39, 42, 46, 49, 47] },
        Delimiter::Ceiling => pair(49, 55, [39, 42, 46, 49, 52]),
        Delimiter::Line => same(11, [15; 5]),
        Delimiter::DoubleLine => same(16, [40; 5]),
        Delimiter::Slash => same(136, [68, 97, 124, 152, 152]),
        Delimiter::Backslash => same(140, [68; 5]),
    }
}

/// Advance of a character at `size`.
pub(super) fn char_width(
    metrics: &dyn FontMetricsProvider,
    style: &FontStyle,
    c: EqChar,
    size: i32,
    bold: bool,
    italic: bool,
) -> i32 {
    let table = |t: &[(u8, i32)], n| t.iter().find(|w| w.0 == n).map_or(120, |w| w.1);
    match c {
        EqChar::Wp(6, n) => scale(table(WIDTH_6, n), size, SIZE),
        EqChar::Wp(8, n) => scale(table(WIDTH_8, n), size, SIZE),
        EqChar::Wp(7, n) => scale(large_sign(n).width, size, SIZE),
        EqChar::Wp(9, 0) => scale(146, size, SIZE),
        EqChar::Wp(..) => 0,
        // From WP's own font.
        EqChar::Text('|') => scale(103, size, SIZE),
        EqChar::Text(c) => {
            let style = FontStyle { bold: style.bold || bold, italic, ..style.clone() };
            scale(metrics.char_width_em(&style, c), size, 3000)
        }
    }
}

impl<'a> Setter<'a> {
    pub fn new(metrics: &'a dyn FontMetricsProvider, style: &FontStyle) -> Self {
        Self { metrics, style: style.clone(), last: style.size_50pt as i32, too_large: false }
    }

    fn char_width(&self, c: EqChar, size: i32, bold: bool, italic: bool) -> i32 {
        char_width(self.metrics, &self.style, c, size, bold, italic)
    }

    fn word(&mut self, text: &[EqChar], italic: bool, look: Look) -> Set {
        let size = look.size();
        self.last = size;
        let italic = look.italic.unwrap_or(italic);
        let (ascent, descent) = look.text_height();
        let width = text.iter().map(|&c| self.char_width(c, size, look.bold, italic)).sum();
        let item = EqItem { bold: look.bold, italic, depth: look.depth, ..EqItem::new(text.to_vec(), size) };
        Set { width, ascent, descent, items: vec![item] }
    }

    fn large(&mut self, n: u8, look: Look) -> Set {
        let sign = large_sign(n);
        self.last = look.size();
        let (mut ascent, mut descent) = look.text_height();
        if sign.above > 0 {
            let more = look.part(11) - look.gap();
            (ascent, descent) = (look.part(sign.above) + more, look.part(sign.below));
        }
        let item = EqItem {
            y: -look.part(sign.below),
            bold: look.bold,
            depth: look.depth,
            ..EqItem::new(vec![EqChar::Wp(7, n)], look.size())
        };
        Set { width: look.part(sign.width), ascent, descent, items: vec![item] }
    }

    /// The bar of a fraction or over something, from `x` on, with its top at `y`.
    fn bar(x: i32, y: i32, width: i32, look: Look) -> EqItem {
        let size_x = width * SIZE / 111;
        EqItem { x, y, size_x, depth: look.depth, ..EqItem::new(vec![EqChar::Wp(7, 3)], look.base) }
    }

    /// Room behind a large sign, which comes after its scripts and limits.
    fn room_after(node: &EqNode, look: Look) -> i32 {
        match node {
            EqNode::Large(n) => look.part(large_sign(*n).after),
            EqNode::Script { base, .. } | EqNode::Limits { base, .. } | EqNode::Primes { base, .. } => {
                Self::room_after(base, look)
            }
            EqNode::Styled { body, .. }
            | EqNode::Phantom(body)
            | EqNode::Scaled { body, .. }
            | EqNode::Accent { body, .. } => Self::room_after(body, look),
            _ => 0,
        }
    }

    fn row(&mut self, items: &[EqNode], look: Look) -> Set {
        let mut out = Set::default();
        let mut up = 0;
        for node in items {
            if !self.check(out.width, out.ascent.max(up), out.descent.max(-up)) {
                return Set::default();
            }
            if let EqNode::Raise(percent) = node {
                up += scale(look.size(), *percent, 300);
                let (ascent, descent) = look.text_height();
                (out.ascent, out.descent) = (out.ascent.max(ascent), out.descent.max(descent));
                continue;
            }
            let set = self.node(node, look);
            out.ascent = out.ascent.max(set.ascent + up);
            out.descent = out.descent.max(set.descent - up.min(0));
            let width = set.width + Self::room_after(node, look);
            let x = out.width;
            out.put(set, x, up);
            out.width += width;
        }
        if items.iter().all(|n| matches!(n, EqNode::Space(_) | EqNode::Raise(_))) {
            let (ascent, descent) = look.text_height();
            // Spaces alone have no depth: an empty line of a stack is 165 high and not 208 (live probe, 40 formulas).
            let descent = if items.iter().any(|n| matches!(n, EqNode::Raise(_))) { descent - up } else { 0 };
            (out.ascent, out.descent) = (out.ascent.max(ascent + up), out.descent.max(descent));
        }
        out
    }

    /// `None`: it is too large.
    pub fn whole(&mut self, node: &EqNode) -> Option<Set> {
        let set = self.node(node, Look { base: self.style.size_50pt as i32, depth: 0, bold: false, italic: None });
        (!self.too_large).then_some(set)
    }

    /// Note whether a size is beyond the limits, so that sums of a few sizes never overflow.
    fn check(&mut self, width: i32, up: i32, down: i32) -> bool {
        self.too_large |= width.abs() > WIDEST || up.abs().max(down.abs()) > HIGHEST;
        !self.too_large
    }

    fn node(&mut self, node: &EqNode, look: Look) -> Set {
        if self.too_large {
            return Set::default();
        }
        let set = self.node_inner(node, look);
        self.too_large |= set.items.len() > MOST_ITEMS;
        if self.check(set.width, set.ascent, set.descent) { set } else { Set::default() }
    }

    fn node_inner(&mut self, node: &EqNode, look: Look) -> Set {
        match node {
            EqNode::Row(items) => self.row(items, look),
            EqNode::Group(body) => match &**body {
                EqNode::Row(items) => self.row(items, look),
                one => self.row(std::slice::from_ref(one), look),
            },
            EqNode::Word { text, italic } => self.word(text, *italic, look),
            EqNode::Large(n) => self.large(*n, look),
            EqNode::Accent { sign, body } => self.accent(*sign, body, look),
            EqNode::Primes { base, count } => {
                let strokes = EqNode::Word { text: vec![EqChar::Wp(6, 230); usize::from(*count)], italic: false };
                self.script(base, Some(&strokes), None, look)
            }
            EqNode::Script { base, sup, sub } => self.script(base, sup.as_deref(), sub.as_deref(), look),
            EqNode::Limits { base, from, to } => self.limits(base, from, to.as_deref(), look),
            EqNode::Frac { num, den, small, bar, .. } => self.fraction([num, den], *small, *bar, look),
            EqNode::Root { index, body } => self.root(index.as_deref(), body, look),
            EqNode::Delim { left, body, right } => self.delimited(*left, body, *right, look),
            EqNode::Grid { rows, kind } => self.grid(rows, *kind, 100, look),
            EqNode::Line { over, body } => self.line(*over, body, look),
            EqNode::Styled { bold, italic, body } => {
                self.node(body, Look { bold: look.bold || *bold, italic: italic.or(look.italic), ..look })
            }
            EqNode::Space(percent) => Set { width: scale(look.size(), *percent, 300), ..Set::default() },
            EqNode::Raise(_) => Set::default(),
            EqNode::Phantom(body) => Set { items: Vec::new(), ..self.node(body, look) },
            EqNode::Scaled { percent, body } => {
                let mut set = self.node(body, look);
                let times = |v: i32| scale(v, i32::from(*percent), 100);
                // Large signs grow only upwards.
                let wide = matches!(**body, EqNode::Large(_)) && *percent > 100;
                if !wide {
                    set.width = times(set.width);
                }
                let extra = if wide { 0 } else { 22 };
                set.ascent = set.ascent.max(times(set.ascent - extra) + extra);
                set.descent = times(set.descent);
                for i in &mut set.items {
                    (i.x, i.y, i.size_y) = (times(i.x), times(i.y), times(i.size_y));
                    if !wide {
                        i.size_x = times(i.size_x);
                    }
                }
                self.last = times(self.last);
                set
            }
            EqNode::LineSpace { percent, body } => {
                let percent = i32::from(*percent);
                if let EqNode::Grid { rows, kind: kind @ GridKind::Matrix } = &**body {
                    return self.grid(rows, *kind, percent, look);
                }
                let mut set = match &**body {
                    EqNode::Grid { rows, kind } => self.grid(rows, *kind, percent, look),
                    other => self.node(other, look),
                };
                // WP widens it too, and leaves it in the middle.
                if percent > 100 {
                    let wider = scale(set.width, percent - 100, 100);
                    set.items.iter_mut().for_each(|i| i.x += wider / 2);
                    set.width += wider;
                }
                set
            }
            EqNode::LongDivision { square, body } => {
                let body = self.node(body, look);
                let size_y = scale(body.height() * 12 + look.gap() * 11, 60, 158);
                let room = look.whole(36);
                let (bottom, width) = (-body.descent, body.width);
                let sign = |n, x, size_x| EqItem {
                    x,
                    y: bottom,
                    size_x,
                    depth: look.depth,
                    ..EqItem::new(vec![EqChar::Wp(7, n)], size_y)
                };
                let (ascent, descent) = (body.ascent + look.part(49), body.descent);
                let mut out = Set { width: width + room, ascent, descent, items: Vec::new() };
                out.items.push(sign(5, room, width * SIZE / 140));
                out.items.push(sign(if *square { 223 } else { 224 }, 0, look.base));
                out.put(body, room, 0);
                out
            }
        }
    }

    fn accent(&mut self, sign: (u8, u8), body: &EqNode, look: Look) -> Set {
        let mut set = self.node(body, look);
        let (first, italic) = match body {
            EqNode::Word { text, italic } => (text.first().copied(), look.italic.unwrap_or(*italic)),
            _ => (None, false),
        };
        let tall = match first {
            Some(EqChar::Text(c)) => c.is_ascii_uppercase() || c.is_ascii_digit() || "bdfhijklt".contains(c),
            Some(EqChar::Wp(8, n)) => n < 52 && n % 2 == 0 || matches!(n, 3 | 9 | 13 | 17 | 23 | 29 | 49 | 71),
            Some(EqChar::Wp(..)) => true,
            None => false,
        };
        // From the middle of the letter to the left edge of the sign, in half units.
        let left = match sign {
            (1, 21) | (6, 47) => 100,
            (6, 224) => 127,
            (6, 225) => 109,
            (1, 14 | 15 | 19 | 22) => 69,
            _ => 67,
        };
        let lean = if italic { 42 + if tall { 22 } else { 0 } } else { 0 };
        let size = look.size();
        let x = (set.width + scale(lean - left, size, SIZE)) / 2;
        let up = if tall { look.part(43) } else { 0 };
        set.ascent += up;
        set.width = set.width.max(look.part(89));
        let accent = EqItem {
            x,
            y: up,
            accent: true,
            bold: look.bold,
            depth: look.depth,
            ..EqItem::new(vec![EqChar::Wp(sign.0, sign.1)], size)
        };
        set.items.insert(0, accent);
        set
    }

    fn script(&mut self, base: &EqNode, sup: Option<&EqNode>, sub: Option<&EqNode>, look: Look) -> Set {
        let body = self.node(base, look);
        let mut inner = |n: &EqNode| {
            let mut set = self.node(n, look.deeper());
            set.width += Self::room_after(n, look.deeper());
            set
        };
        let (above, below) = (sup.map(&mut inner), sub.map(&mut inner));
        let ((ascent, descent), (_, script_descent)) = (look.text_height(), look.deeper().text_height());
        let above_large = if matches!(unaccented(base), EqNode::Large(76 | 77)) { look.part(11) - look.gap() } else { 0 };
        // The baselines of both: the upper one stands on a line over the baseline, or hangs near the top of
        // something high.
        let mut up = above.as_ref().map_or(0, |s| {
            (look.part(44) + s.descent).max(body.ascent - above_large - ascent + look.part(35) + script_descent + 11 - look.whole(11))
        });
        let fall = if look.depth < 2 { scale(look.size(), 115, 1000) - 10 } else { look.whole(30) };
        let mut down = below.as_ref().map_or(0, |s| {
            body.descent - descent + fall.max(s.ascent - scale(ascent, if look.depth < 2 { 6 } else { 10 }, 10))
        });
        // The room below is kept when they would touch and both move up.
        let mut lowest = below.as_ref().map_or(0, |s| down + s.descent);
        if let (Some(a), Some(b)) = (&above, &below) {
            if up - a.descent < b.ascent - down + look.gap() {
                up = look.part(71) + a.descent;
                down = b.ascent - look.part(71) + look.gap();
                lowest = lowest.max(down + b.descent);
            }
        }
        // Room that slanting letters need.
        let single = |n: &EqNode| matches!(unaccented(n), EqNode::Word { italic: true, .. });
        let letter = scale(32, look.deeper().size(), SIZE);
        let (sup_dx, sub_dx, letter_sup, letter_sub) = match unaccented(base) {
            EqNode::Word { italic: true, .. } => (32, 0, letter, 5 + 3 * i32::from(look.depth) / 2),
            EqNode::Large(76 | 77) => (32, -32, letter, letter),
            EqNode::Word { .. } | EqNode::Large(_) => (0, 0, 0, 0),
            _ => (0, 0, letter, letter),
        };
        let (sup_dx, sub_dx) = (look.part(sup_dx), look.part(sub_dx));
        let first = |n: &EqNode| match n {
            EqNode::Script { base, .. } | EqNode::Primes { base, .. } => single(base),
            n => single(n),
        };
        let x = body.width;
        let mut out = Set { width: x, ascent: body.ascent, descent: body.descent, items: Vec::new() };
        out.put(body, 0, 0);
        if let Some(set) = above {
            let dx = x + sup_dx + if sup.is_some_and(first) { letter_sup } else { 0 };
            out.width = out.width.max(dx + set.width);
            out.ascent = out.ascent.max(up + set.ascent);
            out.put(set, dx, up);
        }
        if let Some(set) = below {
            let dx = x + sub_dx + if sub.is_some_and(first) { letter_sub } else { 0 };
            out.width = out.width.max(dx + set.width);
            out.descent = out.descent.max(lowest);
            out.put(set, dx, -down);
        }
        out
    }

    fn limits(&mut self, base: &EqNode, from: &EqNode, to: Option<&EqNode>, look: Look) -> Set {
        let body = self.node(base, look);
        let mut limit = |n: &EqNode| {
            let mut set = self.node(n, look.deeper());
            set.width += Self::room_after(n, look.deeper());
            set
        };
        let below = limit(from);
        let above = to.map(limit);
        let width = body.width.max(below.width).max(above.as_ref().map_or(0, |a| a.width));
        let mut out = Set { width, ascent: body.ascent, descent: body.descent, items: Vec::new() };
        let middle = |w: i32| (width - w) / 2;
        let y = -body.descent - look.gap() - below.ascent;
        out.descent = below.descent - y;
        if let Some(above) = above {
            let y = body.ascent + look.gap() + above.descent;
            out.ascent = y + above.ascent;
            let x = middle(above.width);
            out.put(above, x, y);
        }
        let x = middle(body.width);
        out.put(body, x, 0);
        let x = middle(below.width);
        out.put(below, x, y);
        out
    }

    fn fraction(&mut self, [num, den]: [&EqNode; 2], small: bool, bar: bool, look: Look) -> Set {
        let inside = if small { look.deeper() } else { look };
        let mut inner = |n: &EqNode| {
            let mut set = self.node(n, inside);
            set.items.iter_mut().for_each(|i| i.x += look.whole(loose_shift(n)));
            set.width += Self::room_after(n, inside);
            set
        };
        let (num, den) = (inner(num), inner(den));
        // From the denominator to the bar, and from there to the numerator.
        let (to_bar, from_bar) = (scale(look.size(), 110, 1000) - look.whole(22) - if look.depth == 0 { 2 } else { 0 }, look.part(16));
        let (pad, shift) = if small { (look.whole(11), look.whole(5)) } else { (look.whole(16), look.whole(8)) };
        let widest = num.width.max(den.width);
        let bar_width = widest + look.part(32);
        let axis = look.part(44);
        let mut out = Set { width: bar_width + 2 * pad, ..Set::default() };
        let (up, down) = (axis + from_bar + num.descent, axis - to_bar - den.ascent);
        (out.ascent, out.descent) = (up + num.ascent, den.descent - down);
        if bar {
            out.items.push(Self::bar(pad, axis, bar_width, look));
        }
        for (set, y) in [(num, up), (den, down)] {
            let x = pad + shift + (bar_width - set.width) / 2;
            out.put(set, x, y);
        }
        out
    }

    fn root(&mut self, index: Option<&EqNode>, body: &EqNode, look: Look) -> Set {
        let index = index.map(|n| (n, self.node(n, look.deeper())));
        let room = Self::room_after(body, look);
        let mut body = self.node(body, look);
        body.width += room;
        let (h, bottom) = (body.height(), -body.descent);
        // Signs for 237, 316 and 395 (158 in scripts), stretched down; else one from pieces.
        let need = h + look.gap();
        let one = [(158, 5u8, 78u8), (237, 225, 79), (316, 226, 80), (395, 227, 81)].into_iter();
        let one = one.skip(usize::from(look.depth == 0)).find(|s| need <= look.whole(s.0));
        let (lead, mut out) = (look.whole(111), Set { descent: body.descent, ..Set::default() });
        let item = |n, x, y, size_x, size_y| EqItem {
            x,
            y,
            size_x,
            depth: look.depth,
            ..EqItem::new(vec![EqChar::Wp(7, n)], size_y)
        };
        let body_x = if let Some((height, bar, sign)) = one {
            let size_y = scale(need, SIZE, height);
            out.items = vec![item(bar, lead, bottom, body.width * SIZE / 140, size_y), item(sign, 0, bottom, look.base, size_y)];
            out.ascent = body.ascent + look.part(49);
            lead
        } else {
            let size = look.base;
            let pieces = (scale(h, SIZE, size) + 37 - 356 + 65).div_euclid(66).max(0);
            let up = |v: i32| bottom + look.whole(198 + 66 * v);
            let top = up(pieces);
            let lead = look.whole(178);
            out.items = vec![item(228, lead, top, body.width * SIZE / 140, size), item(84, 0, top, size, size)];
            out.items.extend((0..pieces).rev().map(|i| item(83, 0, up(i), size, size)));
            out.items.push(item(82, 0, bottom, size, size));
            out.ascent = top + look.whole(158 + 12);
            lead
        };
        out.width = body_x + body.width;
        out.put(body, body_x, 0);
        if let Some((node, index)) = index {
            // An index in italics reaches less far over the sign.
            let slanted = matches!(unaccented(node), EqNode::Word { italic: true, .. });
            let behind = if look.depth > 0 { 37 } else if slanted { 40 } else { 49 };
            let dx = (index.width - look.whole(behind)).max(0);
            out.items.iter_mut().for_each(|i| i.x += dx);
            out.width += dx;
            let y = scale(out.ascent, 6, 10) - look.whole(12) - 2 + index.descent;
            out.ascent = out.ascent.max(y + index.ascent);
            out.put(index, 0, y);
        }
        out
    }

    fn delimited(&mut self, left: Option<Delimiter>, body: &EqNode, right: Option<Delimiter>, look: Look) -> Set {
        let body = self.node(body, look);
        // Delimiters around scripts are narrower.
        let last = self.last.min(look.base);
        let bottom = -body.descent;
        let need = (body.height() - look.whole(22)).max(1);
        let class = [132, 198, 264, 330].iter().position(|h| need < look.whole(*h)).unwrap_or(4);
        let mut out = Set { ascent: body.ascent, descent: body.descent, ..Set::default() };
        let room = |w: i32| if class == 4 { look.whole(w) } else { scale(w, last, SIZE) };
        if let Some(d) = left {
            let s = sides(d);
            out.width = room(s.left_width[class]);
            out.ascent = out.ascent.max(delimiter(&mut out.items, d, s.left, (0, bottom), need, look.base));
        }
        let x = out.width;
        out.width += body.width;
        out.put(body, x, 0);
        if let Some(d) = right {
            let (s, x) = (sides(d), out.width);
            out.ascent = out.ascent.max(delimiter(&mut out.items, d, s.right, (x, bottom), need, look.base));
            out.width += room(s.right_width[class]) + look.part(8);
        }
        out
    }

    fn line(&mut self, over: bool, body: &EqNode, look: Look) -> Set {
        let mut set = self.node(body, look);
        set.width += Self::room_after(body, look);
        let bar = if over {
            let y = set.ascent + look.gap();
            set.ascent += look.part(33);
            Self::bar(0, y, set.width, look)
        } else {
            set.descent += look.part(33);
            Self::bar(0, look.part(66) - set.descent, set.width, look)
        };
        set.items.insert(0, bar);
        set
    }

    /// Lines of cells, with the middle of the whole above the baseline. `percent`: the height of a line.
    fn grid(&mut self, rows: &[Vec<Cell>], kind: GridKind, percent: i32, look: Look) -> Set {
        let mut set_rows: Vec<Vec<Set>> = Vec::with_capacity(rows.len());
        for row in rows {
            let mut cells = Vec::with_capacity(row.len());
            for cell in row {
                let mut set = self.node(&cell.body, look);
                // Each fraction without braces of its own moves the line a little.
                let shift: i32 = match &cell.body {
                    EqNode::Row(items) => items.iter().map(loose_shift).sum(),
                    other => loose_shift(other),
                };
                let shift = look.whole(shift);
                set.items.iter_mut().for_each(|i| i.x += shift);
                cells.push(set);
            }
            set_rows.push(cells);
        }
        if let (GridKind::Stack, [only]) = (kind, &mut set_rows[..]) {
            return only.pop().unwrap_or_default();
        }
        let columns = set_rows.iter().map(Vec::len).max().unwrap_or(0);
        let widths: Vec<i32> =
            (0..columns).map(|c| set_rows.iter().filter_map(|r| r.get(c)).map(|s| s.width).max().unwrap_or(0)).collect();
        let sum = widths.iter().map(|w| i64::from(*w)).sum::<i64>() + columns as i64 * i64::from(look.part(132));
        if !self.check(i32::try_from(sum).unwrap_or(i32::MAX), 0, 0) {
            return Set::default();
        }
        let (across, between) = match kind {
            GridKind::Matrix => (look.part(132), look.part(99) + look.gap()),
            _ => (0, look.gap()),
        };
        let mut out = Set { width: widths.iter().sum::<i32>() + across * (columns as i32 - 1).max(0), ..Set::default() };
        let mut y = 0;
        for (cells, row) in set_rows.into_iter().zip(rows) {
            let ascent = cells.iter().map(|s| s.ascent).max().unwrap_or(0);
            let descent = cells.iter().map(|s| s.descent).max().unwrap_or(0);
            if y < 0 {
                let line = ascent + descent + between;
                y -= between + scale(line, percent - 100, 100);
            }
            y -= ascent;
            let mut x = 0;
            for ((set, cell), width) in cells.into_iter().zip(row).zip(&widths) {
                let dx = match cell.align {
                    Align::Left => 0,
                    Align::Center => (width - set.width) / 2,
                    Align::Right => width - set.width,
                };
                out.put(set, x + dx, y);
                x += width + across;
            }
            y -= descent;
            if !self.check(0, 0, y) {
                return Set::default();
            }
        }
        let up = -y / 2 + look.part(55);
        out.items.iter_mut().for_each(|i| i.y += up);
        (out.ascent, out.descent) = (up, -y - up);
        out
    }
}

fn unaccented(node: &EqNode) -> &EqNode {
    match node {
        EqNode::Accent { body, .. } => unaccented(body),
        EqNode::Styled { body, .. } => unaccented(body),
        node => node,
    }
}

fn loose_shift(node: &EqNode) -> i32 {
    match node {
        EqNode::Frac { small, loose: true, .. } => {
            if *small { 5 } else { 8 }
        }
        EqNode::Styled { body, .. } => loose_shift(body),
        _ => 0,
    }
}

/// Put one side into `items`, as the sign of the right height or from pieces. Returns how far up it
/// reaches.
fn delimiter(
    items: &mut Vec<EqItem>,
    d: Delimiter,
    number: u8,
    (x, bottom): (i32, i32),
    need: i32,
    base: i32,
) -> i32 {
    let real = |v: i32| scale(v, base, SIZE);
    let mut put = |n: u8, up: i32, size_y: i32| {
        items.push(EqItem { x, y: bottom + real(up), size_x: base, ..EqItem::new(vec![EqChar::Wp(7, n)], size_y) })
    };
    if d == Delimiter::Backslash {
        put(number, 0, need * SIZE / 132);
        return 0;
    }
    let heights = [132, 198, 264, 330];
    if let Some(i) = heights.iter().position(|h| need < real(*h)) {
        // WP puts the tallest single and double line together from one piece.
        if !(i == 3 && matches!(d, Delimiter::Line | Delimiter::DoubleLine)) {
            put(number + i as u8, 0, need * SIZE / heights[i]);
            return 0;
        }
    }
    let need = scale(need, SIZE, base);
    let pieces = (need - 396 + 65).div_euclid(66).max(0);
    let whole = |base: i32| (need - base + 65).div_euclid(66).max(0);
    let total = match d {
        Delimiter::Paren | Delimiter::Bracket | Delimiter::DoubleBracket => {
            put(number + 4, 198 + 66 * pieces, base);
            (0..pieces).rev().for_each(|i| put(number + 6, 198 + 66 * i, base));
            put(number + 5, 0, base);
            396 + 66 * pieces
        }
        Delimiter::Brace => {
            put(number + 4, 297 + 66 * pieces, base);
            (0..pieces).rev().for_each(|i| put(number + 7, 297 + 33 * (i + pieces), base));
            put(number + 5, 99 + 33 * pieces, base);
            (0..pieces).rev().for_each(|i| put(number + 7, 99 + 33 * i, base));
            put(number + 6, 0, base);
            396 + 66 * pieces
        }
        Delimiter::Line | Delimiter::DoubleLine => {
            let more = whole(330);
            put(number + 3, 66 * more, base);
            (0..more).rev().for_each(|i| put(number + 4, 66 * i, base));
            put(255, 0, 2 * base);
            330 + 66 * more
        }
        Delimiter::Floor => {
            let more = whole(264);
            put(255, 264 + 66 * more, 2 * base);
            (0..more).rev().for_each(|i| put(number + 5, 264 + 66 * i, base));
            put(number + 4, 0, base);
            264 + 66 * more
        }
        Delimiter::Ceiling => {
            let more = whole(264);
            put(number + 4, 66 * more, base);
            (0..more).rev().for_each(|i| put(number + 5, 66 * i, base));
            put(255, 0, 2 * base);
            264 + 66 * more
        }
        Delimiter::Angle | Delimiter::Slash | Delimiter::Backslash => {
            put(number + 3, 0, need * base / 330);
            return 0;
        }
    };
    bottom + real(total + 22)
}
