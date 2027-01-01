//! What the Options of WP's Style List do: copy, delete, reset, bring styles in from a file, and a document
//! that holds styles only. WP asks when it deletes a style whether the codes stay (docs/re/42-menu-gate.md).

use super::Document;
use crate::codes::{StyleMarkerKind, Token};
use crate::wpd::{StyleDefinition, StyleKind, PACKET_STYLE_DATA};

impl Document {
    /// A style's description, as WP's list shows it.
    pub fn style_description(&self, pid: u16) -> String {
        self.wpd_prefix().and_then(|p| p.packet_by_id(pid)).map_or(String::new(), |p| p.style_description())
    }

    /// Take the paragraph styles of the paragraphs in `[start, end)` away (`<None>` in the Style List).
    pub fn remove_paragraph_styles(&mut self, start: usize, end: usize) {
        for para in self.paragraphs_in(start.min(end), start.max(end)).into_iter().rev() {
            self.set_paragraph_style(para, &[], &[]);
        }
    }

    /// Give a style another name, description or both.
    pub fn set_style_names(&mut self, pid: u16, name: &str, description: &str) -> bool {
        let Some(old) = self.styles().into_iter().find(|s| s.pid == pid && s.system_id.is_none()) else { return false };
        let name = name.trim();
        if name.is_empty() || self.styles().iter().any(|s| s.pid != pid && s.name.eq_ignore_ascii_case(name)) {
            return false;
        }
        self.snapshot_prefix_replace_if_capturing();
        let prefix = self.wpd_prefix_for_edit();
        if let Some(p) = prefix.packets.iter_mut().find(|p| p.id == pid) {
            let flags = p.data[27];
            p.data = crate::wpd::PrefixPacket::make_style_data(
                name, old.kind, old.hash, &old.on_part1, &old.on_part2, &old.off_part1, &old.off_part2,
            );
            p.data[27] = flags;
        }
        prefix.set_style_description(pid, description);
        self.note_prefix_mutated();
        true
    }

    /// Copy a style under another name. Returns the packet of the copy.
    pub fn copy_style(&mut self, pid: u16, name: &str) -> Option<u16> {
        let name = name.trim();
        if name.is_empty() || self.styles().iter().any(|s| s.name.eq_ignore_ascii_case(name)) {
            return None;
        }
        let old = self.styles().into_iter().find(|s| s.pid == pid)?;
        let (about, flags) = (self.style_description(pid), self.wpd_prefix()?.packet_by_id(pid)?.data[27]);
        self.snapshot_prefix_replace_if_capturing();
        let prefix = self.wpd_prefix_for_edit();
        let (new, _) = prefix.add_style_data_packet(name, old.kind, &old.on_part1, &old.on_part2, &old.off_part1, &old.off_part2);
        if let Some(p) = prefix.packets.iter_mut().find(|p| p.id == new) {
            p.data[27] = flags;
        }
        prefix.set_style_description(new, &about);
        self.note_prefix_mutated();
        Some(new)
    }

    /// Delete a style and take it out of the text. With `leave_codes` what it switched on stays there as codes.
    pub fn delete_style(&mut self, pid: u16, leave_codes: bool) -> bool {
        use StyleMarkerKind as K;
        if !self.styles().iter().any(|s| s.pid == pid) {
            return false;
        }
        self.snapshot_prefix_replace_if_capturing();
        let marker = |t: &Token| match t {
            Token::RawVariable(v) => v.style_marker(),
            _ => None,
        };
        let starts: Vec<(usize, K)> =
            self.tokens.iter().enumerate().filter_map(|(i, t)| marker(t).filter(|m| m.1 == Some(pid)).map(|m| (i, m.0))).collect();
        for (at, kind) in starts.into_iter().rev() {
            let end_kind = match kind {
                K::CharBeginOn => K::CharBeginOff,
                K::CharEndOn => K::CharEndOff,
                K::ParaBeginOn1 => K::ParaBeginOff1,
                K::ParaBeginOn2 => K::ParaBeginOff2,
                K::ParaEndOn => K::ParaEndOff,
                K::OpenOn => K::OpenOff,
                _ => continue,
            };
            let Some(end) = (at + 1..self.tokens.len()).find(|&i| marker(&self.tokens[i]).is_some_and(|m| m.0 == end_kind)) else { continue };
            // The paragraph's own Hard Return stands between the codes of a paragraph style.
            let kept: Vec<Token> = self
                .tokens
                .iter_range(at + 1..end)
                .filter(|t| leave_codes || t.is_paragraph_end() || t.is_unseen_mark() || Self::undo_mark(t).is_some())
                .cloned()
                .collect();
            let (old, new) = (end + 1 - at, kept.len());
            self.splice_tokens_raw(at, end + 1, kept);
            if self.cursor > end {
                self.cursor = self.cursor + new - old;
            } else if self.cursor > at {
                self.cursor = at;
            }
        }
        self.wpd_prefix_for_edit().clear_packet(pid);
        self.note_prefix_mutated();
        true
    }

    /// Give a heading of WP's own its first look again.
    pub fn reset_style(&mut self, pid: u16) -> bool {
        let Some(level) = self.style_name_by_pid(pid).and_then(|n| n.strip_prefix("Heading ")?.parse::<u8>().ok()).filter(|l| (1..=5).contains(l))
        else {
            return false;
        };
        let mut plain = Document::new();
        let own = plain.ensure_builtin_heading_style(level);
        let Some(def) = plain.styles().into_iter().find(|s| s.pid == own) else { return false };
        self.update_style_parts(pid, &def.on_part1, &def.on_part2, &def.off_part2)
    }

    /// Bring the styles of `other` in. One with the name of a style that is here takes its place if `replace`.
    /// Returns how many came.
    pub fn take_styles(&mut self, other: &Document, replace: bool) -> usize {
        let Some(source) = other.wpd_prefix() else { return 0 };
        let mut count = 0;
        for def in other.styles().into_iter().filter(|s| s.system_id.is_none()) {
            let here = self.styles().into_iter().find(|s| s.name.eq_ignore_ascii_case(&def.name));
            let mut parts = [def.on_part1.clone(), def.on_part2.clone(), def.off_part1.clone(), def.off_part2.clone()];
            self.snapshot_prefix_replace_if_capturing();
            let prefix = self.wpd_prefix_for_edit();
            if here.is_none() || replace {
                parts.iter_mut().for_each(|p| prefix.adopt_packets(source, p));
            }
            let [on1, on2, off1, off2] = &parts;
            match here {
                Some(old) if replace && old.kind == def.kind => {
                    self.update_style_parts(old.pid, on1, on2, &[off1.as_slice(), off2].concat());
                }
                Some(_) => continue,
                None => {
                    let (pid, _) = prefix.add_style_data_packet(&def.name, def.kind, on1, on2, off1, off2);
                    prefix.set_style_description(pid, &other.style_description(def.pid));
                    self.note_prefix_mutated();
                }
            }
            count += 1;
        }
        count
    }

    /// An empty document with the styles of this one: all, or the one of packet `only`.
    pub fn styles_alone(&self, only: Option<u16>) -> Document {
        let mut out = Document::new();
        out.take_styles(self, false);
        if let Some(name) = only.and_then(|pid| self.style_name_by_pid(pid)) {
            let others: Vec<u16> = out.styles().into_iter().filter(|s| s.system_id.is_none() && s.name != name).map(|s| s.pid).collect();
            others.into_iter().for_each(|pid| _ = out.delete_style(pid, false));
        }
        out
    }

    /// WP's QuickStyle: a style with the font, size, color and attributes at the cursor. `font` and `size` are
    /// those of the text there.
    pub fn quick_style(&mut self, name: &str, description: &str, kind: StyleKind, font: &str, size: u32) -> Option<u16> {
        use crate::macro_engine::MacroValue;
        let word = if kind == StyleKind::Character { "CharacterStyle" } else { "ParagraphStyle" };
        let args = [(Some("name".to_string()), MacroValue::Str(name.trim().into())), (Some("type".to_string()), MacroValue::Enum(word.into()))];
        let before = self.styles().len();
        crate::macro_more::create_style(&args, self, Some((font, size)));
        let new: Option<StyleDefinition> = self.styles().into_iter().skip(before).last();
        let pid = new?.pid;
        self.wpd_prefix_for_edit().set_style_description(pid, description);
        self.note_prefix_mutated();
        Some(pid)
    }

    /// Define a counter or change its definition, without a code in the text.
    pub fn set_counter_definition(&mut self, def: &crate::wpd::CounterPacketDef) -> u16 {
        self.snapshot_prefix_replace_if_capturing();
        let pid = self.wpd_prefix_for_edit().add_counter_packet(def);
        self.note_prefix_mutated();
        pid
    }

    /// Delete a counter with its codes and the numbers they show.
    pub fn delete_counter(&mut self, name: &str) -> bool {
        let Some((pid, _)) = self.wpd_prefix().and_then(|p| p.counter_by_name(name)) else { return false };
        let mut i = self.tokens.len();
        while i > 0 {
            i -= 1;
            let own = matches!(self.tokens.get(i), Some(Token::RawVariable(v)) if v.counter_op().is_some_and(|op| op.0 == pid));
            if own {
                let end = self.expansion_end(i).unwrap_or(i + 1);
                self.delete_range_quietly(i, end);
            }
        }
        self.snapshot_prefix_replace_if_capturing();
        self.wpd_prefix_for_edit().clear_packet(pid);
        self.note_prefix_mutated();
        true
    }

    /// What a counter shows at the cursor.
    pub fn counter_value_at_cursor(&self, name: &str, level: u8) -> String {
        let Some((pid, def)) = self.wpd_prefix().and_then(|p| p.counter_by_name(name)) else { return "1".into() };
        let mut state = crate::outline::CounterState::new();
        state.define(&def.name, def.levels, def.methods, def.initial_values);
        for t in self.tokens.iter_range(0..self.cursor) {
            if let Token::RawVariable(v) = t {
                if let Some((_, op)) = v.counter_op().filter(|op| op.0 == pid) {
                    state.apply(&def, &op);
                }
            }
        }
        state.format_snapshot(&def.name, level).unwrap_or_else(|| "1".into())
    }

    /// The styles that a list of this name that a list can show.
    pub fn listed_styles(&self) -> Vec<StyleDefinition> {
        let shown = |p: &&crate::wpd::PrefixPacket| p.packet_type == PACKET_STYLE_DATA;
        let styles = self.wpd_prefix().into_iter().flat_map(|p| &p.packets).filter(shown).filter_map(|p| p.parse_style_data());
        let mut out: Vec<StyleDefinition> = styles.filter(|s| s.system_id.is_none() && !s.name.is_empty()).collect();
        out.sort_by_key(|s| s.name.to_lowercase());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::Attribute;

    fn styled() -> (Document, u16) {
        let mut doc = Document::new();
        doc.insert_str("one\ntwo\nthree");
        let pid = doc.create_style("Mine", StyleKind::Paragraph, &[Token::AttrOn(Attribute::Bold)], &[]);
        let at = doc.cursor();
        assert!(doc.apply_style_to_range(pid, at, at));
        (doc, pid)
    }

    #[test]
    fn a_deleted_style_leaves_its_codes_or_takes_them_along() {
        for leave in [false, true] {
            let (mut doc, pid) = styled();
            let text = doc.plain_text();
            assert!(doc.delete_style(pid, leave));
            assert_eq!(doc.plain_text(), text);
            assert!(!doc.styles().iter().any(|s| s.name == "Mine"));
            assert_eq!(doc.tokens().iter().any(|t| *t == Token::AttrOn(Attribute::Bold)), leave);
            let again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
            assert_eq!(again.plain_text(), text);
        }
    }

    #[test]
    fn styles_go_to_a_file_and_come_back() {
        let (mut doc, pid) = styled();
        assert!(doc.set_style_names(pid, "Yours", "Bold words"));
        let copy = doc.copy_style(pid, "Third").unwrap();
        assert_eq!(doc.style_description(copy), "Bold words");
        assert_eq!(doc.copy_style(pid, "third"), None, "the name is taken");
        let alone = Document::from_wpd_bytes(&doc.styles_alone(Some(pid)).to_wpd_bytes()).unwrap();
        assert_eq!(alone.listed_styles().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Yours"]);
        let mut new = Document::new();
        assert_eq!(new.take_styles(&alone, false), 1);
        let got = new.listed_styles().remove(0);
        assert_eq!((got.name.as_str(), got.on_part1), ("Yours", vec![Token::AttrOn(Attribute::Bold)]));
        assert_eq!(new.style_description(got.pid), "Bold words");
        assert_eq!(new.take_styles(&alone, false), 0);
        assert_eq!(new.take_styles(&alone, true), 1);
    }

    #[test]
    fn a_heading_gets_its_first_look_back() {
        let mut doc = Document::new();
        let pid = doc.ensure_builtin_heading_style(3);
        let first = doc.styles().into_iter().find(|s| s.pid == pid).unwrap();
        assert!(doc.update_style(pid, &[Token::AttrOn(Attribute::Italic)], &[]));
        assert!(doc.reset_style(pid));
        let now = doc.styles().into_iter().find(|s| s.pid == pid).unwrap();
        assert_eq!((now.on_part1, now.on_part2), (first.on_part1, first.on_part2));
    }
}
