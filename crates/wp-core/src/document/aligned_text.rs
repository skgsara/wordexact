//! Centred, flush-right and tab-aligned text: where WP 8.1 writes `0x88`, the end of such text,
//! and what its Tab key does (docs/re/18, "The end of centred text" and "The Tab key").

use super::Document;
use crate::codes::{Attribute, RawVariableFunction, TabAction, TabAlign, Token};
use crate::layout::DocumentLayout;
use std::ops::Range;

const END_MARK: Token = Token::RawSingleByte(crate::refs::END_OF_ALIGNED_TEXT);

/// The subgroup of a tab, indent or alignment code.
fn tab_code(tok: &Token) -> Option<u8> {
    match tok {
        Token::RawVariable(v) if v.group == 0xE0 => Some(v.subgroup),
        _ if matches!(&*tok.typed(), Token::Tab) => Some(0x11),
        _ => None,
    }
}

fn is_flush_right(sub: u8) -> bool {
    matches!(sub, 0x80 | 0x82)
}

fn is_decimal_tab(sub: u8) -> bool {
    matches!(sub, 0xD0..=0xD3)
}

fn is_center(sub: u8) -> bool {
    matches!(sub, 0x40 | 0x42)
}

/// Whether WP 8.1 ends the text behind the code with `0x88`: centre on margin or position,
/// flush right, and centre, right and decimal tabs.
fn aligns_text(sub: u8) -> bool {
    matches!(sub, 0x40 | 0x42 | 0x48 | 0x50..=0x53 | 0x80 | 0x82 | 0x90..=0x93 | 0xC0 | 0xD0..=0xD3)
}

/// The alignment code that governs the text while a line is read from its start.
#[derive(Clone, Copy, Default)]
struct Governing(Option<(usize, u8)>);

impl Governing {
    /// After the tab, indent or alignment code `sub` at token `at`. What follows flush-right
    /// text stays flush right to the end of the line, whatever codes come.
    fn pass(&mut self, at: usize, sub: u8) {
        if !self.0.is_some_and(|(_, s)| is_flush_right(s)) {
            self.0 = aligns_text(sub).then_some((at, sub));
        }
    }
}

/// Where the Tab key is pressed, as far as the codes of the text do not tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabKeyPlace {
    /// In the first line of the paragraph.
    pub first_line: bool,
    /// At the left end of its line.
    pub line_start: bool,
    /// The next tab stop: its kind, and whether it has a dot leader. `None` behind the last one
    /// in front of the right margin.
    pub stop: Option<(TabAlign, bool)>,
}

impl Default for TabKeyPlace {
    /// What is taken where nothing is laid out: the first line, and a plain left stop.
    fn default() -> Self {
        Self { first_line: true, line_start: false, stop: Some((TabAlign::Left, false)) }
    }
}

impl TabKeyPlace {
    /// The place of the cursor of `doc`, which `layout` shows.
    pub fn of(doc: &Document, layout: &DocumentLayout) -> Self {
        let mut place = Self::default();
        let (page, line) = layout.page_and_line_for_cursor(doc.cursor());
        // A layout of other pages than that of the cursor says nothing.
        let shows = |l: &&crate::layout::LayoutLine| (l.start_token..=l.end_token).contains(&doc.cursor());
        let Some(line) = layout.pages.get(page).and_then(|p| p.lines.get(line)).filter(shows) else {
            return place;
        };
        let soft = |t: &Token| t.is_line_break() && !t.is_paragraph_end();
        let paragraph = doc.paragraph_around(line.start_token).start;
        place.first_line = line.start_token <= paragraph;
        // A line that begins with the soft end stored in a file starts behind it.
        let start = (line.start_token..doc.cursor()).find(|&i| !soft(&doc.tokens()[i]));
        place.line_start = !place.first_line && start.is_none();
        let Some(page) = layout.pages.get(page) else { return place };
        let caret = layout.cursor.as_ref().filter(|c| c.cursor.token_index == doc.cursor());
        let x = caret.map_or_else(|| page.token_x_wpu_on_line(line.line_index, doc.cursor()), |c| c.cursor.x_wpu);
        /// A stop nearer than about a space does not count.
        const SPACE_WPU: i32 = 50;
        // A stop at the right margin, or behind it, is none.
        let right = page.page_width_wpu - line.margin_right_wpu;
        let usable = |at: &i32| (x + SPACE_WPU..right).contains(at);
        let tabs = doc.active_tab_set_at_cursor();
        place.stop = if tabs == Default::default() {
            const EVERY_WPU: i32 = 600;
            let behind = (x + SPACE_WPU - line.margin_left_wpu).max(1);
            let next = line.margin_left_wpu + (behind + EVERY_WPU - 1) / EVERY_WPU * EVERY_WPU;
            usable(&next).then_some((TabAlign::Left, false))
        } else {
            let origin = if tabs.relative { line.margin_left_wpu - i32::from(tabs.origin_wpu) } else { 0 };
            let next = tabs.stops.iter().find(|s| usable(&(i32::from(s.pos_wpu) + origin)));
            next.map(|s| (s.align, s.dot_leader))
        };
        place
    }
}

impl Document {
    /// The paragraph that holds the place `at`: from behind the last paragraph end to the next,
    /// without that.
    pub(crate) fn paragraph_around(&self, at: usize) -> Range<usize> {
        let (min, len) = (self.min_cursor(), self.tokens.len());
        let at = at.clamp(min, len);
        let start = (min..at).rev().find(|&i| self.tokens[i].is_paragraph_end()).map_or(min, |i| i + 1);
        let end = (at..len).find(|&i| self.tokens[i].is_paragraph_end()).unwrap_or(len);
        start..end
    }

    /// The code that governs the text at `pos`: where it stands, and its subgroup.
    fn alignment_code_before(&self, pos: usize) -> Option<(usize, u8)> {
        let pos = pos.min(self.tokens.len());
        let start = self.paragraph_around(pos).start;
        let mut governing = Governing::default();
        for (i, tok) in (start..).zip(self.tokens.iter_range(start..pos.max(start))) {
            if matches!(tok, Token::Char(_)) {
                continue;
            }
            if let Some(sub) = tab_code(tok) {
                governing.pass(i, sub);
            } else if tok.is_line_break() || *tok == END_MARK || *tok == Token::RawSingleByte(crate::codes::END_CENTER_ALIGN) {
                // The mark stands where the text ends: nothing but the next code follows it.
                let flush = governing.0.is_some_and(|(_, s)| is_flush_right(s));
                if !flush || *tok != END_MARK {
                    governing.0 = None;
                }
            }
        }
        governing.0
    }

    fn in_aligned_text(&self, pos: usize) -> bool {
        self.alignment_code_before(pos).is_some()
    }

    /// Center or Flush Right given again for text that is already centred or flush right:
    /// WP 8.1 adds no code, it turns the dot leader of the one that is there on, and off with
    /// the next (seen for one, two and three `LineCenter ()` and `LineFlushRight ()`; behind
    /// flush-right text a second centre code was inserted instead).
    pub(super) fn toggle_dot_leader_of_alignment(&mut self, action: TabAction) -> bool {
        let Some((at, sub)) = self.alignment_code_before(self.cursor) else {
            return false;
        };
        let Token::RawVariable(v) = &self.tokens[at] else {
            return false;
        };
        let other = match (action, sub) {
            (TabAction::CenterOnMargins { .. }, 0x40) => 0x42,
            (TabAction::CenterOnMargins { .. }, 0x42) => 0x40,
            (TabAction::FlushRight { .. }, 0x80) => 0x82,
            (TabAction::FlushRight { .. }, 0x82) => 0x80,
            _ => return false,
        };
        let mut code = v.clone();
        code.subgroup = other;
        self.remove_token_raw(at);
        self.insert_token_raw(at, Token::RawVariable(code));
        true
    }

    /// Where to insert `token`, which comes to the cursor: what is typed at the end of aligned
    /// text stands in front of its mark. Only behind text that an alignment code of this line
    /// governs: the mark also stands alone in table cells, and what WP does with text typed
    /// there is not known.
    pub(super) fn place_in_aligned_text(&mut self, token: &Token) -> usize {
        let pos = self.cursor;
        let marked = pos > self.min_cursor() && self.tokens.get(pos - 1) == Some(&END_MARK);
        let moves = marked && !token.is_line_break() && tab_code(token).is_none();
        if moves && self.in_aligned_text(pos - 1) { pos - 1 } else { pos }
    }

    /// The end of the block `[lo, hi)` for the codes of an attribute: WP writes the one that ends
    /// the attribute in front of the mark of aligned text.
    pub(super) fn block_end_in_aligned_text(&self, lo: usize, hi: usize) -> usize {
        let marked = hi > lo + 1 && self.tokens.get(hi - 1) == Some(&END_MARK);
        if marked && self.in_aligned_text(hi - 1) { hi - 1 } else { hi }
    }

    /// The character that decimal tabs align, at `pos`.
    fn decimal_character_at(&self, pos: usize) -> char {
        let codes = self.tokens.iter_range(self.min_cursor()..pos).rev();
        codes
            .filter_map(|t| match t {
                Token::RawVariable(v) => v.decimal_align_char(),
                _ => None,
            })
            .next()
            .unwrap_or('.')
    }

    /// Whether an alignment code stands not far in front of `pos` in its paragraph. Without one
    /// a tab or a paragraph end there ends no aligned text.
    fn is_near_alignment(&self, pos: usize) -> bool {
        const LONGEST_LINE: usize = 500;
        let from = self.min_cursor().max(pos.saturating_sub(LONGEST_LINE));
        self.tokens
            .iter_range(from..pos.max(from))
            .rev()
            .filter(|t| !matches!(t, Token::Char(_)))
            .take_while(|t| !t.is_paragraph_end())
            .any(|t| tab_code(t).is_some_and(aligns_text))
    }

    /// Whether the code nearest in front of `pos` is a decimal tab. A number is short, so the
    /// search is too.
    fn follows_decimal_tab(&self, pos: usize) -> bool {
        const LONGEST_NUMBER: usize = 200;
        let from = self.min_cursor().max(pos.saturating_sub(LONGEST_NUMBER));
        let codes = self.tokens.iter_range(from..pos.max(from)).rev();
        codes.filter(|t| !matches!(t, Token::Char(_))).find_map(|t| match tab_code(t) {
            Some(sub) => Some(is_decimal_tab(sub)),
            None => t.is_line_break().then_some(false),
        }) == Some(true)
    }

    /// Whether the insertion of `token` at `pos` can change where aligned text ends.
    pub(super) fn disturbs_aligned_text(&self, pos: usize, token: &Token) -> bool {
        match token {
            Token::Char(c) => !c.is_alphanumeric() && *c != ' ' && self.follows_decimal_tab(pos),
            tok => match tab_code(tok) {
                Some(sub) if aligns_text(sub) => true,
                Some(_) => self.is_near_alignment(pos),
                None if tok.is_paragraph_end() => self.is_near_alignment(pos),
                None => matches!(tok, Token::RawVariable(v) if v.decimal_align_char().is_some()),
            },
        }
    }

    /// Whether aligned text must be settled after `tokens` came to `pos`, and if so whether its
    /// marks go too where no code is left (`strays` of `settle_aligned_text`).
    pub(super) fn settles_after(&self, pos: usize, tokens: &[Token]) -> Option<bool> {
        let strays = self.mark_belongs_to_code(pos);
        (strays || tokens.iter().any(|t| tab_code(t).is_some_and(aligns_text))).then_some(strays)
    }

    /// The same for Delete or Backspace, which takes the token at `at`: a letter or digit ends
    /// nothing.
    pub(super) fn settles_after_key(&self, at: usize) -> Option<bool> {
        if matches!(self.tokens.get(at), None | Some(Token::Char('a'..='z' | 'A'..='Z' | '0'..='9' | ' '))) {
            return None;
        }
        let paragraph = self.paragraph_around(at);
        Some(self.mark_belongs_to_code(at) || self.mark_belongs_to_code(paragraph.end + 1))
    }

    /// Whether a mark at the end of the line that holds `pos` belongs to an alignment code in
    /// front of `pos`. An edit there takes the mark along; one without a code stays.
    pub(super) fn mark_belongs_to_code(&self, pos: usize) -> bool {
        let paragraph = self.paragraph_around(pos);
        self.tokens.iter_range(paragraph).any(|t| tab_code(t).is_some_and(aligns_text))
    }

    /// Remember for `mark_taken_by_typing` that `token` came to `pos`.
    pub(super) fn note_alignment(&mut self, pos: usize, token: &Token) {
        if tab_code(token).is_some_and(aligns_text) {
            self.fresh_alignment = self.paragraph_around(pos).end < self.tokens.len();
        } else if token.is_paragraph_end() {
            self.fresh_alignment = false;
        }
    }

    /// End centred or aligned text at the cursor (WP's `LineCenterEnd`, `0x89`).
    pub(crate) fn end_aligned_text(&mut self) {
        self.insert_token(Token::RawSingleByte(crate::codes::END_CENTER_ALIGN));
        self.settle_aligned_text(self.cursor, self.cursor, false);
    }

    /// Put `0x88` where WP 8.1 has it in every paragraph that `[lo, hi]` touches, after an edit:
    ///
    /// - behind aligned text at the end of the paragraph, and in front of the next tab, indent or
    ///   alignment code, but not behind flush-right text there;
    /// - not behind centred text in front of another centre code;
    /// - behind a decimal tab in front of the first decimal character;
    /// - none at all under centre and right justification.
    ///
    /// With `strays`, marks in a paragraph without an alignment code go as well.
    pub(super) fn settle_aligned_text(&mut self, lo: usize, hi: usize, strays: bool) {
        let start = self.paragraph_around(lo).start;
        let end = self.paragraph_around(hi.max(start)).end;
        // The marks of the text read since the last end, and changes as (place, insert or not).
        let mut marks: Vec<usize> = Vec::new();
        let mut changes: Vec<(usize, bool)> = Vec::new();
        let mut governing = Governing::default();
        let mut has_code = false;
        let mut decimal = None;
        let mut hidden = if self.has_undo_marks() { self.undo_depth_at(start) } else { 0 };
        for (i, tok) in (start..).zip(self.tokens.iter_range(start..(end + 1).min(self.tokens.len()))) {
            match Self::undo_mark(tok) {
                Some(0) => hidden += 1,
                Some(1) => hidden = hidden.saturating_sub(1),
                _ => {}
            }
            if hidden > 0 {
                continue;
            }
            let code = tab_code(tok);
            let last = tok.is_paragraph_end();
            let point = match (tok, governing.0) {
                (Token::Char(c), Some((_, sub))) if is_decimal_tab(sub) && !c.is_alphanumeric() => {
                    *c == *decimal.get_or_insert_with(|| self.decimal_character_at(i))
                }
                _ => false,
            };
            if *tok == END_MARK {
                marks.push(i);
            } else if last || code.is_some() || point {
                let wanted = match governing.0 {
                    Some((_, sub)) if is_flush_right(sub) => last,
                    Some((_, sub)) if is_center(sub) => !code.is_some_and(is_center),
                    Some(_) => true,
                    None => false,
                } && !matches!(self.justification_code_at(i), Some(2 | 3));
                let in_place = wanted && marks.last().is_some_and(|&m| m + 1 == i);
                if in_place {
                    marks.pop();
                }
                if has_code || strays {
                    changes.extend(marks.iter().map(|&m| (m, false)));
                }
                if wanted && !in_place {
                    changes.push((i, true));
                }
                marks.clear();
                if point {
                    governing.0 = None;
                }
                if let Some(sub) = code {
                    governing.pass(i, sub);
                    has_code |= aligns_text(sub);
                }
                if last {
                    governing = Governing::default();
                    has_code = false;
                }
            } else if tok.is_line_break() || *tok == Token::RawSingleByte(crate::codes::END_CENTER_ALIGN) {
                governing.0 = None;
            }
        }
        // Text that no end follows yet has no mark.
        if has_code && end == self.tokens.len() {
            changes.extend(marks.iter().map(|&m| (m, false)));
        }
        for &(at, insert) in changes.iter().rev() {
            if insert {
                self.insert_token_raw(at, END_MARK);
                if self.cursor >= at {
                    self.cursor += 1;
                }
            } else {
                self.remove_token_raw(at);
                if self.cursor > at {
                    self.cursor -= 1;
                }
            }
        }
    }

    /// WP 8.1 takes the next mark of the line away when a letter is typed in front of it and
    /// writes it again with the next cursor key, attribute or line end. wordexact keeps it in
    /// the text; this is the mark that is left out of a file saved straight after such a letter.
    /// Two other kinds stay in WP's file too: the mark in front of a decimal character, and the marks
    /// of a line whose alignment code was inserted after the line end was there. So does the one in
    /// the end codes of a heading.
    pub(super) fn mark_taken_by_typing(&self) -> Option<usize> {
        if self.typed_last != Some((self.revision, self.cursor)) || self.fresh_alignment {
            return None;
        }
        let paragraph = self.paragraph_around(self.cursor);
        let at = (self.cursor..paragraph.end).find(|&i| self.tokens[i] == END_MARK)?;
        let ends = self.tokens.get(at + 1).is_some_and(|t| t.is_paragraph_end() || tab_code(t).is_some());
        let ends = ends && self.style_codes_around(at).is_none();
        (ends && self.mark_belongs_to_code(self.cursor)).then_some(at)
    }

    /// A letter was typed: see `mark_taken_by_typing`.
    pub(super) fn note_typing(&mut self) {
        self.typed_last = Some((self.revision, self.cursor));
    }

    /// The second pair of start codes, with a bullet or number in it, of a style whose text begins at
    /// the cursor. WP 8.1 puts a tab typed there in front of the mark.
    fn list_mark_at_cursor(&self) -> Option<usize> {
        let start = self.open_paragraph_style(self.cursor)?;
        let second = |t: &Token| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, 0x06));
        let mark = (start..self.cursor).find(|&i| second(&self.tokens[i]))?;
        let is_end = |t: &Token| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, 0x07));
        let has_mark = self.tokens.iter_range(mark..self.cursor).any(|t| {
            t.to_plain_text().is_some() && tab_code(t).is_none()
        });
        (has_mark && is_end(&self.tokens[self.cursor - 1])).then_some(mark)
    }

    /// Backspace at the start of the text of a list item takes the style away. Tabs typed there stand between
    /// its codes and stay: put them in front of the style.
    pub(super) fn free_tabs_of_list_mark(&mut self) {
        // With Reveal Codes closed the key comes from behind the last letter or tab of the mark.
        let is_mark = |t: &Token| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, 0x06));
        if let Some(mark) = self.expansion_containing(self.cursor - 1).filter(|unit| is_mark(&self.tokens[unit.start])) {
            self.cursor = mark.end;
        }
        let Some((start, mark)) = self.open_paragraph_style(self.cursor).zip(self.list_mark_at_cursor()) else { return };
        let tabs = self.tabs_in_front_of(mark).max(start);
        if tabs < mark {
            let moved = self.splice_tokens_raw(tabs, mark, Vec::new());
            self.splice_tokens_raw(start, start, moved);
        }
    }

    /// Where the tabs and indents that end at `at` begin.
    fn tabs_in_front_of(&self, at: usize) -> usize {
        (0..at).rev().take_while(|&i| tab_code(&self.tokens[i]).is_some()).last().unwrap_or(at)
    }

    /// Press the Tab key, as WP 8.1 does outside a table with its QuickIndent on:
    ///
    /// - at the start of a paragraph, where only codes and tabs stand in front, a tab;
    /// - behind text in the first line an indent, in later lines a tab;
    /// - a centre, right, decimal or dot-leader stop gets the tab of its kind;
    /// - at the left end of a later line the paragraph gets a hanging indent, or its first tab
    ///   becomes an indent;
    /// - at the start of the text of a list item, a tab in front of the bullet or number;
    /// - in underlined text always a tab (double underline makes no difference);
    /// - behind flush-right text and behind the last tab stop nothing happens.
    pub fn press_tab_key(&mut self, place: TabKeyPlace) {
        self.leave_expansion();
        self.cursor = self.cursor.max(self.min_cursor());
        // At the start of an item the key moves it one level down.
        if self.is_at_item_start() {
            self.demote_outline_at_cursor();
            return;
        }
        if let Some(mark) = self.list_mark_at_cursor() {
            // The first one is a tab; the next ones are indents, which WP puts in front of it.
            let at = self.tabs_in_front_of(mark);
            let code = match at < mark {
                true => Token::RawVariable(RawVariableFunction::hard_left_indent()),
                false => Token::Tab,
            };
            self.splice_tokens_raw(at, at, vec![code]);
            self.cursor += 1;
            return;
        }
        let flush = |sub: u8| is_flush_right(sub);
        if self.alignment_code_before(self.cursor).is_some_and(|(_, sub)| flush(sub)) {
            return;
        }
        // In underlined text the key makes a tab, for lines to be filled in.
        let underlined = self.is_attribute_active(Attribute::Underline);
        if place.line_start && !place.first_line && !underlined {
            return self.indent_paragraph_by_tab();
        }
        let Some((align, dot_leader)) = place.stop else { return };
        let key_code = |sub: u8| Token::RawVariable(RawVariableFunction::new(0xE0, sub, vec![0x00, 0x00, 0x00]));
        let token = match (align, dot_leader) {
            (TabAlign::Left, false) if place.first_line && !underlined && self.is_behind_text(self.cursor) => {
                Token::RawVariable(RawVariableFunction::hard_left_indent())
            }
            (TabAlign::Left, false) => Token::Tab,
            (TabAlign::Left, true) => key_code(0x13),
            (TabAlign::Center, dots) => key_code(0x51 + 2 * u8::from(dots)),
            (TabAlign::Right, dots) => key_code(0x91 + 2 * u8::from(dots)),
            (TabAlign::Decimal, dots) => key_code(0xD1 + 2 * u8::from(dots)),
        };
        self.insert_token(token);
    }

    /// Whether the paragraph has text in front of `pos`. WP counts a centre code as text, and a
    /// tab or indent not.
    fn is_behind_text(&self, pos: usize) -> bool {
        let start = self.paragraph_around(pos).start;
        self.tokens.iter_range(start..pos).any(|t| match tab_code(t) {
            Some(sub) => matches!(sub, 0x40 | 0x42 | 0x48),
            None => t.to_plain_text().is_some(),
        })
    }

    /// The Tab key at the left end of a later line: see `press_tab_key`.
    fn indent_paragraph_by_tab(&mut self) {
        let indent = || Token::RawVariable(RawVariableFunction::hard_left_indent());
        let paragraph = self.paragraph_around(self.cursor);
        let text = self
            .tokens
            .iter_range(paragraph.clone())
            .position(|t| tab_code(t).is_none() && t.to_plain_text().is_some())
            .map_or(paragraph.end, |n| paragraph.start + n);
        let codes: Vec<(usize, u8)> =
            (paragraph.start..text).filter_map(|i| Some((i, tab_code(&self.tokens[i])?))).collect();
        let tabs: Vec<usize> = codes.iter().filter(|(_, sub)| matches!(sub, 0x10 | 0x11)).map(|c| c.0).collect();
        if !tabs.is_empty() {
            for at in tabs {
                self.replace_code(at, indent());
            }
            return;
        }
        let (at, new) = match codes.last() {
            Some(&(at, 0x00)) => (at, vec![indent()]),
            Some(&(at, sub)) if sub != 0x30 => (at + 1, vec![indent()]),
            Some(&(at, _)) => (at + 1, vec![indent(), Self::back_tab()]),
            None => {
                let later = (text..paragraph.end).rev().find(|&i| tab_code(&self.tokens[i]) == Some(0x30) && i < self.cursor);
                match later {
                    Some(at) => (at + 1, vec![indent()]),
                    None => (text, vec![indent(), Self::back_tab()]),
                }
            }
        };
        let count = new.len();
        self.splice_tokens_raw(at, at, new);
        self.cursor += count;
        self.settle_aligned_text(at, at, false);
    }

    fn back_tab() -> Token {
        Token::RawVariable(RawVariableFunction::tab_action_code(TabAction::BackTab))
    }
}
