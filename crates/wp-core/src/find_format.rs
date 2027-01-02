//! Find and Replace with fonts, sizes and attributes, as the Match and Replace menus of WP 8.1's dialog and the
//! macro commands `MatchWith...` and `ReplaceWith...` set them. What each setting does was read from macros
//! played in the live program (docs/re/10-macros-and-preferences.md).

use crate::codes::{Attribute, Token};
use crate::document::{Document, FindOptions};
use crate::layout::CaretFormat;

/// What the found text must have, or what the new text gets.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextFormat {
    pub attributes: Vec<Attribute>,
    pub font: Option<String>,
    /// In fiftieths of a point.
    pub size: Option<u32>,
}

impl TextFormat {
    pub fn is_empty(&self) -> bool {
        self.attributes.is_empty() && self.font.is_none() && self.size.is_none()
    }

    /// Whether the text at `at` has all of it.
    fn is_at(&self, doc: &Document, at: usize) -> bool {
        let here = CaretFormat::at(doc, at);
        self.attributes.iter().all(|a| here.has(*a))
            && self.font.as_ref().is_none_or(|f| here.family().eq_ignore_ascii_case(f) || doc.face_at(at).eq_ignore_ascii_case(f))
            // A size in inches is not exact.
            && self.size.is_none_or(|s| here.size_50pt().abs_diff(s) <= 5)
    }

    fn holds(&self, doc: &Document, (lo, hi): (usize, usize)) -> bool {
        let tokens = doc.tokens();
        let mut look = true;
        (lo..hi).all(|i| {
            let plain = tokens.get(i).is_none_or(|t| t.to_plain_text().is_some());
            // The format changes only behind codes.
            let same = !look || !plain || self.is_at(doc, i);
            look = !plain;
            same
        })
    }
}

/// How `ReplaceAll`, `ReplaceForward` and `ReplaceBackward` go through the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceFrom {
    Start,
    CursorOn,
    CursorBack,
}

impl Document {
    /// The font at `at` by the name the document has for it; the text may be drawn in another that is installed.
    pub(crate) fn face_at(&self, at: usize) -> String {
        let drawn = CaretFormat::at(self, at).family();
        let prefix = self.wpd_prefix();
        let mut codes = self.tokens().iter_range(self.min_cursor()..at.min(self.tokens().len())).rev();
        let named = codes.find_map(|t| match &*t {
            Token::RawVariable(v) => {
                let packet = prefix?.packet_by_id(v.font_face_pid()?)?;
                packet.desired_font_name().filter(|_| packet.layout_face().is_some_and(|f| f == drawn))
            }
            _ => None,
        });
        named.unwrap_or_else(|| drawn.to_string())
    }

    /// The next place with the text `wanted` that has the format `like`.
    pub fn find_formatted(&self, wanted: &str, like: &TextFormat, from: usize, opts: FindOptions) -> Option<(usize, usize)> {
        let (mut at, mut around) = (from, opts.wrap);
        loop {
            let Some(found) = self.find_source_codes(wanted, at, FindOptions { wrap: false, ..opts }) else {
                if !std::mem::take(&mut around) {
                    return None;
                }
                at = if opts.backward { self.tokens().len() } else { self.min_cursor() };
                continue;
            };
            if like.is_empty() || like.holds(self, found) {
                return Some(found);
            }
            at = if opts.backward { found.0 } else { found.0 + 1 };
        }
    }

    /// Put `text` in place of `[start, end)` with the format `new`. Attributes that were asked for in `like` end
    /// in front of it, as WP does it.
    pub fn replace_formatted(&mut self, start: usize, end: usize, text: &str, like: &TextFormat, new: &TextFormat) -> (usize, usize) {
        if new.is_empty() {
            return self.replace_range_with_text(start, end, text);
        }
        let before = CaretFormat::at(self, start);
        let old = (before.size_50pt(), self.face_at(start));
        let dropped: Vec<Attribute> = like.attributes.iter().copied().filter(|a| before.has(*a) && !new.attributes.contains(a)).collect();
        self.delete_range(start, end);
        let from = self.cursor();
        // Those that end right here anyway are not switched on again behind the new text.
        let ends_here = |a: &Attribute| matches!(self.tokens().get(from).as_deref(), Some(Token::AttrOff(t)) if t == a);
        let go_on: Vec<Attribute> = dropped.iter().copied().filter(|a| !ends_here(a)).collect();
        let set_font = |doc: &mut Document, face: Option<&str>, size: Option<u32>| {
            if let Some(face) = face {
                doc.insert_font_face(face, None);
            }
            if let Some(size) = size {
                doc.insert_font_size(size);
            }
        };
        set_font(self, new.font.as_deref().filter(|f| !f.eq_ignore_ascii_case(&old.1)), new.size.filter(|s| *s != old.0));
        let added: Vec<Attribute> = new.attributes.iter().copied().filter(|a| !before.has(*a)).collect();
        dropped.iter().chain(&added).for_each(|a| self.toggle_attribute(*a));
        self.insert_str(text);
        added.iter().rev().for_each(|a| self.toggle_attribute(*a));
        let end = self.cursor();
        for a in &go_on {
            // Switched off inside its text an attribute goes on behind the cursor. What has no text there goes.
            let is = |at: usize, on: bool| match self.tokens().get(at).as_deref() {
                Some(Token::AttrOn(t)) => on && t == a,
                Some(Token::AttrOff(t)) => !on && t == a,
                _ => false,
            };
            if is(end, true) && is(end + 1, false) {
                self.remove_code(end + 1);
                self.remove_code(end);
            } else if !is(end, true) {
                self.toggle_attribute(*a);
            }
            self.set_cursor(end);
        }
        set_font(self, new.font.as_deref().filter(|f| !f.eq_ignore_ascii_case(&old.1)).map(|_| old.1.as_str()), new.size.filter(|s| *s != old.0).map(|_| old.0));
        self.forget_typed();
        (from, self.cursor())
    }

    /// Replace every match, `limit` at most. The cursor stands behind the last text that was put in. Returns
    /// how many were replaced.
    pub fn replace_matches(
        &mut self,
        (wanted, text): (&str, &str),
        (like, new): (&TextFormat, &TextFormat),
        from: ReplaceFrom,
        opts: FindOptions,
        limit: Option<usize>,
    ) -> usize {
        let backward = from == ReplaceFrom::CursorBack;
        let opts = FindOptions { backward, wrap: false, ..opts };
        let mut at = if from == ReplaceFrom::Start { self.min_cursor() } else { self.cursor() };
        let (mut count, mut last) = (0, None);
        while limit.is_none_or(|l| count < l) {
            let Some((lo, hi)) = self.find_formatted(wanted, like, at, opts) else { break };
            let before = self.tokens().len();
            let (start, end) = self.replace_formatted(lo, hi, text, like, new);
            count += 1;
            last = Some(end);
            // Never the same text again, even if nothing could be deleted.
            let kept_all = self.tokens().len() == before + (end - start);
            at = match (backward, kept_all) {
                (true, _) => lo,
                (false, true) => hi + (end - start),
                (false, false) => end,
            };
        }
        if let Some(last) = last {
            self.set_cursor(last);
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Document {
        let mut doc = Document::new();
        doc.insert_str("ab ");
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str("ab");
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str(" ab");
        doc
    }

    #[test]
    fn only_text_with_the_format_is_found_and_replaced() {
        let bold = TextFormat { attributes: vec![Attribute::Bold], ..Default::default() };
        let mut doc = sample();
        let start = doc.min_cursor();
        let found = doc.find_formatted("ab", &bold, start, FindOptions::default()).unwrap();
        assert_eq!(doc.plain_text_range(start, found.0), "ab ");
        let italic = TextFormat { attributes: vec![Attribute::Italic], ..Default::default() };
        assert_eq!(doc.replace_matches(("ab", "Q"), (&bold, &italic), ReplaceFrom::Start, FindOptions::default(), None), 1);
        assert_eq!(doc.plain_text(), "ab Q ab");
        let at = doc.tokens().iter().position(|t| matches!(t, Token::Char('Q'))).unwrap();
        let here = CaretFormat::at(&doc, at);
        assert!(here.has(Attribute::Italic) && !here.has(Attribute::Bold));
    }

    #[test]
    fn replacing_goes_from_the_cursor_or_through_all() {
        let plain = TextFormat::default();
        let run = |from, limit| {
            let mut doc = sample();
            let middle = doc.min_cursor() + 3;
            doc.set_cursor(middle);
            let n = doc.replace_matches(("ab", "Q"), (&plain, &plain), from, FindOptions::default(), limit);
            (n, doc.plain_text())
        };
        assert_eq!(run(ReplaceFrom::Start, None), (3, "Q Q Q".into()));
        assert_eq!(run(ReplaceFrom::Start, Some(1)), (1, "Q ab ab".into()));
        assert_eq!(run(ReplaceFrom::CursorOn, None), (2, "ab Q Q".into()));
        assert_eq!(run(ReplaceFrom::CursorBack, None), (1, "Q ab ab".into()));
    }
}
