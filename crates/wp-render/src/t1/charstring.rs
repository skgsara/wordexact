//! The Type 1 charstring interpreter: a glyph program becomes a list of events in font units.
//!
//! Coordinates are absolute and include the left side bearing. Hints stay in the order in
//! which the program gives them, because a hint acts on the points that follow it.

use super::fixed::{div, Fx};
use super::parse::Font;

/// A point in font units (fixed point).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pt {
    pub x: Fx,
    pub y: Fx,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A horizontal stem: lower and upper y.
    HStem(Fx, Fx),
    /// A vertical stem: left and right x.
    VStem(Fx, Fx),
    HStem3([(Fx, Fx); 3]),
    VStem3([(Fx, Fx); 3]),
    /// Hint replacement (OtherSubrs 3): the stems before it no longer apply.
    Replace,
    Move(Pt),
    Line(Pt),
    Curve(Pt, Pt, Pt),
    /// Flex (OtherSubrs 0 to 2): reference point, the six points of two curves, and the height
    /// in hundredths of a pixel below which the two curves become a straight line.
    Flex { reference: Pt, points: [Pt; 6], height: Fx },
    Close,
}

/// An accented letter made of two other glyphs (`seac`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seac {
    pub asb: Fx,
    pub adx: Fx,
    pub ady: Fx,
    pub base: u8,
    pub accent: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Program {
    pub events: Vec<Event>,
    pub sbx: Fx,
    pub sby: Fx,
    pub wx: Fx,
    pub wy: Fx,
    pub seac: Option<Seac>,
}

const MAX_DEPTH: u32 = 16;
const MAX_STEPS: u32 = 200_000;

struct Interp<'a> {
    font: &'a Font,
    stack: Vec<i64>,
    ps: Vec<i64>,
    cur: Pt,
    out: Program,
    flex: Option<Vec<Pt>>,
    steps: u32,
    done: bool,
}

fn fx(v: i64) -> Fx {
    v.clamp(i32::MIN as i64 + 1, i32::MAX as i64) as Fx
}

fn ordered(a: Fx, b: Fx) -> (Fx, Fx) {
    (a.min(b), a.max(b))
}

impl Interp<'_> {
    fn arg(&self, i: usize) -> Fx {
        self.stack.get(i).copied().map(fx).unwrap_or(0)
    }

    fn rel(&mut self, dx: Fx, dy: Fx) -> Pt {
        self.cur = Pt { x: self.cur.x.saturating_add(dx), y: self.cur.y.saturating_add(dy) };
        self.cur
    }

    fn moveto(&mut self, dx: Fx, dy: Fx) {
        let p = self.rel(dx, dy);
        match self.flex.as_mut() {
            Some(_) => {}
            None => self.out.events.push(Event::Move(p)),
        }
    }

    fn run(&mut self, code: &[u8], depth: u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut i = 0usize;
        while i < code.len() && !self.done {
            self.steps += 1;
            if self.steps > MAX_STEPS {
                return None;
            }
            let b = code[i];
            i += 1;
            match b {
                32..=246 => self.stack.push((b as i64 - 139) << 16),
                247..=250 => {
                    let w = *code.get(i)? as i64;
                    i += 1;
                    self.stack.push(((b as i64 - 247) * 256 + w + 108) << 16);
                }
                251..=254 => {
                    let w = *code.get(i)? as i64;
                    i += 1;
                    self.stack.push((-(b as i64 - 251) * 256 - w - 108) << 16);
                }
                255 => {
                    let n = code.get(i..i + 4)?;
                    i += 4;
                    self.stack.push((i32::from_be_bytes([n[0], n[1], n[2], n[3]]) as i64) << 16);
                }
                1 => {
                    let (lo, hi) = ordered(self.arg(0).saturating_add(self.out.sby), self.arg(0).saturating_add(self.arg(1)).saturating_add(self.out.sby));
                    self.out.events.push(Event::HStem(lo, hi));
                    self.stack.clear();
                }
                3 => {
                    let (lo, hi) = ordered(self.arg(0).saturating_add(self.out.sbx), self.arg(0).saturating_add(self.arg(1)).saturating_add(self.out.sbx));
                    self.out.events.push(Event::VStem(lo, hi));
                    self.stack.clear();
                }
                4 => {
                    let dy = self.arg(0);
                    self.moveto(0, dy);
                    self.stack.clear();
                }
                5 => {
                    let p = self.rel(self.arg(0), self.arg(1));
                    self.out.events.push(Event::Line(p));
                    self.stack.clear();
                }
                6 => {
                    let p = self.rel(self.arg(0), 0);
                    self.out.events.push(Event::Line(p));
                    self.stack.clear();
                }
                7 => {
                    let p = self.rel(0, self.arg(0));
                    self.out.events.push(Event::Line(p));
                    self.stack.clear();
                }
                8 => {
                    let a = self.rel(self.arg(0), self.arg(1));
                    let b2 = self.rel(self.arg(2), self.arg(3));
                    let c = self.rel(self.arg(4), self.arg(5));
                    self.out.events.push(Event::Curve(a, b2, c));
                    self.stack.clear();
                }
                9 => {
                    self.out.events.push(Event::Close);
                    self.stack.clear();
                }
                10 => {
                    let n = self.stack.pop()? >> 16;
                    let sub = self.font.subrs.get(usize::try_from(n).ok()?)?;
                    self.run(sub, depth + 1)?;
                }
                11 => return Some(()),
                13 => {
                    self.out.sbx = self.arg(0);
                    self.out.sby = 0;
                    self.out.wx = self.arg(1);
                    self.cur = Pt { x: self.out.sbx, y: 0 };
                    self.stack.clear();
                }
                14 => {
                    self.done = true;
                }
                21 => {
                    let (dx, dy) = (self.arg(0), self.arg(1));
                    self.moveto(dx, dy);
                    self.stack.clear();
                }
                22 => {
                    let dx = self.arg(0);
                    self.moveto(dx, 0);
                    self.stack.clear();
                }
                30 => {
                    let a = self.rel(0, self.arg(0));
                    let b2 = self.rel(self.arg(1), self.arg(2));
                    let c = self.rel(self.arg(3), 0);
                    self.out.events.push(Event::Curve(a, b2, c));
                    self.stack.clear();
                }
                31 => {
                    let a = self.rel(self.arg(0), 0);
                    let b2 = self.rel(self.arg(1), self.arg(2));
                    let c = self.rel(0, self.arg(3));
                    self.out.events.push(Event::Curve(a, b2, c));
                    self.stack.clear();
                }
                12 => {
                    let e = *code.get(i)?;
                    i += 1;
                    self.escape(e, depth)?;
                }
                _ => self.stack.clear(),
            }
        }
        Some(())
    }

    fn stem3(&self, base: Fx) -> [(Fx, Fx); 3] {
        let one = |k: usize| ordered(self.arg(k).saturating_add(base), self.arg(k).saturating_add(self.arg(k + 1)).saturating_add(base));
        [one(0), one(2), one(4)]
    }

    fn escape(&mut self, e: u8, _depth: u32) -> Option<()> {
        match e {
            0 => self.stack.clear(), // dotsection
            1 => {
                let s = self.stem3(self.out.sbx);
                self.out.events.push(Event::VStem3(s));
                self.stack.clear();
            }
            2 => {
                let s = self.stem3(self.out.sby);
                self.out.events.push(Event::HStem3(s));
                self.stack.clear();
            }
            6 => {
                self.out.seac = Some(Seac {
                    asb: self.arg(0),
                    adx: self.arg(1),
                    ady: self.arg(2),
                    base: (self.arg(3) >> 16) as u8,
                    accent: (self.arg(4) >> 16) as u8,
                });
                self.stack.clear();
                self.done = true;
            }
            7 => {
                self.out.sbx = self.arg(0);
                self.out.sby = self.arg(1);
                self.out.wx = self.arg(2);
                self.out.wy = self.arg(3);
                self.cur = Pt { x: self.out.sbx, y: self.out.sby };
                self.stack.clear();
            }
            12 => {
                let b = self.stack.pop()?;
                let a = self.stack.pop()?;
                // Both operands carry 16 fraction bits; so does the quotient.
                self.stack.push(div(fx(a), fx(b)) as i64);
            }
            16 => {
                let which = self.stack.pop()? >> 16;
                let n = usize::try_from(self.stack.pop()? >> 16).ok()?;
                if n > self.stack.len() {
                    return None;
                }
                let args: Vec<i64> = self.stack.split_off(self.stack.len() - n);
                match which {
                    1 => self.flex = Some(Vec::with_capacity(7)),
                    2 => {
                        let p = self.cur;
                        if let Some(f) = self.flex.as_mut() {
                            f.push(p);
                        }
                    }
                    0 => {
                        let pts = self.flex.take().unwrap_or_default();
                        if pts.len() == 7 {
                            self.out.events.push(Event::Flex {
                                reference: pts[0],
                                points: [pts[1], pts[2], pts[3], pts[4], pts[5], pts[6]],
                                height: args.first().copied().map(fx).unwrap_or(0),
                            });
                            self.cur = pts[6];
                        }
                        // The end point comes back through two `pop`s and `setcurrentpoint`.
                        self.ps.push(self.cur.y as i64);
                        self.ps.push(self.cur.x as i64);
                    }
                    3 => {
                        self.out.events.push(Event::Replace);
                        self.ps.extend(args.iter().rev());
                    }
                    _ => self.ps.extend(args.iter().rev()),
                }
            }
            17 => {
                let v = self.ps.pop().unwrap_or(0);
                self.stack.push(v);
            }
            33 => {
                self.cur = Pt { x: self.arg(0), y: self.arg(1) };
                self.stack.clear();
            }
            _ => self.stack.clear(),
        }
        Some(())
    }
}

/// Run the charstring of `glyph`. `None` when the glyph is missing or its program is broken.
pub fn interpret(font: &Font, glyph: &str) -> Option<Program> {
    let code = font.charstrings.get(glyph)?;
    let mut it = Interp {
        font,
        stack: Vec::with_capacity(24),
        ps: Vec::new(),
        cur: Pt::default(),
        out: Program::default(),
        flex: None,
        steps: 0,
        done: false,
    };
    it.run(code, 0)?;
    Some(it.out)
}
