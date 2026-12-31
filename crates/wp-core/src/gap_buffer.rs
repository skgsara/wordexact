//! Pure-safe gap buffer for `O(1)` amortized local editing over token streams.

use serde::de::{SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::iter::FusedIterator;
use std::marker::PhantomData;
use std::ops::{Index, Range};

/// A hole of up to this many elements is never given back.
const IDLE_ROOM: usize = 4096;

/// Gap buffer in one allocation: `buf[..gap]` is the text before the gap, `buf[gap + hole..]` the
/// text after it, both in reading order. The hole holds default values.
#[derive(Clone)]
pub struct GapBuffer<T> {
    buf: Vec<T>,
    gap: usize,
    hole: usize,
}

impl<T> Default for GapBuffer<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> GapBuffer<T> {
    pub fn new() -> Self {
        Self {
            buf: Vec::new(),
            gap: 0,
            hole: 0,
        }
    }
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
            gap: 0,
            hole: 0,
        }
    }
    /// Wrap an existing `Vec<T>` with zero copies (gap starts at the end).
    pub fn from_vec(vec: Vec<T>) -> Self {
        let n = vec.len();
        Self {
            buf: vec,
            gap: n,
            hole: 0,
        }
    }
    #[inline]
    pub fn len(&self) -> usize {
        self.buf.len() - self.hole
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    #[inline]
    pub fn gap_pos(&self) -> usize {
        self.gap
    }
    #[inline]
    pub fn get(&self, index: usize) -> Option<&T> {
        self.buf.get(if index < self.gap {
            index
        } else {
            index + self.hole
        })
    }
    #[inline]
    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.buf.get_mut(if index < self.gap {
            index
        } else {
            index + self.hole
        })
    }
    #[inline]
    pub fn first(&self) -> Option<&T> {
        self.get(0)
    }
    #[inline]
    pub fn last(&self) -> Option<&T> {
        self.len().checked_sub(1).and_then(|i| self.get(i))
    }
    #[inline]
    pub fn iter(&self) -> GapIter<'_, T> {
        self.iter_range(0..self.len())
    }
    /// Iterate over `range` (clamped to `0..len`).
    #[inline]
    pub fn iter_range(&self, range: Range<usize>) -> GapIter<'_, T> {
        let len = self.len();
        let lo = range.start.min(len);
        let hi = range.end.min(len).max(lo);
        let g = self.gap;
        GapIter {
            left: self.buf[lo.min(g)..hi.min(g)].iter(),
            right: self.buf[lo.max(g) + self.hole..hi.max(g) + self.hole].iter(),
        }
    }
    /// Mutate every element in `range` (clamped to `0..len`) in forward logical order.
    pub fn for_each_mut_in_range(&mut self, range: Range<usize>, mut f: impl FnMut(&mut T)) {
        let len = self.len();
        let lo = range.start.min(len);
        let hi = range.end.min(len).max(lo);
        for i in lo..hi {
            if let Some(t) = self.get_mut(i) {
                f(t);
            }
        }
    }
    pub fn contains(&self, needle: &T) -> bool
    where
        T: PartialEq,
    {
        self.iter().any(|item| item == needle)
    }
    pub fn to_vec(&self) -> Vec<T>
    where
        T: Clone,
    {
        let mut out = Vec::with_capacity(self.len());
        out.extend(self.iter().cloned());
        out
    }
}

impl<T: Default> GapBuffer<T> {
    /// Move the internal gap to `pos` (clamped to `0..=self.len()`).
    pub fn move_gap_to(&mut self, pos: usize) {
        let pos = pos.min(self.len());
        if self.hole > 0 {
            while self.gap > pos {
                self.gap -= 1;
                self.buf.swap(self.gap, self.gap + self.hole);
            }
            while self.gap < pos {
                self.buf.swap(self.gap, self.gap + self.hole);
                self.gap += 1;
            }
        }
        self.gap = pos;
    }
    /// Move the gap to `pos` with room for at least `n` more elements.
    fn open(&mut self, pos: usize, n: usize) {
        self.move_gap_to(pos);
        if self.hole >= n {
            return;
        }
        // A sixteenth of slack: growth stays cheap and little memory lies idle.
        let more = n - self.hole + (self.len() / 16).max(64);
        let old = self.buf.len();
        self.buf.reserve_exact(more);
        self.buf.resize_with(old + more, T::default);
        for i in (self.gap + self.hole..old).rev() {
            self.buf.swap(i, i + more);
        }
        self.hole += more;
    }
    pub fn insert(&mut self, pos: usize, item: T) {
        assert!(
            pos <= self.len(),
            "GapBuffer::insert index {pos} out of bounds for len {}",
            self.len()
        );
        self.open(pos, 1);
        self.buf[self.gap] = item;
        self.gap += 1;
        self.hole -= 1;
    }
    pub fn insert_slice(&mut self, pos: usize, items: &[T])
    where
        T: Clone,
    {
        assert!(
            pos <= self.len(),
            "GapBuffer::insert_slice index {pos} out of bounds for len {}",
            self.len()
        );
        self.open(pos, items.len());
        for t in items {
            self.buf[self.gap] = t.clone();
            self.gap += 1;
            self.hole -= 1;
        }
    }
    pub fn insert_iter(&mut self, pos: usize, items: impl IntoIterator<Item = T>) {
        let items = items.into_iter();
        // Room for all that is known to come, made once.
        let known = items.size_hint().0;
        if known > 1 && pos <= self.len() {
            self.open(pos, known);
        }
        for (i, t) in items.enumerate() {
            self.insert(pos + i, t);
        }
    }
    /// Give memory back when the hole has become large against the text: after most of a long
    /// text was deleted. Typing and deleting a little never gets here.
    fn release_idle_room(&mut self) {
        let len = self.len();
        if self.hole <= IDLE_ROOM.max(len / 2) {
            return;
        }
        let keep = (len / 16).max(64);
        let (from, to) = (self.gap + self.hole, self.gap + keep);
        for i in 0..len - self.gap {
            self.buf.swap(to + i, from + i);
        }
        self.buf.truncate(len + keep);
        self.buf.shrink_to_fit();
        self.hole = keep;
    }
    pub fn remove(&mut self, pos: usize) -> T {
        let len = self.len();
        assert!(
            pos < len,
            "GapBuffer::remove index {pos} out of bounds for len {len}"
        );
        if pos + 1 == self.gap {
            self.gap -= 1;
            self.hole += 1;
            return std::mem::take(&mut self.buf[self.gap]);
        }
        self.move_gap_to(pos);
        let t = std::mem::take(&mut self.buf[self.gap + self.hole]);
        self.hole += 1;
        self.release_idle_room();
        t
    }
    /// Remove and return all elements in `[start, end)` in forward logical order.
    pub fn drain_range(&mut self, start: usize, end: usize) -> Vec<T> {
        let len = self.len();
        let lo = start.min(end).min(len);
        let n = start.max(end).min(len) - lo;
        if n == 0 {
            return Vec::new();
        }
        self.move_gap_to(lo);
        let at = lo + self.hole;
        let out = self.buf[at..at + n]
            .iter_mut()
            .map(std::mem::take)
            .collect();
        self.hole += n;
        self.release_idle_room();
        out
    }
    /// Remove all elements in `[start, end)` without giving them back.
    pub fn discard_range(&mut self, start: usize, end: usize) {
        let len = self.len();
        let lo = start.min(end).min(len);
        let n = start.max(end).min(len) - lo;
        if n == 0 {
            return;
        }
        self.move_gap_to(lo);
        let at = lo + self.hole;
        self.buf[at..at + n].iter_mut().for_each(|t| *t = T::default());
        self.hole += n;
        self.release_idle_room();
    }
    /// `splice_range` for a caller that does not want the removed elements.
    pub fn replace_range(&mut self, start: usize, end: usize, replacement: impl IntoIterator<Item = T>) {
        self.discard_range(start, end);
        self.insert_iter(start.min(end).min(self.len()), replacement);
    }
    /// Replace `[start, end)` with `replacement`, returning the removed elements in forward order.
    pub fn splice_range(
        &mut self,
        start: usize,
        end: usize,
        replacement: impl IntoIterator<Item = T>,
    ) -> Vec<T> {
        let removed = self.drain_range(start, end);
        self.insert_iter(start.min(end).min(self.len()), replacement);
        removed
    }
}

/// Zero-allocation double-ended iterator over a `GapBuffer<T>` or subrange thereof.
pub struct GapIter<'a, T> {
    left: std::slice::Iter<'a, T>,
    right: std::slice::Iter<'a, T>,
}

impl<T> Clone for GapIter<'_, T> {
    fn clone(&self) -> Self {
        Self {
            left: self.left.clone(),
            right: self.right.clone(),
        }
    }
}

impl<'a, T> Iterator for GapIter<'a, T> {
    type Item = &'a T;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.left.next().or_else(|| self.right.next())
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.left.len() + self.right.len();
        (n, Some(n))
    }

    /// Two plain loops, without asking for each element which side it is on.
    #[inline]
    fn fold<B, F: FnMut(B, Self::Item) -> B>(self, init: B, mut f: F) -> B {
        let init = self.left.fold(init, &mut f);
        self.right.fold(init, f)
    }
}

impl<T> DoubleEndedIterator for GapIter<'_, T> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        self.right.next_back().or_else(|| self.left.next_back())
    }
}

impl<T> ExactSizeIterator for GapIter<'_, T> {}
impl<T> FusedIterator for GapIter<'_, T> {}

impl<'a, T> IntoIterator for &'a GapBuffer<T> {
    type Item = &'a T;
    type IntoIter = GapIter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T> From<Vec<T>> for GapBuffer<T> {
    fn from(vec: Vec<T>) -> Self {
        Self::from_vec(vec)
    }
}

impl<T> FromIterator<T> for GapBuffer<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self::from_vec(iter.into_iter().collect())
    }
}

impl<T> Index<usize> for GapBuffer<T> {
    type Output = T;

    #[inline]
    fn index(&self, index: usize) -> &Self::Output {
        self.get(index).unwrap_or_else(|| {
            panic!(
                "GapBuffer index {index} out of bounds for len {}",
                self.len()
            )
        })
    }
}

impl<T: fmt::Debug> fmt::Debug for GapBuffer<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<T: PartialEq> PartialEq<GapBuffer<T>> for GapBuffer<T> {
    fn eq(&self, other: &GapBuffer<T>) -> bool {
        self.len() == other.len() && self.iter().zip(other.iter()).all(|(a, b)| a == b)
    }
}

impl<T: Eq> Eq for GapBuffer<T> {}

impl<T: PartialEq> PartialEq<[T]> for GapBuffer<T> {
    fn eq(&self, other: &[T]) -> bool {
        self.len() == other.len() && self.iter().zip(other.iter()).all(|(a, b)| a == b)
    }
}

impl<T: PartialEq> PartialEq<&[T]> for GapBuffer<T> {
    fn eq(&self, other: &&[T]) -> bool {
        self.eq(*other)
    }
}

impl<T: PartialEq> PartialEq<Vec<T>> for GapBuffer<T> {
    fn eq(&self, other: &Vec<T>) -> bool {
        self.eq(other.as_slice())
    }
}

impl<T: PartialEq> PartialEq<&GapBuffer<T>> for Vec<T> {
    fn eq(&self, other: &&GapBuffer<T>) -> bool {
        (*other).eq(self.as_slice())
    }
}

impl<T: PartialEq> PartialEq<GapBuffer<T>> for Vec<T> {
    fn eq(&self, other: &GapBuffer<T>) -> bool {
        other.eq(self.as_slice())
    }
}

impl<T: PartialEq, const N: usize> PartialEq<[T; N]> for GapBuffer<T> {
    fn eq(&self, other: &[T; N]) -> bool {
        self.eq(other.as_slice())
    }
}

impl<T: Serialize> Serialize for GapBuffer<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.len()))?;
        for item in self.iter() {
            seq.serialize_element(item)?;
        }
        seq.end()
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for GapBuffer<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct GapVisitor<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for GapVisitor<T> {
            type Value = GapBuffer<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a sequence of elements")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut left = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(item) = seq.next_element()? {
                    left.push(item);
                }
                Ok(GapBuffer::from_vec(left))
            }
        }

        deserializer.deserialize_seq(GapVisitor(PhantomData))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document that was emptied kept the room of all its text.
    #[test]
    fn room_is_given_back_after_most_of_a_long_text_is_deleted() {
        let all: Vec<u32> = (0..100_000).collect();
        let mut gb = GapBuffer::from_vec(all.clone());
        assert_eq!(gb.drain_range(10, 99_990).len(), 99_980);
        assert!(gb.buf.capacity() < 1000, "room for {}", gb.buf.capacity());
        assert_eq!(gb.to_vec(), [&all[..10], &all[99_990..]].concat());
        gb.insert_iter(10, all[10..99_990].iter().copied());
        assert_eq!(gb.to_vec(), all);
        // One at a time, from the middle and from the ends; a little room stays.
        // One at a time, as Backspace and Delete do; a little room stays.
        for i in 0..99_000u32 {
            assert_eq!(gb.remove(500), 500 + i);
        }
        let left = [&all[..500], &all[99_500..]].concat();
        assert_eq!(gb.to_vec(), left);
        assert!(gb.buf.capacity() < 3 * IDLE_ROOM, "room for {}", gb.buf.capacity());
        gb.discard_range(0, 400);
        gb.insert(50, 7);
        assert_eq!(gb.to_vec(), [&left[400..450], &[7][..], &left[450..]].concat());
        let mut spliced = gb.clone();
        gb.replace_range(10, 60, [1, 2, 3]);
        spliced.splice_range(10, 60, [1, 2, 3]);
        assert_eq!(gb.to_vec(), spliced.to_vec());
        // Deleting a little from a long text gives nothing back.
        let mut gb = GapBuffer::from_vec(all.clone());
        gb.drain_range(100, 100 + IDLE_ROOM);
        gb.drain_range(5000, 30_000);
        assert_eq!(gb.buf.capacity(), all.len());
    }

    #[test]
    fn gap_buffer_edits_iters_and_equality_are_exact() {
        let mut gb = GapBuffer::from_vec(vec![0, 1, 2, 3, 4]);
        gb.insert(2, 99);
        assert_eq!(gb.gap_pos(), 3);
        assert_eq!(gb, vec![0, 1, 99, 2, 3, 4]);
        assert_eq!(gb, [0, 1, 99, 2, 3, 4]);

        let other = GapBuffer::from_vec(vec![0, 1, 99, 2, 3, 4]);
        assert_eq!(gb, other); // independent of gap position

        assert_eq!(gb.remove(2), 99); // edge delete
        assert_eq!(gb.remove(2), 2); // opposite edge delete
        assert_eq!(gb, vec![0, 1, 3, 4]);

        gb.insert_slice(1, &[10, 11]);
        assert_eq!(gb, vec![0, 10, 11, 1, 3, 4]);

        let drained = gb.drain_range(2, 5);
        assert_eq!(drained, vec![11, 1, 3]);
        assert_eq!(gb, vec![0, 10, 4]);

        let replaced = gb.splice_range(1, 2, [20, 21, 22]);
        assert_eq!(replaced, vec![10]);
        assert_eq!(gb, vec![0, 20, 21, 22, 4]);

        let sub: Vec<i32> = gb.iter_range(1..4).copied().collect();
        assert_eq!(sub, vec![20, 21, 22]);
        let rev: Vec<i32> = gb.iter_range(1..4).rev().copied().collect();
        assert_eq!(rev, vec![22, 21, 20]);
        assert_eq!(gb.iter().len(), 5);
        assert_eq!(gb.iter().rev().copied().collect::<Vec<_>>(), vec![4, 22, 21, 20, 0]);

        gb.for_each_mut_in_range(1..4, |v| *v += 1);
        assert_eq!(gb, vec![0, 21, 22, 23, 4]);
        assert!(gb.contains(&22));
        assert!(!gb.contains(&99));
        assert_eq!(gb.first(), Some(&0));
        assert_eq!(gb.last(), Some(&4));
        assert_eq!(gb.to_vec(), vec![0, 21, 22, 23, 4]);
    }
}
