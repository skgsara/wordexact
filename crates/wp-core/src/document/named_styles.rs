//! What the Options of WP's Style List do: copy, delete, reset, bring styles in from a file, and a document
//! that holds styles only. WP asks when it deletes a style whether the codes stay (docs/re/42-menu-gate.md).

use super::Document;
use crate::codes::Token;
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
        let own = self.styles().iter().any(|s| s.pid == pid && s.system_id.is_none());
        let Some(now) = self.style_properties(pid).filter(|_| own) else { return false };
        self.set_style_properties(pid, &crate::StyleProperties { name: name.trim().into(), description: description.into(), ..now })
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
        let mut count = 0;
        for style in other.listed_styles() {
            let known = self.styles().iter().any(|s| s.name.eq_ignore_ascii_case(&style.name));
            if (replace || !known) && self.copy_style_from(other, style.pid).is_some() {
                count += 1;
            }
        }
        count
    }

    /// An empty document with the styles of this one: all, or the one of packet `only`.
    pub fn styles_alone(&self, only: Option<u16>) -> Document {
        self.style_file(&only.map_or_else(|| self.listed_styles().iter().map(|s| s.pid).collect(), |pid| vec![pid]))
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
            assert!(doc.delete_style(pid, !leave));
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
        let copy = doc.duplicate_style(pid, "Third").unwrap();
        assert_eq!(doc.style_description(copy), "Bold words");
        assert_eq!(doc.duplicate_style(pid, "third"), None, "the name is taken");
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

    /// `<None>` over a selection does what it does for the paragraph of the cursor: nothing of the style stays.
    #[test]
    fn taking_a_style_away_leaves_nothing_of_it() {
        let mut doc = Document::new();
        doc.insert_str("one\ntwo\nthree");
        let text = |d: &Document| d.tokens().iter_range(d.min_cursor()..d.tokens().len()).cloned().collect::<Vec<_>>();
        let before = text(&doc);
        let mut with = Document::new();
        with.insert_font_size(1200);
        with.toggle_attribute(Attribute::Bold);
        let codes: Vec<Token> = with.tokens().iter().filter(|t| !matches!(t, Token::AttrOff(_))).cloned().collect();
        let pid = doc.create_style("Big", StyleKind::Paragraph, &codes, &[]);
        for at in [doc.tokens().len(), 0] {
            doc.apply_style_to_range(pid, at, at);
        }
        let mut one = doc.clone();
        doc.remove_paragraph_styles(0, doc.tokens().len());
        assert_eq!(text(&doc), before);
        for at in [one.min_cursor(), one.tokens().len()] {
            one.set_cursor(at);
            one.clear_paragraph_style();
        }
        assert_eq!(text(&one), before);
    }
}
