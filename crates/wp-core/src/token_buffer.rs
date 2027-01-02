//! The tokens of a document in four bytes each.
//!
//! A `Token` takes 16 bytes (8 on a 32-bit machine), and nearly all tokens of a document are
//! characters. Here every token is a number in a gap buffer: a character or one of the plain
//! codes stands for itself, and every other token is kept in a list that the number points
//! into. Reading gives `&Token` as before: for characters and plain codes a reference into a
//! table that is part of the program.

use crate::codes::Token;
use crate::gap_buffer::GapBuffer;
use serde::de::{SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::iter::FusedIterator;
use std::ops::{Index, Range};

/// Characters below this stand for themselves; they cover Latin, Greek, Cyrillic, punctuation,
/// arrows, mathematical signs and the lines of boxes. Others are kept like codes.
const PLAIN_CHARS: u32 = 0x3000;

/// Tokens without contents, which follow the characters.
const UNIT_COUNT: usize = 5;
static UNITS: [Token; UNIT_COUNT] =
    [Token::HardReturn, Token::SoftReturn, Token::Tab, Token::HardSpace, Token::HardPage];

/// `Token::Char` for every plain character.
static CHARS: [Token; PLAIN_CHARS as usize] = {
    let mut all = [const { Token::Char('\0') }; PLAIN_CHARS as usize];
    let mut i = 0;
    while i < PLAIN_CHARS {
        // No value below `PLAIN_CHARS` is a surrogate.
        if let Some(c) = char::from_u32(i) {
            // A `Token` may own memory, so it cannot be dropped here; this one owns none.
            std::mem::forget(std::mem::replace(&mut all[i as usize], Token::Char(c)));
        }
        i += 1;
    }
    all
};

/// Set in the number of a token that is kept in `TokenBuffer::kept`.
const KEPT: u32 = 1 << 31;

/// A gap buffer of tokens. It reads like a `GapBuffer<Token>` and takes a quarter of the room.
#[derive(Clone, Default)]
pub struct TokenBuffer {
    cells: GapBuffer<u32>,
    /// Tokens that are neither plain characters nor plain codes. A place that is free holds
    /// the default token and is listed in `free`.
    kept: Vec<Token>,
    free: Vec<u32>,
}

/// The number of a token that needs no place in `kept`.
#[inline]
fn plain(token: &Token) -> Option<u32> {
    Some(match token {
        Token::Char(c) if (*c as u32) < PLAIN_CHARS => *c as u32,
        Token::HardReturn => PLAIN_CHARS,
        Token::SoftReturn => PLAIN_CHARS + 1,
        Token::Tab => PLAIN_CHARS + 2,
        Token::HardSpace => PLAIN_CHARS + 3,
        Token::HardPage => PLAIN_CHARS + 4,
        _ => return None,
    })
}

/// The number that stands for `token` from now on, with a place in `kept` if it needs one.
fn cell_for(kept: &mut Vec<Token>, free: &mut Vec<u32>, token: Token) -> u32 {
    match plain(&token) {
        Some(cell) => cell,
        None => place_for(kept, free, token) | KEPT,
    }
}

/// A place in `kept` for `token`: one that is free, or a new one.
fn place_for(kept: &mut Vec<Token>, free: &mut Vec<u32>, token: Token) -> u32 {
    if let Some(at) = free.pop() {
        kept[at as usize] = token;
        return at;
    }
    let at = u32::try_from(kept.len()).ok().filter(|at| at & KEPT == 0);
    kept.push(token);
    at.expect("more codes than a document can hold")
}

impl TokenBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self { cells: GapBuffer::with_capacity(cap), ..Self::default() }
    }

    /// The tokens of a list. A long list is taken over from its end in pieces and gives its room
    /// back piece by piece, so that the list and the buffer are never both in memory in full: a
    /// file is read into a list of 16-byte tokens first.
    pub fn from_vec(mut tokens: Vec<Token>) -> Self {
        const PIECE: usize = 1 << 16;
        let mut all = Self::default();
        // Room that is not touched takes no memory yet.
        let mut cells = vec![0u32; tokens.len()];
        while !tokens.is_empty() {
            let start = tokens.len().saturating_sub(PIECE);
            for (cell, token) in cells[start..].iter_mut().zip(tokens.drain(start..)) {
                *cell = all.cell_of(token);
            }
            tokens.shrink_to_fit();
        }
        all.cells = GapBuffer::from_vec(cells);
        all
    }

    /// The number that stands for `token` from now on.
    fn cell_of(&mut self, token: Token) -> u32 {
        cell_for(&mut self.kept, &mut self.free, token)
    }

    #[inline]
    fn token_of(&self, cell: u32) -> &Token {
        if cell < PLAIN_CHARS {
            &CHARS[cell as usize]
        } else if cell & KEPT == 0 {
            &UNITS[(cell - PLAIN_CHARS) as usize]
        } else {
            &self.kept[(cell & !KEPT) as usize]
        }
    }

    /// Take the token of a number that is no longer in `cells`.
    fn take(&mut self, cell: u32) -> Token {
        if cell & KEPT == 0 {
            return self.token_of(cell).clone();
        }
        let at = cell & !KEPT;
        self.free.push(at);
        std::mem::take(&mut self.kept[at as usize])
    }

    /// Give back the places of all kept tokens if none is in use, and unused room at the end.
    fn tidy(&mut self) {
        if self.free.len() == self.kept.len() && !self.kept.is_empty() {
            self.kept = Vec::new();
            self.free = Vec::new();
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    #[inline]
    pub fn get(&self, index: usize) -> Option<&Token> {
        self.cells.get(index).map(|&cell| self.token_of(cell))
    }

    /// The token at `index` to change in place. A plain token gets a place of its own for that.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut Token> {
        let cell = *self.cells.get(index)?;
        let at = if cell & KEPT == 0 {
            let own = self.token_of(cell).clone();
            let at = place_for(&mut self.kept, &mut self.free, own);
            *self.cells.get_mut(index)? = at | KEPT;
            at
        } else {
            cell & !KEPT
        };
        self.kept.get_mut(at as usize)
    }

    #[inline]
    pub fn first(&self) -> Option<&Token> {
        self.get(0)
    }

    #[inline]
    pub fn last(&self) -> Option<&Token> {
        self.len().checked_sub(1).and_then(|i| self.get(i))
    }

    #[inline]
    pub fn iter(&self) -> TokenIter<'_> {
        self.iter_range(0..self.len())
    }

    /// Iterate over `range` (clamped to `0..len`).
    #[inline]
    pub fn iter_range(&self, range: Range<usize>) -> TokenIter<'_> {
        TokenIter { cells: self.cells.iter_range(range), tokens: self }
    }

    /// The tokens that are not characters, with their places, in reading order. Faster than
    /// `iter` with a test of every token: a character is told by its number alone. (A character
    /// that is not a plain one is given as well.)
    pub fn non_chars(&self) -> impl Iterator<Item = (usize, &Token)> + Clone + '_ {
        let cells = self.cells.iter().enumerate().filter(|(_, cell)| **cell >= PLAIN_CHARS);
        cells.map(|(i, cell)| (i, self.token_of(*cell)))
    }

    /// The tokens that are neither plain characters nor one of the five plain codes (hard and
    /// soft return, tab, hard space, hard page), in no order: a short list in any document.
    pub fn kept_codes(&self) -> impl Iterator<Item = &Token> + '_ {
        self.kept.iter()
    }

    /// Call `text` with the bytes of runs of printable ASCII characters, spaces and hard returns
    /// as WP stores them in a document (`0x80` for a space, `0xCC` for a hard return), and
    /// `other` with every other token, all in reading order.
    pub(crate) fn encode_text(&self, out: &mut Vec<u8>, mut other: impl FnMut(&Token, &mut Vec<u8>)) {
        const SPACE: u32 = ' ' as u32;
        const FIRST: u32 = '!' as u32;
        const LAST: u32 = '~' as u32;
        self.cells.iter().for_each(|&cell| match cell {
            FIRST..=LAST => out.push(cell as u8),
            SPACE => out.push(0x80),
            PLAIN_CHARS => out.push(0xCC),
            _ => other(self.token_of(cell), out),
        });
    }

    pub fn contains(&self, needle: &Token) -> bool {
        self.iter().any(|item| item == needle)
    }

    pub fn to_vec(&self) -> Vec<Token> {
        let mut out = Vec::with_capacity(self.len());
        out.extend(self.iter().cloned());
        out
    }

    pub fn insert(&mut self, pos: usize, item: Token) {
        assert!(pos <= self.len(), "TokenBuffer::insert index {pos} out of bounds for len {}", self.len());
        let cell = self.cell_of(item);
        self.cells.insert(pos, cell);
    }

    pub fn insert_slice(&mut self, pos: usize, items: &[Token]) {
        self.insert_iter(pos, items.iter().cloned());
    }

    pub fn insert_iter(&mut self, pos: usize, items: impl IntoIterator<Item = Token>) {
        assert!(pos <= self.len(), "TokenBuffer::insert_iter index {pos} out of bounds for len {}", self.len());
        let Self { cells, kept, free } = self;
        cells.insert_iter(pos, items.into_iter().map(|t| cell_for(kept, free, t)));
    }

    pub fn remove(&mut self, pos: usize) -> Token {
        let cell = self.cells.remove(pos);
        let token = self.take(cell);
        self.tidy();
        token
    }

    /// Remove and return all elements in `[start, end)` in forward logical order.
    pub fn drain_range(&mut self, start: usize, end: usize) -> Vec<Token> {
        let cells = self.cells.drain_range(start, end);
        let out = cells.into_iter().map(|cell| self.take(cell)).collect();
        self.tidy();
        out
    }

    /// Remove all elements in `[start, end)` without giving them back.
    pub fn discard_range(&mut self, start: usize, end: usize) {
        let len = self.len();
        let lo = start.min(end).min(len);
        let hi = start.max(end).min(len);
        for cell in self.cells.iter_range(lo..hi) {
            if cell & KEPT != 0 {
                let at = cell & !KEPT;
                self.free.push(at);
                self.kept[at as usize] = Token::default();
            }
        }
        self.cells.discard_range(lo, hi);
        self.tidy();
    }

    /// `splice_range` for a caller that does not want the removed elements.
    pub fn replace_range(&mut self, start: usize, end: usize, replacement: impl IntoIterator<Item = Token>) {
        self.discard_range(start, end);
        self.insert_iter(start.min(end).min(self.len()), replacement);
    }

    /// Replace `[start, end)` with `replacement`, returning the removed elements in forward order.
    pub fn splice_range(
        &mut self,
        start: usize,
        end: usize,
        replacement: impl IntoIterator<Item = Token>,
    ) -> Vec<Token> {
        let removed = self.drain_range(start, end);
        self.insert_iter(start.min(end).min(self.len()), replacement);
        removed
    }
}

/// Double-ended iterator over a `TokenBuffer` or a part of it.
#[derive(Clone)]
pub struct TokenIter<'a> {
    cells: crate::gap_buffer::GapIter<'a, u32>,
    tokens: &'a TokenBuffer,
}

impl<'a> Iterator for TokenIter<'a> {
    type Item = &'a Token;

    #[inline]
    fn next(&mut self) -> Option<&'a Token> {
        let tokens = self.tokens;
        self.cells.next().map(|&cell| tokens.token_of(cell))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.cells.size_hint()
    }

    /// Two plain loops, as in `GapIter`.
    #[inline]
    fn fold<B, F: FnMut(B, Self::Item) -> B>(self, init: B, mut f: F) -> B {
        let tokens = self.tokens;
        self.cells.fold(init, |acc, &cell| f(acc, tokens.token_of(cell)))
    }
}

impl DoubleEndedIterator for TokenIter<'_> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        let tokens = self.tokens;
        self.cells.next_back().map(|&cell| tokens.token_of(cell))
    }
}

impl ExactSizeIterator for TokenIter<'_> {}
impl FusedIterator for TokenIter<'_> {}

impl<'a> IntoIterator for &'a TokenBuffer {
    type Item = &'a Token;
    type IntoIter = TokenIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl From<Vec<Token>> for TokenBuffer {
    fn from(vec: Vec<Token>) -> Self {
        Self::from_vec(vec)
    }
}

impl FromIterator<Token> for TokenBuffer {
    fn from_iter<I: IntoIterator<Item = Token>>(iter: I) -> Self {
        let mut all = Self::default();
        all.insert_iter(0, iter);
        all
    }
}

impl Index<usize> for TokenBuffer {
    type Output = Token;

    #[inline]
    fn index(&self, index: usize) -> &Token {
        self.get(index)
            .unwrap_or_else(|| panic!("TokenBuffer index {index} out of bounds for len {}", self.len()))
    }
}

impl fmt::Debug for TokenBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl PartialEq for TokenBuffer {
    fn eq(&self, other: &TokenBuffer) -> bool {
        self.len() == other.len() && self.iter().zip(other.iter()).all(|(a, b)| a == b)
    }
}

impl Eq for TokenBuffer {}

impl PartialEq<[Token]> for TokenBuffer {
    fn eq(&self, other: &[Token]) -> bool {
        self.len() == other.len() && self.iter().zip(other.iter()).all(|(a, b)| a == b)
    }
}

impl PartialEq<&[Token]> for TokenBuffer {
    fn eq(&self, other: &&[Token]) -> bool {
        self.eq(*other)
    }
}

impl PartialEq<Vec<Token>> for TokenBuffer {
    fn eq(&self, other: &Vec<Token>) -> bool {
        self.eq(other.as_slice())
    }
}

impl PartialEq<&TokenBuffer> for Vec<Token> {
    fn eq(&self, other: &&TokenBuffer) -> bool {
        (*other).eq(self.as_slice())
    }
}

impl PartialEq<TokenBuffer> for Vec<Token> {
    fn eq(&self, other: &TokenBuffer) -> bool {
        other.eq(self.as_slice())
    }
}

impl<const N: usize> PartialEq<[Token; N]> for TokenBuffer {
    fn eq(&self, other: &[Token; N]) -> bool {
        self.eq(other.as_slice())
    }
}

impl Serialize for TokenBuffer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.len()))?;
        for item in self.iter() {
            seq.serialize_element(item)?;
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for TokenBuffer {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Tokens;

        impl<'de> Visitor<'de> for Tokens {
            type Value = TokenBuffer;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a sequence of tokens")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<TokenBuffer, A::Error> {
                let mut all = TokenBuffer::with_capacity(seq.size_hint().unwrap_or(0).min(1 << 20));
                while let Some(token) = seq.next_element::<Token>()? {
                    let at = all.len();
                    all.insert(at, token);
                }
                Ok(all)
            }
        }

        deserializer.deserialize_seq(Tokens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::{Attribute, RawVariableFunction};

    fn code(n: u8) -> Token {
        Token::RawVariable(RawVariableFunction::new(0xD4, n, vec![n; 3]))
    }

    /// Every kind of token, among them the first and last plain character and the first that
    /// is kept like a code.
    fn samples() -> Vec<Token> {
        vec![
            Token::Char('a'),
            Token::Char('\0'),
            Token::Char(' '),
            Token::Char('\u{2FFF}'),
            Token::Char('\u{3000}'),
            Token::Char('\u{10FFFF}'),
            Token::HardReturn,
            Token::SoftReturn,
            Token::Tab,
            Token::HardSpace,
            Token::HardPage,
            Token::AttrOn(Attribute::Bold),
            Token::AttrOff(Attribute::Bold),
            Token::ExtendedChar { set: 4, char_num: 7 },
            Token::RawSingleByte(0x87),
            Token::RawFixed { code: 0xF1, payload: Box::new(vec![0, 1]) },
            code(1),
            code(2),
        ]
    }

    #[test]
    fn a_token_takes_four_bytes_and_reads_as_itself() {
        assert_eq!(std::mem::size_of::<u32>(), 4);
        let all = samples();
        let buf = TokenBuffer::from_vec(all.clone());
        assert_eq!(buf, all);
        assert_eq!(buf.to_vec(), all);
        assert_eq!(buf.iter().rev().cloned().collect::<Vec<_>>(), all.iter().rev().cloned().collect::<Vec<_>>());
        for (i, token) in all.iter().enumerate() {
            assert_eq!(&buf[i], token);
            assert_eq!(buf.get(i), Some(token));
        }
        assert_eq!(buf.get(all.len()), None);
        assert_eq!(format!("{buf:?}"), format!("{all:?}"));
        // Nine of them are plain; the other nine have a place each.
        assert_eq!(buf.kept.len(), 9);
        // The text of a long document is nothing but numbers. It is taken over in pieces.
        let mut text: Vec<Token> = "The quick brown fox.\n".repeat(9000).chars().map(Token::Char).collect();
        let long = TokenBuffer::from_vec(text.clone());
        assert!(long.kept.is_empty() && text.len() > 2 * (1 << 16));
        assert_eq!(long, text);
        // With codes in every piece, each at its place.
        for at in (0..text.len()).step_by(7001) {
            text[at] = code((at % 251) as u8);
        }
        let long = TokenBuffer::from_vec(text.clone());
        assert_eq!(long.kept.len(), text.len().div_ceil(7001));
        assert_eq!(long, text);
    }

    /// The same edits on a `TokenBuffer` and on a `Vec<Token>` give the same tokens, and a place
    /// that a removed code had is used again.
    #[test]
    fn edits_are_those_of_a_list_of_tokens() {
        let all = samples();
        let mut buf = TokenBuffer::new();
        let mut list: Vec<Token> = Vec::new();
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        for step in 0..4000 {
            let at = next(list.len() + 1);
            let end = (at + next(6)).min(list.len());
            let new: Vec<Token> = (0..next(5)).map(|_| all[next(all.len())].clone()).collect();
            match next(9) {
                0 => {
                    buf.insert(at, new.first().cloned().unwrap_or_default());
                    list.insert(at, new.first().cloned().unwrap_or_default());
                }
                1 => {
                    buf.insert_slice(at, &new);
                    list.splice(at..at, new.iter().cloned());
                }
                2 if at < list.len() => assert_eq!(buf.remove(at), list.remove(at), "step {step}"),
                3 => assert_eq!(buf.drain_range(at, end), list.drain(at..end).collect::<Vec<_>>(), "step {step}"),
                4 => {
                    buf.discard_range(at, end);
                    list.drain(at..end);
                }
                5 => {
                    buf.replace_range(at, end, new.iter().cloned());
                    list.splice(at..end, new.iter().cloned());
                }
                6 => {
                    let gone = buf.splice_range(at, end, new.iter().cloned());
                    assert_eq!(gone, list.splice(at..end, new.iter().cloned()).collect::<Vec<_>>(), "step {step}");
                }
                7 if at < list.len() => {
                    *buf.get_mut(at).unwrap() = code(9);
                    list[at] = code(9);
                }
                _ => {
                    let copy = buf.clone();
                    assert_eq!(copy, buf);
                    let range = at..end;
                    assert!(buf.iter_range(range.clone()).eq(list[range].iter()), "step {step}");
                }
            }
            assert_eq!(buf, list, "step {step}");
            assert_eq!(buf.len(), list.len());
            assert_eq!((buf.first(), buf.last()), (list.first(), list.last()));
            let used = list.iter().filter(|t| plain(t).is_none()).count();
            assert!(buf.kept.len() - buf.free.len() >= used, "step {step}");
            // Places are used again: never more than the most tokens that were there at once,
            // and those that `get_mut` gave to plain tokens.
            assert!(buf.kept.len() <= used + buf.free.len(), "step {step}");
        }
        buf.discard_range(0, buf.len());
        assert!(buf.is_empty() && buf.kept.is_empty() && buf.free.is_empty());
    }

    /// The short cuts for saving give what reading every token gives.
    #[test]
    fn the_lists_of_codes_are_those_found_by_reading_every_token() {
        let mut all = samples();
        all.extend("Plain text, and more of it.".chars().map(Token::Char));
        all.extend(samples());
        let mut buf = TokenBuffer::from_vec(all.clone());
        // A place that was given up is not a code any more.
        let gone = buf.remove(16);
        all.remove(16);
        assert_eq!(gone, code(1));
        let non_chars: Vec<(usize, &Token)> = buf.non_chars().collect();
        let wanted: Vec<(usize, &Token)> =
            all.iter().enumerate().filter(|(_, t)| !matches!(t, Token::Char(c) if (*c as u32) < PLAIN_CHARS)).collect();
        assert_eq!(non_chars, wanted);
        let is_code = |t: &&Token| matches!(t, Token::RawVariable(_));
        assert_eq!(buf.kept_codes().filter(is_code).count(), all.iter().filter(is_code).count());
        assert!(buf.kept_codes().all(|t| plain(t).is_none() || *t == Token::default()));
        let (mut fast, mut slow) = (Vec::new(), Vec::new());
        let other = |t: &Token, out: &mut Vec<u8>| out.extend_from_slice(format!("<{t:?}>").as_bytes());
        buf.encode_text(&mut fast, other);
        for t in &all {
            match t {
                Token::Char(c @ '!'..='~') => slow.push(*c as u8),
                Token::Char(' ') => slow.push(0x80),
                Token::HardReturn => slow.push(0xCC),
                t => other(t, &mut slow),
            }
        }
        assert_eq!(fast, slow);
    }

    #[test]
    fn it_is_written_and_read_as_a_list_of_tokens() {
        let all = samples();
        let buf = TokenBuffer::from_vec(all.clone());
        let json = serde_json::to_string(&buf).unwrap();
        assert_eq!(json, serde_json::to_string(&all).unwrap());
        let back: TokenBuffer = serde_json::from_str(&json).unwrap();
        assert_eq!(back, all);
        assert!(buf.contains(&Token::HardPage) && !buf.contains(&code(77)));
        let collected: TokenBuffer = all.iter().cloned().collect();
        assert_eq!(collected, buf);
    }
}
