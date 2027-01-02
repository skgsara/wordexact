//! What Tools > QuickCorrect does while text is typed: SmartQuotes, spaces, capitals, QuickSymbols,
//! QuickOrdinals, QuickLines and QuickBullets. Rules and codes were read from files that WP 8.1 wrote
//! after the same keys (docs/re/39-editing-selections.md, section 10).

use crate::codes::{Attribute, CounterCode, HyperlinkDef, PageNumberMethod, RawVariableFunction, Token};
use crate::document::Document;
use crate::native_graphics::{LineSpec, LineStyle};
use crate::proofing::{is_sentence_start, QuickCorrectEngine, SentenceSpaces};
use crate::wp_charsets::wp_extended_char_to_unicode;
use crate::wpd::{CounterPacketDef, StyleKind};

/// Marks that Tab turns into a bullet, with the character of WP's sets that 8.1 writes: set and number.
const BULLETS: [(char, u8, u8); 6] =
    [('*', 6, 0x22), ('o', 4, 0x00), ('-', 4, 0x32), ('>', 6, 0x1B), ('+', 5, 0x48), ('^', 6, 0x60)];

fn char_at(doc: &Document, at: Option<usize>) -> Option<char> {
    match doc.tokens().get(at?)?.typed().as_ref() {
        Token::Char(c) => Some(*c),
        Token::HardSpace => Some('\u{A0}'),
        // The hyphen of WP's keyboard.
        Token::RawSingleByte(0x84) => Some('-'),
        _ => None,
    }
}

/// How many tokens at the start of a paragraph are the rest of the end codes of the style before it and
/// other codes that show nothing.
fn codes_in_front(doc: &Document, paragraph: &std::ops::Range<usize>) -> usize {
    let is_code = |t: &Token| match t {
        Token::RawVariable(v) => v.group != 0xE0 && v.style_marker().is_none_or(|m| m.1.is_none()),
        t => t.is_unseen_mark(),
    };
    doc.tokens().iter_range(paragraph.clone()).take_while(|t| is_code(t)).count()
}

/// Write `with` in place of the tokens `[lo, hi)` and leave the cursor where it was in the text.
fn replace(doc: &mut Document, lo: usize, hi: usize, with: &str) {
    let behind = doc.cursor().saturating_sub(hi);
    doc.replace_range_with_text(lo, hi, with);
    doc.set_cursor(lo + with.chars().count() + behind);
}

impl QuickCorrectEngine {
    /// The letter `typed` was written in front of the cursor.
    pub fn after_typing(&self, doc: &mut Document, typed: char) {
        let at = doc.cursor().wrapping_sub(1);
        if char_at(doc, Some(at)) != Some(typed) {
            return;
        }
        if typed == '"' || typed == '\'' {
            if self.options.quick_symbols {
                self.make_dash(doc, at, false);
            }
            return self.smart_quote(doc, doc.cursor() - 1, typed);
        }
        if typed == ' ' {
            self.drop_second_space(doc, at);
        }
        let mut at = doc.cursor() - 1;
        if self.options.quick_symbols && typed != '-' {
            self.make_dash(doc, at, typed == ' ');
            at = doc.cursor() - 1;
        }
        let capital = self.options.capitalize_sentence && typed.is_lowercase();
        if typed.is_alphanumeric() && (capital || self.options.sentence_spaces == SentenceSpaces::Two) {
            let first = is_sentence_start(doc, doc.min_cursor(), at, self.exceptions());
            if first && capital && typed.to_uppercase().count() == 1 {
                replace(doc, at, at + 1, &typed.to_uppercase().to_string());
            }
            let one_space = char_at(doc, at.checked_sub(1)) == Some(' ')
                && matches!(char_at(doc, at.checked_sub(2)), Some('.' | '!' | '?'));
            if first && one_space && self.options.sentence_spaces == SentenceSpaces::Two {
                replace(doc, at, at, " ");
            }
        }
        if matches!(typed, ' ' | '-') {
            self.raise_ordinal(doc, doc.cursor() - 1);
        }
        self.apply_on_boundary(doc, typed);
        if typed == ' ' {
            self.make_link(doc, doc.cursor() - 1);
        }
    }

    /// The Return key is about to end the paragraph at the cursor.
    pub fn before_return(&self, doc: &mut Document) {
        let at = doc.cursor();
        if self.options.quick_symbols {
            self.make_dash(doc, at, true);
        }
        self.raise_ordinal(doc, doc.cursor());
        self.apply_to_word_before(doc);
        self.make_link(doc, doc.cursor());
        if !self.options.quick_lines {
            return;
        }
        let mut range = doc.paragraph_around(doc.cursor());
        range.start += codes_in_front(doc, &range);
        let text: Vec<Option<char>> = range.clone().map(|i| char_at(doc, Some(i))).collect();
        let style = match text.first() {
            Some(Some('-')) => 0,
            Some(Some('=')) => 1,
            _ => return,
        };
        if text.len() < 4 || doc.cursor() != range.end || text.iter().any(|c| *c != text[0]) {
            return;
        }
        doc.delete_range(range.start, range.end);
        let mut line = LineSpec::horizontal();
        if style == 1 {
            line.style = LineStyle::system(-1);
            line.thickness = 48;
        }
        doc.insert_graphics_line(&line);
    }

    /// The Tab key was pressed: make the mark in front of the cursor a bullet or the number of a list.
    /// Returns `false` where it stays a tab.
    pub fn before_tab(&self, doc: &mut Document) -> bool {
        let (range, cursor) = (doc.paragraph_around(doc.cursor()), doc.cursor());
        if !self.options.quick_bullets || cursor - range.start > 32 {
            return false;
        }
        let codes = codes_in_front(doc, &range);
        let lead = codes + (range.start + codes..cursor)
            .take_while(|&i| matches!(doc.tokens()[i].typed().as_ref(), Token::Tab | Token::Char(' ')))
            .count();
        let start = range.start + lead;
        let Some(mark) = (start..cursor).map(|i| char_at(doc, Some(i))).collect::<Option<String>>() else {
            return false;
        };
        let bullet = BULLETS.iter().find(|(c, ..)| mark.chars().eq([*c]));
        let bullet = bullet.map(|&(_, set, n)| List::Bullet(set, n));
        let Some(list) = bullet.or_else(|| List::number(&mark)) else { return false };
        doc.delete_range(start, cursor);
        doc.set_cursor(start);
        doc.start_list(list);
        true
    }

    fn smart_quote(&self, doc: &mut Document, at: usize, typed: char) {
        let o = &self.options;
        let on = if typed == '"' { o.smart_quotes } else { o.smart_single_quotes };
        let before = char_at(doc, at.checked_sub(1).filter(|&i| i >= doc.min_cursor()));
        if !on || (o.straight_after_numbers && before.is_some_and(|c| c.is_ascii_digit())) {
            return;
        }
        let opens = before.is_none_or(|c| {
            c.is_whitespace() || matches!(c, '(' | '[' | '{' | '-' | '\u{2013}' | '\u{2014}' | '\u{201C}' | '\u{2018}')
        });
        let [open, close] = if typed == '"' { o.double_marks } else { o.single_marks };
        replace(doc, at, at + 1, &if opens { open } else { close }.to_string());
    }

    /// Two spaces become one between words, and behind a sentence if that is asked for.
    fn drop_second_space(&self, doc: &mut Document, at: usize) {
        if at < 2 || char_at(doc, Some(at - 1)) != Some(' ') {
            return;
        }
        let wanted = match char_at(doc, Some(at - 2)) {
            Some('.' | '!' | '?') => self.options.sentence_spaces == SentenceSpaces::One,
            Some(c) => c != ' ' && self.options.double_space_to_single,
            None => false,
        };
        if wanted {
            doc.delete_range(at - 1, at);
            doc.set_cursor(at);
        }
    }

    /// Two hyphens in front of `at` become an en dash and three an em dash, but not those at the end of a word
    /// with a space behind them. More are left for a line.
    fn make_dash(&self, doc: &mut Document, at: usize, space_behind: bool) {
        let min = doc.min_cursor();
        let count = (min..at).rev().take_while(|&i| char_at(doc, Some(i)) == Some('-')).count();
        if !matches!(count, 2 | 3) {
            return;
        }
        let lo = at - count;
        let space_before = lo == min || char_at(doc, Some(lo - 1)).is_none_or(char::is_whitespace);
        if space_before || !space_behind {
            replace(doc, lo, at, if count == 2 { "\u{2013}" } else { "\u{2014}" });
        }
    }

    /// Raise the letters of `1st`, `2nd` and so on that end at `at`, with a mark behind them or not.
    fn raise_ordinal(&self, doc: &mut Document, at: usize) {
        if !self.options.quick_ordinals {
            return;
        }
        let marks = (0..at).rev().take_while(|&i| matches!(char_at(doc, Some(i)), Some('.' | ',' | ';' | ':' | ')' | '!' | '?' | '"' | '”' | '’')));
        let end = at - marks.count();
        let min = doc.min_cursor();
        let start = (min..end).rev().take_while(|&i| char_at(doc, Some(i)).is_some_and(char::is_alphanumeric)).last();
        let Some(start) = start.filter(|&s| end - s >= 3) else { return };
        let text = |lo: usize, hi: usize| (lo..hi).filter_map(|i| char_at(doc, Some(i))).collect::<String>();
        let (number, suffix) = (text(start, end - 2), text(end - 2, end));
        let Ok(number) = number.parse::<u32>() else { return };
        let right = match (number % 10, number % 100) {
            (_, 11..=13) => "th",
            (1, _) => "st",
            (2, _) => "nd",
            (3, _) => "rd",
            _ => "th",
        };
        if suffix.eq_ignore_ascii_case(right) {
            let (behind, len) = (doc.cursor() - end, doc.tokens().len());
            doc.apply_attribute_to_range(Attribute::Superscript, end - 2, end);
            doc.set_cursor(end + (doc.tokens().len() - len) + behind);
        }
    }
}

impl QuickCorrectEngine {
    /// QuickLinks: make the address of a page or a mailbox that ends at `at` a hypertext link. Marks behind
    /// it stay outside, which WP 8.1 takes into the address.
    fn make_link(&self, doc: &mut Document, at: usize) {
        if !self.options.quick_links {
            return;
        }
        let min = doc.min_cursor();
        let is_word = |i: &usize| char_at(doc, Some(*i)).is_some_and(|c| !c.is_whitespace());
        let Some(start) = (min..at).rev().take_while(is_word).last() else { return };
        let word: String = (start..at).filter_map(|i| char_at(doc, Some(i))).collect();
        if let Some(name) = word.strip_prefix('@') {
            return self.make_named_link(doc, start, name);
        }
        // Behind a bracket or a quotation mark live WP 8.1 makes no link.
        let text = word.as_str();
        let text = text.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '>', '"', '”']);
        let lower = text.to_lowercase();
        let is_page = ["http://", "https://", "ftp://", "mailto:", "www."]
            .iter()
            .any(|s| lower.strip_prefix(s).is_some_and(|rest| rest.len() > 2));
        let is_mailbox = text.split_once('@').is_some_and(|(name, host)| {
            !name.is_empty() && !host.contains('@') && host.split('.').count() > 1 && host.split('.').all(|p| !p.is_empty())
        });
        if !is_page && !is_mailbox {
            return;
        }
        let target = if is_page { text.to_string() } else { format!("mailto:{text}") };
        let (lo, hi) = (start, start + text.chars().count());
        let (behind, len) = (doc.cursor() - hi, doc.tokens().len());
        doc.snapshot_prefix_replace_if_capturing();
        doc.apply_hyperlink_to_range(&HyperlinkDef { target, bookmark: String::new() }, lo, hi);
        doc.note_prefix_mutated();
        doc.set_cursor(hi + (doc.tokens().len() - len) + behind);
    }

    /// `@name`: a word of the QuickLinks list becomes a link without its `@`.
    fn make_named_link(&self, doc: &mut Document, start: usize, name: &str) {
        let Some(target) = self.links().get(&name.to_lowercase()).cloned() else { return };
        doc.snapshot_prefix_replace_if_capturing();
        let behind = doc.tokens().len() - doc.cursor();
        doc.delete_range(start, start + 1);
        doc.apply_hyperlink_to_range(&HyperlinkDef { target, bookmark: String::new() }, start, start + name.chars().count());
        doc.note_prefix_mutated();
        doc.set_cursor(doc.tokens().len() - behind);
    }

    /// Correct the word that Return or Tab ends, as a space behind it does.
    pub fn apply_to_word_before(&self, doc: &mut Document) {
        let at = doc.cursor();
        if char_at(doc, at.checked_sub(1)).is_some_and(|c| !c.is_whitespace()) {
            doc.insert_char(' ');
            self.apply_on_boundary(doc, ' ');
            let at = doc.cursor();
            doc.delete_range(at - 1, at);
            doc.set_cursor(at - 1);
        }
    }
}

/// The list that a mark at the start of a paragraph begins.
enum List {
    /// The bullet as a set of WP's characters and its number there.
    Bullet(u8, u8),
    Number { value: u16, method: PageNumberMethod, mark: char },
}

impl List {
    /// `1.`, `a)`, `i.` and their kind. WP 8.1 writes capital letters as small ones.
    fn number(text: &str) -> Option<Self> {
        let mark = text.chars().last().filter(|c| matches!(c, '.' | ')'))?;
        let text = &text[..text.len() - 1];
        let (value, method) = match text.to_ascii_lowercase().as_bytes() {
            [b'i'] => (1, PageNumberMethod::LowerRoman),
            [b'v'] => (5, PageNumberMethod::LowerRoman),
            [b'x'] => (10, PageNumberMethod::LowerRoman),
            [c @ b'a'..=b'z'] => (u16::from(c - b'a') + 1, PageNumberMethod::LowerAlpha),
            _ if text.bytes().all(|c| c.is_ascii_digit()) => (text.parse().ok().filter(|&n| n > 0)?, PageNumberMethod::Arabic),
            _ => return None,
        };
        Some(List::Number { value, method, mark })
    }
}

impl Document {
    /// Give the paragraph at the cursor WP 8.1's style for `list` and go behind its start codes.
    fn start_list(&mut self, list: List) {
        self.snapshot_prefix_replace_if_capturing();
        let indent = Token::RawVariable(RawVariableFunction::hard_left_indent());
        let (name, on, off, counter) = match list {
            List::Bullet(set, char_num) => {
                let shown = wp_extended_char_to_unicode(set, char_num).unwrap_or('*');
                (format!("Quick {shown}"), vec![Token::ExtendedChar { set, char_num }, indent], Vec::new(), None)
            }
            List::Number { value, method, mark } => {
                let (names, first, end) = match method {
                    PageNumberMethod::Arabic => ("1, 2, 3,", '1', ""),
                    PageNumberMethod::LowerAlpha => ("a, b, c,", 'a', " "),
                    _ => ("i., ii., iii.,", 'i', " "),
                };
                let prefix = self.ensure_wpd_prefix_mut();
                let pid = prefix.counter_by_name(names).map(|c| c.0).unwrap_or_else(|| {
                    prefix.add_counter_packet(&CounterPacketDef {
                        name: names.to_string(),
                        levels: 1,
                        methods: [method; 5],
                        initial_values: [1; 5],
                    })
                });
                let mut on = RawVariableFunction::counter_display_tokens(pid, 1, "");
                on.extend([Token::Char(mark), indent]);
                let next = Token::RawVariable(RawVariableFunction::counter_code(pid, &CounterCode::Increase(1)));
                (format!("Quick {first}{mark}{end}"), on, vec![next], Some((pid, names, value)))
            }
        };
        let prefix = self.ensure_wpd_prefix_mut();
        let known = prefix
            .packets
            .iter()
            .filter_map(|p| p.parse_style_data())
            .find(|d| d.name == name && d.kind == StyleKind::Paragraph)
            .map(|d| d.pid);
        let style = known
            .unwrap_or_else(|| prefix.add_list_style(&name, &on, &off));
        self.note_prefix_mutated();
        if let Some((pid, names, value)) = counter {
            if self.count_at_cursor(pid, names) != u32::from(value) {
                let set = CounterCode::set(5, &[u32::from(value), 1, 1, 1, 1]);
                self.insert_token(Token::RawVariable(RawVariableFunction::counter_code(pid, &set)));
            }
        }
        let at = self.cursor();
        self.apply_style_to_range(style, at, at);
        self.enter_paragraph_style();
    }

    /// The value of the first level of a counter at the cursor.
    fn count_at_cursor(&self, pid: u16, name: &str) -> u32 {
        let Some(def) = self.wpd_prefix().and_then(|p| p.counter_by_pid(pid)) else { return 1 };
        let mut state = crate::outline::CounterState::new();
        state.define(&def.name, def.levels, def.methods, def.initial_values);
        for tok in self.tokens().iter().take(self.cursor()) {
            if let Token::RawVariable(rv) = tok {
                if let Some((_, op)) = rv.counter_op().filter(|(p, _)| *p == pid) {
                    state.apply(&def, &op);
                }
            }
        }
        state.entries.get(name).map_or(1, |c| c.values[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Type with QuickCorrect as WP 8.1 has it at first. `\t` and `\n` are the keys.
    fn typed(keys: &str) -> Document {
        let (qc, mut doc) = (QuickCorrectEngine::new(), Document::new());
        for c in keys.chars() {
            match c {
                '\t' if qc.before_tab(&mut doc) => {}
                '\n' => {
                    qc.before_return(&mut doc);
                    doc.insert_token(Token::HardReturn);
                }
                '\t' => doc.insert_token(Token::Tab),
                _ => {
                    doc.insert_char(c);
                    qc.after_typing(&mut doc, c);
                }
            }
        }
        doc
    }

    /// The same keys gave these in live WP 8.1.
    #[test]
    fn typed_text_changes_as_in_wp() {
        for (keys, text) in [
            ("\"Hi\" said 'x' and 6' tall 5\" end. ", "“Hi” said ‘x’ and 6' tall 5\" end. "),
            ("(quote 'in \"deep\" x) [\"a\"] -\"b\" a\"b", "(Quote ‘in “deep” x) [“a”] -“b” a”b"),
            ("a--b a---b c -- d e --- f", "A–b a—b c – d e — f"),
            ("a --b c --\"d\" e--\"f\" (--g h-- i", "A –b c –“d” e–“f” (–g h-- i"),
            ("x --\n1--5, x--- y -----z", "X –\n1–5, x--- y -----z"),
            ("one. two  three.  four. Five  \nsix.\nseven\neight", "One. Two three.  Four. Five \nsix.\nSeven\neight"),
            ("one TWo THree dOG. and next? so! it a.m. is", "One Two Three dOG. And next? So! It a.m. is"),
            ("TEh teh Adn adn HEllo HELLO CDs ", "The the And and Hello HELLO CDs "),
            ("he said \"go.\" then", "He said “go.” then"),
            ("==== x", "==== x"),
        ] {
            assert_eq!(typed(keys).plain_text(), text, "{keys:?}");
        }
    }

    #[test]
    fn addresses_become_links() {
        let links = |keys| typed(keys).hyperlinks().into_iter().map(|l| (l.2.target, l.3)).collect::<Vec<_>>();
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(links("x www.abc.com, ftp.a.org www. a@b "), [pair("www.abc.com", "www.abc.com")]);
        // Live WP 8.1 makes no link behind a bracket.
        assert_eq!(links("x me@b.org (http://x.org/a)\n"), [pair("mailto:me@b.org", "me@b.org")]);
        assert_eq!(links("x www.a.org. y"), [pair("www.a.org", "www.a.org")], "the full stop is not part of the address");
        // Words of the QuickLinks list, without their mark.
        assert_eq!(links("x @Yahoo @nothing y"), [pair("http://www.yahoo.com", "Yahoo")]);
        assert_eq!(typed("x @Yahoo @nothing y").plain_text(), "X Yahoo @nothing y");
        assert_eq!(typed("x me@b.org y").plain_text(), "X me@b.org y");
    }

    #[test]
    fn ordinals_lines_and_lists_get_wps_codes() {
        let codes = |keys| typed(keys).reveal_codes_string();
        assert_eq!(codes("x 1st 2st a1st 11th. "), "X 1[Suprscpt On]st[Suprscpt Off] 2st a1st 11[Suprscpt On]th[Suprscpt Off]. ");
        for keys in ["----\nx", "=====\nx"] {
            let doc = typed(keys);
            assert!(doc.tokens()[doc.min_cursor()].to_plain_text().is_none());
            assert_eq!(doc.plain_text(), "\nX");
        }
        for (keys, text) in [
            ("*\titem\nsecond", "● item|● second"),
            ("-\titem\nsecond", "– item|– second"),
            ("1.\tfirst\nsecond", "1. First|2. Second"),
            ("c)\tfirst\nsecond", "c) first|d) second"),
            ("I.\tfirst\nsecond", "i. First|ii. Second"),
            ("10.\tfirst", "10. First"),
            ("née\n1é ", "Née|1é"),
        ] {
            let doc = typed(keys);
            let lines = crate::layout::layout_document_pages(&doc, &crate::layout::FallbackMetrics, &Default::default())
                .pages[0]
                .lines
                .iter()
                .map(|l| l.glyphs.iter().map(|g| g.ch).collect::<String>())
                .collect::<Vec<_>>();
            let words = |s: &str| s.split_whitespace().collect::<String>();
            assert_eq!(words(&lines.join("|")), words(text), "{keys:?} {}", doc.reveal_codes_string());
        }
        for keys in ["&\tx", "ii.\tx", "(1)\tx", "ab.\tx", "0.\tx"] {
            assert!(typed(keys).wpd_prefix().is_none_or(|p| p.counter_by_name("1, 2, 3,").is_none()), "{keys}");
            assert!(!codes(keys).contains("Quick"), "{keys}");
        }
    }
}
