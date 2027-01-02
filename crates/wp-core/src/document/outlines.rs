//! Outline definitions of the user: WP's Define Outline dialog with Create, Edit and Options
//! (`docs/re/40-tools-menu.md`).

use super::Document;
use crate::codes::{RawVariableFunction, StyleMarkerKind, Token};
use crate::outline::{OutlinePreset, OutlineState, OutlineStylePacket};
use crate::wpd::{StyleKind, PACKET_OUTLINE_STYLE};

/// System numbers of WP's paragraph styles `Level 1`, `Legal 1` and `Heading 1`; the other seven follow.
const LEVEL_1: u32 = 0xB4;
const LEGAL_1: u32 = 0xBC;
const HEADING_1: u32 = 0xC4;

impl Document {
    /// The outline definitions this document holds, each name once.
    pub fn outline_definitions(&self) -> Vec<(u16, OutlineStylePacket)> {
        let mut out: Vec<(u16, OutlineStylePacket)> = Vec::new();
        for p in self.wpd_prefix().iter().flat_map(|p| &p.packets) {
            let Some(def) = p.parse_outline_style() else { continue };
            match out.iter_mut().find(|(_, d)| d.name.eq_ignore_ascii_case(&def.name)) {
                // The last one is the one in force for new items.
                Some(old) => *old = (p.id, def),
                None => out.push((p.id, def)),
            }
        }
        out.sort_by_key(|(_, d)| d.name.to_lowercase());
        out
    }

    /// Store `def` in the document, in place of definition `old`. Codes that start an outline with
    /// `old` take the new settings, and the numbers of its items are written again.
    pub fn store_outline_definition(&mut self, def: &OutlineStylePacket, old: Option<u16>) -> u16 {
        let data = crate::wpd::PrefixPacket::make_outline_style(def);
        let prefix = self.wpd_prefix_for_edit();
        let Some(pid) = old else {
            let pid = prefix.append_packet(0x09, PACKET_OUTLINE_STYLE, 1, data);
            self.note_prefix_mutated();
            return pid;
        };
        if let Some(p) = prefix.packets.iter_mut().find(|p| p.id == pid) {
            p.data = data;
        }
        self.note_prefix_mutated();
        let starts: Vec<usize> = (0..self.tokens.len())
            .filter(|&i| matches!(&self.tokens[i], Token::RawVariable(v) if v.outline_define().is_some_and(|d| d.0 == Some(pid))))
            .collect();
        for i in starts {
            self.replace_code(i, Token::RawVariable(RawVariableFunction::outline_define_code(pid, def)));
        }
        self.renumber_outline_items();
        pid
    }

    /// [`Self::store_outline_definition`] with Associated Style: the names of paragraph styles for the levels, where a
    /// heading of WP's own is made if need be.
    pub fn store_outline_with_styles(&mut self, def: &OutlineStylePacket, styles: &[Option<String>], old: Option<u16>) -> u16 {
        let mut def = def.clone();
        for (slot, name) in def.styles.iter_mut().zip(styles) {
            let Some(name) = name else { continue };
            let known = self.styles().into_iter().find(|s| s.name.eq_ignore_ascii_case(name)).map(|s| s.pid);
            let level = name.strip_prefix("Heading ").and_then(|l| l.parse().ok()).filter(|l| (1..=5).contains(l));
            *slot = known.or_else(|| level.map(|l| self.ensure_builtin_heading_style(l))).unwrap_or(0);
        }
        self.store_outline_definition(&def, old)
    }

    /// Start an outline with a stored definition at the cursor; `restart` begins at 1 again. WP
    /// writes the code for that only where an item has been counted.
    pub fn begin_outline(&mut self, pid: u16, restart: bool) -> bool {
        let Some(def) = self.wpd_prefix().and_then(|p| p.outline_style_by_pid(pid)) else { return false };
        let codes = RawVariableFunction::outline_start_codes(pid, &def).map(Token::RawVariable);
        let counted = self.outline_state_at(self.cursor).counts != [0; 8];
        self.insert_tokens(if restart && counted { &codes } else { &codes[..1] });
        true
    }

    /// Start an outline of WP's own as `OutlineStyleSelect` and Insert > Outline/Bullets & Numbering do: the code of
    /// the definition at the start of the paragraph, and no item yet.
    pub fn select_outline(&mut self, preset: OutlinePreset) -> u16 {
        let def = OutlineStylePacket::of_wp(preset);
        let known = self.outline_definitions().into_iter().find(|(_, d)| d.name.eq_ignore_ascii_case(&def.name));
        let pid = known.map_or_else(|| self.store_outline_definition(&def, None), |(pid, _)| pid);
        self.ensure_initial_codes();
        let behind = self.tokens.len() - self.cursor;
        let start = self.line_token_bounds(self.cursor).0;
        self.set_cursor(start);
        self.begin_outline(pid, false);
        self.set_cursor(self.tokens.len() - behind);
        pid
    }

    /// The definition of the outline at the cursor.
    pub(crate) fn outline_pid_at_cursor(&self) -> Option<u16> {
        self.outline_state_at(self.cursor).pid
    }

    /// Remove a definition. Where a code of the text used it, WP 8.1 takes that code out and keeps the packet as type
    /// `0x2E`; the items go on with the outline before it or with WP's Paragraph.
    pub fn delete_outline_definition(&mut self, pid: u16) {
        let uses = |t: &Token| matches!(t, Token::RawVariable(v) if v.outline_define().is_some_and(|d| d.0 == Some(pid)));
        let used: Vec<usize> = self.tokens.iter().enumerate().filter(|(_, t)| uses(t)).map(|(i, _)| i).collect();
        let prefix = self.wpd_prefix_for_edit();
        let gone = prefix.outline_style_by_pid(pid).map(|d| d.hash);
        prefix.drop_definition(pid, !used.is_empty());
        for i in used.iter().rev() {
            self.splice_tokens_raw(*i, *i + 1, Vec::new());
            self.cursor -= usize::from(self.cursor > *i);
        }
        self.note_prefix_mutated();
        if !used.is_empty() {
            self.renumber_items_of(gone);
        }
    }

    /// Take the user's outline definitions of another document over; the names that came.
    pub fn retrieve_outline_definitions(&mut self, from: &Document) -> Vec<String> {
        let mine = self.outline_definitions();
        let mut names = Vec::new();
        for (_, mut def) in from.outline_definitions().into_iter().filter(|(_, d)| !d.is_system()) {
            def.styles = [0; 8]; // they are packets of the other document
            let old = mine.iter().find(|(_, d)| d.name.eq_ignore_ascii_case(&def.name)).map(|d| d.0);
            self.store_outline_definition(&def, old);
            names.push(def.name);
        }
        names
    }

    /// The definition and the numbers that an item at `pos` belongs to.
    pub(super) fn outline_in_force(&self, pos: usize) -> Option<(OutlineState, OutlineStylePacket)> {
        let state = self.outline_state_at(pos);
        let def = match state.pid {
            Some(pid) => self.wpd_prefix()?.outline_style_by_pid(pid)?,
            // Without a definition WP takes its own, Paragraph.
            None => OutlineStylePacket::of_wp(OutlinePreset::Paragraph),
        };
        Some((state, def))
    }

    /// WP's `OutlineParagraphNumber`: an item at the cursor. Without an outline it is one of WP's
    /// Paragraph, and no definition is written.
    pub(crate) fn insert_paragraph_number(&mut self, level: u8) {
        self.leave_expansion();
        self.ensure_wpd_prefix_mut();
        if !self.insert_level_style(level) {
            self.insert_outline_item(level, false, "");
        }
    }

    /// The codes of an item in WP's style `Level n`, and its end codes; `None` where the
    /// definition has numbers only.
    fn level_style_codes(&mut self, pos: usize, level: u8) -> Option<[Vec<Token>; 2]> {
        let (mut state, def) = self.outline_in_force(pos)?;
        if !def.uses_level_styles() {
            return None;
        }
        crate::outline::advance_outline_counts(&mut state.counts, level);
        let own = def.styles[usize::from(level) - 1];
        if let Some(style) = self.wpd_prefix()?.packet_by_id(own).and_then(|p| p.parse_style_data()) {
            return Some([RawVariableFunction::para_style_on_tokens(&style), RawVariableFunction::para_style_off_tokens(&style)]);
        }
        // The first five levels of Headings are the headings, without a number.
        if def.is_headings() && level <= 5 {
            let pid = self.ensure_builtin_heading_style(level);
            let style = self.wpd_prefix()?.packet_by_id(pid)?.parse_style_data()?;
            return Some([RawVariableFunction::para_style_on_tokens(&style), RawVariableFunction::para_style_off_tokens(&style)]);
        }
        let (name, first, indents) = match () {
            _ if def.is_legal() => ("Legal", LEGAL_1, 0),
            _ if def.is_headings() => ("Heading", HEADING_1, level - 5),
            _ => ("Level", LEVEL_1, level - 1),
        };
        let indent = || Token::RawVariable(RawVariableFunction::hard_left_indent());
        let codes = |number: Vec<Token>| {
            let mut out: Vec<Token> = (0..indents).map(|_| indent()).collect();
            out.extend(number);
            out.push(indent());
            out
        };
        let shown = codes(crate::outline::outline_item_tokens(&state, &def, level));
        // The style itself shows the number 0.
        let none = OutlineState { counts: [0; 8], ..state.clone() };
        let in_style = codes(crate::outline::outline_item_tokens(&none, &def, level));
        let id = first + u32::from(level) - 1;
        let prefix = self.ensure_wpd_prefix_mut();
        let known = prefix.packets.iter().filter_map(|p| p.parse_style_data()).find(|d| d.system_id == Some(id));
        let pid = match known {
            Some(d) => {
                prefix.update_style_data_packet(d.pid, &[], &in_style, &[], &[]);
                d.pid
            }
            None => {
                prefix.add_style_data_packet(&format!("{name} {level}"), StyleKind::Paragraph, &[], &in_style, &[], &[]).0
            }
        };
        let mut style = prefix.packet_by_id(pid)?.parse_style_data()?;
        style.on_part2 = shown;
        Some([RawVariableFunction::para_style_on_tokens(&style), RawVariableFunction::para_style_off_tokens(&style)])
    }

    /// The level a plain paragraph gets that is moved down (`delta` 1) or up, where items are
    /// numbers only: live WP 8.1 goes on from the last item.
    pub(super) fn next_plain_level(&self, delta: i8) -> Option<u8> {
        let (state, def) = self.outline_in_force(self.cursor)?;
        if def.is_headings() {
            // Headings are not counted: the last one tells the level.
            let prefix = self.wpd_prefix()?;
            let level = |i: usize| {
                let Token::RawVariable(v) = &self.tokens[i] else { return None };
                let (StyleMarkerKind::ParaBeginOn1, pid) = v.style_marker()? else { return None };
                let id = prefix.packet_by_id(pid?)?.parse_style_data()?.system_id?;
                id.checked_sub(HEADING_1).filter(|n| *n < 8).map(|n| n as u8 + 1)
            };
            let last = (0..self.cursor).rev().find_map(level)?;
            return Some(if delta > 0 { (last + 1).min(8) } else { last });
        }
        let last = state.counts.iter().rposition(|n| *n > 0)? as u8 + 1;
        def.is_numbers_only().then(|| if delta > 0 { (last + 1).min(8) } else { last })
    }

    /// Make the paragraph at the cursor an item in the style of its level. `false` where items are
    /// numbers without a style.
    pub(super) fn insert_level_style(&mut self, level: u8) -> bool {
        self.cursor = self.cursor.max(self.min_cursor());
        let Some([on, off]) = self.level_style_codes(self.cursor, level) else { return false };
        for para in self.paragraphs_in(self.cursor, self.cursor).into_iter().rev() {
            self.set_paragraph_style(para, &on, &off);
        }
        self.enter_paragraph_style();
        true
    }

    /// Begin codes of the `Level n` style of the paragraph at the cursor, and the level.
    fn level_style_codes_here(&self) -> Option<(std::ops::Range<usize>, u8)> {
        let start = self.open_paragraph_style(self.cursor)?;
        let Token::RawVariable(v) = &self.tokens[start] else { return None };
        let pid = v.style_marker()?.1?;
        // A style that the definition names for a level (Associated Style) makes an item of that level.
        let named = self.outline_in_force(self.cursor).and_then(|(_, d)| d.styles.iter().position(|s| *s == pid));
        if let Some(at) = named {
            return Some((start..self.para_style_codes_end(start)?, at as u8 + 1));
        }
        let id = self.wpd_prefix()?.packet_by_id(pid)?.parse_style_data()?.system_id?;
        let level = [LEVEL_1, LEGAL_1, HEADING_1].into_iter().find_map(|first| id.checked_sub(first).filter(|n| *n < 8))? as u8 + 1;
        // A heading is an item only in the outline Headings.
        if id >= HEADING_1 && !self.outline_in_force(self.cursor).is_some_and(|(_, d)| d.is_headings()) {
            return None;
        }
        Some((start..self.para_style_codes_end(start)?, level))
    }

    /// Level of the item in which the cursor is, where items have a style of their own.
    pub fn outline_item_level(&self) -> Option<u8> {
        self.level_style_codes_here().map(|(_, level)| level)
    }

    /// Give the item at the cursor these numbers, from the first level on, or its own level if there is only
    /// one: the code stands in front of the item with the numbers used before (live WP 8.1).
    pub fn set_outline_numbers(&mut self, numbers: &[u32]) -> bool {
        let Some((codes, level)) = self.level_style_codes_here().filter(|_| !numbers.is_empty()) else { return false };
        let numbers = &numbers[..numbers.len().min(8)];
        let first = if numbers.len() == 1 { level - 1 } else { 0 };
        let mut nd = vec![numbers.len() as u8, first];
        for (i, n) in numbers.iter().enumerate() {
            let used = if i + 1 == numbers.len() { n.saturating_sub(1) } else { *n };
            nd.extend((used.min(0xFFFF) as u16).to_le_bytes());
        }
        let code = RawVariableFunction::from_nd(0xD8, 0x06, &nd);
        self.splice_tokens_raw(codes.start, codes.start, vec![Token::RawVariable(code)]);
        self.cursor += 1;
        self.renumber_outline_items();
        true
    }

    /// Whether the cursor stands at the start of an item's text.
    pub fn is_at_item_start(&self) -> bool {
        let shown = |r: std::ops::Range<usize>| self.tokens.iter_range(r).any(|t| t.to_plain_text().is_some());
        self.level_style_codes_here().is_some_and(|(codes, _)| !shown(codes.end.min(self.cursor)..self.cursor))
    }

    /// The Enter key. In an item WP 8.1 makes the next item of the same level; in an item without
    /// text it moves the item down and leaves an empty line in front of it.
    pub fn press_enter_key(&mut self) {
        // A heading without a number is left as anywhere else: the next paragraph is plain (live WP 8.1).
        let item = self.level_style_codes_here().filter(|(_, level)| {
            *level > 5 || !self.outline_in_force(self.cursor).is_some_and(|(_, d)| d.is_headings())
        });
        let Some((codes, level)) = item else {
            if self.enter_key_of_style() {
                return;
            }
            return self.insert_token(Token::HardReturn);
        };
        let end = (codes.end..self.tokens.len())
            .find(|&i| self.style_kind(i) == Some(StyleMarkerKind::ParaEndOn) || self.tokens[i].is_paragraph_end())
            .unwrap_or(self.tokens.len());
        if !self.tokens.iter_range(codes.end..end).any(|t| t.to_plain_text().is_some()) {
            self.splice_tokens_raw(codes.start, codes.start, vec![Token::HardReturn]);
            self.cursor += 1;
            return;
        }
        self.insert_token(Token::HardReturn);
        if self.outline_item_level().is_none() {
            self.insert_level_style(level);
        }
        self.renumber_outline_items();
    }

    /// Make the item at the cursor plain text (WP's `OutlineChangeToBodyText`).
    pub fn outline_item_to_text(&mut self) -> bool {
        let Some((codes, _)) = self.level_style_codes_here() else { return false };
        let Some(para) = self.paragraphs_in(codes.start, codes.start).into_iter().next() else { return false };
        self.set_paragraph_style(para, &[], &[]);
        self.renumber_outline_items();
        true
    }

    /// Take the style of its paragraph away: that of a bullet or a number in a list, or a heading.
    pub fn end_list_style(&mut self) {
        if self.outline_item_to_text() {
            return;
        }
        if let Some(para) = self.paragraphs_in(self.cursor, self.cursor).into_iter().next() {
            self.set_paragraph_style(para, &[], &[]);
        }
    }

    /// The packet of the paragraph style at the cursor.
    pub fn list_style_at_cursor(&self) -> Option<u16> {
        let range = self.paragraph_around(self.cursor);
        self.tokens.iter_range(range).find_map(|t| match t {
            Token::RawVariable(v) => v.style_marker().and_then(|m| m.1),
            _ => None,
        })
    }

    /// Write the numbers of all items as they are now.
    pub(super) fn renumber_outline_items(&mut self) {
        self.renumber_items_of(None);
    }

    /// The same when the definition with the identity `gone` has been deleted: its items are WP's Paragraph now.
    fn renumber_items_of(&mut self, gone: Option<u16>) {
        let Some(prefix) = self.wpd_prefix() else { return };
        let definitions: std::collections::BTreeMap<u16, OutlineStylePacket> =
            prefix.packets.iter().filter_map(|p| Some((p.id, p.parse_outline_style()?))).collect();
        let standard = OutlineStylePacket::of_wp(OutlinePreset::Paragraph);
        let mut state = OutlineState::default();
        let mut changed: Vec<(usize, usize, Vec<Token>)> = Vec::new();
        for i in 0..self.tokens.len() {
            let Token::RawVariable(v) = &self.tokens[i] else { continue };
            let level = v.outline_item_on();
            if !state.apply(v) {
                continue;
            }
            let def = match state.pid {
                Some(pid) => definitions.get(&pid),
                None => Some(&standard).filter(|d| v.outline_item_hash().is_some_and(|h| h == d.hash || Some(h) == gone)),
            };
            let (Some(level), Some(def)) = (level, def) else { continue };
            let off = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_outline_item_off());
            let Some(len) = self.tokens.iter_range(i..self.tokens.len()).take(64).position(off) else { continue };
            let new = crate::outline::outline_item_tokens(&state, def, level);
            if !self.tokens.iter_range(i..i + len + 1).eq(new.iter()) {
                changed.push((i, i + len + 1, new));
            }
        }
        for (start, end, new) in changed.into_iter().rev() {
            let new_end = start + new.len();
            self.splice_tokens_raw(start, end, new);
            if self.cursor >= end {
                self.cursor = self.cursor - end + new_end;
            } else if self.cursor > start {
                self.cursor = new_end;
            }
        }
    }
}
