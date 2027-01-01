//! Compact delta undo/redo log for `Document`, replacing full-document snapshots.

use crate::document::{CopiedText, Document, PageGeometry};
use crate::wpd::{PrefixPacket, WpdPrefix};
use std::collections::VecDeque;
use std::mem::size_of;

/// Default maximum number of undo entries retained per open document.
pub const DEFAULT_MAX_UNDO_ENTRIES: usize = 256;

/// Default approximate memory cap (2 MiB) for undo + redo history per open document.
pub const DEFAULT_MAX_UNDO_BYTES: usize = 2 * 1024 * 1024;

/// A single reversible token-stream replacement at logical position `pos`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenPatch {
    pub pos: usize,
    /// Kept as text and codes, not as tokens: a deleted document would take sixteen times its
    /// size otherwise.
    pub removed: CopiedText,
    pub inserted: CopiedText,
}

impl TokenPatch {
    /// Approximate heap bytes owned by this patch.
    pub fn estimated_bytes(&self) -> usize {
        size_of::<Self>() + self.removed.estimated_bytes() + self.inserted.estimated_bytes()
    }
}

/// Reversible change to `Document::wpd_prefix`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrefixDelta {
    /// Prefix table was untouched (zero allocation for normal typing/editing).
    Unchanged,
    /// Packets were strictly appended to an existing prefix table.
    AppendedPackets {
        prev_len: usize,
        added: Vec<PrefixPacket>,
    },
    /// Prefix transitioned `None <-> Some` or an existing packet was updated in place.
    Replace {
        before: Option<Box<WpdPrefix>>,
        after: Option<Box<WpdPrefix>>,
    },
}

impl PrefixDelta {
    pub fn estimated_bytes(&self) -> usize {
        match self {
            PrefixDelta::Unchanged => 0,
            PrefixDelta::AppendedPackets { added, .. } => {
                added.iter().map(estimate_packet_bytes).sum()
            }
            PrefixDelta::Replace { before, after } => {
                before.as_deref().map_or(0, estimate_prefix_bytes)
                    + after.as_deref().map_or(0, estimate_prefix_bytes)
            }
        }
    }
}

/// Complete reversible delta recorded for a single user edit command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoEntry {
    pub token_patches: Vec<TokenPatch>,
    pub cursor_before: usize,
    pub cursor_after: usize,
    pub selection_before: Option<usize>,
    pub selection_after: Option<usize>,
    pub page_before: PageGeometry,
    pub page_after: PageGeometry,
    pub prefix_delta: PrefixDelta,
}

impl UndoEntry {
    /// Approximate heap memory consumed by this undo entry.
    pub fn estimated_bytes(&self) -> usize {
        size_of::<Self>()
            + self
                .token_patches
                .iter()
                .map(TokenPatch::estimated_bytes)
                .sum::<usize>()
            + self.prefix_delta.estimated_bytes()
    }
}

/// Bounded undo/redo history log enforcing both entry count and approximate byte caps.
#[derive(Debug, Clone)]
pub struct UndoLog {
    undo: VecDeque<UndoEntry>,
    redo: VecDeque<UndoEntry>,
    max_entries: usize,
    max_bytes: usize,
    undo_bytes: usize,
    redo_bytes: usize,
}

impl Default for UndoLog {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_UNDO_ENTRIES, DEFAULT_MAX_UNDO_BYTES)
    }
}

impl UndoLog {
    /// Create a new bounded undo log.
    /// Keep this many entries at most from now on.
    pub fn set_max_entries(&mut self, most: usize) {
        self.max_entries = most.max(1);
        while self.undo.len() > self.max_entries {
            self.undo.pop_front();
        }
    }

    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            max_entries: max_entries.max(1),
            max_bytes,
            undo_bytes: 0,
            redo_bytes: 0,
        }
    }

    /// Push a new edit delta, clearing redo history and evicting oldest entries when over budget.
    /// Always retains at least the most recent 1 entry even if it alone exceeds `max_bytes`.
    pub fn push(&mut self, entry: UndoEntry) {
        self.redo.clear();
        self.redo_bytes = 0;

        let bytes = entry.estimated_bytes();
        self.undo_bytes = self.undo_bytes.saturating_add(bytes);
        self.undo.push_back(entry);
        self.evict_excess();
    }

    fn evict_excess(&mut self) {
        while self.undo.len() > self.max_entries {
            if let Some(old) = self.undo.pop_front() {
                self.undo_bytes = self.undo_bytes.saturating_sub(old.estimated_bytes());
            }
        }
        while self.undo.len() > 1 && self.estimated_bytes() > self.max_bytes {
            if let Some(old) = self.undo.pop_front() {
                self.undo_bytes = self.undo_bytes.saturating_sub(old.estimated_bytes());
            }
        }
    }

    /// Revert the most recent entry on `doc` and restore `selection_anchor`.
    pub fn undo(&mut self, doc: &mut Document, selection_anchor: &mut Option<usize>) -> bool {
        let Some(entry) = self.undo.pop_back() else {
            return false;
        };
        let bytes = entry.estimated_bytes();
        self.undo_bytes = self.undo_bytes.saturating_sub(bytes);
        doc.apply_undo(&entry);
        *selection_anchor = entry.selection_before;
        self.redo_bytes = self.redo_bytes.saturating_add(bytes);
        self.redo.push_back(entry);
        true
    }

    /// Re-apply the most recently undone entry on `doc` and restore `selection_anchor`.
    pub fn redo(&mut self, doc: &mut Document, selection_anchor: &mut Option<usize>) -> bool {
        let Some(entry) = self.redo.pop_back() else {
            return false;
        };
        let bytes = entry.estimated_bytes();
        self.redo_bytes = self.redo_bytes.saturating_sub(bytes);
        doc.apply_redo(&entry);
        *selection_anchor = entry.selection_after;
        self.undo_bytes = self.undo_bytes.saturating_add(bytes);
        self.undo.push_back(entry);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// The edits that can be undone, the latest first.
    pub fn undo_entries(&self) -> impl Iterator<Item = &UndoEntry> {
        self.undo.iter().rev()
    }

    /// The edits that can be redone, the next one first.
    pub fn redo_entries(&self) -> impl Iterator<Item = &UndoEntry> {
        self.redo.iter().rev()
    }

    pub fn estimated_bytes(&self) -> usize {
        self.undo_bytes.saturating_add(self.redo_bytes)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.undo_bytes = 0;
        self.redo_bytes = 0;
    }
}

fn estimate_packet_bytes(pkt: &PrefixPacket) -> usize {
    size_of::<PrefixPacket>() + pkt.data.len()
}

fn estimate_prefix_bytes(prefix: &WpdPrefix) -> usize {
    size_of::<WpdPrefix>()
        + prefix.packets.iter().map(estimate_packet_bytes).sum::<usize>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_history_lists_the_latest_edit_first() {
        let mut doc = Document::new();
        let mut log = UndoLog::default();
        for word in ["one", "two", "three"] {
            doc.begin_undo_capture();
            doc.insert_str(word);
            log.push(doc.finish_undo_capture(None, None).expect("an edit"));
        }
        let typed = |e: &UndoEntry| {
            let chars = e.token_patches.iter().flat_map(|p| p.inserted.iter());
            chars.filter_map(|t| t.to_plain_text()).collect::<String>()
        };
        let undo: Vec<String> = log.undo_entries().map(typed).collect();
        assert_eq!(undo, ["three", "two", "one"]);
        assert_eq!(log.redo_entries().count(), 0);
        let mut sel = None;
        log.undo(&mut doc, &mut sel);
        log.undo(&mut doc, &mut sel);
        let redo: Vec<String> = log.redo_entries().map(typed).collect();
        assert_eq!(redo, ["two", "three"], "the next edit to redo comes first");
        assert_eq!(log.undo_entries().map(typed).collect::<Vec<_>>(), ["one"]);
    }
}
