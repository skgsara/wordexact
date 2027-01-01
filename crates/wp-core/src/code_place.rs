//! Where WP 8.1 puts a formatting code, and which codes it leaves out. A code for the paragraph stands
//! behind the codes that the paragraph begins with, one for the page behind those the page begins with,
//! and margins in front of all of them. A new code takes the place of one of its kind that stands
//! beside it, and a code for what is in force already is not written. All read from macros played in the live
//! program (docs/re/10-macros-and-preferences.md).

use crate::codes::{RawVariableFunction, Token};
use crate::document::Document;
use crate::layout::{CaretFormat, DocumentLayout};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Cursor,
    /// In front of the codes that begin the paragraph, and behind them.
    ParagraphFront,
    Paragraph,
    PageFront,
    Page,
}

/// The code a macro command writes.
pub(crate) fn code_of_command(name: &str) -> Option<(u8, u8)> {
    Some(match name {
        "marginleft" => (0xD2, 0x00),
        "marginright" => (0xD2, 0x01),
        "margintop" => (0xD1, 0x00),
        "marginbottom" => (0xD1, 0x01),
        "suppress" | "pagesuppress" => (0xD1, 0x02),
        "pagenumberposition" => (0xD1, 0x03),
        "centercurrentpage" => (0xD1, 0x04),
        "centerpages" => (0xD1, 0x05),
        "widoworphan" | "pagewidoworphan" => (0xD1, 0x06),
        "pagenumberformat" => (0xD1, 0x18),
        "pagenumbermethod" => (0xD9, 0x02),
        "columnsdefinition" => (0xD2, 0x02),
        "lineheight" => (0xD3, 0x00),
        "linespacing" => (0xD3, 0x01),
        "justifyleft" | "justifycenter" | "justifyright" | "justifyfull" | "justifyall" | "justification" => (0xD3, 0x05),
        "hyphenation" | "linehyphenation" => (0xD3, 0x06),
        "linenumbering" => (0xD3, 0x12),
        "fontsize" => (0xD4, 0x1B),
        "font" => (0xD4, 0x1A),
        "textcolor" => (0xD4, 0x18),
        _ => return None,
    })
}

fn place(group: u8, subgroup: u8) -> Place {
    match (group, subgroup) {
        (0xD2, 0x00 | 0x01) => Place::ParagraphFront,
        (0xD1, 0x00 | 0x01) | (0xD9, _) => Place::PageFront,
        (0xD1, _) => Place::Page,
        (0xD4, _) => Place::Cursor,
        _ => Place::Paragraph,
    }
}

fn is(t: &Token, group: u8, subgroup: u8) -> bool {
    use crate::macro_variables::code_number;
    let code = code_number(t);
    (code & 0xFF, code >> 8) == (i64::from(group), i64::from(subgroup))
}

/// Codes that can stand in front of the text of a paragraph without being part of it.
fn is_setting(t: &Token) -> bool {
    match t {
        Token::RawVariable(v) => {
            matches!(v.group, 0xD1 | 0xD2 | 0xD3 | 0xD6 | 0xD8 | 0xD9) && !v.is_outline_item_off()
                || v.group == 0xD4 && matches!(v.subgroup, 0x00..=0x03 | 0x15..=0x1C | 0x1E | 0x23 | 0x24 | 0x2D)
        }
        Token::MarginLeft(_) | Token::MarginRight(_) | Token::MarginTop(_) | Token::MarginBottom(_) => true,
        t => t.is_unseen_mark(),
    }
}

/// What a code sets, without the old value that it carries along.
fn same_setting(doc: &Document, at: usize, code: &Token) -> bool {
    let Token::RawVariable(new) = code else {
        // Margins that are not in WP's form yet.
        return matches!(&*code.typed(), Token::MarginLeft(_) | Token::MarginRight(_) | Token::MarginTop(_) | Token::MarginBottom(_))
            && margin_in_force(doc, at, code);
    };
    let (group, subgroup) = (new.group, new.subgroup);
    let now = || CaretFormat::at(doc, at);
    match (group, subgroup) {
        (0xD1 | 0xD2, 0x00 | 0x01) => margin_in_force(doc, at, code),
        (0xD3, 0x05) => new.justification_code() == Some(doc.justification_code_at(at).unwrap_or(0)),
        (0xD3, 0x01) => new.line_spacing_fp16().is_some_and(|s| s == now().line_spacing_fp16()),
        (0xD4, 0x1B) => new.font_size_50pt() == Some(now().size_50pt()),
        (0xD4, 0x18) => new.text_color_rgb() == Some(now().text_color()),
        (0xD4, 0x1A) => {
            let pid = new.font_face_pid();
            let name = pid.and_then(|p| doc.wpd_prefix()?.packet_by_id(p)?.desired_font_name());
            name.is_some_and(|n| n.eq_ignore_ascii_case(&doc.face_at(at)))
        }
        _ => {
            let value = |v: &RawVariableFunction| v.non_deletable_and_deletable().map(|(nd, _)| nd.to_vec());
            let old = doc.tokens().iter_range(0..at).rev().find_map(|t| match t {
                Token::RawVariable(v) if (v.group, v.subgroup) == (group, subgroup) => Some(value(v)),
                _ => None,
            });
            old.is_some_and(|old| old == value(new))
        }
    }
}

fn margin_in_force(doc: &Document, at: usize, code: &Token) -> bool {
    // The code in front counts as it is written, also where the printer cannot reach the margin.
    let kind = std::mem::discriminant(&*code.typed());
    let before = doc.tokens().iter_range(0..at).rev().find(|t| std::mem::discriminant(&*t.typed()) == kind);
    if let Some(before) = before {
        return *before.typed() == *code.typed();
    }
    let margins = CaretFormat::at(doc, at).margins();
    match &*code.typed() {
        Token::MarginLeft(w) => w.0 == margins[0],
        Token::MarginRight(w) => w.0 == margins[1],
        Token::MarginTop(w) => w.0 == margins[2],
        Token::MarginBottom(w) => w.0 == margins[3],
        _ => false,
    }
}

impl Document {
    /// Behind the codes that stand at `start` in front of text.
    fn behind_settings(&self, start: usize) -> usize {
        (start..self.tokens().len()).find(|&i| !self.tokens().get(i).is_some_and(|t| is_setting(&t))).unwrap_or(self.tokens().len())
    }

    /// Where the page of the cursor begins. `layout` knows the pages that no code begins.
    fn page_start(&self, layout: Option<&DocumentLayout>) -> usize {
        let hard = self.hard_page_start();
        let page = layout.and_then(|l| l.pages.get(l.cursor?.page_index));
        let first = page.and_then(|p| p.lines.first()).map_or(hard, |l| l.start_token);
        if first <= hard {
            return hard;
        }
        // The first paragraph that begins on the page.
        let paragraph = self.paragraph_start_at(first);
        if paragraph == first {
            return first;
        }
        let end = (first..self.cursor()).find(|&i| self.tokens().get(i).is_some_and(|t| t.is_paragraph_end()));
        end.map_or(paragraph, |i| i + 1)
    }

    /// Where a new code of this kind belongs.
    pub(crate) fn place_of_code(&self, group: u8, subgroup: u8, layout: Option<&DocumentLayout>) -> usize {
        let min = self.min_cursor();
        match place(group, subgroup) {
            Place::Cursor => self.cursor(),
            Place::ParagraphFront => self.paragraph_start_at(self.cursor()),
            // A cursor between those codes is a place among them.
            Place::Paragraph => {
                let start = self.paragraph_start_at(self.cursor());
                self.behind_settings(start).min(self.cursor().max(start))
            }
            Place::PageFront => self.page_start(layout),
            Place::Page => {
                let start = self.page_start(layout);
                self.behind_settings(start).min(self.cursor().max(start))
            }
        }
        .max(min)
    }

    /// The code of this kind in front of the cursor is new: put it where WP puts it, take those of its kind
    /// beside it away, and the code itself if it changes nothing.
    pub(crate) fn settle_new_code(&mut self, group: u8, subgroup: u8, layout: Option<&DocumentLayout>) {
        let min = self.min_cursor();
        let cursor = self.cursor();
        let Some(at) = (min..cursor.min(self.tokens().len())).rev().find(|&i| self.tokens().get(i).is_some_and(|t| is(&t, group, subgroup))) else {
            return;
        };
        let code = self.tokens()[at].clone();
        // The old value that codes carry is the one of the place where they stand.
        self.remove_code(at);
        let mut to = self.place_of_code(group, subgroup, layout);
        let from = (min..to).rev().take_while(|&i| self.tokens().get(i).is_some_and(|t| is_setting(&t))).last().unwrap_or(to);
        let end = self.behind_settings(to);
        for i in (from..end).rev() {
            if self.tokens().get(i).is_some_and(|t| is(&t, group, subgroup)) {
                self.remove_code(i);
                to -= usize::from(i < to);
            }
        }
        if same_setting(self, to, &code) {
            return;
        }
        let cursor = self.cursor();
        self.set_cursor(to);
        let before = self.tokens().len();
        self.insert_token(code);
        let added = self.tokens().len() - before;
        self.set_cursor(if cursor >= to { cursor + added } else { cursor });
    }
}
