//! What a deletion or copy does with codes that only work in pairs or groups when the block holds
//! part of them: styles (`0xDD 0x00`..`0x09`), tables, merge commands, links, marks, generated text
//! and subdocuments. A missing half makes WP 8.1 hang or drop text. The rules are those seen in live WP 8.1:
//!
//! * Deleting text on both sides of a style's start leaves the start in place. Deleting over the
//!   end of a heading joins the next paragraph to it, and the end moves behind that paragraph.
//! * Deleting part of a table only empties cells, and Backspace steps over table codes.
//! * A copy of part of a style keeps its attributes without the style. A copy of part of a table
//!   is plain text, with a tab for each cell and a hard return for each row. So is a whole table
//!   that is pasted into a table.
//! * Deleting part of a merge command only deletes text; Backspace or Delete at one of its codes
//!   removes both and leaves the parameters. A copy that holds only its start is completed, and
//!   one that holds only its end is made without it.
//! * Marks for lists, highlighting and generated text follow the same rule. So do links and subdocuments, but a
//!   copy of part of one is plain text. (WP itself stops responding after pasting the start of a
//!   subdocument, and underlines the text after a copied link end.)

use super::*;
use crate::merge_codes::{MergeCode, HIDDEN_TEXT_OFF, HIDDEN_TEXT_ON};
use crate::native_table::UndoText;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// THRt: the paragraph end WP 8.1 puts in front of a table that starts in the middle of a line.
const TABLE_HARD_RETURN: Token = Token::RawSingleByte(0xB9);

const HIGHLIGHT_ON: u8 = 0xFB;
const HIGHLIGHT_OFF: u8 = 0xFC;

/// WP 8.1's highlight color (red, green, blue) and shading in percent before another is chosen.
pub const DEFAULT_HIGHLIGHT: ([u8; 3], u8) = ([255, 255, 0], 100);

#[derive(Clone)]
struct StyleHalf {
    range: Range<usize>,
    is_start: bool,
    is_para: bool,
}

/// The codes at both ends of a merge command (each with the code that hides the parameters if it
/// has one), mark, link, generated text or subdocument.
struct CodePair {
    on: Range<usize>,
    off: Range<usize>,
    /// Whether a copy that only holds the start gets the end too.
    completes: bool,
}

/// Codes that make up a table's structure, including the row and cell details after its markers.
fn is_table_code(token: &Token) -> bool {
    matches!(token, Token::RawVariable(v)
        if v.is_table_def_on() || v.is_table_col_def() || v.is_table_def_off()
            || v.is_table_row() || v.is_table_cell() || v.is_table_off()
            || is_table_detail(token) || v.table_pro_meta().is_some())
}

fn is_table_detail(token: &Token) -> bool {
    matches!(token, Token::RawVariable(v)
        if v.table_row_meta().is_some() || v.table_cell_style().is_some())
}

/// Codes from Tbl Def On to Tbl Def Off, in front of the first row.
fn is_table_definition_code(token: &Token) -> bool {
    matches!(token, Token::RawVariable(v)
        if v.is_table_def_on() || v.is_table_col_def() || v.is_table_def_off())
}

/// Tells the codes inside style codes from the others.
#[derive(Default)]
pub(super) struct StyleCodes {
    inside: bool,
}

impl StyleCodes {
    /// Whether `tok`, the next token of the text, belongs to style codes.
    pub(super) fn holds(&mut self, tok: &Token) -> bool {
        let Token::RawVariable(v) = tok else { return self.inside };
        if v.style_marker().is_some() {
            self.inside = v.subgroup % 2 == 0;
            return true;
        }
        self.inside
    }
}

/// Writes text in place of table codes, as WP 8.1 does where a table cannot go.
struct TableText {
    at_line_start: bool,
    after_def: bool,
}

impl TableText {
    fn new() -> Self {
        Self { at_line_start: true, after_def: false }
    }

    /// Notice that `tok` is written as it is.
    fn see(&mut self, tok: &Token) {
        if tok.is_paragraph_end() {
            self.at_line_start = true;
        } else if tok.to_plain_text().is_some() {
            self.at_line_start = false;
        }
    }

    fn replace(&mut self, code: &RawVariableFunction, out: &mut Vec<Token>) {
        if code.is_table_def_on() {
            if out.last() == Some(&TABLE_HARD_RETURN) {
                out.pop();
            }
            if !self.at_line_start {
                out.push(Token::HardReturn);
            }
            self.at_line_start = true;
            self.after_def = true;
        } else if code.is_table_cell() {
            out.push(Token::Tab);
            self.at_line_start = false;
        } else if code.is_table_row() {
            // The first row starts with its table.
            if !std::mem::take(&mut self.after_def) {
                out.push(Token::HardReturn);
                self.at_line_start = true;
            }
        }
    }
}

/// `tokens` with their tables turned into text.
fn tables_as_text(tokens: &[Token]) -> Vec<Token> {
    let mut undo = UndoText::default();
    let mut text = TableText::new();
    let mut out = Vec::with_capacity(tokens.len());
    for tok in tokens {
        match tok {
            _ if undo.hides(tok) => {}
            Token::RawVariable(v) if is_table_code(tok) => text.replace(v, &mut out),
            _ => {
                text.see(tok);
                out.push(tok.clone());
            }
        }
    }
    out
}

/// `tokens` with every table that stands in another one turned into text. WP 8.1 stops responding
/// when a merge puts a table into a cell.
pub(crate) fn nested_tables_as_text(tokens: Vec<Token>) -> Vec<Token> {
    let edge = |t: &Token| match t {
        Token::RawVariable(v) if v.is_table_def_on() => 1i32,
        Token::RawVariable(v) if v.is_table_off() => -1,
        _ => 0,
    };
    let mut undo = UndoText::default();
    let mut out = Vec::with_capacity(tokens.len());
    let mut nested = Vec::new();
    let mut depth = 0i32;
    for tok in tokens {
        let change = if undo.hides(&tok) { 0 } else { edge(&tok) };
        depth = (depth + change).max(0);
        if depth > 1 || (depth == 1 && change < 0) {
            nested.push(tok);
            if depth == 1 {
                out.append(&mut tables_as_text(&std::mem::take(&mut nested)));
            }
        } else {
            out.push(tok);
        }
    }
    out.append(&mut tables_as_text(&nested));
    out
}

/// Text that was typed between style codes, rather than a code or the paragraph's Hard Return.
/// The style that a style code names.
fn style_pid(tok: &Token) -> Option<u16> {
    match tok {
        Token::RawVariable(v) => v.style_marker()?.1,
        _ => None,
    }
}

fn is_typed_text(token: &Token) -> bool {
    token.to_plain_text().is_some() && !token.is_paragraph_end()
}

impl Document {
    /// Whether `pos` lies in a table that has an end.
    pub(super) fn is_inside_table(&self, pos: usize) -> bool {
        let mut undo = UndoText::default();
        let mut depth = 0usize;
        for (i, tok) in self.tokens.iter_range(0..self.tokens.len()).enumerate() {
            if i == pos && depth == 0 {
                return false;
            }
            let Token::RawVariable(v) = tok else {
                undo.hides(tok);
                continue;
            };
            if undo.hides(tok) {
                continue;
            }
            if v.is_table_def_on() {
                depth += 1;
            } else if v.is_table_off() {
                depth = depth.saturating_sub(1);
                if i >= pos && depth == 0 {
                    return true;
                }
            }
        }
        false
    }

    /// `tokens` as they can be inserted at the cursor: a table inside a table becomes text, as in
    /// WP 8.1, which has no nested tables.
    pub(super) fn fit_into_table(&self, tokens: Vec<Token>) -> Vec<Token> {
        let has_table = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_table_def_on());
        if tokens.iter().any(has_table) && self.is_inside_table(self.cursor) {
            return tables_as_text(&tokens);
        }
        tokens
    }

    /// Where text typed at `pos` belongs: in the first cell, not in the definition of the table.
    pub(super) fn leave_table_definition(&self, pos: usize) -> usize {
        let is_def = |i: usize| self.tokens.get(i).is_some_and(is_table_definition_code);
        if pos == 0 || !is_def(pos - 1) {
            return pos;
        }
        let row = (pos..self.tokens.len()).find(|&i| !is_def(i));
        match row.filter(|&i| matches!(&self.tokens[i], Token::RawVariable(v) if v.is_table_row())) {
            Some(row) => row + 1,
            None => pos,
        }
    }

    /// The parts of `[lo, hi)` that codes with two ends may enclose. A range from one table cell to
    /// another, or into or out of a table, has a part for each stretch of text in one cell: row
    /// and column edits would otherwise separate the two ends.
    pub(super) fn cell_parts(&self, lo: usize, hi: usize) -> Vec<(usize, usize)> {
        let mut depth = 0i32;
        let mut crosses = false;
        let mut undo = UndoText::default();
        let mut cuts = Vec::new();
        for (i, tok) in (lo..hi).zip(self.tokens.iter_range(lo..hi)) {
            let Token::RawVariable(v) = tok else {
                undo.hides(tok);
                continue;
            };
            if undo.hides(tok) || !is_table_code(tok) {
                continue;
            }
            cuts.push(i);
            if v.is_table_def_on() {
                depth += 1;
            } else if depth == 0 {
                crosses = true;
            } else if v.is_table_off() {
                depth -= 1;
            }
        }
        if !crosses && depth == 0 {
            return vec![(lo, hi)];
        }
        let mut parts = Vec::new();
        let mut from = lo;
        for cut in cuts.into_iter().chain([hi]) {
            // Nothing goes between the codes that define the table.
            let has_text = self.tokens.iter_range(from..cut).any(is_typed_text);
            if has_text && self.leave_table_definition(from) == from {
                parts.push((from, cut));
            }
            from = (cut + 1).min(hi);
        }
        parts
    }

    /// The codes that end columns around token `pos`: a hard column for each column that is left
    /// and the definition behind them. WP 8.1 steps over the former and deletes all with the latter.
    pub(super) fn columns_end_at(&self, pos: usize) -> Option<Range<usize>> {
        let is_return = |i: usize| matches!(self.tokens.get(i), Some(Token::RawVariable(v))
            if v.is_terminating_hard_column());
        let is_def = |i: usize| matches!(self.tokens.get(i), Some(Token::RawVariable(v))
            if v.column_def_info().is_some());
        let end = (pos..self.tokens.len()).find(|&i| !is_return(i)).filter(|&i| is_def(i))?;
        let start = (0..end).rev().take_while(|&i| is_return(i)).last()?;
        Some(start..end + 1)
    }

    /// Where text typed at `pos` belongs: in the last column, not behind its end.
    pub(super) fn leave_columns_end(&self, pos: usize) -> usize {
        match self.columns_end_at(pos) {
            Some(codes) if codes.start < pos && codes.end == pos + 1 => pos - 1,
            _ => pos,
        }
    }

    pub(super) fn style_kind(&self, i: usize) -> Option<StyleMarkerKind> {
        match self.tokens.get(i) {
            Some(Token::RawVariable(v)) => v.style_marker().map(|m| m.0),
            _ => None,
        }
    }

    /// `style_kind` without the character style that belongs to the codes of a link: it has its own
    /// two ends, whatever styles are in the link.
    fn text_style_kind(&self, i: usize) -> Option<StyleMarkerKind> {
        let of_link = i.checked_sub(1).is_some_and(|k| {
            matches!(&self.tokens[k], Token::RawVariable(v)
                if matches!((v.group, v.subgroup), (0xD4, 0x34 | 0x36)))
        });
        if of_link { None } else { self.style_kind(i) }
    }

    /// End (exclusive) of the style codes that start at token `start`.
    pub(super) fn style_codes_end(&self, start: usize) -> Option<usize> {
        let off = match self.style_kind(start)? {
            StyleMarkerKind::CharBeginOn => StyleMarkerKind::CharBeginOff,
            StyleMarkerKind::CharEndOn => StyleMarkerKind::CharEndOff,
            StyleMarkerKind::OpenOn => StyleMarkerKind::OpenOff,
            _ => return self.para_style_codes_end(start),
        };
        let end = (start + 1..self.tokens.len()).find(|&i| self.style_kind(i).is_some())?;
        (self.style_kind(end) == Some(off)).then_some(end + 1)
    }

    /// The start or end codes (`first` tells which) of a character style, not of a link, that hold
    /// token `pos`.
    fn char_style_codes_at(&self, pos: usize, first: StyleMarkerKind) -> Option<Range<usize>> {
        const MAX_CODES: usize = 64;
        let limit = self.min_cursor().max(pos.saturating_sub(MAX_CODES));
        // The last of the codes belongs to them.
        let is_last = matches!(
            self.style_kind(pos),
            Some(StyleMarkerKind::CharBeginOff | StyleMarkerKind::CharEndOff)
        );
        let start = (limit..pos + usize::from(!is_last)).rev().find(|&i| self.style_kind(i).is_some())?;
        if self.text_style_kind(start) != Some(first) {
            return None;
        }
        let end = self.style_codes_end(start)?;
        (end > pos && !self.tokens.iter_range(start..end).any(is_typed_text)).then_some(start..end)
    }

    /// The end codes of a character style at token `pos`. WP 8.1 steps over them.
    pub(super) fn char_style_end_at(&self, pos: usize) -> Option<Range<usize>> {
        self.char_style_codes_at(pos, StyleMarkerKind::CharEndOn)
    }

    /// If token `pos` belongs to the start codes of a character style, take the style from its
    /// text: one end without the other would leave its attributes on.
    pub(super) fn delete_char_style_at(&mut self, pos: usize) -> Option<Token> {
        let begin = self.char_style_codes_at(pos, StyleMarkerKind::CharBeginOn)?;
        let removed = self.tokens.get(pos).cloned();
        if let Some(end) = self.next_style_end(begin.end, false) {
            let after = self.style_codes_end(end)?;
            self.splice_tokens_raw(end, after, Vec::new());
        }
        self.splice_tokens_raw(begin.start, begin.end, Vec::new());
        self.cursor = begin.start;
        removed
    }

    /// Style codes with token boundary `pos` inside them, unless text was typed there.
    pub(super) fn style_codes_around(&self, pos: usize) -> Option<Range<usize>> {
        const MAX_CODES: usize = 256;
        let limit = self.min_cursor().max(pos.saturating_sub(MAX_CODES));
        let start = (limit..pos).rev().find(|&i| self.style_kind(i).is_some())?;
        let end = self.style_codes_end(start)?;
        let has_text = self.style_kind(start) != Some(StyleMarkerKind::ParaBeginOn1)
            && self.tokens.iter_range(start..end).any(is_typed_text);
        (end > pos && !has_text).then_some(start..end)
    }

    /// Where text typed at `pos` belongs: not inside style codes, which WP 8.1 regenerates.
    /// The end of a heading's line stands behind its end codes; text typed there is in the heading.
    pub(super) fn leave_style_codes(&self, pos: usize) -> usize {
        let Some(codes) = self.style_codes_around(pos) else { return self.end_of_styled_text(pos) };
        match codes.clone().find(|&i| self.tokens[i].is_paragraph_end()) {
            Some(end) if pos <= end => codes.start,
            _ => codes.end,
        }
    }

    /// `pos`, or the place in front of the end codes of a paragraph style if only those, and marks
    /// WP does not show, stand between that place and `pos` and the paragraph ends there.
    pub(super) fn end_of_styled_text(&self, pos: usize) -> usize {
        let seen = |i: &usize| !self.tokens[*i].is_unseen_mark();
        let Some(last) = (self.min_cursor()..pos).rev().find(seen) else { return pos };
        if self.style_kind(last) != Some(StyleMarkerKind::ParaEndOff) {
            return pos;
        }
        let ends = (pos..self.tokens.len()).find(seen).is_none_or(|i| self.tokens[i].is_paragraph_end());
        // The Hard Return inside the codes of a file of WP's ends the paragraph: `pos` is in the next.
        let codes = self.style_codes_around(last).filter(|c| !c.clone().any(|i| self.tokens[i].is_paragraph_end()));
        codes.filter(|_| ends).map_or(pos, |codes| codes.start)
    }

    /// Flag of a style whose next paragraph has it too after Enter, at offset 27 of its packet.
    /// WP 8.1 sets it for its headings 4 and 5 and for styles of the user, not for headings 1 to 3.
    fn goes_on_after_enter(&self, start: usize) -> bool {
        const GOES_ON: u8 = 0x08;
        let pid = style_pid(&self.tokens[start]);
        let packet = pid.and_then(|pid| self.wpd_prefix.as_ref()?.packet_by_id(pid));
        packet.and_then(|p| p.data.get(27)).is_none_or(|flags| flags & GOES_ON != 0)
    }

    /// The same for the style of a bullet or number, which WP 8.1 goes on with only if the next bit is
    /// set too: New Bullet or Number on ENTER.
    fn list_goes_on_after_enter(&self, start: usize) -> bool {
        const LIST_GOES_ON: u8 = 0x18;
        let pid = style_pid(&self.tokens[start]);
        let packet = pid.and_then(|pid| self.wpd_prefix.as_ref()?.packet_by_id(pid));
        packet.and_then(|p| p.data.get(27)).is_some_and(|flags| flags & LIST_GOES_ON == LIST_GOES_ON)
    }

    /// The end of the second pair of start codes of a style, where only tabs and indents stand between it and
    /// the first pair, which ends at `first_end`.
    fn list_begin_with_tabs(&self, first_end: usize) -> Option<usize> {
        let is_tab = |t: &Token| t.is_tab() || matches!(t, Token::RawVariable(v) if v.group == 0xE0);
        let tabs = self.tokens.iter_range(first_end..self.tokens.len()).take_while(|t| is_tab(t)).count();
        let second = first_end + tabs;
        let is_second = matches!(self.tokens.get(second), Some(Token::RawVariable(v)) if (v.group, v.subgroup) == (0xDD, 0x06));
        if tabs == 0 || !is_second {
            return None;
        }
        let rest = self.tokens.iter_range(second..self.tokens.len()).take_while(|t| !t.is_paragraph_end());
        let ends = |t: &Token| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, 0x07));
        rest.enumerate().find(|(_, t)| ends(t)).map(|(i, _)| second + i + 1)
    }

    /// First token of the paragraph style that is open at `pos`, seen from inside its paragraph.
    pub(super) fn open_paragraph_style(&self, pos: usize) -> Option<usize> {
        let mut undo_depth = 0usize;
        for i in (self.min_cursor()..pos).rev() {
            match Self::undo_mark(&self.tokens[i]) {
                Some(0) => undo_depth = undo_depth.saturating_sub(1),
                Some(1) => undo_depth += 1,
                _ if undo_depth > 0 => {}
                _ => match self.style_kind(i) {
                    Some(StyleMarkerKind::ParaBeginOn1) => return Some(i),
                    Some(StyleMarkerKind::ParaEndOn | StyleMarkerKind::ParaEndOff) => return None,
                    _ if self.tokens[i].is_paragraph_end() => return None,
                    _ => {}
                },
            }
        }
        None
    }

    /// Give every paragraph its own style codes after `inserted` tokens came into a paragraph
    /// with a style. As in WP 8.1, Enter or a hard page in such a paragraph ends the style, and
    /// the text behind it has it too only if the style goes on after Enter (`goes_on_after_enter`).
    /// Enter at the very start of the paragraph moves the style down with the text. A paragraph
    /// never has two styles.
    pub(super) fn settle_paragraph_style(&mut self, inserted: Range<usize>) {
        let begins = |i: usize| self.style_kind(i) == Some(StyleMarkerKind::ParaBeginOn1);
        if !inserted.clone().any(|i| self.tokens[i].is_paragraph_end() || begins(i)) {
            return;
        }
        let Some(start) = self.open_paragraph_style(inserted.start) else { return };
        self.finish_paragraph_style(start, inserted.end);
        let goes_on = self.goes_on_after_enter(start);
        let is_begin = |i: usize| self.style_kind(i) == Some(StyleMarkerKind::ParaBeginOn1);
        /// `None` stands for the cursor.
        type Item = Option<Token>;
        #[derive(Default)]
        struct Paragraph {
            /// Its own style: begin and end codes.
            style: Option<(Vec<Item>, Vec<Item>)>,
            content: Vec<Item>,
            end: Vec<Item>,
        }
        let items = |range: Range<usize>| range.map(|i| Some(self.tokens[i].clone()));
        let Some(begin_end) = self.para_style_codes_end(start) else { return };
        // Tabs in front of the mark of a list item stand between its start codes and go on with them.
        let list_begin = self.list_begin_with_tabs(begin_end);
        let begin_end = list_begin.unwrap_or(begin_end);
        let mut paragraphs = vec![Paragraph::default()];
        let mut outer_close = Vec::new();
        let mut open = 1usize;
        let mut cursor_seen = self.cursor < begin_end;
        let mut i = begin_end;
        while open > 0 && i < self.tokens.len() {
            let Some(par) = paragraphs.last_mut() else { break };
            if !cursor_seen && i >= self.cursor {
                par.content.push(None);
                cursor_seen = true;
            }
            let undo_text = self.undo_text_end(i);
            let codes = if undo_text.is_none() { self.para_style_codes_end(i) } else { None };
            let mut ended = false;
            let after = if let Some(after) = undo_text {
                par.content.extend(items(i..after));
                after
            } else if let Some(after) = codes {
                if is_begin(i) {
                    open += 1;
                    par.style.get_or_insert_with(|| (items(i..after).collect(), Vec::new()));
                } else {
                    open -= 1;
                    let close = self.style_end_without_return(i..after).into_iter().map(Some).collect();
                    match &mut par.style {
                        _ if open == 0 => outer_close = close,
                        Some(own) => own.1 = close,
                        None => {}
                    }
                    par.end = items(i..after).filter(|t| t.as_ref().is_some_and(Token::is_paragraph_end)).collect();
                    ended = !par.end.is_empty() && open > 0;
                }
                after
            } else if self.tokens[i].is_paragraph_end() {
                par.end = items(i..i + 1).collect();
                ended = true;
                i + 1
            } else {
                par.content.extend(items(i..i + 1));
                i + 1
            };
            i = after;
            if ended {
                // Without end codes the style ends with its paragraph.
                if i >= inserted.end && open == 1 && self.next_style_end(i, true).is_none() {
                    break;
                }
                paragraphs.push(Paragraph::default());
            }
        }
        let end = i;
        let begin: Vec<Item> = items(start..begin_end).collect();
        // A start of a style that was pasted without its end has met the end of the one around it.
        let pid = |codes: &[Item]| codes.first().and_then(|t| style_pid(t.as_ref()?));
        for own in paragraphs.iter_mut().filter_map(|par| par.style.as_mut()) {
            if pid(&own.1) != pid(&own.0) {
                let at = (begin_end..end).find(|&i| is_begin(i) && style_pid(&self.tokens[i]) == pid(&own.0));
                own.1 = at.map(|at| self.end_codes_of_style(at)).unwrap_or_default().into_iter().map(Some).collect();
            }
        }
        if outer_close.is_empty() {
            outer_close = self.end_codes_of_style(start).into_iter().map(Some).collect();
        }
        let has_text = |t: &[Item]| t.iter().flatten().any(is_typed_text);
        let may_go_on = !has_text(&begin) || self.list_goes_on_after_enter(start);
        let mut new: Vec<Item> = Vec::with_capacity(end - start);
        let count = paragraphs.len();
        type Depths = Vec<(Attribute, i32)>;
        fn depth_of(depths: &Depths, attr: Attribute) -> i32 {
            depths.iter().find(|(a, _)| *a == attr).map_or(0, |d| d.1)
        }
        fn add_depth(depths: &mut Depths, attr: Attribute, by: i32) {
            match depths.iter_mut().find(|(a, _)| *a == attr) {
                Some((_, n)) => *n += by,
                None => depths.push((attr, by)),
            }
            depths.retain(|&(_, n)| n != 0);
        }
        let (mut flow, mut actual) = (Depths::new(), Depths::new());
        let is_empty = |par: &Paragraph| par.style.is_none() && par.content.iter().flatten().next().is_none();
        // WP's tabs can stand between the two pairs of start codes: a paragraph without the second gets both anew.
        let style = self.style_of_code(start);
        let next_begin: Vec<Item> = match style {
            Some(style) if list_begin.is_none() => {
                RawVariableFunction::para_style_on_tokens(&style).into_iter().map(Some).collect()
            }
            _ => begin.clone(),
        };
        let moves_down = count > 1 && may_go_on && is_empty(&paragraphs[0]);
        let first = usize::from(moves_down);
        for (k, par) in paragraphs.into_iter().enumerate() {
            let goes_on = goes_on && may_go_on && (has_text(&par.content) || k + 1 == count);
            let (open, close) = match par.style {
                Some(own) if k > first => own,
                _ if k == first => (begin.clone(), outer_close.clone()),
                _ if k > first && goes_on => {
                    let has_second_pair = par.content.iter().flatten().any(|t| {
                        matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xDD, 0x06))
                    });
                    (if has_second_pair { begin.clone() } else { next_begin.clone() }, outer_close.clone())
                }
                _ => Default::default(),
            };
            // Codes that end or define columns stay with the break in front of them.
            let is_columns = |t: &Item| matches!(t, Some(Token::RawVariable(v)) if v.column_def_info().is_some());
            let mut content = par.content;
            if k > 0 && content.first().is_some_and(is_columns) {
                new.push(content.remove(0));
            }
            // The end codes of a style end its attributes. A pair that the break has cut in two
            // is closed in front of it and opened again behind, so that each paragraph is whole.
            // `flow` is how deep the text is in such pairs, `actual` what the codes written so
            // far give.
            let styled = !open.is_empty();
            let codes = |from: &Depths, to: &Depths| -> Vec<Item> {
                let mut out = Vec::new();
                for &attr in from.iter().chain(to.iter()).map(|(a, _)| a) {
                    let (a, b) = (depth_of(from, attr), depth_of(to, attr));
                    let code = if b > a { Token::AttrOn(attr) } else { Token::AttrOff(attr) };
                    let n = out.iter().filter(|t| **t == Some(code.clone())).count();
                    out.extend(std::iter::repeat_n(Some(code), ((b - a).unsigned_abs() as usize).saturating_sub(n)));
                }
                out
            };
            let reopen = codes(&actual, &flow);
            let mut undo = UndoText::default();
            for tok in content.iter().flatten() {
                match tok {
                    _ if undo.hides(tok) => {}
                    Token::AttrOn(a) => add_depth(&mut flow, *a, 1),
                    Token::AttrOff(a) => add_depth(&mut flow, *a, -1),
                    _ => {}
                }
            }
            content.splice(0..0, reopen);
            actual = flow.clone();
            if styled && k + 1 < count {
                for close in codes(&flow, &Depths::new()).into_iter().rev() {
                    let opened = match &close {
                        Some(Token::AttrOff(a)) => Some(Token::AttrOn(*a)),
                        Some(Token::AttrOn(a)) => Some(Token::AttrOff(*a)),
                        _ => None,
                    };
                    // A code that switched the attribute just before the break goes instead.
                    if content.last() == Some(&opened) {
                        content.pop();
                    } else {
                        content.push(close);
                    }
                }
                actual.clear();
            }
            new.extend(open.into_iter().chain(content).chain(close).chain(par.end));
        }
        let cursor = new.iter().position(Option::is_none);
        let old_cursor = self.cursor;
        let new: Vec<Token> = new.into_iter().flatten().collect();
        let len = new.len();
        self.splice_tokens_raw(start, end, new);
        self.cursor = match cursor {
            Some(c) => start + c,
            None if old_cursor >= end => old_cursor - end + start + len,
            None => old_cursor,
        };
        // A paragraph that lost the style has no use for pairs that switched its attributes off.
        self.drop_orphan_attribute_codes(start, start + len);
        self.hold_returns(start, start + len);
    }

    /// WP 8.1 writes the Hard Return of a paragraph with a style inside the end codes: `DD 08`,
    /// the first end part, `8C`, the return, `8C`, the second end part, `DD 09`. Brings the end
    /// codes in `[lo, hi)` into this form. The codes of table cells stay outside.
    pub(super) fn hold_returns(&mut self, lo: usize, hi: usize) {
        let ends = (lo..hi.min(self.tokens.len())).rev();
        let ends: Vec<usize> = ends.filter(|&i| self.style_kind(i) == Some(StyleMarkerKind::ParaEndOn)).collect();
        for on in ends {
            self.hold_return(on);
        }
    }

    fn hold_return(&mut self, on: usize) -> Option<()> {
        const BESIDE_RETURN: Token = Token::RawSingleByte(0x8C);
        let end = self.para_style_codes_end(on)?;
        if self.tokens.iter_range(on..end).any(|t| t.is_paragraph_end() || Self::undo_mark(t).is_some()) {
            return None;
        }
        let Token::RawVariable(marker) = &self.tokens[on] else { return None };
        let packet = self.wpd_prefix.as_ref()?.packet_by_id(marker.style_marker()?.1?)?;
        let first_part = on + 1 + packet.parse_style_data()?.off_part1.len();
        if first_part >= end {
            return None;
        }
        let is_mark = |t: &Token| *t == Token::RawSingleByte(crate::refs::END_OF_ALIGNED_TEXT);
        let ret = (end..self.tokens.len()).find(|&i| !is_mark(&self.tokens[i]))?;
        if !self.tokens[ret].is_line_break() || !self.tokens[ret].is_paragraph_end() {
            return None;
        }
        let mut new: Vec<Token> = self.tokens.iter_range(on..first_part).cloned().collect();
        new.push(BESIDE_RETURN);
        new.extend(self.tokens.iter_range(end..ret + 1).cloned());
        new.push(BESIDE_RETURN);
        new.extend(self.tokens.iter_range(first_part..end).cloned());
        self.splice_tokens_raw(on, ret + 1, new);
        if self.cursor > ret {
            self.cursor += 2;
        } else if self.cursor > on {
            self.cursor = on;
        }
        Some(())
    }

    /// [`Self::hold_returns`] for the paragraph with the cursor.
    pub(super) fn hold_return_here(&mut self) {
        if let Some(start) = self.open_paragraph_style(self.leave_style_codes(self.cursor)) {
            if let Some(end) = self.next_style_end(start + 1, true) {
                self.hold_returns(end, end + 1);
            }
        }
    }

    /// WP 8.1 saves the heading that is being typed at the end of a text without its end codes and
    /// writes them with the next paragraph end. Writes them for the style that begins at `start`,
    /// if they are missing, at the end of the paragraph that holds `from`.
    fn finish_paragraph_style(&mut self, start: usize, from: usize) {
        if self.next_style_end(from, true).is_some() {
            return;
        }
        let close = self.end_codes_of_style(start);
        let mut at = from;
        while at < self.tokens.len() && !self.tokens[at].is_paragraph_end() {
            at = self.undo_text_end(at).unwrap_or(at + 1);
        }
        let len = close.len();
        self.splice_tokens_raw(at, at, close);
        if self.cursor > at {
            self.cursor += len;
        }
    }

    /// The style that the code at `at` names.
    fn style_of_code(&self, at: usize) -> Option<crate::wpd::StyleDefinition> {
        self.wpd_prefix.as_ref()?.packet_by_id(style_pid(&self.tokens[at])?)?.parse_style_data()
    }

    /// The end codes, from its packet, of the style that begins at `start`. None for a bullet: it
    /// has nothing to switch off, and its paragraph end is enough.
    fn end_codes_of_style(&self, start: usize) -> Vec<Token> {
        let is_bullet = self
            .para_style_codes_end(start)
            .is_some_and(|end| self.tokens.iter_range(start..end).any(is_typed_text));
        let style = self.style_of_code(start).filter(|_| !is_bullet);
        style.map(|style| RawVariableFunction::para_style_off_tokens(&style)).unwrap_or_default()
    }

    /// End the paragraph style that is open at the cursor and take it from the rest of its
    /// paragraph, as WP 8.1 does when a table is inserted there.
    pub(super) fn end_paragraph_style_here(&mut self) {
        let Some(start) = self.open_paragraph_style(self.cursor) else { return };
        self.finish_paragraph_style(start, self.cursor);
        let Some(end) = self.next_style_end(self.cursor, true) else { return };
        let Some(after) = self.para_style_codes_end(end) else { return };
        let text_start = self.para_style_codes_end(start).unwrap_or(start).min(self.cursor);
        // An item of a list without text is ended too: WP leaves its mark on a line above the table.
        let is_list = self.tokens.iter_range(start..text_start).any(is_typed_text);
        if !is_list && !self.tokens.iter_range(text_start..self.cursor).any(is_typed_text) {
            return;
        }
        let mut close = self.style_end_without_return(end..after);
        let ret: Vec<Token> =
            self.tokens.iter_range(end..after).filter(|t| t.is_paragraph_end()).cloned().collect();
        self.splice_tokens_raw(end, after, ret);
        close.push(Token::HardReturn);
        let (at, len) = (self.cursor, close.len());
        self.splice_tokens_raw(at, at, close);
        self.cursor += len;
        self.hold_returns(at, at + 1);
    }

    /// Extend or shrink `[lo, hi)` so that it does not split style codes. WP 8.1 may keep the
    /// paragraph's Hard Return inside the end codes; a boundary then goes to the side of it that
    /// it was on.
    pub(super) fn cover_style_codes(&self, lo: usize, hi: usize) -> (usize, usize) {
        if lo == hi {
            return (lo, hi);
        }
        let place = |pos: usize, is_lo: bool| {
            let Some(codes) = self.style_codes_around(pos) else { return pos };
            let before = match codes.clone().find(|&i| self.tokens[i].is_paragraph_end()) {
                Some(end) => pos <= end,
                None => is_lo,
            };
            if before { codes.start } else { codes.end }
        };
        let (lo, hi) = (place(lo, true), place(hi, false));
        (lo, hi.max(lo))
    }

    /// Style starts in `[lo, hi)` whose end is not in it, and the reverse, in document order.
    fn split_styles(&self, lo: usize, hi: usize) -> Vec<StyleHalf> {
        let mut open: Vec<StyleHalf> = Vec::new();
        let mut undo_depth = None;
        let mut i = lo;
        while i < hi {
            if let Some(mark) = Self::undo_mark(&self.tokens[i]) {
                let depth = undo_depth.get_or_insert_with(|| self.undo_depth_at(i));
                match mark {
                    0 => *depth += 1,
                    1 => *depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
            let half = match self.text_style_kind(i) {
                Some(StyleMarkerKind::ParaBeginOn1) => Some((true, true)),
                Some(StyleMarkerKind::ParaEndOn) => Some((false, true)),
                Some(StyleMarkerKind::CharBeginOn) => Some((true, false)),
                Some(StyleMarkerKind::CharEndOn) => Some((false, false)),
                _ => None,
            };
            let codes = half.and_then(|h| Some((h, self.style_codes_end(i)?)));
            let Some(((is_start, is_para), end)) = codes.filter(|c| c.1 <= hi) else {
                i += 1;
                continue;
            };
            if *undo_depth.get_or_insert_with(|| self.undo_depth_at(i)) > 0 {
                i += 1;
                continue;
            }
            let start = open.iter().rposition(|h| h.is_para == is_para && h.is_start);
            match start.filter(|_| !is_start) {
                Some(start) => drop(open.remove(start)),
                None => open.push(StyleHalf { range: i..end, is_start, is_para }),
            }
            i = end;
        }
        open
    }

    /// First token of the codes that end a style of the given type open at `from`.
    fn next_style_end(&self, from: usize, is_para: bool) -> Option<usize> {
        let (start, end) = if is_para {
            (StyleMarkerKind::ParaBeginOn1, StyleMarkerKind::ParaEndOn)
        } else {
            (StyleMarkerKind::CharBeginOn, StyleMarkerKind::CharEndOn)
        };
        let mut i = from;
        let mut nested = 0usize;
        while i < self.tokens.len() {
            if let Some(after) = self.undo_text_end(i) {
                i = after;
                continue;
            }
            match self.text_style_kind(i) {
                Some(kind) if kind == start && is_para => return None,
                Some(kind) if kind == start => nested += 1,
                Some(kind) if kind == end && nested == 0 => return Some(i),
                Some(kind) if kind == end => nested -= 1,
                _ => {}
            }
            i += 1;
        }
        None
    }

    /// Whether a style of the given type is open just before token `pos`.
    fn style_open_at(&self, pos: usize, is_para: bool) -> bool {
        let half = |i: usize| match self.text_style_kind(i) {
            Some(StyleMarkerKind::ParaBeginOn1) if is_para => Some(true),
            Some(StyleMarkerKind::ParaEndOn) if is_para => Some(false),
            Some(StyleMarkerKind::CharBeginOn) if !is_para => Some(true),
            Some(StyleMarkerKind::CharEndOn) if !is_para => Some(false),
            _ => None,
        };
        let mut undo_depth = self.undo_depth_at(pos);
        let mut nested = 0usize;
        for i in (self.min_cursor()..pos).rev() {
            match Self::undo_mark(&self.tokens[i]) {
                Some(0) => undo_depth = undo_depth.saturating_sub(1),
                Some(1) => undo_depth += 1,
                _ if undo_depth > 0 => {}
                _ => match half(i) {
                    Some(is_start) if is_para || is_start && nested == 0 => return is_start,
                    Some(true) => nested -= 1,
                    Some(false) => nested += 1,
                    None => {}
                },
            }
        }
        false
    }

    /// Complete the `keep` list of a deletion of `[lo, hi)` for styles and tables that lie partly
    /// outside. Returns tokens to put in place of a range at or after `hi`: the end codes of a
    /// paragraph style that now also covers the paragraph joined to it.
    pub(super) fn keep_split_groups(
        &self,
        lo: usize,
        hi: usize,
        keep: &mut [bool],
    ) -> Option<(Range<usize>, Vec<Token>)> {
        let table_codes = self.split_table_codes(lo, hi, true);
        for &i in &table_codes {
            keep[i - lo] = true;
        }
        for pair in self.split_code_pairs(lo, hi) {
            for i in pair.on.chain(pair.off).filter(|i| (lo..hi).contains(i)) {
                keep[i - lo] = true;
            }
        }
        let mut set = |half: &StyleHalf, value: bool| {
            for i in half.range.clone() {
                let tok = &self.tokens[i];
                let is_bullet = half.is_start && half.is_para;
                if Self::undo_mark(tok).is_none() && (is_bullet || !is_typed_text(tok)) {
                    keep[i - lo] = value;
                }
            }
        };
        let mut para_end: Option<StyleHalf> = None;
        let mut para_start: Option<StyleHalf> = None;
        for half in self.split_styles(lo, hi) {
            let paired = if half.is_start {
                // A new bullet has no end codes until it is saved: its paragraph end closes it.
                let mut rest = half.range.end..hi;
                self.next_style_end(hi, half.is_para).is_some()
                    || half.is_para && !rest.any(|i| self.tokens[i].is_paragraph_end())
            } else {
                self.style_open_at(lo, half.is_para)
            };
            set(&half, paired);
            if paired && half.is_para {
                let slot = if half.is_start { &mut para_start } else { &mut para_end };
                *slot = Some(half);
            }
        }
        let para_end = para_end?;
        if table_codes.iter().any(|&i| i > para_end.range.start) {
            return None;
        }
        // The two paragraphs become one, in the style of the first.
        set(&para_end, false);
        let mut close = self.style_end_without_return(para_end.range.clone());
        let at = match para_start {
            Some(start) => {
                set(&start, false);
                match self.next_style_end(hi, true) {
                    Some(end_codes) => end_codes..self.style_codes_end(end_codes)?,
                    None => self.joined_paragraph_end(hi),
                }
            }
            None => self.joined_paragraph_end(hi),
        };
        close.extend(self.tokens.iter_range(at.clone()).filter(|t| t.is_paragraph_end()).cloned());
        Some((at, close))
    }

    /// The end codes `codes` of a paragraph style without the Hard Return WP may keep in them.
    fn style_end_without_return(&self, codes: Range<usize>) -> Vec<Token> {
        let has_return = codes.clone().any(|i| self.tokens[i].is_paragraph_end());
        self.tokens
            .iter_range(codes)
            .filter(|t| {
                !matches!(t, Token::RawSingleByte(_)) && !t.is_line_break()
                    && !is_typed_text(t)
                    && Self::undo_mark(t).is_none()
            })
            .map(|t| match t {
                Token::RawVariable(v) if has_return && v.subgroup == 0x08 && v.body.len() >= 8 => {
                    let pid = v.prefix_ids().first().copied().unwrap_or(0);
                    let hash = u16::from_le_bytes([v.body[6], v.body[7]]);
                    Token::RawVariable(RawVariableFunction::style_para_end_on(pid, hash))
                }
                t => t.clone(),
            })
            .collect()
    }

    /// Where the paragraph that continues at `from` ends, or its text meets a table or a style. A
    /// style that begins at `from` itself is that of a paragraph which loses it.
    fn joined_paragraph_end(&self, from: usize) -> Range<usize> {
        let mut i = from;
        let (mut second, mut text) = (false, false);
        while let Some(tok) = self.tokens.get(i) {
            if let Some(after) = self.undo_text_end(i) {
                i = after;
                continue;
            }
            match self.style_kind(i) {
                Some(StyleMarkerKind::ParaBeginOn1) if !second && !text => {
                    second = true;
                    i = self.para_style_codes_end(i).unwrap_or(i + 1);
                    continue;
                }
                Some(StyleMarkerKind::ParaBeginOn1) => break,
                Some(StyleMarkerKind::ParaEndOn) if second => break,
                _ => {}
            }
            if tok.is_paragraph_end() || is_table_code(tok) || *tok == TABLE_HARD_RETURN {
                break;
            }
            text |= is_typed_text(tok);
            i += 1;
        }
        i..i
    }

    /// Table codes in `[lo, hi)` of tables that lie partly outside. With `only_complete`, codes
    /// that do not belong to a table with both a start and an end are left out.
    fn split_table_codes(&self, lo: usize, hi: usize, only_complete: bool) -> Vec<usize> {
        let mut codes: Vec<usize> = Vec::new();
        // Positions in `codes` where the tables open at this point start.
        let mut open: Vec<usize> = Vec::new();
        let mut ends_outer = 0;
        // Rows that WP keeps for its own undo are not part of the table.
        let mut undo = UndoText::at_depth(self.undo_depth_at(lo));
        for (off, tok) in self.tokens.iter_range(lo..hi).enumerate() {
            if undo.hides(tok) || !is_table_code(tok) {
                continue;
            }
            let Token::RawVariable(v) = tok else { continue };
            codes.push(lo + off);
            if v.is_table_def_on() {
                let mut first = codes.len() - 1;
                let is_meta = |i: usize| {
                    matches!(&self.tokens[i], Token::RawVariable(v) if v.table_pro_meta().is_some())
                };
                if first > 0 && codes[first - 1] + 1 == codes[first] && is_meta(codes[first - 1]) {
                    first -= 1;
                }
                open.push(first);
            } else if v.is_table_off() {
                match open.pop() {
                    Some(first) => codes.truncate(first),
                    None => ends_outer = codes.len(),
                }
            }
        }
        if !only_complete || codes.is_empty() {
            return codes;
        }
        // Tables open at `lo`, and tables that end after `hi` without starting there.
        let def = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_table_def_on());
        let off = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_table_off());
        let mut undo_before = UndoText::default();
        let before = self.tokens.iter_range(0..lo).fold(0usize, |d, t| {
            if undo_before.hides(t) {
                d
            } else if def(t) {
                d + 1
            } else {
                d.saturating_sub(usize::from(off(t)))
            }
        });
        let mut depth = 0usize;
        let ends_after = self.tokens.iter_range(hi..self.tokens.len()).any(|t| {
            if undo.hides(t) {
                return false;
            }
            if def(t) {
                depth += 1;
            } else if off(t) {
                if depth == 0 {
                    return true;
                }
                depth -= 1;
            }
            false
        });
        let starts = open.first().copied().unwrap_or(codes.len());
        let mut kept = codes;
        if !ends_after {
            // Neither tables that start here nor codes after the last table end have an end.
            kept.truncate(if before > 0 { ends_outer.min(starts) } else { 0 });
        } else if before == 0 {
            kept.drain(..starts);
        }
        kept
    }

    /// The merge commands with parameters, in the order of their ends. Codes without their other
    /// half are left out.
    fn merge_pairs(&self) -> Vec<CodePair> {
        let is = |i: usize, byte: u8| self.tokens.get(i) == Some(&Token::RawSingleByte(byte));
        let mut undo = UndoText::default();
        let mut open: Vec<(u8, usize)> = Vec::new();
        let mut pairs = Vec::new();
        for (i, tok) in self.tokens.iter_range(0..self.tokens.len()).enumerate() {
            if undo.hides(tok) {
                continue;
            }
            let Token::RawVariable(v) = tok else { continue };
            match v.merge_code() {
                Some(MergeCode::On(command)) => open.push((command, i)),
                Some(MergeCode::Off(command)) => {
                    let Some(at) = open.iter().rposition(|o| o.0 == command) else { continue };
                    let on = open[at].1;
                    open.truncate(at);
                    let hidden = on + 2 < i && is(on + 1, HIDDEN_TEXT_ON) && is(i - 1, HIDDEN_TEXT_OFF);
                    let extra = usize::from(hidden);
                    pairs.push(CodePair {
                        on: on..on + 1 + extra,
                        off: i - extra..i + 1,
                        completes: true,
                    });
                }
                _ => {}
            }
        }
        pairs
    }

    /// Links, marks, generated text and subdocuments, in the order of their ends. Codes without
    /// their other half are left out.
    fn reference_pairs(&self) -> Vec<CodePair> {
        let mut undo = UndoText::default();
        // Starts by their kind and, for subdocuments, the packet both ends name.
        let mut open: BTreeMap<(u8, u8, u16), Vec<Range<usize>>> = BTreeMap::new();
        let mut pairs = Vec::new();
        for (i, tok) in self.tokens.iter_range(0..self.tokens.len()).enumerate() {
            if undo.hides(tok) {
                continue;
            }
            let Token::RawVariable(v) = tok else { continue };
            let Some((group, on, is_on)) = v.enclosing_pair() else { continue };
            let is_link = (group, on) == (0xD4, 0x34);
            let codes = match is_link {
                true => i..self.expansion_end(i).unwrap_or(i + 1),
                false => i..i + 1,
            };
            let subdoc = (group, on) == (0xD4, 0x0E);
            let pid = if subdoc { v.prefix_ids().first().copied().unwrap_or(0) } else { 0 };
            let starts = open.entry((group, on, pid)).or_default();
            if is_on {
                starts.push(codes);
            } else if let Some(start) = starts.pop() {
                pairs.push(CodePair { on: start, off: codes, completes: !is_link && !subdoc });
            }
        }
        pairs
    }

    /// The start and end of each highlighted text. Highlights do not nest in WP 8.1.
    fn highlight_pairs(&self) -> Vec<CodePair> {
        let mut undo = UndoText::default();
        let mut open = None;
        let mut pairs = Vec::new();
        for (i, tok) in self.tokens.iter_range(0..self.tokens.len()).enumerate() {
            match tok {
                _ if undo.hides(tok) => {}
                Token::RawFixed { code: HIGHLIGHT_ON, .. } => open = Some(i),
                Token::RawFixed { code: HIGHLIGHT_OFF, .. } => {
                    if let Some(on) = open.take() {
                        pairs.push(CodePair { on: on..on + 1, off: i..i + 1, completes: true });
                    }
                }
                _ => {}
            }
        }
        pairs
    }

    /// The highlighted text at token boundary `pos`, without its codes.
    pub fn highlight_at(&self, pos: usize) -> Option<Range<usize>> {
        let pairs = self.highlight_pairs();
        pairs.into_iter().map(|p| p.on.end..p.off.start).find(|r| r.start <= pos && pos <= r.end)
    }

    /// Highlight `[start, end)` in `rgb` at `shade` percent, or with `None` take highlighting away
    /// from it, as WP 8.1's Tools > Highlight does.
    pub fn set_highlight(&mut self, start: usize, end: usize, color: Option<([u8; 3], u8)>) {
        let shift = self.ensure_initial_codes();
        let (min, len) = (self.min_cursor(), self.tokens.len());
        let lo = start.min(end).saturating_add(shift).clamp(min, len);
        let hi = start.max(end).saturating_add(shift).clamp(min, len);
        let (lo, hi) = self.cover_whole_units(lo, hi);
        let (lo, hi) = self.cover_style_codes(lo, hi);
        for (lo, hi) in self.cell_parts(lo, hi).into_iter().rev() {
            if lo < hi {
                self.set_highlight_in_part(lo, hi, color);
            }
        }
    }

    fn set_highlight_in_part(&mut self, lo: usize, hi: usize, color: Option<([u8; 3], u8)>) {
        let is = |i: usize, code: u8| matches!(self.tokens.get(i), Some(Token::RawFixed { code: c, .. }) if *c == code);
        // A highlight that starts or ends exactly here is replaced, not left empty.
        let lo = if lo > self.min_cursor() && is(lo - 1, HIGHLIGHT_ON) { lo - 1 } else { lo };
        let hi = if is(hi, HIGHLIGHT_OFF) { hi + 1 } else { hi };
        let code = |code: u8, payload: &[u8]| Token::RawFixed { code, payload: payload.to_vec().into() };
        let around = |at: usize, pairs: &[CodePair]| {
            let pair = pairs.iter().find(|p| p.on.start < at && at <= p.off.start)?;
            match &self.tokens[pair.on.start] {
                Token::RawFixed { payload, .. } => Some(payload.clone()),
                _ => None,
            }
        };
        let pairs = self.highlight_pairs();
        let (before, after) = (around(lo, &pairs), around(hi, &pairs));
        let mut new: Vec<Token> = Vec::with_capacity(hi - lo + 4);
        new.extend(before.as_ref().map(|p| code(HIGHLIGHT_OFF, p)));
        let payload = color.map(|([r, g, b], shade)| [r, g, b, shade.min(100)]);
        new.extend(payload.as_ref().map(|p| code(HIGHLIGHT_ON, p)));
        let added = new.len();
        let mut cursor = self.cursor.min(hi).max(lo) - lo + added;
        let mut undo = UndoText::at_depth(self.undo_depth_at(lo));
        for (i, tok) in self.tokens.iter_range(lo..hi).enumerate() {
            let is_highlight = matches!(tok, Token::RawFixed { code: HIGHLIGHT_ON | HIGHLIGHT_OFF, .. });
            if !undo.hides(tok) && is_highlight {
                cursor -= usize::from(lo + i < self.cursor);
            } else {
                new.push(tok.clone());
            }
        }
        new.extend(payload.as_ref().map(|p| code(HIGHLIGHT_OFF, p)));
        new.extend(after.as_ref().map(|p| code(HIGHLIGHT_ON, p)));
        let cursor = match self.cursor {
            c if c < lo => c,
            c if c > hi => c + new.len() - (hi - lo),
            _ => lo + cursor,
        };
        self.splice_tokens_raw(lo, hi, new);
        self.cursor = cursor;
    }

    /// Pairs with codes in `[lo, hi)` and also outside.
    fn split_code_pairs(&self, lo: usize, hi: usize) -> Vec<CodePair> {
        let mut pairs = self.merge_pairs();
        pairs.extend(self.reference_pairs());
        pairs.extend(self.highlight_pairs());
        pairs.sort_by_key(|p| p.off.start);
        pairs.retain(|p| {
            let codes = || p.on.clone().chain(p.off.clone());
            codes().any(|i| (lo..hi).contains(&i)) && !codes().all(|i| (lo..hi).contains(&i))
        });
        pairs
    }

    /// If token `pos` is one of the two codes of a merge command, delete both, leaving the
    /// parameters, and return the token that was at `pos`.
    pub(super) fn delete_merge_command_at(&mut self, pos: usize) -> Option<Token> {
        let removed = match self.tokens.get(pos)? {
            Token::RawVariable(v) if v.merge_code().is_some() => self.tokens[pos].clone(),
            Token::RawSingleByte(HIDDEN_TEXT_ON | HIDDEN_TEXT_OFF) => self.tokens[pos].clone(),
            _ => return None,
        };
        let has_pos = |p: &CodePair| p.on.contains(&pos) || p.off.contains(&pos);
        let pair = self.merge_pairs().into_iter().find(has_pos)?;
        self.cursor = if pair.on.contains(&pos) { pair.on.start } else { pair.off.start - pair.on.len() };
        self.splice_tokens_raw(pair.off.start, pair.off.end, Vec::new());
        self.splice_tokens_raw(pair.on.start, pair.on.end, Vec::new());
        Some(removed)
    }

    /// If token `pos` is one of the codes around a mark, generated text or subdocument, delete
    /// both, leaving the text between them, and return the token that was at `pos`.
    pub(super) fn delete_mark_at(&mut self, pos: usize) -> Option<Token> {
        let removed = self.tokens.get(pos)?.clone();
        let pairs = match &removed {
            Token::RawVariable(v) if v.enclosing_pair().is_some() => self.reference_pairs(),
            Token::RawFixed { code: HIGHLIGHT_ON | HIGHLIGHT_OFF, .. } => self.highlight_pairs(),
            _ => return None,
        };
        let has_pos = |p: &CodePair| p.on.contains(&pos) || p.off.contains(&pos);
        let pair = pairs.into_iter().find(has_pos)?;
        self.cursor = if pair.on.contains(&pos) { pair.on.start } else { pair.off.start - pair.on.len() };
        self.splice_tokens_raw(pair.off.start, pair.off.end, Vec::new());
        self.splice_tokens_raw(pair.on.start, pair.on.end, Vec::new());
        Some(removed)
    }

    /// `[lo, hi)` for the clipboard: attributes stay, but codes of styles, tables, links and
    /// subdocuments that lie partly outside do not. Merge commands and marks that start in it are
    /// completed.
    pub(super) fn tokens_without_split_groups(&self, lo: usize, hi: usize, out: &mut impl FnMut(Token)) {
        let mut styles = self.split_styles(lo, hi);
        // A bullet can lack its end codes; the heading that WP saved without them gives attributes only.
        let is_bullet = |half: &StyleHalf| half.is_para && self.tokens.iter_range(half.range.clone()).any(is_typed_text);
        styles.retain(|half| !half.is_start || !is_bullet(half) || self.next_style_end(hi, half.is_para).is_some());
        let pairs = self.split_code_pairs(lo, hi);
        let (completed, dropped): (Vec<_>, Vec<_>) =
            // The marks of a style go with its codes.
            pairs.iter().partition(|p| {
                p.completes && lo <= p.on.start && p.on.end <= hi && !styles.iter().any(|h| h.range.contains(&p.on.start))
            });
        let left_out: BTreeSet<usize> = completed
            .iter()
            .flat_map(|p| p.off.clone())
            .chain(dropped.iter().flat_map(|p| p.on.clone().chain(p.off.clone())))
            .collect();
        let mut table_codes = self.split_table_codes(lo, hi, false).into_iter().peekable();
        let splits_table = table_codes.peek().is_some();
        let mut undo = UndoText::at_depth(self.undo_depth_at(lo));
        let mut text = TableText::new();
        // The end of what was copied, which the text of a table can still change.
        let mut held: Vec<Token> = Vec::new();
        for i in lo..hi {
            let tok = &self.tokens[i];
            if undo.hides(tok) && splits_table && is_table_code(tok) {
                continue;
            }
            if table_codes.next_if_eq(&i).is_some() {
                if let Token::RawVariable(v) = tok {
                    text.replace(v, &mut held);
                }
                continue;
            }
            // The end of a link also ends its underline.
            if left_out.contains(&i) && !matches!(tok, Token::AttrOff(_)) {
                continue;
            }
            if let Some(half) = styles.iter().find(|h| h.range.contains(&i)) {
                let is_text = !half.is_start && tok.is_paragraph_end()
                    || !(half.is_start && half.is_para) && is_typed_text(tok);
                let is_attr = matches!(tok, Token::AttrOn(_) | Token::AttrOff(_));
                if !is_text && !is_attr && Self::undo_mark(tok).is_none() {
                    continue;
                }
            }
            text.see(tok);
            held.drain(..).for_each(&mut *out);
            held.push(tok.clone());
        }
        held.into_iter().for_each(&mut *out);
        for pair in completed {
            self.tokens.iter_range(pair.off.clone()).cloned().for_each(&mut *out);
        }
    }

    /// If the token before `pos` belongs to the structure of a table, the position before that
    /// code: Backspace moves there and deletes nothing.
    pub(super) fn step_over_table_code_backward(&self, pos: usize) -> Option<usize> {
        let is_code = |i: usize| i > self.min_cursor() && is_table_code(&self.tokens[i - 1]);
        if !is_code(pos) || self.split_table_codes(pos - 1, pos, true).is_empty() {
            return None;
        }
        let mut at = pos;
        while is_code(at) && is_table_detail(&self.tokens[at - 1]) {
            at -= 1;
        }
        let is_marker = |i: usize| matches!(&self.tokens[i], Token::RawVariable(v)
            if v.group == 0xD0 && !v.is_table_off());
        if is_code(at) {
            let marker = is_marker(at - 1);
            at -= 1;
            // The table definition and its first row are stepped over together.
            while marker && is_code(at) && matches!(&self.tokens[at - 1], Token::RawVariable(v)
                if v.group != 0xD0 && !is_table_detail(&self.tokens[at - 1]))
            {
                at -= 1;
            }
        }
        Some(at)
    }

    /// Backspace or Delete when the next token in that direction is one of the end codes of a
    /// paragraph style that hold the paragraph's Hard Return. Those codes count as the Hard Return:
    /// deleting it joins the next paragraph. From their other side the deletion starts again at
    /// their near side, where there can be undo text or other codes. `None` if there are no such codes.
    pub(super) fn delete_return_in_style_codes(&mut self, backward: bool) -> Option<Option<Token>> {
        let inner = if backward { self.cursor - 1 } else { self.cursor + 1 };
        let codes = self
            .style_codes_around(self.cursor)
            .or_else(|| self.style_codes_around(inner))?;
        let end = codes.clone().find(|&i| self.tokens[i].is_paragraph_end())?;
        if backward && self.cursor <= end {
            self.cursor = codes.start;
            if codes.start <= self.min_cursor() {
                return Some(None);
            }
            return Some(self.delete_backward());
        }
        if !backward && self.cursor > end {
            self.cursor = codes.end;
            if codes.end >= self.tokens.len() {
                return Some(None);
            }
            return Some(self.delete_forward());
        }
        let removed = self.tokens.get(end).cloned();
        self.delete_range(codes.start, codes.end);
        Some(removed)
    }

    /// Where Delete at `pos` works: behind details of the cell the cursor is in. `None` if the
    /// next code belongs to the structure of a table, which Delete does not remove.
    pub(super) fn skip_table_codes_forward(&self, mut pos: usize) -> Option<usize> {
        let in_table = |i: usize| {
            self.tokens.get(i).is_some_and(is_table_code)
                && !self.split_table_codes(i, i + 1, true).is_empty()
        };
        while in_table(pos) {
            if !is_table_detail(&self.tokens[pos]) {
                return None;
            }
            pos += 1;
        }
        Some(pos)
    }
}
