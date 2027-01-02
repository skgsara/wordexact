//! Items of an outline and their families (an item with the deeper ones behind it), for the outline commands of
//! WP 8.1's macros.

use super::*;
use crate::codes::StyleMarkerKind as Kind;

/// One item: all its tokens with the line end, where its text begins, and its level.
#[derive(Debug, Clone)]
pub(crate) struct OutlineItem {
    pub all: std::ops::Range<usize>,
    pub text: usize,
    pub level: u8,
}

impl Document {
    pub(crate) fn outline_items(&self) -> Vec<OutlineItem> {
        let mut out = Vec::new();
        let mut at = self.min_cursor();
        while at < self.tokens.len() {
            if self.style_kind(at) != Some(Kind::ParaBeginOn1) {
                at += 1;
                continue;
            }
            let find = |from: usize, kind: Kind| (from..self.tokens.len()).find(|&i| self.style_kind(i) == Some(kind));
            let Some(text) = find(at, Kind::ParaBeginOff2).map(|i| i + 1) else { break };
            let end = find(text, Kind::ParaEndOff).map_or(self.tokens.len(), |i| i + 1);
            let level = self.tokens.iter_range(at..text).find_map(|t| match t {
                Token::RawVariable(v) => v.outline_item_on(),
                _ => None,
            });
            if let Some(level) = level {
                out.push(OutlineItem { all: at..end, text, level });
            }
            at = end.max(at + 1);
        }
        out
    }

    /// The items, and the number of the one the cursor is in.
    pub(crate) fn outline_item_here(&self) -> Option<(Vec<OutlineItem>, usize)> {
        let items = self.outline_items();
        let at = items.iter().position(|i| i.all.contains(&self.cursor) || i.all.end == self.cursor && i.all.end == self.tokens.len())?;
        Some((items, at))
    }

    /// The tokens of the item at the cursor, or of its family.
    pub(crate) fn outline_part(&self, family: bool) -> Option<std::ops::Range<usize>> {
        let (items, at) = self.outline_item_here()?;
        let last = if family { (at + 1..items.len()).take_while(|&i| items[i].level > items[at].level).last().unwrap_or(at) } else { at };
        Some(items[at].all.start..items[last].all.end)
    }

    /// Put the item of the cursor in front of the one above it or behind the one below.
    pub(crate) fn move_outline_item(&mut self, down: bool) -> bool {
        let Some((items, at)) = self.outline_item_here() else { return false };
        let other = if down { at + 1 } else { at.wrapping_sub(1) };
        if other >= items.len() {
            return false;
        }
        // The last item gets a line end, as in WP.
        let last = items[at].all.end.max(items[other].all.end);
        let ends = |r: &std::ops::Range<usize>| self.tokens.iter_range(r.clone()).any(|t| t.is_paragraph_end());
        if last == self.tokens.len() && !(ends(&items[at].all) && ends(&items[other].all)) {
            let cursor = self.cursor;
            let close = (0..last).rev().find(|&i| self.style_kind(i) == Some(Kind::ParaEndOff)).unwrap_or(last);
            self.splice_tokens_raw(close, close, vec![Token::HardReturn]);
            self.cursor = cursor;
        }
        let items = self.outline_items();
        let (first, second) = (items[at.min(other)].all.clone(), items[at.max(other)].all.clone());
        let mut new: Vec<Token> = self.tokens.iter_range(second.clone()).cloned().collect();
        new.extend(self.tokens.iter_range(first.end..second.start).cloned());
        new.extend(self.tokens.iter_range(first.clone()).cloned());
        self.splice_tokens_raw(first.start, second.end, new);
        self.renumber_outline_items();
        if let Some(moved) = self.outline_items().get(other) {
            self.cursor = moved.text;
        }
        true
    }

    /// Numbers after items were cut or pasted.
    pub(crate) fn outline_changed(&mut self) {
        self.renumber_outline_items();
    }
}
