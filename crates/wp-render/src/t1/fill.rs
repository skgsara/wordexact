//! Closed polygons to pixel spans: scan conversion, thin mode, closing of gaps, extrema and the
//! clean-up of small sizes (note 29, sections 4.2 to 4.4 as restated in section 10).
//!
//! The work is done on one list of points per contour, in the order of the contour: the
//! places where the outline passes the centre line of a pixel row ("crossings") and the
//! corners of the outline between them ("vertices"). Every crossing knows, from its two
//! neighbours on the contour, whether the outline goes on in the row below, in the row above
//! or along its own row. Pixels that are added later are put into the list as small closed
//! detours of their own, so every later step sees them as part of the outline.
//!
//! The list is kept in one growing array. A point never moves; where points are put in
//! between, the array gets "jump" entries that say where the contour goes on.

use std::collections::BTreeMap;

use super::fixed::{div, mul, Fx};
use super::flatten::DPt;

/// The next crossing on the contour lies in the row below.
const DOWN_FWD: u16 = 0x0001;
/// The crossing before this one lies in the row below.
const DOWN_BACK: u16 = 0x0002;
const DOWN: u16 = 0x0003;
/// The next crossing lies in the same row, further right.
const RIGHT_FWD: u16 = 0x0004;
/// The crossing before this one lies in the same row, further right.
const RIGHT_BACK: u16 = 0x0008;
const RIGHT: u16 = 0x000C;
/// Slope class for thin mode, 1 to 5.
const CLASS_SHIFT: u16 = 4;
const CLASS: u16 = 0x00F0;
/// A neighbouring crossing lies in the row above.
const UP: u16 = 0x0100;
/// The clean-up took a pixel from this end of its span.
const CUT: u16 = 0x0200;
/// Left end of a span.
const LEFT: u16 = 0x0400;
/// Put in while closing gaps.
const NEW: u16 = 0x0800;
/// Not a point: the contour goes on elsewhere in the array.
const JUMP: u16 = 0x1000;
/// Not a crossing (a vertex or a jump).
const OFF: u16 = 0x2000;

const NONE: u32 = u32::MAX;

/// How far thin mode moves an edge, by slope class (1/65536 pixel).
const THIN: [Fx; 6] = [0, 4096, 19195, 23988, 28454, 32768];

#[derive(Debug, Clone, Copy)]
struct Node {
    flags: u16,
    /// Pixel column: the first column of the span for a left end, one past the last for a
    /// right end.
    col: i32,
    /// Next crossing of the row, from left to right.
    next: u32,
    /// Position; for a jump, `x` is where the contour goes on forwards and `y` backwards.
    x: Fx,
    y: Fx,
}

/// Ink of one row: `start..end` pixel columns, in order.
pub type Spans = Vec<(i32, i32)>;

/// What a glyph needs besides its outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mode {
    /// Below 34 pixels per em every corner of the outline is kept as a vertex.
    pub all_vertices: bool,
    /// Thin mode with the standard device width S (note 29, section 2.5).
    pub thin: Option<Fx>,
    /// The clean-up of small sizes.
    pub clean: bool,
}

struct Fill {
    n: Vec<Node>,
    rows: BTreeMap<i32, u32>,
    /// Vertices where the outline turns from going left to going right, and the reverse.
    minima: Vec<u32>,
    maxima: Vec<u32>,
    top: i32,
    bottom: i32,
    min_col: i32,
    max_col: i32,
}

fn centre(v: i32) -> Fx {
    (v << 16) | 0x8000
}

fn slope_class(k: Fx) -> u16 {
    let a = k.unsigned_abs();
    if a < 8629 {
        1
    } else if a < 85408 {
        2
    } else if a < 158218 {
        3
    } else if a < 497795 {
        4
    } else {
        5
    }
}

/// A passage of the outline through a column centre: its height, the point before it and the
/// direction along the contour (1 forwards, 2 backwards).
#[derive(Debug, Clone, Copy)]
struct Pass {
    y: Fx,
    node: u32,
    dir: u32,
}

impl Fill {
    fn f(&self, i: u32) -> u16 {
        self.n[i as usize].flags
    }

    fn has(&self, i: u32, bit: u16) -> bool {
        self.n[i as usize].flags & bit != 0
    }

    fn col(&self, i: u32) -> i32 {
        self.n[i as usize].col
    }

    fn x(&self, i: u32) -> Fx {
        self.n[i as usize].x
    }

    fn y(&self, i: u32) -> Fx {
        self.n[i as usize].y
    }

    fn next(&self, i: u32) -> u32 {
        self.n[i as usize].next
    }

    fn row(&self, i: u32) -> i32 {
        self.n[i as usize].y >> 16
    }

    fn head(&self, row: i32) -> u32 {
        self.rows.get(&row).copied().unwrap_or(NONE)
    }

    fn push(&mut self, flags: u16, x: Fx, y: Fx) -> u32 {
        self.n.push(Node { flags, col: 0, next: NONE, x, y });
        (self.n.len() - 1) as u32
    }

    fn jump(&mut self) -> u32 {
        let i = self.n.len() as u32;
        self.n.push(Node { flags: JUMP | OFF, col: 0, next: NONE, x: i as Fx, y: i as Fx });
        i
    }

    /// One step along the contour, forwards (`dir` 1) or backwards.
    fn step(&self, i: u32, dir: u32) -> u32 {
        if dir == 1 {
            let t = i + 1;
            match self.n.get(t as usize) {
                Some(n) if n.flags & JUMP != 0 => n.x as u32,
                Some(_) => t,
                None => i,
            }
        } else {
            let t = i.wrapping_sub(1);
            match self.n.get(t as usize) {
                Some(n) if n.flags & JUMP != 0 => n.y as u32,
                Some(_) => t,
                None => i,
            }
        }
    }

    /// The next crossing on the contour.
    fn fwd(&self, i: u32) -> u32 {
        let mut t = i + 1;
        for _ in 0..=self.n.len() {
            let Some(n) = self.n.get(t as usize) else { return i };
            if n.flags & OFF == 0 {
                return t;
            }
            t = if n.flags & JUMP != 0 { n.x as u32 } else { t + 1 };
        }
        i
    }

    /// The crossing before this point on the contour.
    fn back(&self, i: u32) -> u32 {
        let mut t = i.wrapping_sub(1);
        for _ in 0..=self.n.len() {
            let Some(n) = self.n.get(t as usize) else { return i };
            if n.flags & OFF == 0 {
                return t;
            }
            t = if n.flags & JUMP != 0 { n.y as u32 } else { t.wrapping_sub(1) };
        }
        i
    }

    /// Steps until a point that was not put in while closing gaps.
    fn step_old(&self, i: u32, dir: u32) -> u32 {
        let mut t = i;
        for _ in 0..=self.n.len() {
            t = self.step(t, dir);
            if !self.has(t, NEW) {
                break;
            }
        }
        t
    }

    /// Where a point is now, if room was made behind it.
    fn now(&self, mut i: u32) -> u32 {
        while i != NONE && self.has(i, JUMP) {
            let t = self.x(i) as u32;
            if t == i {
                break;
            }
            i = t;
        }
        i
    }

    /// The left end of the span a crossing belongs to.
    fn left_of(&self, i: u32) -> u32 {
        if self.has(i, LEFT) {
            return i;
        }
        let mut l = self.head(self.row(i));
        while l != NONE {
            let r = self.next(l);
            if r == i || r == NONE {
                return l;
            }
            l = self.next(r);
        }
        i
    }

    /// The other end of the span of a left end.
    fn right_of(&self, l: u32) -> u32 {
        let r = self.next(l);
        if r == NONE {
            l
        } else {
            r
        }
    }

    fn down_of(&self, i: u32) -> u32 {
        if self.f(i) & DOWN == DOWN_FWD {
            self.fwd(i)
        } else {
            self.back(i)
        }
    }

    fn up_of(&self, i: u32) -> u32 {
        let t = self.step(i, 1);
        if self.y(i) < self.y(t) {
            self.fwd(i)
        } else {
            self.back(i)
        }
    }

    /// Work out again how the crossings from `from` forwards to `to` are joined.
    fn relink(&mut self, from: u32, to: u32) {
        let mut i = from;
        for _ in 0..=self.n.len() {
            let mut f = self.f(i) & !(UP | 0x000F);
            let (x, y) = (self.x(i), self.y(i));
            let p = self.back(i);
            if self.y(p) < y {
                f |= DOWN_BACK;
            } else if y < self.y(p) {
                f |= UP;
            } else if x < self.x(p) || (self.x(p) == x && i < p) {
                f |= RIGHT_BACK;
            }
            let q = self.fwd(i);
            if self.y(q) < y {
                f |= DOWN_FWD;
            } else if y < self.y(q) {
                f |= UP;
            } else if x < self.x(q) || (self.x(q) == x && i < q) {
                f |= RIGHT_FWD;
            }
            self.n[i as usize].flags = f;
            if i == to {
                break;
            }
            i = q;
        }
    }

    /// Put a crossing into the list of its row, after all that are not further right.
    fn into_row(&mut self, i: u32) {
        let row = self.row(i);
        let mut cur = self.head(row);
        let mut prev = NONE;
        while cur != NONE && self.x(cur) <= self.x(i) {
            prev = cur;
            cur = self.next(cur);
        }
        if prev == NONE {
            self.rows.insert(row, i);
        } else {
            self.n[prev as usize].next = i;
        }
        self.n[i as usize].next = cur;
    }

    // ------------------------------------------------------------------ scan conversion

    fn contour(&mut self, pts: &[DPt], mode: &Mode) {
        if pts.len() < 3 {
            return;
        }
        let start = pts[0];
        let mut rest: Vec<DPt> = pts[1..].to_vec();
        if rest.last() != Some(&start) {
            rest.push(start);
        }
        let head = self.jump();
        let mut minima: Vec<u32> = Vec::new();
        let mut maxima: Vec<u32> = Vec::new();
        let (mut x0, mut y0) = start;
        if y0 & 0xFFFF == 0x8000 {
            y0 += 1;
        }
        // Direction so far: 1 left, 2 right, 3 straight up or down; 4 up, 5 down, 6 level.
        let (mut xdir, mut ydir) = (0u8, 0u8);
        let mut last = NONE;
        let mut any = false;
        for &(x1, mut y1) in &rest {
            if y1 & 0xFFFF == 0x8000 {
                y1 += 1;
            }
            let k = div(x1.wrapping_sub(x0), y1.wrapping_sub(y0));
            let mut vertex = if mode.all_vertices { self.push(OFF, x0, y0) } else { NONE };
            let turn = if x1 < x0 { 1 } else if x1 == x0 { 3 } else { 2 };
            if xdir != turn {
                if xdir != 0 {
                    if vertex == NONE {
                        vertex = self.push(OFF, x0, y0);
                    }
                    let to_min = match turn {
                        1 => false,
                        3 => xdir == 1,
                        _ => true,
                    };
                    if to_min {
                        minima.push(vertex);
                    } else {
                        maxima.push(vertex);
                    }
                }
                xdir = turn;
            }
            let vdir = if y1 < y0 { 5 } else if y1 == y0 { 6 } else { 4 };
            if ydir != vdir && vertex == NONE {
                self.push(OFF, x0, y0);
            }
            ydir = vdir;
            if vdir != 6 {
                let down = vdir == 5;
                // The first row centre on the way.
                let mut c = if down {
                    (y0.wrapping_sub(0x8000) & !0xFFFF) | 0x8000
                } else {
                    (y0.wrapping_add(0x8000) & !0xFFFF) | 0x8000
                };
                if (down && y1 <= c) || (!down && c <= y1) {
                    let class = if mode.thin.is_some() { slope_class(k) << CLASS_SHIFT } else { 0 };
                    let mut x = x0.wrapping_add(mul(k, c.wrapping_sub(y0)));
                    let mut node = self.push(class, x, c);
                    any = true;
                    if last == NONE {
                        self.n[node as usize].flags |= UP;
                    } else if c < self.y(last) {
                        let fl = &mut self.n[last as usize].flags;
                        *fl = (*fl & !DOWN) | if down { DOWN_FWD } else { DOWN_BACK };
                        self.n[node as usize].flags |= UP;
                    } else if self.y(last) < c {
                        let fl = &mut self.n[node as usize].flags;
                        *fl = (*fl & !DOWN) | DOWN_BACK;
                        self.n[last as usize].flags |= UP;
                    } else if x < self.x(last) {
                        let fl = &mut self.n[node as usize].flags;
                        *fl = (*fl & !RIGHT) | RIGHT_BACK;
                    } else {
                        self.n[last as usize].flags |= RIGHT_FWD;
                    }
                    loop {
                        last = node;
                        c = if down { c.wrapping_sub(0x10000) } else { c.wrapping_add(0x10000) };
                        if (down && c < y1) || (!down && y1 < c) {
                            break;
                        }
                        x = if down { x.wrapping_sub(k) } else { x.wrapping_add(k) };
                        let nn = self.push(class, x, c);
                        if down {
                            let fl = &mut self.n[node as usize].flags;
                            *fl = (*fl & !DOWN) | DOWN_FWD;
                            self.n[nn as usize].flags |= UP;
                        } else {
                            let fl = &mut self.n[nn as usize].flags;
                            *fl = (*fl & !DOWN) | DOWN_BACK;
                            self.n[node as usize].flags |= UP;
                        }
                        node = nn;
                    }
                }
            }
            x0 = x1;
            y0 = y1;
        }
        // Close the list: after the last point comes the first.
        let last_node = (self.n.len() - 1) as u32;
        let first = head + 1;
        self.n[head as usize].y = last_node as Fx;
        let tail = self.jump();
        self.n[tail as usize].x = first as Fx;
        if !any {
            return;
        }
        let lc = if self.has(last_node, OFF) { self.back(last_node) } else { last_node };
        let fc = self.fwd(lc);
        self.relink(lc, fc);
        // The start point is a turn too, seen from the last direction.
        let nb = self.step(first, 1);
        let turn = if self.x(nb) < self.x(first) { 1 } else if self.x(nb) == self.x(first) { 3 } else { 2 };
        if xdir != turn {
            let to_min = match turn {
                1 => false,
                3 => xdir == 1,
                _ => true,
            };
            if to_min {
                minima.push(first);
            } else {
                maxima.push(first);
            }
        }
        // Latest first, and the latest contour first.
        minima.reverse();
        maxima.reverse();
        minima.append(&mut self.minima);
        maxima.append(&mut self.maxima);
        self.minima = minima;
        self.maxima = maxima;
    }

    /// The crossings of every row from left to right; false when there are none.
    fn make_rows(&mut self) -> bool {
        for i in 0..self.n.len() as u32 {
            if !self.has(i, OFF) {
                self.into_row(i);
            }
        }
        let (Some((&bottom, _)), Some((&top, _))) = (self.rows.first_key_value(), self.rows.last_key_value()) else {
            return false;
        };
        self.top = top;
        self.bottom = bottom;
        true
    }

    /// Pair the crossings of each row to spans; thin mode moves the crossings first.
    fn make_spans(&mut self, thin: Option<Fx>) {
        let mut table = THIN;
        if let Some(s) = thin {
            if s > 0x10000 {
                for t in table.iter_mut().skip(1) {
                    *t = mul(*t, 2 * s - 0x10000).min(0x10000);
                }
            }
        }
        self.min_col = i32::MAX;
        let mut max_end = i32::MIN;
        let heads: Vec<u32> = self.rows.values().copied().collect();
        for head in heads {
            let mut l = head;
            let mut r = NONE;
            while l != NONE {
                r = self.next(l);
                if r == NONE {
                    break;
                }
                self.n[l as usize].flags |= LEFT;
                if thin.is_some() {
                    let tl = table[((self.f(l) & CLASS) >> CLASS_SHIFT) as usize % 6];
                    let tr = table[((self.f(r) & CLASS) >> CLASS_SHIFT) as usize % 6];
                    let (xl, xr) = (self.x(l).wrapping_add(tl), self.x(r).wrapping_sub(tr));
                    self.n[l as usize].x = xl;
                    self.n[r as usize].x = xr;
                    if xr <= xl {
                        let m = (xl.wrapping_sub(tl).wrapping_add(xr).wrapping_add(tr)) >> 1;
                        self.n[l as usize].x = m;
                        self.n[r as usize].x = m + 1;
                    }
                }
                let (xl, xr) = (self.x(l), self.x(r));
                let (a, b) = ((xl.wrapping_add(0x8000)) >> 16, (xr.wrapping_add(0x8000)) >> 16);
                if a == b {
                    let c = xl.wrapping_add(xr) >> 17;
                    self.n[l as usize].col = c;
                    self.n[r as usize].col = c + 1;
                } else {
                    self.n[l as usize].col = a;
                    self.n[r as usize].col = b;
                }
                l = self.next(r);
            }
            if r != NONE {
                max_end = max_end.max(self.col(r));
            }
            self.min_col = self.min_col.min(self.col(head));
        }
        self.max_col = max_end - 1;
    }

    fn widen(&mut self, col: i32, row: i32) {
        self.min_col = self.min_col.min(col);
        self.max_col = self.max_col.max(col);
        self.bottom = self.bottom.min(row);
        self.top = self.top.max(row);
    }

    // ------------------------------------------------------------------ closing gaps

    /// The height at which the line from point `a` to point `b` passes `x`, if it does.
    fn passage(&self, a: u32, b: u32, x: Fx) -> Option<Fx> {
        let (ax, bx) = (self.x(a), self.x(b));
        if ((x <= ax && bx <= x) || (ax <= x && x <= bx)) && bx != ax {
            let slope = div(self.y(b).wrapping_sub(self.y(a)), bx.wrapping_sub(ax));
            Some(mul(x.wrapping_sub(ax), slope).wrapping_add(self.y(a)))
        } else {
            None
        }
    }

    /// Make a span next to column `col` in `row` one pixel longer, if the outline piece of
    /// `p` ends in such a span.
    fn attach(&mut self, col: i32, row: i32, p: Pass) -> bool {
        let e = if p.dir == 1 { self.fwd(p.node) } else { self.back(p.node) };
        let mut done = false;
        if row == self.row(e) {
            let l = self.left_of(e);
            let r = self.right_of(l);
            if col == self.col(l) - 1 {
                self.n[l as usize].col = col;
                done = true;
            } else if col == self.col(r) {
                self.n[r as usize].col = col + 1;
                done = true;
            }
        }
        if !done {
            let mut s = p.node;
            if self.has(s, OFF) {
                s = if p.dir == 1 { self.back(s) } else { self.fwd(s) };
            }
            if row != self.row(s) {
                return false;
            }
            let l = self.left_of(s);
            let r = self.right_of(l);
            if col == self.col(l) - 1 {
                self.n[l as usize].col = col;
            } else if col == self.col(r) {
                self.n[r as usize].col = col + 1;
            } else {
                return false;
            }
        }
        self.widen(col, row);
        true
    }

    fn covers(&self, crossing: u32, col: i32, row: i32) -> bool {
        if row != self.row(crossing) {
            return false;
        }
        let l = self.left_of(crossing);
        self.col(l) <= col && col < self.col(self.right_of(l))
    }

    /// Put a pixel of its own at (`col`, `row`) into the outline, between the point `node` and
    /// its neighbour in direction `dir`.
    fn insert(&mut self, col: i32, row: i32, node: u32, dir: u32) {
        let nb = self.step(node, dir);
        let (mut first, mut second) = if dir == 1 { (node, nb) } else { (nb, node) };
        if self.x(second) == self.x(first) {
            return;
        }
        let t = if self.has(first, OFF) { self.back(first) } else { first };
        if self.covers(t, col, row) {
            return;
        }
        let t = if self.has(second, OFF) { self.fwd(second) } else { second };
        if self.covers(t, col, row) {
            return;
        }
        self.widen(col, row);
        // Room behind `first`.
        let j1 = self.jump();
        self.n[j1 as usize].flags |= NEW;
        let after = first + 1;
        let moved = !self.has(after, JUMP);
        let first_was_crossing = !self.has(first, OFF);
        let mut copy = NONE;
        if moved {
            let node = self.n[first as usize];
            self.n.push(node);
            copy = (self.n.len() - 1) as u32;
            if first_was_crossing {
                let r = self.row(first);
                let head = self.head(r);
                if head == first {
                    self.rows.insert(r, copy);
                } else {
                    let mut p = head;
                    while p != NONE && self.next(p) != first {
                        p = self.next(p);
                    }
                    if p != NONE {
                        self.n[p as usize].next = copy;
                    }
                }
            }
        }
        let (fx, fy) = (self.x(first), self.y(first));
        let sy = self.y(second);
        let second_is_crossing = !self.has(second, OFF);
        // A free place in the row for the two new crossings.
        let mut x = centre(col);
        let y = centre(row);
        let mut inside = false;
        let mut t = self.head(row);
        let mut hit = NONE;
        while t != NONE && self.x(t) <= x.wrapping_add(1) {
            let r = self.next(t);
            if r == NONE {
                break;
            }
            if x.wrapping_sub(1) <= self.x(r) {
                hit = r;
                break;
            }
            t = self.next(r);
        }
        if hit != NONE {
            inside = true;
            if self.x(hit) <= x.wrapping_add(1) || x.wrapping_sub(1) <= self.x(t) {
                let mut r = hit;
                loop {
                    let nl = self.next(r);
                    if nl == NONE || self.x(r).wrapping_add(4) < self.x(nl) {
                        x = self.x(r).wrapping_add(2);
                        inside = false;
                        break;
                    }
                    let nr = self.next(nl);
                    if nr == NONE || self.x(nr) > self.x(nl).wrapping_add(4) {
                        x = self.x(nl).wrapping_add(2);
                        break;
                    }
                    r = nr;
                }
            }
        }
        let dx: Fx = if x < fx { 1 } else { -1 };
        let dy: Fx = if y < fy || y < sy { -1 } else { 1 };
        let block = self.n.len() as u32;
        if first_was_crossing {
            self.push(OFF, x + dx, y - dy);
        }
        let n1 = self.push(0, x + dx, y);
        self.into_row(n1);
        self.push(OFF, x, y + dy);
        let n2 = self.push(0, x - dx, y);
        self.into_row(n2);
        if second_is_crossing {
            self.push(OFF, x - dx, y - dy);
        }
        let (l, r) = if self.x(n2) < self.x(n1) { (n2, n1) } else { (n1, n2) };
        self.n[l as usize].col = col;
        self.mark_left(l);
        self.n[r as usize].col = if inside { col } else { col + 1 };
        self.mark_left(r);
        // Join the new points into the contour.
        let j2 = self.jump();
        let last_new = j2 - 1;
        if moved {
            let before = first - 1;
            let pred = if self.has(before, JUMP) { self.y(before) as u32 } else { before };
            let f = &mut self.n[first as usize];
            f.flags |= JUMP | OFF;
            f.x = copy as Fx;
            f.y = last_new as Fx;
            // The jump behind the point before leads to the copy.
            let lead = pred + 1;
            if (lead as usize) < self.n.len() && self.has(lead, JUMP) {
                self.n[lead as usize].x = copy as Fx;
            }
            self.n[j1 as usize].y = pred as Fx;
            self.n[j2 as usize].x = after as Fx;
        } else {
            let land = self.x(after) as u32;
            self.n[j2 as usize].x = land as Fx;
            self.n[after as usize].x = block as Fx;
            let before_land = land.wrapping_sub(1);
            if (before_land as usize) < self.n.len() {
                self.n[before_land as usize].y = last_new as Fx;
            }
            self.n[j1 as usize].y = first as Fx;
        }
        for i in block..=j2 {
            self.n[i as usize].flags |= NEW;
        }
        first = self.now(first);
        second = self.now(second);
        if self.has(second, OFF) {
            second = self.fwd(second);
        }
        if self.has(first, OFF) {
            first = self.back(first);
        }
        self.relink(first, second);
    }

    /// A new crossing is a left end when it stands first in a pair of its row.
    fn mark_left(&mut self, i: u32) {
        let mut l = self.head(self.row(i));
        while l != NONE {
            if l == i {
                self.n[i as usize].flags |= LEFT;
                return;
            }
            let r = self.next(l);
            if r == i || r == NONE {
                return;
            }
            l = self.next(r);
        }
    }

    fn place(&mut self, col: i32, a: Pass, b: Pass, may_insert: bool) -> bool {
        let row = a.y.wrapping_add(b.y) >> 17;
        if self.attach(col, row, a) {
            return true;
        }
        if !may_insert {
            return false;
        }
        if self.attach(col, row, b) {
            return true;
        }
        let c = centre(row);
        let pick = if a.y < c {
            if a.y < b.y {
                b
            } else {
                a
            }
        } else if b.y < a.y {
            b
        } else {
            a
        };
        self.insert(col, row, pick.node, pick.dir);
        true
    }

    /// Walk from `from` in direction `dir` to the next crossing and report every passage of `x`.
    fn walk(&self, from: u32, dir: u32, x: Fx, mut seen: impl FnMut(Pass)) {
        let mut c = from;
        for _ in 0..=self.n.len() {
            let nn = self.step_old(c, dir);
            if let Some(y) = self.passage(c, nn, x) {
                seen(Pass { y, node: c, dir });
            }
            c = nn;
            if !self.has(nn, OFF) {
                break;
            }
        }
    }

    /// One pixel in column `col` for the outline piece that leaves `node` in direction `dir`.
    /// `ink_above` says on which side of the piece its ink lies. Returns false only when the
    /// pixel could not be joined to a span and `may_insert` is off.
    fn fill_col(&mut self, node: u32, dir: u32, col: i32, ink_above: bool, may_insert: bool) -> bool {
        let x = centre(col);
        let none = Pass { y: 0, node: NONE, dir: 0 };
        let mut best = Pass { y: if ink_above { i32::MIN } else { i32::MAX }, ..none };
        let mut high = Pass { y: i32::MIN, ..none };
        let mut low = Pass { y: i32::MAX, ..none };
        self.walk(node, dir, x, |p| {
            if !ink_above {
                if p.y < best.y {
                    low = best;
                    best = p;
                } else if p.y < low.y {
                    low = p;
                }
            } else if best.y < p.y {
                high = best;
                best = p;
            } else if high.y < p.y {
                high = p;
            }
        });
        if best.y == i32::MIN || best.y == i32::MAX {
            return true;
        }
        let mut row = self.row(node);
        if self.y(node) < self.y(self.step(node, dir)) {
            row += 1;
        }
        // The other outline pieces between the same two rows.
        for (r, upper) in [(row, true), (row - 1, false)] {
            let mut m = self.head(r);
            while m != NONE {
                let cur = m;
                m = self.next(m);
                if cur == node {
                    continue;
                }
                let mut d = if upper { (self.f(cur) & DOWN) as u32 } else { 0 };
                if d == 0 {
                    d = ((self.f(cur) & RIGHT) >> 2) as u32;
                    if d == 0 {
                        continue;
                    }
                    if d == 3 {
                        let t = self.step_old(cur, 1);
                        let first_fits = if upper { self.y(t) < self.y(cur) } else { self.y(cur) < self.y(t) };
                        d = if first_fits { 1 } else { 2 };
                    } else {
                        let t = self.step_old(cur, d);
                        let away = if upper { self.y(cur) < self.y(t) } else { self.y(t) < self.y(cur) };
                        if away {
                            continue;
                        }
                    }
                }
                let mut c = cur;
                if self.has(c, NEW) {
                    c = if d == 1 { self.fwd(c) } else { self.back(c) };
                    if self.has(c, NEW) {
                        continue;
                    }
                    d = !d & 3;
                }
                self.walk(c, d, x, |p| {
                    if !ink_above {
                        if high.y < p.y {
                            high = p;
                        }
                    } else if p.y < low.y {
                        low = p;
                    }
                });
            }
        }
        let other = if !ink_above {
            if high.y == i32::MIN {
                if low.y == i32::MAX {
                    return true;
                }
                low
            } else {
                high
            }
        } else if low.y == i32::MAX {
            if high.y == i32::MIN {
                return true;
            }
            high
        } else {
            low
        };
        self.place(col, best, other, may_insert)
    }

    /// Columns `c0..=c1`, from the first as long as the pixels join a span, the rest from the
    /// last backwards.
    fn fill_range(&mut self, mut node: u32, dir: u32, mut c0: i32, mut c1: i32, ink_above: bool) {
        loop {
            if !self.fill_col(node, dir, c0, ink_above, false) {
                while c0 <= c1 {
                    node = self.now(node);
                    self.fill_col(node, dir, c1, ink_above, true);
                    c1 -= 1;
                }
                return;
            }
            node = self.now(node);
            c0 += 1;
            if c0 > c1 {
                return;
            }
        }
    }

    /// The columns between two spans (left ends `a`, `b`) along the piece that leaves `node`.
    fn between(&mut self, a: u32, b: u32, node: u32, dir: u32, a_is_node: bool) {
        if self.col(a) < self.col(b) {
            self.fill_range(node, dir, self.col(self.right_of(a)), self.col(b) - 1, a_is_node);
        } else {
            self.fill_range(node, dir, self.col(self.right_of(b)), self.col(a) - 1, !a_is_node);
        }
    }

    /// Two crossings that follow each other on the contour in neighbouring rows.
    fn join(&mut self, p1: u32, p2: u32) {
        let a = self.left_of(p1);
        let b = self.left_of(p2);
        if self.col(self.right_of(b)) < self.col(a) || self.col(self.right_of(a)) < self.col(b) {
            self.between(a, b, p1, (self.f(p1) & DOWN) as u32, a == p1);
        }
    }

    /// The span a crossing leads to in the row below (`below`) or above, if it has ink.
    fn reached(&self, i: u32, below: bool) -> u32 {
        if i == NONE {
            return NONE;
        }
        let r = if below {
            if self.f(i) & DOWN == 0 {
                return NONE;
            }
            self.down_of(i)
        } else {
            if !self.has(i, UP) {
                return NONE;
            }
            self.up_of(i)
        };
        let l = self.left_of(r);
        if self.col(self.right_of(l)) <= self.col(l) {
            NONE
        } else {
            l
        }
    }

    /// Two crossings joined along their row with white between their spans.
    fn join_in_row(&mut self, node: u32, dir: u32) {
        if dir == 3 {
            self.join_in_row(node, 1);
            let node = self.now(node);
            self.join_in_row(node, 2);
            return;
        }
        let o = if dir == 1 { self.fwd(node) } else { self.back(node) };
        if self.has(node, LEFT) && !self.has(o, LEFT) {
            return;
        }
        let a = self.left_of(node);
        let b = self.left_of(o);
        if self.col(self.right_of(a)) >= self.col(b) {
            return;
        }
        let mut node = node;
        let below = self.y(self.step(node, dir)) < self.y(node);
        let mut c0 = self.col(self.right_of(a));
        let c1 = self.col(b) - 1;
        let p = self.reached(a, below);
        let q = self.reached(self.next(b), below);
        // The spans the two ends reach in the row beside the outline, left one first.
        let (mut near, mut far) = if q == NONE {
            (NONE, p)
        } else if p == NONE {
            (NONE, q)
        } else if self.col(p) <= self.col(q) {
            (p, q)
        } else {
            (q, p)
        };
        if near != NONE {
            if c0 < self.col(near) {
                self.fill_range(node, dir, c0, c1.min(self.col(near) - 1), !below);
                node = self.now(node);
                near = self.now(near);
            }
            c0 = c0.max(self.col(self.right_of(near)));
        }
        if far != NONE && c0 <= c1 {
            far = self.now(far);
            if c0 < self.col(far) {
                self.fill_range(node, dir, c0, c1.min(self.col(far) - 1), !below);
                node = self.now(node);
                far = self.now(far);
            }
            c0 = c0.max(self.col(self.right_of(far)));
        }
        if c0 <= c1 {
            self.fill_range(node, dir, c0, c1, !below);
        }
    }

    fn close_gaps(&mut self) {
        let (top, bottom) = (self.top, self.bottom);
        let mut row = top;
        while row >= bottom {
            let mut l = self.head(row);
            while l != NONE {
                let mut r = self.next(l);
                if r == NONE {
                    break;
                }
                let mut rd = NONE;
                if self.f(r) & DOWN != 0 {
                    rd = self.down_of(r);
                }
                if self.f(l) & DOWN == 0 {
                    if rd != NONE {
                        self.join(r, rd);
                        l = self.now(l);
                        r = self.now(r);
                    }
                } else {
                    let ld = self.down_of(l);
                    if !self.has(ld, LEFT) || rd != self.next(ld) {
                        self.join(l, ld);
                        l = self.now(l);
                        r = self.now(r);
                        if rd != NONE && self.f(r) & DOWN != 0 {
                            rd = self.now(rd);
                            self.join(r, rd);
                            l = self.now(l);
                            r = self.now(r);
                        }
                    } else if self.col(rd) < self.col(l) || self.col(r) < self.col(ld) {
                        self.between(l, ld, l, (self.f(l) & DOWN) as u32, true);
                        l = self.now(l);
                        r = self.now(r);
                    }
                }
                if self.f(l) & RIGHT != 0 {
                    self.join_in_row(l, ((self.f(l) & RIGHT) >> 2) as u32);
                    l = self.now(l);
                    r = self.now(r);
                }
                let _ = l;
                if self.f(r) & RIGHT != 0 {
                    self.join_in_row(r, ((self.f(r) & RIGHT) >> 2) as u32);
                    r = self.now(r);
                }
                l = self.next(r);
            }
            row -= 1;
        }
        self.extrema();
    }

    /// The first two passages of column `col` going forwards from `start` give one pixel.
    fn tip(&mut self, start: u32, col: i32) {
        let x = centre(col);
        let mut first: Option<Pass> = None;
        let mut c = start;
        for _ in 0..=2 * self.n.len() {
            let nn = self.step_old(c, 1);
            if let Some(y) = self.passage(c, nn, x) {
                let p = Pass { y, node: c, dir: 1 };
                match first {
                    None => first = Some(p),
                    Some(a) => {
                        self.place(col, a, p, true);
                        return;
                    }
                }
            }
            c = nn;
        }
    }

    /// Turns of the outline that reach past the spans beside them get their columns.
    fn extrema(&mut self) {
        for is_min in [true, false] {
            let list = if is_min { self.minima.clone() } else { self.maxima.clone() };
            for v in list {
                let mut c = v;
                if self.has(c, JUMP) {
                    c = self.now(c);
                    for _ in 0..=self.n.len() {
                        if self.has(c, OFF) {
                            break;
                        }
                        c = self.step(c, 1);
                    }
                }
                if self.x(c) & 0xFFFF == 0x8000 {
                    self.n[c as usize].x += if is_min { 1 } else { -1 };
                }
                let a = self.left_of(self.fwd(c));
                let mut start = self.back(c);
                let b = self.left_of(start);
                let reach = self.x(c).wrapping_add(0x8000) >> 16;
                if is_min {
                    let from = self.col(a).min(self.col(b));
                    let mut col = from - 1;
                    while col >= reach {
                        self.tip(start, col);
                        start = self.now(start);
                        col -= 1;
                    }
                } else {
                    let from = self.col(self.right_of(a)).max(self.col(self.right_of(b)));
                    let mut col = from;
                    while col < reach {
                        self.tip(start, col);
                        start = self.now(start);
                        col += 1;
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------ clean-up

    fn ink(&self, col: i32, row: i32) -> bool {
        if row < self.bottom || row > self.top {
            return false;
        }
        let mut l = self.head(row);
        while l != NONE && self.col(l) <= col {
            let r = self.next(l);
            if r == NONE {
                break;
            }
            if col < self.col(r) {
                return true;
            }
            l = self.next(r);
        }
        false
    }

    /// The neighbours of column `col` among the spans from left end `a` to right end `b`,
    /// which lie `dy` rows above.
    fn neighbours(&self, a: u32, b: u32, col: i32, dy: i32, with_removed: bool) -> u8 {
        // Bits by position: clockwise from the upper left.
        const BIT: [u8; 9] = [64, 32, 16, 128, 0, 8, 1, 2, 4];
        if self.x(b) < self.x(a) {
            return 0;
        }
        let mut bits = 0u8;
        let (mut seen_left, mut stop) = (false, false);
        let mut l = a;
        for _ in 0..=self.n.len() {
            let e = self.next(l);
            if e == NONE {
                break;
            }
            let mut hi = self.col(e) - col - 1;
            let mut lo = self.col(l) - col;
            if with_removed {
                if self.has(e, CUT) {
                    hi += 1;
                }
                if self.has(l, CUT) {
                    lo -= 1;
                }
            }
            hi = hi.min(1);
            lo = lo.max(-1);
            let mut count = true;
            if self.f(e) & RIGHT == 0 {
                if hi != -1 {
                    if hi == 0 && (seen_left || dy == 0) {
                        stop = true;
                    }
                } else {
                    seen_left = true;
                    count = dy != 0;
                }
            }
            if count {
                let mut d = lo;
                while d <= hi {
                    bits |= BIT[(d + dy * 3 + 4) as usize];
                    d += 1;
                }
                if stop {
                    return bits;
                }
            }
            if e == b {
                return bits;
            }
            l = self.next(e);
            if l == NONE {
                break;
            }
        }
        bits
    }

    /// The neighbours of the pixel in column `col` of the span with left end `n` that belong
    /// to the same stroke, or `None` when the stroke cannot be followed.
    fn pattern(&self, n: u32, col: i32, with_removed: bool) -> Option<u8> {
        let row = self.row(n);
        let nx = self.next(n);
        if nx == NONE || self.x(nx) == self.x(n) {
            return None;
        }
        let head = self.head(row);
        let (mut can_down, mut can_up) = (true, true);
        // An arc along the row that passes over this span closes one side.
        let mut m = head;
        while m != NONE && m != nx {
            for (bit, dir) in [(RIGHT_FWD, 1u32), (RIGHT_BACK, 2u32)] {
                if !self.has(m, bit) {
                    continue;
                }
                let t = if dir == 1 { self.fwd(m) } else { self.back(m) };
                if self.x(n) < self.x(t) {
                    if self.has(t, LEFT) == self.has(m, LEFT) {
                        return None;
                    }
                    if self.y(n) < self.y(self.step(m, dir)) {
                        can_up = false;
                    } else {
                        can_down = false;
                    }
                }
            }
            m = self.next(m);
        }
        let mut bits = 0u8;
        let (mut first, mut last) = (NONE, NONE);
        // Among the crossings up to this span, the one whose neighbour in the other row lies
        // furthest right; among those after it, the one whose neighbour lies furthest left.
        let bracket = |this: &Fill, down: bool| -> Option<(u32, u32)> {
            let linked = |i: u32| if down { this.f(i) & DOWN != 0 } else { this.has(i, UP) };
            let other = |i: u32| if down { this.down_of(i) } else { this.up_of(i) };
            let mut a = NONE;
            let mut best = i32::MIN;
            let mut m = head;
            while m != NONE && m != nx {
                if linked(m) {
                    let x = this.x(other(m));
                    if best < x {
                        a = m;
                        best = x;
                    }
                }
                m = this.next(m);
            }
            if a == NONE {
                return None;
            }
            let mut b = NONE;
            let mut best = i32::MAX;
            let mut m = this.next(a);
            while m != NONE {
                if linked(m) {
                    let x = this.x(other(m));
                    if x < best {
                        b = m;
                        best = x;
                    }
                }
                m = this.next(m);
            }
            if b == NONE {
                return None;
            }
            Some((a, b))
        };
        if can_down {
            let (a, b) = bracket(self, true)?;
            first = a;
            last = b;
            let (da, db) = (self.down_of(a), self.down_of(b));
            if !self.has(da, LEFT) || self.has(db, LEFT) || self.x(db) <= self.x(da) {
                return None;
            }
            bits = self.neighbours(da, db, col, -1, with_removed);
        } else if self.f(n) & DOWN != 0 || self.f(nx) & DOWN != 0 {
            return None;
        }
        if can_up {
            let (a, b) = bracket(self, false)?;
            if can_down {
                if self.x(a) < self.x(first) {
                    first = a;
                }
                if self.x(last) < self.x(b) {
                    last = b;
                }
            } else {
                first = a;
                last = b;
            }
            let (ua, ub) = (self.up_of(a), self.up_of(b));
            if !self.has(ua, LEFT) || self.has(ub, LEFT) || self.x(ub) <= self.x(ua) {
                return None;
            }
            bits |= self.neighbours(ua, ub, col, 1, with_removed);
        } else {
            if self.has(n, UP) || self.has(nx, UP) {
                return None;
            }
            if !can_down {
                first = head;
                last = head;
                while self.next(last) != NONE {
                    last = self.next(last);
                }
            }
        }
        if first != NONE && last != NONE && self.has(first, LEFT) && !self.has(last, LEFT) {
            return Some(bits | self.neighbours(first, last, col, 0, with_removed));
        }
        None
    }

    /// What may be done with the pixel (`n1`, `c1`) seen towards the pixel (`n2`, `c2`):
    /// the neighbours as found, and (is a move, priority, direction) in order.
    fn actions(&self, n1: u32, c1: i32, n2: u32, c2: i32) -> (u8, Vec<(bool, u32, u8)>) {
        const DIR: [u8; 9] = [6, 5, 4, 7, 8, 3, 0, 1, 2];
        let Some(found) = self.pattern(n1, c1, true) else { return (0xFF, Vec::new()) };
        let idx = (c2 - c1) + (self.row(n2) - self.row(n1)) * 3 + 4;
        if !(0..9).contains(&idx) {
            return (found, Vec::new());
        }
        let dir = DIR[idx as usize] as u32;
        let mut pat = found;
        let (best, rot) = loop {
            if pat == 0 {
                break (0u8, (6u32.wrapping_sub(dir)) & 6);
            }
            let mut best = pat;
            let mut rot = 0u32;
            let mut p = pat;
            for k in [2u32, 4, 6] {
                let out = p >> 6;
                p = out | (p << 2);
                if p < best && out != 0 {
                    rot = k;
                    best = p;
                }
            }
            if (best != 1 && best != 2) || self.pattern(n1, c1, false) != Some(0) {
                break (best, rot);
            }
            pat = 0;
        };
        let d = ((dir + rot) & 7) as u8;
        let back = |t: u8| -> u8 { ((t as u32 + 8 - rot) & 7) as u8 };
        let list = table(best, d).iter().map(|&(mv, prio, t)| (mv, prio, back(t))).collect();
        (found, list)
    }

    fn removable(&self, n: u32, col: i32) -> bool {
        if col == self.col(n) {
            return !self.has(n, CUT);
        }
        let r = self.next(n);
        r != NONE && col == self.col(r) - 1 && !self.has(r, CUT)
    }

    fn remove(&mut self, n: u32, col: i32) {
        if col == self.col(n) {
            self.n[n as usize].col += 1;
            self.n[n as usize].flags |= CUT;
        } else {
            let r = self.next(n);
            self.n[r as usize].col -= 1;
            self.n[r as usize].flags |= CUT;
        }
    }

    /// Let a span of `row` that ends at `col` take the column.
    fn grow_right(&mut self, col: i32, row: i32) -> bool {
        let mut l = self.head(row);
        loop {
            if l == NONE {
                return false;
            }
            let r = self.next(l);
            if r == NONE {
                return false;
            }
            if col == self.col(r) {
                self.n[r as usize].col = col + 1;
                return true;
            }
            if self.has(r, CUT) && self.col(r) == col - 1 && self.col(r) <= self.col(l) {
                self.n[l as usize].col = col;
                self.n[l as usize].flags |= CUT;
                self.n[r as usize].flags &= !CUT;
                self.n[r as usize].col = col + 1;
                return true;
            }
            l = self.next(r);
        }
    }

    /// Let a span of `row` that starts right of `col` take the column.
    fn grow_left(&mut self, col: i32, row: i32) -> bool {
        let mut l = self.head(row);
        loop {
            if l == NONE {
                return false;
            }
            if self.col(l) == col + 1 {
                self.n[l as usize].col = col;
                return true;
            }
            let r = self.next(l);
            if r == NONE {
                return false;
            }
            if self.has(l, CUT) && self.col(l) == col + 2 && self.col(r) <= self.col(l) {
                self.n[r as usize].col = col + 1;
                self.n[l as usize].flags &= !CUT;
                self.n[r as usize].flags |= CUT;
                self.n[l as usize].col = col;
                return true;
            }
            l = self.next(r);
        }
    }

    fn try_act(&mut self, found: u8, act: (bool, u32, u8), n: u32, col: i32) -> bool {
        let row = self.row(n);
        let (is_move, _, dir) = act;
        if !is_move {
            if !self.removable(n, col) {
                return false;
            }
            self.remove(n, col);
            return true;
        }
        let single = self.next(n) != NONE && self.col(n) == self.col(self.next(n)) - 1;
        match dir {
            3 | 7 => {
                let d = if dir == 3 { 1 } else { -1 };
                let edge = if dir == 3 { self.max_col } else { self.min_col };
                if !single || col == edge {
                    return false;
                }
                if self.ink(col + 2 * d, row - 1) || self.ink(col + 2 * d, row) || self.ink(col + 2 * d, row + 1) || self.ink(col + d, row) {
                    return false;
                }
                let r = self.next(n);
                self.n[n as usize].col += d;
                self.n[r as usize].col += d;
                true
            }
            1 | 5 => {
                let d = if dir == 1 { 1 } else { -1 };
                let edge = if dir == 1 { self.top } else { self.bottom };
                if row == edge {
                    return false;
                }
                if self.ink(col - 1, row + 2 * d) || self.ink(col, row + 2 * d) || self.ink(col + 1, row + 2 * d) || self.ink(col, row + d) {
                    return false;
                }
                if !self.removable(n, col) {
                    return false;
                }
                // A neighbour on that side, left or right, takes the column.
                let (left_bit, right_bit) = if dir == 1 { (0x01, 0x04) } else { (0x40, 0x10) };
                let grown = (found & left_bit != 0 && self.grow_right(col, row + d))
                    || (found & right_bit != 0 && self.grow_left(col, row + d));
                if !grown {
                    return false;
                }
                self.remove(n, col);
                true
            }
            _ => true,
        }
    }

    /// Compare the pixel `c1` of the span `n1` with the touching pixel `c2` of the span `n2`.
    fn pair(&mut self, n1: u32, c1: i32, n2: u32, c2: i32) {
        let (found1, mut l1) = self.actions(n1, c1, n2, c2);
        let (found2, mut l2) = self.actions(n2, c2, n1, c1);
        let (mut i1, mut i2) = (0usize, 0usize);
        for _ in 0..64 {
            let p1 = l1.get(i1).map_or(0, |a| a.1);
            let p2 = l2.get(i2).map_or(0, |a| a.1);
            if p1 == p2 {
                if p1 == 0 {
                    return;
                }
                // The lower pixel, or in one row the right one, goes first.
                let favour_1 = if self.y(n2) == self.y(n1) { c2 < c1 } else { self.y(n1) < self.y(n2) };
                let list = if favour_1 { &mut l1[i1..] } else { &mut l2[i2..] };
                for a in list.iter_mut() {
                    a.1 += 1;
                }
            }
            let p1 = l1.get(i1).map_or(0, |a| a.1);
            let p2 = l2.get(i2).map_or(0, |a| a.1);
            if p2 < p1 {
                if self.try_act(found1, l1[i1], n1, c1) {
                    return;
                }
                i1 += 1;
            } else {
                if i2 >= l2.len() {
                    return;
                }
                if self.try_act(found2, l2[i2], n2, c2) {
                    return;
                }
                i2 += 1;
            }
        }
    }

    /// Two spans (left ends) that touch: which of their pixels are compared.
    fn compare(&mut self, a: u32, b: u32) {
        let (mut a, mut b) = (a, b);
        if a == NONE || b == NONE || self.next(a) == NONE || self.next(b) == NONE {
            return;
        }
        if self.col(a) >= self.col(self.next(a)) || self.col(b) >= self.col(self.next(b)) {
            return;
        }
        if self.col(b) < self.col(a) {
            std::mem::swap(&mut a, &mut b);
        }
        let ae = self.col(self.next(a));
        let be = self.col(self.next(b));
        if self.col(b) == ae {
            self.pair(a, ae - 1, b, self.col(b));
        } else if self.y(b) != self.y(a) {
            if ae - 1 == self.col(b) {
                self.pair(a, self.col(b), b, self.col(b));
            } else if self.col(a) == ae - 1 {
                self.pair(a, self.col(a), b, self.col(a));
            } else if self.col(b) == be - 1 {
                self.pair(a, self.col(b), b, self.col(b));
            }
        }
    }

    /// A white gap (from right end `p1` to the next left end) against the crossing `p2` of the
    /// row below.
    fn compare_gap(&mut self, p1: u32, p2: u32) {
        if self.next(p1) == NONE || self.next(p2) == NONE {
            return;
        }
        if self.col(self.next(p1)) <= self.col(p1) || self.col(self.next(p2)) <= self.col(p2) {
            return;
        }
        let (lo, hi) = if self.col(p2) < self.col(p1) { (p2, p1) } else { (p1, p2) };
        if self.col(hi) == self.col(self.next(lo)) {
            let a = self.left_of(hi);
            self.compare(a, self.next(lo));
        }
    }

    /// A span whose end is joined along the row: against the spans of the row on the side of
    /// the joining outline.
    fn compare_beside(&mut self, node: u32, dir: u32) {
        if dir == 3 {
            self.compare_beside(node, 1);
            self.compare_beside(node, 2);
            return;
        }
        let o = if dir == 1 { self.fwd(node) } else { self.back(node) };
        if self.has(o, LEFT) || self.next(node) == NONE {
            return;
        }
        let mut c0 = self.col(node);
        let mut c1 = self.col(self.next(node));
        let nb = self.step(node, dir);
        let row = if self.y(node) < self.y(nb) { self.row(node) + 1 } else { self.row(node) - 1 };
        let mut m = self.head(row);
        while m != NONE && self.col(m) <= c1 {
            let e = self.next(m);
            if e == NONE {
                break;
            }
            if c0 <= self.col(e) {
                self.compare(node, m);
                c0 = self.col(node);
                c1 = self.col(self.next(node));
            }
            m = self.next(e);
        }
    }

    fn clean(&mut self) {
        let (top, bottom) = (self.top, self.bottom);
        // Spans of one row that touch without being joined along the row.
        let mut row = top;
        while row >= bottom {
            let mut l = self.head(row);
            while l != NONE {
                let r = self.next(l);
                if r == NONE {
                    break;
                }
                let m = self.next(r);
                if m == NONE {
                    break;
                }
                if self.col(m) <= self.col(r) && self.f(r) & RIGHT == 0 {
                    self.compare(l, m);
                }
                l = m;
            }
            row -= 1;
        }
        let mut row = top;
        while row >= bottom {
            let mut l = self.head(row);
            while l != NONE {
                if self.f(l) & RIGHT != 0 {
                    self.compare_beside(l, ((self.f(l) & RIGHT) >> 2) as u32);
                }
                let r = self.next(l);
                if r == NONE {
                    break;
                }
                let l2 = self.next(r);
                if l2 == NONE {
                    break;
                }
                l = l2;
                // The white gap between this span and the next, and what is below it.
                let mut below_next = NONE;
                if self.f(l2) & DOWN != 0 {
                    below_next = self.down_of(l2);
                }
                if self.f(r) & DOWN != 0 {
                    let q = self.down_of(r);
                    if self.has(q, LEFT) && below_next != NONE && below_next == self.next(q) {
                        if self.col(below_next) < self.col(r) || self.col(l2) < self.col(q) {
                            self.compare_gap(r, q);
                        }
                        continue;
                    }
                    let qn = self.next(q);
                    if !self.has(q, LEFT) && qn != NONE && (self.col(qn) <= self.col(r) || self.col(l2) <= self.col(q)) {
                        self.compare_gap(r, q);
                    }
                }
                if below_next != NONE && self.has(below_next, LEFT) {
                    let mut pr = self.head(row - 1);
                    if pr != below_next && pr != NONE {
                        while self.next(pr) != NONE && self.next(pr) != below_next {
                            pr = self.next(pr);
                        }
                        if self.col(below_next) <= self.col(r) || self.col(l2) <= self.col(pr) {
                            self.compare_gap(r, pr);
                        }
                    }
                }
            }
            row -= 1;
        }
    }

    fn result(&self) -> BTreeMap<i32, Spans> {
        let mut out: BTreeMap<i32, Spans> = BTreeMap::new();
        for (&row, &head) in &self.rows {
            let mut spans: Spans = Vec::new();
            let mut l = head;
            while l != NONE {
                let r = self.next(l);
                if r == NONE {
                    break;
                }
                let (a, b) = (self.col(l), self.col(r));
                if a < b {
                    match spans.last_mut() {
                        Some(last) if a <= last.1 => {
                            last.0 = last.0.min(a);
                            last.1 = last.1.max(b);
                            // An earlier span may now be reached as well.
                            while spans.len() > 1 && spans[spans.len() - 2].1 >= spans[spans.len() - 1].0 {
                                let top = spans.pop().unwrap_or((a, b));
                                if let Some(prev) = spans.last_mut() {
                                    prev.0 = prev.0.min(top.0);
                                    prev.1 = prev.1.max(top.1);
                                }
                            }
                        }
                        _ => spans.push((a, b)),
                    }
                }
                l = self.next(r);
            }
            if !spans.is_empty() {
                out.insert(row, spans);
            }
        }
        out
    }
}

/// The table of the clean-up: neighbours of the pixel in normal form and the direction to the
/// other pixel give (is a move, priority, target position).
fn table(neighbours: u8, dir: u8) -> &'static [(bool, u32, u8)] {
    const R: bool = false;
    const M: bool = true;
    match (neighbours, dir) {
        (0b00001, 2 | 3) => &[(M, 40, 7), (R, 24, 0)],
        (0b00001, 4) => &[(M, 40, 7), (M, 40, 1), (R, 24, 0)],
        (0b00001, 5 | 6) => &[(M, 40, 1), (R, 24, 0)],
        (0b00010, 3 | 7) => &[(R, 10, 0)],
        (0b00010, 4..=6) => &[(R, 24, 0)],
        (0b00011, 3) => &[(R, 6, 0)],
        (0b00011, 4..=6) => &[(R, 20, 0)],
        (0b00101, 4..=6) => &[(M, 32, 1)],
        (0b00110, 4..=6) => &[(R, 20, 0)],
        (0b00110, 7) => &[(R, 6, 0)],
        (0b00111, 4..=6) => &[(R, 18, 0)],
        (0b01001, 5) => &[(M, 14, 1)],
        (0b01001, 6) => &[(M, 36, 1)],
        (0b01010, 5 | 7) => &[(R, 8, 0)],
        (0b01010, 6) => &[(R, 22, 0)],
        (0b01011, 5) => &[(R, 8, 0)],
        (0b01011, 6) => &[(R, 22, 0)],
        (0b01110, 5 | 7) => &[(R, 4, 0)],
        (0b01110, 6) => &[(R, 18, 0)],
        (0b01111, 5) => &[(R, 4, 0)],
        (0b01111, 6) => &[(R, 18, 0)],
        (0b10010, 6) => &[(M, 36, 3)],
        (0b10010, 7) => &[(M, 14, 3)],
        (0b10011, 6) => &[(M, 36, 3)],
        (0b10111, 6) => &[(M, 36, 3)],
        (0b11001, 6) => &[(M, 36, 1)],
        (0b11010, 6) => &[(R, 22, 0)],
        (0b11010, 7) => &[(R, 8, 0)],
        (0b11011, 6) => &[(R, 18, 0)],
        (0b11110, 6) => &[(R, 18, 0)],
        (0b11110, 7) => &[(R, 4, 0)],
        (0b11111, 6) => &[(R, 18, 0)],
        _ => &[],
    }
}

/// Fill closed polygons given in device pixels.
pub fn fill(contours: &[Vec<DPt>], mode: Mode) -> BTreeMap<i32, Spans> {
    let mut f = Fill {
        n: Vec::new(),
        rows: BTreeMap::new(),
        minima: Vec::new(),
        maxima: Vec::new(),
        top: 0,
        bottom: 0,
        min_col: 0,
        max_col: 0,
    };
    for c in contours {
        f.contour(c, &mode);
    }
    if !f.make_rows() {
        return BTreeMap::new();
    }
    f.make_spans(mode.thin);
    f.close_gaps();
    if mode.clean {
        f.clean();
    }
    f.result()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::t1::fixed::{HALF, ONE};

    const PLAIN: Mode = Mode { all_vertices: true, thin: None, clean: false };

    fn px(v: i32, sixteenths: i32) -> Fx {
        v * ONE + sixteenths * (ONE / 16)
    }

    fn rect(x0: Fx, y0: Fx, x1: Fx, y1: Fx) -> Vec<DPt> {
        vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    fn pixels(rows: &BTreeMap<i32, Spans>) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        for (&r, spans) in rows {
            for &(a, b) in spans {
                for c in a..b {
                    out.push((c, r));
                }
            }
        }
        out
    }

    #[test]
    fn a_rectangle_fills_the_pixels_whose_centres_it_holds() {
        let rows = fill(&[rect(ONE / 4, ONE / 4, 3 * ONE + ONE / 4, 2 * ONE + ONE / 4)], PLAIN);
        // Centres 0.5 and 1.5 lie inside in y; columns round(0.25)=0 .. round(3.25)=3.
        assert_eq!(rows.keys().copied().collect::<Vec<_>>(), vec![0, 1]);
        assert_eq!(rows[&0], vec![(0, 3)]);
        assert_eq!(rows[&1], vec![(0, 3)]);
    }

    #[test]
    fn a_sliver_still_gives_one_pixel() {
        let rows = fill(&[rect(ONE + 100, 0, ONE + 200, ONE)], PLAIN);
        assert_eq!(rows[&0], vec![(1, 2)]);
    }

    #[test]
    fn a_vertex_on_a_pixel_centre_counts_as_just_above() {
        // The triangle's lowest point is exactly on the centre of row 0: no crossing there.
        let tri = vec![(0, HALF), (4 * ONE, 3 * ONE), (0, 3 * ONE)];
        let rows = fill(&[tri], PLAIN);
        assert!(!rows.contains_key(&0));
        assert!(rows.contains_key(&1));
    }

    #[test]
    fn thin_mode_moves_both_edges_inwards() {
        // Vertical edges move 1/16 px each: 0.45..2.55 becomes 0.5125..2.4875, columns 1..2
        // instead of 0..3. The corners of the outline stay where they are, so in the one row
        // between them the turn of the outline still reaches its column (section 10.4).
        let r = rect(29491, 0, 167117, 6 * ONE);
        let plain = fill(&[r.clone()], PLAIN);
        assert!(plain.values().all(|s| s == &vec![(0, 3)]), "{plain:?}");
        let thin = fill(&[r], Mode { thin: Some(ONE), ..PLAIN });
        assert_eq!(thin.len(), 6);
        let narrow = thin.values().filter(|s| *s == &vec![(1, 2)]).count();
        assert!(narrow >= 4, "{thin:?}");
        assert!(thin.values().all(|s| s.len() == 1 && s[0].0 >= 0 && s[0].1 <= 3), "{thin:?}");
    }

    #[test]
    fn thin_mode_never_loses_a_stroke() {
        // 0.1 px wide: the edges would cross; they meet in the middle and keep one pixel.
        let r = rect(px(2, 4), 0, px(2, 4) + ONE / 10, ONE);
        let thin = Mode { thin: Some(ONE), ..PLAIN };
        assert_eq!(fill(&[r], thin)[&0], vec![(2, 3)]);
    }

    #[test]
    fn fewer_than_three_points_are_dropped() {
        assert!(fill(&[vec![(0, 0), (5 * ONE, 5 * ONE)]], PLAIN).is_empty());
        assert!(fill(&[], PLAIN).is_empty());
    }

    #[test]
    fn a_thin_shallow_stroke_gets_one_pixel_in_every_column() {
        // A band 0.25 px high rising 3 px over 12 px: its rows hold one pixel each, far apart.
        let band = vec![(px(0, 0), px(0, 4)), (px(12, 0), px(3, 4)), (px(12, 0), px(3, 8)), (px(0, 0), px(0, 8))];
        for all_vertices in [true, false] {
            let rows = fill(&[band.clone()], Mode { all_vertices, ..PLAIN });
            let px = pixels(&rows);
            for c in 0..12 {
                let in_col: Vec<i32> = px.iter().filter(|p| p.0 == c).map(|p| p.1).collect();
                assert_eq!(in_col.len(), 1, "column {c}: {rows:?}");
                // Each column's pixel is in the row its ink passes through.
                assert_eq!(in_col[0], (c + 2) / 4, "column {c}");
            }
        }
    }

    #[test]
    fn a_tip_beyond_the_spans_is_added() {
        // A triangle pointing right whose tip lies between two row centres.
        let tri = vec![(px(0, 0), px(0, 2)), (px(6, 0), px(1, 0)), (px(0, 0), px(1, 14))];
        let rows = fill(&[tri.clone()], PLAIN);
        let reach = pixels(&rows).iter().map(|p| p.0).max().unwrap_or(-1);
        // Columns up to, but not including, round(x max) = 6.
        assert_eq!(reach, 5, "{rows:?}");
        // Pointing left: columns down to round(x min).
        let mirrored: Vec<DPt> = tri.iter().rev().map(|&(x, y)| (px(8, 0) - x, y)).collect();
        let rows = fill(&[mirrored], PLAIN);
        let reach = pixels(&rows).iter().map(|p| p.0).min().unwrap_or(99);
        assert_eq!(reach, 2, "{rows:?}");
    }

    #[test]
    fn solid_shapes_stay_as_they_are() {
        let square = rect(px(1, 4), px(1, 4), px(5, 4), px(5, 4));
        for clean in [false, true] {
            let rows = fill(&[square.clone()], Mode { clean, ..PLAIN });
            assert_eq!(rows.len(), 4);
            assert!(rows.values().all(|s| s == &vec![(1, 5)]), "{rows:?}");
        }
    }

    #[test]
    fn the_clean_up_takes_the_corner_pixel_where_two_strokes_meet_at_a_corner() {
        // Two bars that touch only at a corner: one ends at (3, 3), the other starts at (4, 2).
        // Without the clean-up every pixel stays; with it exactly one pixel is taken or moved,
        // and never more than one per span end.
        let upper = rect(px(1, 0), px(3, 2), px(4, 0), px(3, 14));
        let lower = rect(px(4, 0), px(2, 2), px(7, 0), px(2, 14));
        let before = pixels(&fill(&[upper.clone(), lower.clone()], PLAIN));
        assert_eq!(before, vec![(4, 2), (5, 2), (6, 2), (1, 3), (2, 3), (3, 3)]);
        let after = pixels(&fill(&[upper, lower], Mode { clean: true, ..PLAIN }));
        assert_eq!(after.len(), 5, "{after:?}");
        // The lower pixel of the two that touch goes (note 29, section 10.6).
        assert!(!after.contains(&(4, 2)) && after.contains(&(3, 3)), "{after:?}");
    }

    #[test]
    fn the_clean_up_leaves_a_stroke_that_goes_on_diagonally() {
        // One diagonal band, every row joined to the next by the outline.
        let band = vec![(px(0, 2), px(0, 0)), (px(1, 6), px(0, 0)), (px(5, 6), px(4, 0)), (px(4, 2), px(4, 0))];
        let plain = fill(&[band.clone()], PLAIN);
        let cleaned = fill(&[band], Mode { clean: true, ..PLAIN });
        assert_eq!(plain, cleaned);
    }

    #[test]
    fn the_table_of_the_clean_up_has_47_entries() {
        let mut count = 0;
        for n in 0..=255u8 {
            for d in 0..8u8 {
                if !table(n, d).is_empty() {
                    count += 1;
                    // Normal form: no quarter turn gives a smaller value by bringing a bit round.
                    assert!(n < 32, "{n}");
                }
            }
        }
        assert_eq!(count, 47);
    }
}
