//! Lines that are level or upright: borders, table lines, graphics lines. See `docs/re/38-graphics.md`.

use super::LayoutRule;
use crate::draw_object::dash_pattern;
use serde::{Deserialize, Serialize};

/// More pieces than this are drawn as a whole line.
const MAX_PIECES: usize = 2000;

/// Place of a line in a style of several lines. On the screen WP gives the whole style a number of
/// pixels first and then divides it among the lines and the gaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RulePart {
    /// From the outer edge of the style to this line.
    pub offset_wpu: i32,
    /// Thickness of the style.
    pub total_wpu: i32,
    /// The outer edge is the right or the lower one.
    pub far: bool,
    /// A line of a table cell, which the screen places by other rules than that of a box.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_table: bool,
    /// How much shorter the line is than the style, at its beginning and its end.
    pub insets: [i32; 2],
}

pub(crate) fn is_zero(n: &u8) -> bool {
    *n == 0
}

impl LayoutRule {
    /// A line of `length` from `x`, `y`, its upper left corner.
    pub fn new(vertical: bool, x: i32, y: i32, length: i32, thickness: i32, rgb: [u8; 3]) -> Self {
        // A rule is drawn `thickness` longer than the distance between its ends. An upright one
        // that is shorter than it is thick must still show that it is upright.
        let end = (length - thickness).max(i32::from(vertical));
        let (dx, dy) = if vertical { (0, end) } else { (end, 0) };
        Self {
            x0_wpu: x,
            y0_wpu: y,
            x1_wpu: x + dx,
            y1_wpu: y + dy,
            thickness_wpu: thickness,
            rgb,
            dash: 0,
            part: None,
        }
    }

    pub fn is_level(&self) -> bool {
        self.y0_wpu == self.y1_wpu
    }

    /// The line itself, or the pieces of a dashed one, all whole lines.
    pub fn pieces(&self) -> Vec<LayoutRule> {
        let whole = LayoutRule { dash: 0, ..*self };
        let pattern = dash_pattern(self.dash.into());
        let t = self.thickness_wpu.max(1);
        let level = self.is_level();
        let (from, to) = if level {
            (self.x0_wpu.min(self.x1_wpu), self.x0_wpu.max(self.x1_wpu) + t)
        } else {
            (self.y0_wpu.min(self.y1_wpu), self.y0_wpu.max(self.y1_wpu) + t)
        };
        let period: i32 = pattern.iter().sum();
        if period == 0 || (to - from) as usize / period as usize * pattern.len() / 2 > MAX_PIECES {
            return vec![whole];
        }
        let mut out = Vec::new();
        for (a, b) in dashes(pattern.iter().copied(), from, to) {
            // A piece shorter than the line is thick is a short line across.
            let (along, length, thick) = if b - a < t { (!level, t, b - a) } else { (level, b - a, t) };
            let (x, y) = if level { (a, self.y0_wpu) } else { (self.x0_wpu, a) };
            out.push(Self { part: None, ..Self::new(!along, x, y, length, thick, self.rgb) });
        }
        out
    }
}

/// Beginning and end of the lines of a dash pattern between two places. Lines and gaps take turns.
pub fn dashes(pattern: impl Iterator<Item = i32> + Clone, from: i32, to: i32) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    let mut at = from;
    for (i, length) in pattern.cycle().enumerate() {
        if at >= to {
            break;
        }
        let next = at + length.max(1);
        if i % 2 == 0 {
            out.push((at, next.min(to)));
        }
        at = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashes_have_the_lengths_of_wps_print() {
        // Live WP 8.1: a line of 3000 in dash style 9 is `[145 36 18 36 18 36] 0 setdash`.
        for (vertical, thickness) in [(false, 12), (true, 12), (false, 48), (true, 48)] {
            let rule = LayoutRule { dash: 9, ..LayoutRule::new(vertical, 1200, 2400, 3000, thickness, [0; 3]) };
            let rects: Vec<[i32; 4]> = rule
                .pieces()
                .iter()
                .map(|r| {
                    let t = r.thickness_wpu;
                    let (w, h) = if r.is_level() { (r.x1_wpu - r.x0_wpu + t, t) } else { (t, r.y1_wpu - r.y0_wpu + t) };
                    if vertical { [r.y0_wpu - 2400, h, r.x0_wpu, w] } else { [r.x0_wpu - 1200, w, r.y0_wpu, h] }
                })
                .collect();
            let across = if vertical { 1200 } else { 2400 };
            let want = [[0, 145], [181, 18], [235, 18], [289, 145]].map(|[a, n]| [a, n, across, thickness]);
            assert_eq!(rects[..4], want, "{vertical} {thickness}");
            assert_eq!(rects.last().map(|r| r[0] + r[1]), Some(3000), "{vertical} {thickness}");
        }
        let rule = LayoutRule::new(true, 0, 0, 100, 16, [0; 3]);
        assert_eq!(rule.pieces(), [rule]);
    }
}
