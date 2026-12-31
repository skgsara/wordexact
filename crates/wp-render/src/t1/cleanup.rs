//! Clean-up of small sizes (note 29, section 4.4): corner pixels that make strokes look heavy
//! where two spans touch are taken away or moved by one pixel.

use std::collections::BTreeMap;

use super::gaps::{Closed, Span};

/// What can be done with a pixel, with its priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Remove(u32),
    /// Move one pixel towards a neighbour position (0..8, already turned back).
    Move(u32, u8),
}

impl Act {
    fn priority(self) -> u32 {
        match self {
            Act::Remove(p) | Act::Move(p, _) => p,
        }
    }

    fn raised(self) -> Act {
        match self {
            Act::Remove(p) => Act::Remove(p + 1),
            Act::Move(p, n) => Act::Move(p + 1, n),
        }
    }
}

/// Neighbour positions clockwise from the upper left, as (dx, dy) with y up.
const OFFSETS: [(i32, i32); 8] = [(-1, 1), (0, 1), (1, 1), (1, 0), (1, -1), (0, -1), (-1, -1), (-1, 0)];

fn turn(pattern: u8, quarter_turns: u32) -> u8 {
    pattern.rotate_right(2 * (quarter_turns % 4))
}

/// The table of note 29, section 4.4: neighbours of P in normal form, direction to Q.
fn table(neighbours: u8, dir: u8) -> &'static [(bool, u32, u8)] {
    // (is a move, priority, target position)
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

struct State<'a> {
    shape: &'a mut Closed,
    /// The spans as they were before this step: removed pixels still count as neighbours.
    before: Vec<Span>,
    /// A pixel was taken from the left / right end.
    cut: Vec<(bool, bool)>,
    /// Span indices by row.
    rows: BTreeMap<i32, Vec<u32>>,
    bounds: (i32, i32, i32, i32),
}

impl State<'_> {
    fn linked(&self, a: u32, b: u32) -> bool {
        a == b || self.shape.links.contains(&(a.min(b), a.max(b)))
    }

    /// The spans of the stroke of span `id`: those the outline joins to it along its row, and
    /// the spans of the rows above and below that are joined to any of these.
    fn stroke(&self, id: u32) -> Vec<u32> {
        let row_of = |i: u32| self.shape.spans[i as usize].row;
        let neighbours = |g: u32| {
            self.shape.links.iter().filter_map(move |&(a, b)| if a == g { Some(b) } else if b == g { Some(a) } else { None })
        };
        let mut group = vec![id];
        let mut i = 0;
        while i < group.len() {
            let g = group[i];
            for other in neighbours(g) {
                if row_of(other) == row_of(g) && !group.contains(&other) {
                    group.push(other);
                }
            }
            i += 1;
        }
        let same_row = group.len();
        for i in 0..same_row {
            for other in neighbours(group[i]) {
                if !group.contains(&other) {
                    group.push(other);
                }
            }
        }
        group
    }

    fn ink(&self, c: i32, r: i32) -> bool {
        self.rows.get(&r).is_some_and(|ids| {
            ids.iter().any(|&i| {
                let s = &self.shape.spans[i as usize];
                s.start <= c && c < s.end
            })
        })
    }

    /// Neighbours of the pixel (c, r) of span `id` that belong to the same stroke.
    fn pattern(&self, c: i32, r: i32, id: u32, with_removed: bool) -> u8 {
        let mut bits = 0u8;
        let stroke = self.stroke(id);
        for (k, (dx, dy)) in OFFSETS.iter().enumerate() {
            let (x, y) = (c + dx, r + dy);
            let Some(ids) = self.rows.get(&y) else { continue };
            let hit = ids.iter().any(|&i| {
                let s = if with_removed { &self.before[i as usize] } else { &self.shape.spans[i as usize] };
                s.start <= x && x < s.end && stroke.contains(&i)
            });
            if hit {
                bits |= 1 << k;
            }
        }
        bits
    }

    /// The actions for P seen towards Q.
    fn actions(&self, p: (i32, i32), id: u32, q: (i32, i32)) -> Vec<Act> {
        let pattern = self.pattern(p.0, p.1, id, true);
        if pattern == 0 {
            return Vec::new();
        }
        let k = (0..4u32).min_by_key(|&k| turn(pattern, k)).unwrap_or(0);
        let normal = turn(pattern, k);
        if normal > 31 {
            return Vec::new();
        }
        if (normal == 1 || normal == 2) && self.pattern(p.0, p.1, id, false) == 0 {
            return Vec::new();
        }
        let Some(dir) = OFFSETS.iter().position(|&o| o == (q.0 - p.0, q.1 - p.1)) else { return Vec::new() };
        let dir = ((dir as u32 + 8 - 2 * k) % 8) as u8;
        table(normal, dir)
            .iter()
            .map(|&(is_move, prio, n)| if is_move { Act::Move(prio, ((n as u32 + 2 * k) % 8) as u8) } else { Act::Remove(prio) })
            .collect()
    }

    fn removable(&self, c: i32, id: u32) -> Option<bool> {
        let s = &self.shape.spans[id as usize];
        let cut = self.cut[id as usize];
        if s.start >= s.end {
            None
        } else if c == s.start && !cut.0 {
            Some(true)
        } else if c == s.end - 1 && !cut.1 {
            Some(false)
        } else {
            None
        }
    }

    fn try_act(&mut self, act: Act, p: (i32, i32), id: u32) -> bool {
        let (c, r) = p;
        match act {
            Act::Remove(_) => {
                let Some(left) = self.removable(c, id) else { return false };
                let s = &mut self.shape.spans[id as usize];
                if left {
                    s.start += 1;
                    self.cut[id as usize].0 = true;
                } else {
                    s.end -= 1;
                    self.cut[id as usize].1 = true;
                }
                true
            }
            Act::Move(_, n) => {
                let (dx, dy) = OFFSETS[n as usize % 8];
                let s = self.shape.spans[id as usize];
                let (min_c, max_c, min_r, max_r) = self.bounds;
                if dy == 0 {
                    // Left or right: P is the whole span, and there is room.
                    if !(s.start == c && s.end == c + 1) || (dx < 0 && c <= min_c) || (dx > 0 && c >= max_c) {
                        return false;
                    }
                    let t = c + dx;
                    if self.ink(t, r) || (-1..=1).any(|d| self.ink(t + dx, r + d)) {
                        return false;
                    }
                    let s = &mut self.shape.spans[id as usize];
                    s.start += dx;
                    s.end += dx;
                    true
                } else if dx == 0 {
                    if (dy > 0 && r >= max_r) || (dy < 0 && r <= min_r) {
                        return false;
                    }
                    let t = r + dy;
                    if self.ink(c, t) || (-1..=1).any(|d| self.ink(c + d, t + dy)) {
                        return false;
                    }
                    let Some(left) = self.removable(c, id) else { return false };
                    // A diagonal neighbour on that side whose span can take the target column.
                    let Some(grow) = self.rows.get(&t).and_then(|ids| {
                        ids.iter().copied().find(|&i| {
                            let o = &self.shape.spans[i as usize];
                            o.start < o.end && (o.end == c || o.start == c + 1)
                        })
                    }) else {
                        return false;
                    };
                    let o = &mut self.shape.spans[grow as usize];
                    if o.end == c {
                        o.end = c + 1;
                    } else {
                        o.start = c;
                    }
                    let s = &mut self.shape.spans[id as usize];
                    if left {
                        s.start += 1;
                        self.cut[id as usize].0 = true;
                    } else {
                        s.end -= 1;
                        self.cut[id as usize].1 = true;
                    }
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Compare the pixel P of span `a` with the touching pixel Q of span `b`.
    fn pair(&mut self, p: (i32, i32), a: u32, q: (i32, i32), b: u32) {
        let mut lp = self.actions(p, a, q);
        let mut lq = self.actions(q, b, p);
        // On a tie the lower pixel, or in one row the right one, goes first.
        let p_favoured = p.1 < q.1 || (p.1 == q.1 && p.0 > q.0);
        let mut raised = false;
        loop {
            let (pp, pq) = (lp.first().map_or(0, |a| a.priority()), lq.first().map_or(0, |a| a.priority()));
            if pp == 0 && pq == 0 {
                return;
            }
            if pp == pq && !raised {
                raised = true;
                if p_favoured {
                    lp = lp.into_iter().map(Act::raised).collect();
                } else {
                    lq = lq.into_iter().map(Act::raised).collect();
                }
                continue;
            }
            let use_p = pp > pq || (pp == pq && p_favoured);
            let done = if use_p {
                let act = lp.remove(0);
                self.try_act(act, p, a)
            } else {
                let act = lq.remove(0);
                self.try_act(act, q, b)
            };
            if done {
                return;
            }
        }
    }
}

/// Run the clean-up over the spans of a glyph.
pub fn clean(shape: &mut Closed) {
    let mut rows: BTreeMap<i32, Vec<u32>> = BTreeMap::new();
    let (mut min_c, mut max_c) = (i32::MAX, i32::MIN);
    for (i, s) in shape.spans.iter().enumerate() {
        if s.start < s.end {
            rows.entry(s.row).or_default().push(i as u32);
            min_c = min_c.min(s.start);
            max_c = max_c.max(s.end - 1);
        }
    }
    let (Some((&min_r, _)), Some((&max_r, _))) = (rows.first_key_value(), rows.last_key_value()) else { return };
    for ids in rows.values_mut() {
        ids.sort_by_key(|&i| (shape.spans[i as usize].start, shape.spans[i as usize].end));
    }
    let before = shape.spans.clone();
    let cut = vec![(false, false); shape.spans.len()];
    let mut st = State { shape, before, cut, rows, bounds: (min_c, max_c, min_r, max_r) };
    let order: Vec<i32> = st.rows.keys().rev().copied().collect();
    // Spans of a row that touch or overlap their right neighbour without being joined to it.
    for &r in &order {
        let ids = st.rows[&r].clone();
        for w in ids.windows(2) {
            let (a, b) = (w[0], w[1]);
            let (sa, sb) = (st.shape.spans[a as usize], st.shape.spans[b as usize]);
            if sa.start < sa.end && sb.start < sb.end && sa.end >= sb.start && !st.linked(a, b) {
                st.pair((sa.end - 1, r), a, (sb.start, r), b);
            }
        }
    }
    // Spans of neighbouring rows that touch.
    for &r in &order {
        let Some(below) = st.rows.get(&(r - 1)).cloned() else { continue };
        let ids = st.rows[&r].clone();
        for &a in &ids {
            for &b in &below {
                let (sa, sb) = (st.shape.spans[a as usize], st.shape.spans[b as usize]);
                if sa.start >= sa.end || sb.start >= sb.end {
                    continue;
                }
                if sa.end == sb.start {
                    st.pair((sa.end - 1, r), a, (sb.start, r - 1), b);
                } else if sb.end == sa.start {
                    st.pair((sa.start, r), a, (sb.end - 1, r - 1), b);
                } else if sa.start < sb.end && sb.start < sa.end {
                    // The shared column, but only where it is the end of one of them.
                    let (lo, hi) = (sa.start.max(sb.start), sa.end.min(sb.end) - 1);
                    st.pair((lo, r), a, (lo, r - 1), b);
                    if hi != lo {
                        let (sa, sb) = (st.shape.spans[a as usize], st.shape.spans[b as usize]);
                        if sa.start < sa.end && sb.start < sb.end && sa.start <= hi && hi < sa.end && sb.start <= hi && hi < sb.end {
                            st.pair((hi, r), a, (hi, r - 1), b);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn shape(spans: &[(i32, i32, i32)], links: &[(u32, u32)]) -> Closed {
        Closed {
            spans: spans.iter().map(|&(row, start, end)| Span { row, start, end }).collect(),
            links: links.iter().copied().collect::<BTreeSet<_>>(),
        }
    }

    #[test]
    fn patterns_turn_in_quarter_turns() {
        // Position 5 (down) becomes position 1 (up) after two quarter turns.
        assert_eq!(turn(1 << 5, 2), 1 << 1);
        assert_eq!(turn(0b1100_0000, 3), 0b0000_0011);
    }

    #[test]
    fn two_stroke_ends_that_touch_at_a_corner_lose_the_lower_pixel() {
        // A stroke coming down to (8, 8) and another going down from (7, 7): not joined.
        let mut s = shape(&[(9, 8, 9), (8, 8, 9), (7, 7, 8), (6, 7, 8)], &[(0, 1), (2, 3)]);
        clean(&mut s);
        assert_eq!(s.spans[1], Span { row: 8, start: 8, end: 9 });
        assert_eq!(s.spans[2].start, s.spans[2].end, "the lower end pixel is removed");
        assert_eq!(s.spans[3], Span { row: 6, start: 7, end: 8 });
    }

    #[test]
    fn a_stroke_that_goes_on_diagonally_is_left_alone() {
        // One stroke: the outline joins every span to the next.
        let mut s = shape(&[(3, 0, 1), (2, 1, 2), (1, 2, 3), (0, 3, 4)], &[(0, 1), (1, 2), (2, 3)]);
        let before = s.clone();
        clean(&mut s);
        assert_eq!(s, before);
    }

    #[test]
    fn touching_spans_of_one_row_lose_the_first_pixel_of_the_right_one() {
        // Two serifs side by side, each with its stem below: (3, 7) | (4, 7).
        let mut s = shape(&[(7, 1, 4), (7, 4, 7), (6, 2, 3), (6, 5, 6)], &[(0, 2), (1, 3)]);
        clean(&mut s);
        assert_eq!(s.spans[0], Span { row: 7, start: 1, end: 4 });
        assert_eq!(s.spans[1], Span { row: 7, start: 5, end: 7 });
    }
}
