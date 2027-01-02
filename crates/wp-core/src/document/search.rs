//! Searching for codes together with text: the Codes of WP's Find and Replace. A code is written by its name
//! in Reveal Codes, in brackets: `[Bold On]word[Bold Off]`, `[HRt]`. What a code says behind a colon does
//! not count.

use super::{Document, FindOptions};
use crate::codes::Token;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Char(char),
    Code(String),
}

enum Item {
    Char(char),
    /// A number that is shown: it stands between two texts.
    Shown,
    Code(String),
}

/// What can be searched for besides the names of codes that the document has.
const COMMON: [&str; 12] =
    ["Bold On", "Bold Off", "Italic On", "Italic Off", "Und On", "Und Off", "HRt", "HPg", "Left Tab", "Font", "Font Size", "Ln Spacing"];

impl Document {
    fn code_name(&self, tok: &Token) -> Option<String> {
        match tok {
            Token::AttrOn(a) => return Some(format!("{} On", a.reveal_name())),
            Token::AttrOff(a) => return Some(format!("{} Off", a.reveal_name())),
            t if t.is_unseen_mark() => return None,
            _ => {}
        }
        let text = self.reveal_label_for_token(tok).unwrap_or_else(|| tok.to_string());
        let inner = text.strip_prefix('[')?;
        let name = inner.split([':', ']', '[']).next()?.trim();
        (!name.is_empty()).then(|| name.to_string())
    }

    /// The names of the codes in the text, each once, and the usual ones.
    pub fn code_names(&self) -> Vec<String> {
        let mut names: std::collections::BTreeSet<String> = COMMON.iter().map(|n| n.to_string()).collect();
        names.extend(self.tokens.iter().filter_map(|t| self.code_name(t)));
        names.into_iter().collect()
    }

    /// The parts of a search text with codes in it; `None` if it has none.
    fn search_parts(&self, text: &str) -> Option<Vec<Part>> {
        if !text.contains('[') {
            return None;
        }
        let names = self.code_names();
        let (mut out, mut rest, mut codes) = (Vec::new(), text, false);
        while let Some(c) = rest.chars().next() {
            let code = rest.strip_prefix('[').and_then(|r| r.split_once(']'));
            match code.and_then(|(n, after)| Some((names.iter().find(|x| x.eq_ignore_ascii_case(n.trim()))?, after))) {
                Some((name, after)) => {
                    out.push(Part::Code(name.clone()));
                    (rest, codes) = (after, true);
                }
                None => {
                    out.push(Part::Char(c));
                    rest = &rest[c.len_utf8()..];
                }
            }
        }
        codes.then_some(out)
    }

    /// What is seen from `range.start` on, up to the first thing behind `range.end`.
    fn items(&self, range: Range<usize>) -> Vec<(Range<usize>, Item)> {
        let (len, mut idx, mut out) = (self.tokens.len(), range.start.max(self.min_cursor()), Vec::new());
        while idx < len.min(range.end) {
            let at = idx;
            if Self::undo_mark(&self.tokens[at]) == Some(0) {
                idx = self.undo_text_end(at).unwrap_or(len);
                continue;
            }
            let end = self.expansion_end(at);
            idx = end.unwrap_or(at + 1);
            let name = self.code_name(&self.tokens[at]);
            if let Some(c) = self.tokens[at].to_plain_text().filter(|_| end.is_none()) {
                // A Hard Return is a letter and a code.
                out.push((at..idx, if c == '\n' { Item::Code(name.unwrap_or_else(|| "HRt".into())) } else { Item::Char(c) }));
                continue;
            }
            if let Some(name) = name {
                out.push((at..idx, Item::Code(name)));
            }
            if end.is_some_and(|e| self.tokens.iter_range(at..e).any(|t| t.to_plain_text().is_some())) {
                out.push((at..idx, Item::Shown));
            }
        }
        out
    }

    /// [`Self::find_text`] for a text that can have codes in brackets, within `limits`.
    pub fn find_with_codes(&self, text: &str, start: usize, opts: FindOptions, limits: Option<Range<usize>>) -> Option<(usize, usize)> {
        let limits = limits.unwrap_or(0..self.tokens.len());
        let inside = |span: &(usize, usize)| span.0 >= limits.start && span.1 <= limits.end;
        let Some(parts) = self.search_parts(text) else {
            let found = self.find_text(text, start, opts);
            if found.as_ref().is_none_or(inside) {
                return found;
            }
            // Around the end of the limits, as around the end of the document.
            let from = if opts.backward { limits.end } else { limits.start };
            return self.find_text(text, from, FindOptions { wrap: false, ..opts }).filter(|f| inside(f) && opts.wrap);
        };
        self.find_parts(&parts, start, opts, &limits)
    }

    fn find_parts(&self, parts: &[Part], start: usize, opts: FindOptions, limits: &Range<usize>) -> Option<(usize, usize)> {
        self.find_parts_in(&self.items(0..self.tokens.len()), parts, start, opts, limits)
    }

    /// The first match at or behind `start`. Reads only as far as it has to.
    fn next_match(&self, parts: &[Part], start: usize, opts: FindOptions, limits: &Range<usize>) -> Option<(usize, usize)> {
        // For whole words the letter in front counts.
        let mut from = start.max(self.min_cursor());
        while from > self.min_cursor() && self.tokens[from - 1].is_unseen_mark() {
            from -= 1;
        }
        if from > self.min_cursor() && matches!(self.tokens[from - 1], Token::Char(_)) {
            from -= 1;
        }
        let mut size = 256;
        loop {
            let end = from.saturating_add(size).min(limits.end);
            let items = self.items(from..end);
            let found = self.find_parts_in(&items, parts, start, FindOptions { wrap: false, backward: false, ..opts }, limits);
            // At the edge of what was read the next letter is not known.
            let sure = |f: &(usize, usize)| items.last().is_some_and(|l| l.0.start >= f.1);
            if end >= limits.end {
                let all = self.items(from..self.tokens.len().min(limits.end.saturating_add(64)));
                return self.find_parts_in(&all, parts, start, FindOptions { wrap: false, backward: false, ..opts }, limits);
            }
            if found.as_ref().is_some_and(sure) {
                return found;
            }
            size = size.saturating_mul(4);
        }
    }

    fn find_parts_in(
        &self,
        items: &[(Range<usize>, Item)],
        parts: &[Part],
        start: usize,
        opts: FindOptions,
        limits: &Range<usize>,
    ) -> Option<(usize, usize)> {
        let inside = |span: &(usize, usize)| span.0 >= limits.start && span.1 <= limits.end;
        let fold = |c: char| if opts.case_sensitive { c } else { c.to_lowercase().next().unwrap_or(c) };
        let is_word = |i: Option<usize>| i.and_then(|i| items.get(i)).is_some_and(|i| matches!(i.1, Item::Char(c) if c.is_alphanumeric() || c == '_'));
        let at = |first: usize| -> Option<(usize, usize)> {
            let mut i = first;
            let mut last = first;
            for (n, part) in parts.iter().enumerate() {
                loop {
                    let item = items.get(i)?;
                    let same = match (part, &item.1) {
                        (Part::Char(a), Item::Char(b)) => fold(*a) == fold(*b),
                        (Part::Code(a), Item::Code(b)) => a == b,
                        _ => false,
                    };
                    if same {
                        break;
                    }
                    // Other codes may stand between; the first part is where the search is.
                    if n == 0 || !matches!(item.1, Item::Code(_)) {
                        return None;
                    }
                    i += 1;
                }
                last = i;
                i += 1;
            }
            if opts.whole_word {
                let (front, end) = (matches!(parts[0], Part::Char(_)), matches!(parts[parts.len() - 1], Part::Char(_)));
                if front && is_word(first.checked_sub(1)) || end && is_word(Some(last + 1)) {
                    return None;
                }
            }
            Some((items[first].0.start, items[last].0.end)).filter(inside)
        };
        let split = items.partition_point(|i| i.0.start < start);
        let all = items.len();
        if opts.backward {
            let front = (0..split).rev().find_map(&at);
            front.or_else(|| (split..all).rev().filter(|_| opts.wrap).find_map(&at))
        } else {
            let behind = (split..all).find_map(&at);
            behind.or_else(|| (0..split).filter(|_| opts.wrap).find_map(&at))
        }
    }

    /// Replace what [`Self::find_with_codes`] finds within `limits`, at most `most` times.
    pub fn replace_with_codes(&mut self, text: &str, new: &str, opts: FindOptions, limits: Option<Range<usize>>, most: usize) -> usize {
        let opts = FindOptions { backward: false, wrap: false, ..opts };
        let (mut at, behind) = limits.map_or((self.min_cursor(), 0), |l| (l.start, self.tokens.len().saturating_sub(l.end)));
        let mut count = 0;
        let parts = self.search_parts(text);
        while count < most {
            let end = self.tokens.len().saturating_sub(behind);
            let limits = at.min(end)..end;
            let found = match &parts {
                Some(parts) => self.next_match(parts, at, opts, &limits),
                None => self.find_with_codes(text, at, opts, Some(limits)),
            };
            let Some((lo, hi)) = found else { break };
            let before = self.tokens.len();
            let (start, new_end) = self.replace_range_with_text(lo, hi, new);
            count += 1;
            // Never search the same text again, even if nothing could be deleted.
            let kept = self.tokens.len() == before + (new_end - start);
            at = if kept { hi + (new_end - start) } else { new_end };
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::Attribute;

    #[test]
    fn codes_are_found_between_letters() {
        let mut doc = Document::new();
        doc.insert_str("one two\n");
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str("two");
        doc.toggle_attribute(Attribute::Bold);
        doc.insert_str(" three\nfour");
        let opts = FindOptions { wrap: true, ..FindOptions::default() };
        let text = |f: Option<(usize, usize)>, d: &Document| f.map(|(a, b)| d.plain_text_range(a, b));
        let bold = doc.find_with_codes("[Bold On]TWO", 0, opts, None);
        assert_eq!(text(bold, &doc).as_deref(), Some("two"));
        assert!(bold.unwrap().0 > doc.find_text("two", 0, opts).unwrap().0);
        assert_eq!(doc.find_with_codes("[Bold On]one", 0, opts, None), None);
        assert_eq!(text(doc.find_with_codes("three[HRt]f", 0, opts, None), &doc).as_deref(), Some("three\nf"));
        // Not a code: brackets are letters.
        assert_eq!(doc.find_with_codes("[x]", 0, opts, None), None);
        let all = doc.find_text("two", 0, opts).unwrap();
        assert_eq!(doc.find_with_codes("two", all.1, opts, Some(all.0..all.1)), Some(all), "around inside the limits");
        assert_eq!(doc.clone().replace_with_codes("two", "2", opts, None, 1), 1);
        assert_eq!(doc.replace_with_codes("o", "0", opts, None, 99), 4);
        assert!(doc.plain_text().starts_with("0ne tw0\ntw0"), "{}", doc.plain_text());
    }
}
