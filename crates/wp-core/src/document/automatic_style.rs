//! WP 8.1's automatic styles: an attribute switched inside a heading of WP's own (`Auto Heading
//! 1`) changes the style of all such headings (docs/re/18, "Inside a heading").

use super::Document;
use crate::codes::{Attribute, RawVariableFunction, StyleMarkerKind, Token};
use crate::wpd::{StyleDefinition, StyleKind, PACKET_STYLE_DATA};
use std::collections::BTreeMap;

/// Packet type of an earlier form of an automatic style.
pub(super) const STYLE_HISTORY: u8 = 0x7B;
/// Flag of a style that follows changes made to its text, at offset 27 of its packet.
const FOLLOWS_TEXT: u8 = 0x40;

/// Attributes of which only one can be on.
const ONE_OF: [&[Attribute]; 2] = [
    &[
        Attribute::ExtraLarge,
        Attribute::VeryLarge,
        Attribute::Large,
        Attribute::SmallPrint,
        Attribute::FinePrint,
    ],
    &[Attribute::Superscript, Attribute::Subscript],
];

/// The attributes that `codes` leave on, in the order in which they came on.
fn left_on<'a>(codes: impl Iterator<Item = &'a Token>) -> Vec<Attribute> {
    let mut on: Vec<Attribute> = Vec::new();
    for tok in codes {
        match tok {
            Token::AttrOn(a) if !on.contains(a) => on.push(*a),
            Token::AttrOff(a) => on.retain(|b| b != a),
            _ => {}
        }
    }
    on
}

/// `style` with `attr` switched, as WP writes it: the code that undoes goes again, else a new one
/// comes to the end of the start codes; the end codes switch off what is on.
fn switched(style: &StyleDefinition, attr: Attribute) -> StyleDefinition {
    let mut new = style.clone();
    let on = left_on(style.on_part1.iter().chain(&style.on_part2)).contains(&attr);
    let (code, opposite) = if on { (Token::AttrOff(attr), Token::AttrOn(attr)) } else { (Token::AttrOn(attr), Token::AttrOff(attr)) };
    let last = if new.on_part2.is_empty() { &mut new.on_part1 } else { &mut new.on_part2 };
    match last.iter().rposition(|t| *t == opposite) {
        Some(at) => drop(last.remove(at)),
        None => last.push(code),
    }
    let on = left_on(new.on_part1.iter().chain(&new.on_part2));
    let others = style.off_part2.iter().filter(|t| !matches!(t, Token::AttrOn(_) | Token::AttrOff(_))).cloned();
    new.off_part2 = on.into_iter().map(Token::AttrOff).chain(others).collect();
    new
}

/// A number that differs for different codes. WP's own could not be derived (docs/re/18); WP
/// takes any, as long as the codes of the paragraphs have it too.
fn hash_of(style: &StyleDefinition) -> u16 {
    let parts = [&style.on_part1, &style.on_part2, &style.off_part1, &style.off_part2];
    let bytes = parts.into_iter().flat_map(|p| crate::wpd::encode_document_area(p));
    bytes.fold(0u16, |h, b| h.rotate_left(1).wrapping_add(u16::from(b))).max(1)
}

impl Document {
    /// Packet and contents of the automatic style of the paragraph at `pos`.
    fn automatic_style_at(&self, pos: usize) -> Option<(u16, StyleDefinition)> {
        let start = self.open_paragraph_style(pos.min(self.tokens.len()))?;
        let Token::RawVariable(v) = &self.tokens[start] else { return None };
        let pid = v.style_marker()?.1?;
        let packet = self.wpd_prefix.as_ref()?.packet_by_id(pid)?;
        let style = packet.parse_style_data()?;
        let follows = style.kind == StyleKind::Paragraph && packet.data.get(27).is_some_and(|f| f & FOLLOWS_TEXT != 0);
        follows.then_some((pid, style))
    }

    /// Switch `attr` in the automatic style of the paragraph at the cursor, as WP 8.1 does when
    /// the attribute is switched anywhere in such a paragraph or for a block `[lo, hi)` in it:
    /// the style packet changes, a packet of type `0x7B` keeps the earlier form, a `D4 54` code
    /// at the cursor names both, and every paragraph of the style gets its codes anew. `false`,
    /// with nothing changed, where the style is not automatic.
    ///
    /// WP 8.1 itself goes back to the earlier form when it opens the saved file, and so does
    /// [`Self::refresh_styles`].
    pub fn switch_in_automatic_style(&mut self, attr: Attribute, lo: usize, hi: usize) -> bool {
        // The end of the line stands behind the end codes, or in front of the Hard Return in them.
        let mut at = self.leave_style_codes(self.cursor);
        // Behind both pairs of start codes: a mark between them would part them.
        let second = |i: &usize| self.style_kind(*i) == Some(StyleMarkerKind::ParaBeginOn2);
        if let Some(on) = (at..self.tokens.len()).take_while(|&i| self.tokens[i].to_plain_text().is_none()).find(second) {
            let end = (on..self.tokens.len()).find(|&i| self.style_kind(i) == Some(StyleMarkerKind::ParaBeginOff2));
            at = end.map_or(at, |end| end + 1);
        }
        let Some((pid, mut style)) = self.automatic_style_at(at) else {
            return false;
        };
        if self.tokens.iter_range(lo..hi.min(self.tokens.len())).any(Token::is_paragraph_end) {
            return false;
        }
        // Another size that is on goes off first, with a change of its own.
        let on = left_on(style.on_part1.iter().chain(&style.on_part2));
        let rival = ONE_OF.iter().find(|set| set.contains(&attr)).and_then(|set| on.iter().find(|a| **a != attr && set.contains(a)));
        self.cursor = at;
        for attr in rival.copied().into_iter().chain([attr]) {
            let next = switched(&style, attr);
            style = self.replace_automatic_style(pid, &style, next);
        }
        true
    }

    fn replace_automatic_style(&mut self, pid: u16, old: &StyleDefinition, mut new: StyleDefinition) -> StyleDefinition {
        self.snapshot_prefix_replace_if_capturing();
        new.hash = hash_of(&new);
        let Some(prefix) = self.wpd_prefix.as_mut() else { return new };
        let Some(before) = prefix.packet_by_id(pid).map(|p| p.data.clone()) else { return new };
        prefix.update_style_data_packet(pid, &new.on_part1, &new.on_part2, &new.off_part1, &new.off_part2);
        let without_hash = |data: &[u8]| [&data[..28], &data[30..]].concat();
        let after = prefix.packet_by_id(pid).map(|p| without_hash(&p.data)).unwrap_or_default();
        // An earlier form has its number already.
        let known = prefix.packets.iter().find(|p| {
            p.packet_type == STYLE_HISTORY && p.data.len() > 40 && without_hash(&p.data) == after
        });
        if let Some(known) = known {
            new.hash = u16::from_le_bytes([known.data[28], known.data[29]]);
        }
        if let Some(packet) = prefix.packets.iter_mut().find(|p| p.id == pid && p.packet_type == PACKET_STYLE_DATA) {
            packet.data[28..30].copy_from_slice(&new.hash.to_le_bytes());
            packet.use_count = packet.use_count.saturating_add(1);
        }
        let copy = prefix.append_packet(0x0B, STYLE_HISTORY, 2, before);
        self.note_prefix_mutated();
        let ([p0, p1], [c0, c1]) = (pid.to_le_bytes(), copy.to_le_bytes());
        let mark = RawVariableFunction::new(0xD4, 0x54, vec![0x80, 2, p0, p1, c0, c1, 0, 0]);
        let at = self.cursor;
        self.insert_token_raw(at, Token::RawVariable(mark));
        self.cursor = at + 1;
        let defs = BTreeMap::from([(pid, Some(new.clone()))]);
        debug_assert_eq!(old.pid, pid);
        self.rewrite_styled_paragraphs(&defs);
        new
    }

    /// Give every paragraph with one of the styles `defs` the codes of its style anew where the
    /// hash in them is another one. Returns the number of paragraphs.
    pub(super) fn rewrite_styled_paragraphs(&mut self, defs: &BTreeMap<u16, Option<StyleDefinition>>) -> usize {
        let mut stale: Vec<(usize, u16)> = Vec::new();
        for (i, tok) in self.tokens.iter().enumerate() {
            let Token::RawVariable(v) = tok else { continue };
            let Some((StyleMarkerKind::ParaBeginOn1 | StyleMarkerKind::ParaBeginOn2 | StyleMarkerKind::ParaEndOn, Some(pid))) =
                v.style_marker()
            else {
                continue;
            };
            let Some(Some(def)) = defs.get(&pid) else { continue };
            let hash = v.non_deletable_and_deletable().and_then(|(nd, _)| Some(u16::from_le_bytes([*nd.first()?, *nd.get(1)?])));
            if hash.is_some_and(|hash| hash != def.hash) {
                stale.push((i, pid));
            }
        }
        let mut paragraphs = 0;
        for &(at, pid) in stale.iter().rev() {
            let Some(def) = defs.get(&pid).cloned().flatten() else { continue };
            let Token::RawVariable(marker) = &self.tokens[at] else { continue };
            let Some((kind, _)) = marker.style_marker() else { continue };
            let (end_kind, sub) = match kind {
                StyleMarkerKind::ParaBeginOn1 => (StyleMarkerKind::ParaBeginOff1, 0x04),
                StyleMarkerKind::ParaBeginOn2 => (StyleMarkerKind::ParaBeginOff2, 0x06),
                _ => (StyleMarkerKind::ParaEndOff, 0x08),
            };
            // The codes are a few tokens; a style that never ends is left alone.
            let Some(end) = (at + 1..self.tokens.len().min(at + 256)).find(|&i| {
                matches!(&self.tokens[i], Token::RawVariable(v) if v.style_marker().is_some())
            }) else {
                continue;
            };
            if !matches!(&self.tokens[end], Token::RawVariable(v) if v.style_marker().is_some_and(|m| m.0 == end_kind)) {
                continue;
            }
            // What is not the style's own stays: the paragraph's Hard Return, WP's marks
            // beside it and its undo text.
            let kept: Vec<Token> = self
                .tokens
                .iter_range(at + 1..end)
                .filter(|t| t.is_paragraph_end() || t.is_unseen_mark() || Self::undo_mark(t).is_some())
                .cloned()
                .collect();
            let mut inner = match kind {
                StyleMarkerKind::ParaBeginOn1 => def.on_part1.clone(),
                StyleMarkerKind::ParaBeginOn2 => def.on_part2.clone(),
                _ => def.off_part1.clone(),
            };
            inner.extend(kept);
            if kind == StyleMarkerKind::ParaEndOn {
                inner.extend(def.off_part2.iter().cloned());
            }
            let mut fresh = marker.clone();
            let flags_and_pids = fresh.body.len()
                - fresh.non_deletable_and_deletable().map_or(0, |(nd, d)| nd.len() + d.len());
            if fresh.body.len() < flags_and_pids + 2 || fresh.subgroup != sub {
                continue;
            }
            fresh.body[flags_and_pids..flags_and_pids + 2].copy_from_slice(&def.hash.to_le_bytes());
            let (old_len, new_len) = (end - at, 1 + inner.len());
            let mut replacement = vec![Token::RawVariable(fresh)];
            replacement.extend(inner);
            self.splice_tokens_raw(at, end, replacement);
            if self.cursor >= end {
                self.cursor = self.cursor + new_len - old_len;
            } else if self.cursor > at {
                self.cursor = at + new_len;
            }
            paragraphs += usize::from(kind == StyleMarkerKind::ParaBeginOn1);
        }
        paragraphs
    }
}
