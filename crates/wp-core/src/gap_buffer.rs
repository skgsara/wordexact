//! Pure-safe two-stack gap buffer for `O(1)` amortized local editing over token streams.
//!
//! Stores logical elements in `[left[0], .., left[left.len()-1], right[right.len()-1], .., right[0]]`,
//! where `right` is reversed so the gap sits directly between `left.last()` and `right.last()`.

use serde::de::{SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::iter::FusedIterator;
use std::marker::PhantomData;
use std::ops::{Index, Range};

/// Two-stack gap buffer offering `O(1)` amortized local edits and `O(1)` random access.
#[derive(Clone)]
pub struct GapBuffer<T> {
    left: Vec<T>,
    /// Logical suffix stored in reverse order (`right.last()` is at logical index `left.len()`).
    right: Vec<T>,
}

impl<T> Default for GapBuffer<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> GapBuffer<T> {
    /// Create an empty gap buffer.
    pub fn new() -> Self {
        Self {
            left: Vec::new(),
            right: Vec::new(),
        }
    }

    /// Create an empty gap buffer with pre-allocated capacity in the left stack.
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            left: Vec::with_capacity(cap),
            right: Vec::new(),
        }
    }

    /// Wrap an existing `Vec<T>` with zero copies (gap starts at the end).
    pub fn from_vec(vec: Vec<T>) -> Self {
        Self {
            left: vec,
            right: Vec::new(),
        }
    }

    /// Total number of logical elements.
    #[inline]
    pub fn len(&self) -> usize {
        self.left.len() + self.right.len()
    }

    /// Returns `true` if there are no elements.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.left.is_empty() && self.right.is_empty()
    }

    /// Current logical index of the gap (`0..=self.len()`).
    #[inline]
    pub fn gap_pos(&self) -> usize {
        self.left.len()
    }

    /// Move the internal gap to `pos` (clamped to `0..=self.len()`).
    pub fn move_gap_to(&mut self, pos: usize) {
        let target = pos.min(self.len());
        let left_len = self.left.len();
        if target < left_len {
            let count = left_len - target;
            self.right.reserve(count);
            for _ in 0..count {
                if let Some(item) = self.left.pop() {
                    self.right.push(item);
                }
            }
        } else if target > left_len {
            let count = target - left_len;
            self.left.reserve(count);
            for _ in 0..count {
                if let Some(item) = self.right.pop() {
                    self.left.push(item);
                }
            }
        }
    }

    /// Return a reference to the element at logical `index`, or `None` if out of bounds.
    #[inline]
    pub fn get(&self, index: usize) -> Option<&T> {
        let left_len = self.left.len();
        if index < left_len {
            self.left.get(index)
        } else {
            let r_off = index - left_len;
            if r_off < self.right.len() {
                Some(&self.right[self.right.len() - 1 - r_off])
            } else {
                None
            }
        }
    }

    /// Return a mutable reference to the element at logical `index`, or `None` if out of bounds.
    #[inline]
    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        let left_len = self.left.len();
        if index < left_len {
            self.left.get_mut(index)
        } else {
            let r_off = index - left_len;
            let r_len = self.right.len();
            if r_off < r_len {
                Some(&mut self.right[r_len - 1 - r_off])
            } else {
                None
            }
        }
    }

    /// Return the first logical element, if non-empty.
    #[inline]
    pub fn first(&self) -> Option<&T> {
        self.get(0)
    }

    /// Return the last logical element, if non-empty.
    #[inline]
    pub fn last(&self) -> Option<&T> {
        if let Some(item) = self.right.first() {
            Some(item)
        } else {
            self.left.last()
        }
    }

    /// Insert `item` at logical index `pos` (panics if `pos > self.len()`).
    pub fn insert(&mut self, pos: usize, item: T) {
        assert!(
            pos <= self.len(),
            "GapBuffer::insert index {pos} out of bounds for len {}",
            self.len()
        );
        self.move_gap_to(pos);
        self.left.push(item);
    }

    /// Insert cloned elements from `items` at logical index `pos` in forward order.
    pub fn insert_slice(&mut self, pos: usize, items: &[T])
    where
        T: Clone,
    {
        if items.is_empty() {
            return;
        }
        assert!(
            pos <= self.len(),
            "GapBuffer::insert_slice index {pos} out of bounds for len {}",
            self.len()
        );
        self.move_gap_to(pos);
        self.left.extend_from_slice(items);
    }

    /// Insert items from an iterator at logical index `pos` in forward order.
    pub fn insert_iter(&mut self, pos: usize, items: impl IntoIterator<Item = T>) {
        assert!(
            pos <= self.len(),
            "GapBuffer::insert_iter index {pos} out of bounds for len {}",
            self.len()
        );
        self.move_gap_to(pos);
        self.left.extend(items);
    }

    /// Remove and return the element at logical index `pos` (panics if `pos >= self.len()`).
    ///
    /// Fast paths avoid moving the gap when deleting immediately at either edge.
    pub fn remove(&mut self, pos: usize) -> T {
        let len = self.len();
        assert!(
            pos < len,
            "GapBuffer::remove index {pos} out of bounds for len {len}"
        );
        let left_len = self.left.len();
        if pos == left_len {
            self.right.pop().expect("right is non-empty when pos < len")
        } else if pos + 1 == left_len {
            self.left.pop().expect("left is non-empty when pos + 1 == left_len")
        } else {
            self.move_gap_to(pos);
            self.right.pop().expect("right is non-empty after move_gap_to")
        }
    }

    /// Remove and return all elements in `[start, end)` in forward logical order.
    pub fn drain_range(&mut self, start: usize, end: usize) -> Vec<T> {
        let len = self.len();
        let lo = start.min(end).min(len);
        let hi = start.max(end).min(len);
        if lo == hi {
            return Vec::new();
        }
        let count = hi - lo;
        self.move_gap_to(lo);
        let mut removed = Vec::with_capacity(count);
        for _ in 0..count {
            if let Some(item) = self.right.pop() {
                removed.push(item);
            }
        }
        removed
    }

    /// Replace `[start, end)` with `replacement`, returning the removed elements in forward order.
    pub fn splice_range(
        &mut self,
        start: usize,
        end: usize,
        replacement: impl IntoIterator<Item = T>,
    ) -> Vec<T> {
        let removed = self.drain_range(start, end);
        let lo = start.min(end).min(self.len());
        self.move_gap_to(lo);
        self.left.extend(replacement);
        removed
    }

    /// Return a zero-allocation double-ended, exact-size iterator over all logical elements.
    #[inline]
    pub fn iter(&self) -> GapIter<'_, T> {
        GapIter {
            left: self.left.iter(),
            right: self.right.iter().rev(),
        }
    }

    /// Return a zero-allocation double-ended, exact-size iterator over `range` (clamped to `0..len`).
    #[inline]
    pub fn iter_range(&self, range: Range<usize>) -> GapIter<'_, T> {
        let len = self.len();
        let lo = range.start.min(len);
        let hi = range.end.min(len).max(lo);
        let left_len = self.left.len();
        let r_len = self.right.len();

        let l_start = lo.min(left_len);
        let l_end = hi.min(left_len);

        let r_lo_logical = lo.saturating_sub(left_len);
        let r_hi_logical = hi.saturating_sub(left_len);
        let r_slice_start = r_len.saturating_sub(r_hi_logical);
        let r_slice_end = r_len.saturating_sub(r_lo_logical);

        GapIter {
            left: self.left[l_start..l_end].iter(),
            right: self.right[r_slice_start..r_slice_end].iter().rev(),
        }
    }

    /// Mutate every element in `range` (clamped to `0..len`) in forward logical order.
    pub fn for_each_mut_in_range(&mut self, range: Range<usize>, mut f: impl FnMut(&mut T)) {
        let len = self.len();
        let lo = range.start.min(len);
        let hi = range.end.min(len).max(lo);
        let left_len = self.left.len();
        let r_len = self.right.len();

        let l_start = lo.min(left_len);
        let l_end = hi.min(left_len);
        for item in &mut self.left[l_start..l_end] {
            f(item);
        }

        let r_lo_logical = lo.saturating_sub(left_len);
        let r_hi_logical = hi.saturating_sub(left_len);
        let r_slice_start = r_len.saturating_sub(r_hi_logical);
        let r_slice_end = r_len.saturating_sub(r_lo_logical);
        for item in self.right[r_slice_start..r_slice_end].iter_mut().rev() {
            f(item);
        }
    }

    /// Returns `true` if `needle` appears in the buffer.
    pub fn contains(&self, needle: &T) -> bool
    where
        T: PartialEq,
    {
        self.iter().any(|item| item == needle)
    }

    /// Collect all logical elements into a contiguous `Vec<T>`.
    pub fn to_vec(&self) -> Vec<T>
    where
        T: Clone,
    {
        let mut out = Vec::with_capacity(self.len());
        out.extend(self.left.iter().cloned());
        out.extend(self.right.iter().rev().cloned());
        out
    }
}

/// Zero-allocation double-ended iterator over a `GapBuffer<T>` or subrange thereof.
pub struct GapIter<'a, T> {
    left: std::slice::Iter<'a, T>,
    right: std::iter::Rev<std::slice::Iter<'a, T>>,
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
