//! Families of an outline: an item with all that stands under it. WP 8.1 hides a paragraph by taking it
//! out of the text into a packet (type `0x08`), and leaves `D4 10`, `D4 46` and `D4 11` in its place. The
//! codes were read from files of the live program (docs/re/42-menu-gate.md).

use super::Document;
use crate::codes::{RawVariableFunction, Token};
use std::ops::Range;

/// What `D4 10` has for text that is no item of the outline.
const BODY: u8 = 8;

/// A paragraph of the text, or a hidden one.
#[derive(Debug, Clone)]
struct Paragraph {
    range: Range<usize>,
    /// 0 to 7 for an item, [`BODY`] for other text.
    level: u8,
    /// The packet with its text.
    hidden: Option<u16>,
}

fn hidden_level(t: &Token) -> Option<u8> {
    let Token::RawVariable(v) = t else { return None };
    if (v.group, v.subgroup) != (0xD4, 0x10) {
        return None;
    }
    let (data, _) = v.non_deletable_and_deletable()?;
    // FF FF is for the rest of a cell with a fixed height.
    data.first().copied().filter(|l| *l <= BODY)
}

impl RawVariableFunction {
    /// The packet of a paragraph that an outline hides.
    pub fn hidden_paragraph_pid(&self) -> Option<u16> {
        ((self.group, self.subgroup) == (0xD4, 0x46)).then(|| self.prefix_ids().first().copied()).flatten()
    }
}

impl Document {
    fn outline_paragraphs(&self) -> Vec<Paragraph> {
        let tokens = self.tokens();
        let (mut out, mut i) = (Vec::new(), self.min_cursor());
        while i < tokens.len() {
            if let Some(level) = hidden_level(&tokens[i]) {
                let pid = match tokens.get(i + 1).map(|t| t.clone()) {
                    Some(Token::RawVariable(v)) => v.hidden_paragraph_pid(),
                    _ => None,
                };
                if pid.is_some() {
                    let closes = matches!(tokens.get(i + 2).map(|t| t.clone()), Some(Token::RawVariable(v)) if (v.group, v.subgroup) == (0xD4, 0x11));
                    let end = i + 2 + usize::from(closes);
                    out.push(Paragraph { range: i..end, level, hidden: pid });
                    i = end;
                    continue;
                }
            }
            let start = i;
            let mut level = BODY;
            while i < tokens.len() {
                if i > start && hidden_level(&tokens[i]).is_some() {
                    break;
                }
                let t = tokens[i].clone();
                i += 1;
                match &t {
                    Token::RawVariable(v) if level == BODY => level = v.outline_item_on().map_or(level, |l| l - 1),
                    _ => {}
                }
                if t.is_paragraph_end() {
                    break;
                }
            }
            out.push(Paragraph { range: start..i, level, hidden: None });
        }
        out
    }

    /// The item at the cursor and where its family ends, as places in `all`.
    fn outline_family(&self, all: &[Paragraph]) -> Option<Range<usize>> {
        let cursor = self.cursor();
        let at = all.iter().rposition(|p| p.range.start <= cursor && p.hidden.is_none())?;
        // Text under an item belongs to it.
        let item = all[..=at].iter().rposition(|p| p.level != BODY && p.hidden.is_none())?;
        let level = all[item].level;
        let end = all[item + 1..].iter().position(|p| p.level <= level).map_or(all.len(), |n| item + 1 + n);
        Some(item..end)
    }

    /// Codes of tables, columns and notes stay in the text: they belong to more than their paragraph.
    fn can_hide(&self, p: &Paragraph) -> bool {
        p.hidden.is_none()
            && !p.range.is_empty()
            // Hidden text is kept in the form of the file, which has no place for some letters.
            && !p.range.clone().any(|i| matches!(self.tokens()[i], Token::Char(c) if !crate::wpd::has_a_place(c)))
            && p.range.clone().all(|i| {
                let t = self.tokens()[i].clone();
                !matches!(&t, Token::HardPage)
                    && !matches!(&t, Token::RawVariable(v)
                        if v.is_table_cell() || v.is_table_row() || v.is_table_off() || v.is_hard_page()
                            || matches!((v.group, v.subgroup), (0xD4, 0x2A..=0x2C) | (0xD2, 0x02) | (0xD3, 0x0E)))
            })
    }

    /// Hide or show each paragraph `which` chooses. Returns whether something changed.
    fn change_hidden(&mut self, all: &[Paragraph], hide: bool, which: impl Fn(usize, &Paragraph) -> bool) -> bool {
        let keep = self.cursor();
        let (mut changed, mut cursor) = (false, keep);
        // From the end, so that the places in front stay right.
        for (i, p) in all.iter().enumerate().rev() {
            if !which(i, p) || (hide && !self.can_hide(p)) || (!hide && p.hidden.is_none()) {
                continue;
            }
            let new = if hide {
                let text: Vec<Token> = p.range.clone().map(|i| self.tokens()[i].clone()).collect();
                let pid = self.wpd_prefix_for_edit().add_subdocument_packet(&text);
                self.note_prefix_mutated();
                let [a, b] = pid.to_le_bytes();
                let code = |sub, body: Vec<u8>| Token::RawVariable(RawVariableFunction::new(0xD4, sub, body));
                vec![code(0x10, vec![0x03, 0x02, 0x00, p.level, p.level]), code(0x46, vec![0x80, 1, a, b, 0, 0]), code(0x11, vec![0x03, 0, 0])]
            } else {
                let Some(text) = p.hidden.and_then(|pid| self.subdocument_tokens(pid)) else { continue };
                text
            };
            let (len, was) = (new.len(), p.range.len());
            self.splice_tokens_raw(p.range.start, p.range.end, new);
            if cursor >= p.range.end {
                cursor = cursor - was + len;
            } else if cursor > p.range.start {
                cursor = p.range.start;
            }
            changed = true;
        }
        self.set_cursor(cursor);
        if changed {
            self.renumber_outline_items();
        }
        changed
    }

    /// Hide Family: what stands under the item at the cursor.
    pub fn hide_outline_family(&mut self) -> bool {
        let all = self.outline_paragraphs();
        let Some(family) = self.outline_family(&all) else { return false };
        self.change_hidden(&all, true, |i, _| i > family.start && i < family.end)
    }

    /// Show Family: all hidden paragraphs under the item at the cursor.
    pub fn show_outline_family(&mut self) -> bool {
        let all = self.outline_paragraphs();
        let Some(family) = self.outline_family(&all) else { return false };
        self.change_hidden(&all, false, |i, _| i > family.start && i < family.end)
    }

    /// Show/Hide Body Text: text of the outline that is no item.
    pub fn toggle_outline_body_text(&mut self) -> bool {
        let all = self.outline_paragraphs();
        let Some(first) = all.iter().position(|p| p.level != BODY) else { return false };
        let hide = !all.iter().any(|p| p.level == BODY && p.hidden.is_some());
        self.change_hidden(&all, hide, |i, p| i > first && p.level == BODY)
    }

    /// Show Outline Levels: the items of the first `levels` levels, and what belongs to them without an
    /// item of a deeper level between. 0 hides all items.
    pub fn show_outline_levels(&mut self, levels: u8) -> bool {
        let all = self.outline_paragraphs();
        let shown = self.change_hidden(&all, false, |_, p| p.hidden.is_some());
        let all = self.outline_paragraphs();
        let mut under_hidden = false;
        let hide: Vec<bool> = all
            .iter()
            .map(|p| {
                if p.level != BODY {
                    under_hidden = p.level >= levels;
                }
                under_hidden
            })
            .collect();
        self.change_hidden(&all, true, |i, _| hide[i]) || shown
    }

    /// Move the item at the cursor with its family in front of the one before it, or behind the next.
    pub fn move_outline_family(&mut self, up: bool) -> bool {
        let all = self.outline_paragraphs();
        let Some(family) = self.outline_family(&all) else { return false };
        let level = all[family.start].level;
        let (a, b) = if up {
            // The item before it on the same level, unless a higher one is between.
            let before = all[..family.start].iter().enumerate().rev().find(|(_, p)| p.level <= level).filter(|(_, p)| p.level == level);
            let Some((start, _)) = before else { return false };
            (start..family.start, family)
        } else {
            if all.get(family.end).is_none_or(|p| p.level != level) {
                return false;
            }
            let end = all[family.end + 1..].iter().position(|p| p.level <= level).map_or(all.len(), |n| family.end + 1 + n);
            (family.clone(), family.end..end)
        };
        let places = |r: &Range<usize>| all[r.start].range.start..all[r.end - 1].range.end;
        let (first, second) = (places(&a), places(&b));
        if !self.has_whole_tables(first.clone()) || !self.has_whole_tables(second.clone()) {
            return false;
        }
        let taken = |r: &Range<usize>| -> Vec<Token> { r.clone().map(|i| self.tokens()[i].clone()).collect() };
        let (mut front, mut back) = (taken(&second), taken(&first));
        // The codes that start the outline, its definition and its first numbers, stay in front of it.
        let heads = back.iter().take_while(|t| matches!(t, Token::RawVariable(v) if v.outline_define().is_some() || v.para_number_set().is_some())).count();
        let head: Vec<Token> = back.drain(..heads).collect();
        // The last paragraph of the document has no end: it gets that of the other one.
        if !front.last().is_some_and(Token::is_paragraph_end) && hidden_end(&front).is_none() {
            if back.last().is_some_and(Token::is_paragraph_end) {
                front.extend(back.pop());
            } else {
                return false;
            }
        }
        let cursor = if up { first.start + heads } else { first.start + heads + front.len() };
        front.extend(back);
        self.splice_tokens_raw(first.start, second.end, head.into_iter().chain(front).collect());
        self.set_cursor(cursor);
        self.renumber_outline_items();
        true
    }

    /// Whether no table begins or ends in the middle of `range`, and no cell of one that began before it.
    fn has_whole_tables(&self, range: Range<usize>) -> bool {
        let mut inside = false;
        for t in self.tokens().iter_range(range) {
            let Token::RawVariable(v) = t else { continue };
            if v.is_table_def_on() {
                inside = true;
            } else if (v.is_table_cell() || v.is_table_row() || v.is_table_off()) && !inside {
                return false;
            } else if v.is_table_off() {
                inside = false;
            }
        }
        !inside
    }

    /// QuickSum: the formula WP writes into the cell of the cursor, for the numbers above it or, if there is
    /// none right above, for those to the left.
    pub fn quick_sum_formula(&self) -> Option<String> {
        let ctx = self.table_context_at_cursor()?;
        let number = |r: usize, c: usize| {
            let start = self.find_table_cell(&cell_name(r, c))?;
            let inside = |t: &Token| !matches!(t, Token::RawVariable(v) if v.is_table_cell() || v.is_table_row() || v.is_table_off());
            let text: String = (start..self.tokens().len()).map(|i| self.tokens()[i].clone()).take_while(inside).filter_map(|t| t.to_plain_text()).collect();
            crate::table_formula::parse_numeric_cell_text(&text)
        };
        let (row, col) = (ctx.row, ctx.col);
        let above = (0..row).rev().take_while(|&r| number(r, col).is_some()).last();
        if let Some(top) = above {
            return Some(format!("SUM({}:{})", cell_name(top, col), cell_name(row - 1, col)));
        }
        let left = (0..col).rev().take_while(|&c| number(row, c).is_some()).last()?;
        Some(format!("SUM({}:{})", cell_name(row, left), cell_name(row, col - 1)))
    }
}

/// `A1`, `AA12`.
fn cell_name(row: usize, col: usize) -> String {
    let letter = |n: usize| char::from(b'A' + (n % 26) as u8);
    let first = (col >= 26).then(|| letter(col / 26 - 1));
    first.into_iter().chain([letter(col)]).collect::<String>() + &(row + 1).to_string()
}

/// A family that ends with a hidden paragraph has its end in the packet.
fn hidden_end(tokens: &[Token]) -> Option<()> {
    matches!(tokens.last(), Some(Token::RawVariable(v)) if (v.group, v.subgroup) == (0xD4, 0x11)).then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline() -> Document {
        let mut doc = Document::new();
        for (i, (level, text)) in [(1, "First"), (2, "Under"), (0, "Body"), (1, "Second"), (2, "Below")].into_iter().enumerate() {
            if i > 0 {
                doc.insert_token(Token::HardReturn);
            }
            if level > 0 {
                doc.insert_outline_item(level, false, "");
            }
            doc.insert_str(text);
        }
        doc.move_cursor_doc_start();
        doc
    }

    fn words(doc: &Document) -> Vec<String> {
        doc.plain_text().lines().map(|l| l.chars().filter(|c| c.is_alphabetic()).collect::<String>()).collect()
    }

    #[test]
    fn a_family_is_hidden_kept_in_the_file_and_shown_again() {
        let mut doc = outline();
        let before = doc.to_wpd_bytes();
        let all = doc.plain_text();
        assert!(doc.hide_outline_family());
        assert!(!doc.plain_text().contains("Under") && !doc.plain_text().contains("Body") && doc.plain_text().contains("Below"));
        let mut again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        again.move_cursor_doc_start();
        assert!(again.show_outline_family());
        assert_eq!(again.plain_text(), all);
        assert!(!again.show_outline_family());
        assert_eq!(Document::from_wpd_bytes(&before).unwrap().plain_text(), all);
    }

    #[test]
    fn levels_and_body_text() {
        let mut doc = outline();
        assert!(doc.show_outline_levels(1));
        assert!(!doc.plain_text().contains("Body") && !doc.plain_text().contains("Below"));
        assert!(doc.show_outline_levels(8));
        assert!(doc.plain_text().contains("Body"));
        assert!(doc.toggle_outline_body_text());
        assert!(!doc.plain_text().contains("Body") && doc.plain_text().contains("Under"));
        assert!(doc.toggle_outline_body_text());
        assert!(doc.plain_text().contains("Body"));
    }

    #[test]
    fn families_change_places() {
        let mut doc = outline();
        assert!(!doc.move_outline_family(true));
        assert!(doc.move_outline_family(false));
        let all = words(&doc);
        let at = |w: &str| all.iter().position(|l| l.ends_with(w)).unwrap();
        assert!(at("Second") < at("Below") && at("Below") < at("First") && at("First") < at("Under") && at("Under") < at("Body"), "{all:?}");
        assert!(doc.move_outline_family(true));
        assert!(words(&doc)[0].ends_with("First"));
    }

    #[test]
    fn quick_sum_looks_above_and_then_to_the_left() {
        let mut doc = Document::new();
        let cells = ["10", "1", "20", "2", "30", "", "60", ""].map(|t| t.chars().map(Token::Char).collect::<Vec<_>>());
        doc.insert_table(2, 4, None, &cells, None);
        for (cell, want) in [("A4", Some("SUM(A1:A3)")), ("B4", Some("SUM(A4:A4)")), ("B3", Some("SUM(B1:B2)")), ("A1", None)] {
            doc.set_cursor(doc.find_table_cell(cell).unwrap());
            assert_eq!(doc.quick_sum_formula().as_deref(), want, "{cell}");
        }
    }
}
