//! Where WP 8.1 puts a formatting code, and which codes it leaves out. A code for the paragraph stands
//! behind the codes that the paragraph begins with, one for the page behind those the page begins with,
//! and margins behind the margins that are there, in front of all others. A new code takes the place of one of its kind that stands
//! beside it, and a code for what is in force already is not written. All read from macros played in the live
//! program (docs/re/10-macros-and-preferences.md).

use crate::codes::{HeaderFooterKind, HeaderFooterOccurrence, RawVariableFunction, Token, WatermarkKind};
use crate::document::Document;
use crate::layout::{CaretFormat, DocumentLayout};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Cursor,
    /// Behind the margins that begin the paragraph, and behind all codes it begins with.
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
        "tabset" | "tabadd" | "tabdelete" => (0xD3, 0x04),
        "paragraphspacing" => (0xD3, 0x0A),
        "firstlineindent" => (0xD3, 0x0B),
        "marginadjustleft" => (0xD3, 0x0C),
        "marginadjustright" => (0xD3, 0x0D),
        "forcepage" => (0xD3, 0x13),
        "fontsize" => (0xD4, 0x1B),
        "font" => (0xD4, 0x1A),
        "textcolor" => (0xD4, 0x18),
        _ => return None,
    })
}

/// The first token of the page the cursor of `layout` is on.
pub(crate) fn first_on_page(layout: &DocumentLayout) -> Option<usize> {
    Some(layout.pages.get(layout.cursor?.page_index)?.lines.first()?.start_token)
}

/// The kind of a code that has a place of its own in front of the text.
fn kind_with_place(t: &Token) -> Option<(u8, u8)> {
    use crate::macro_variables::code_number;
    let code = code_number(t);
    let kind = (u8::try_from(code & 0xFF).ok()?, u8::try_from(code >> 8).ok()?);
    let known = matches!(
        kind,
        (0xD2, 0x00..=0x02) | (0xD1, 0x00..=0x06 | 0x18) | (0xD9, 0x02) | (0xD3, 0x00 | 0x01 | 0x04..=0x06 | 0x0A..=0x0D | 0x12 | 0x13) | (0xD6, 0x00..=0x05)
    );
    known.then_some(kind)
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

fn is_bookmark(t: &Token) -> bool {
    matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xD4, 0x25))
}

/// Codes that can stand in front of the text of a paragraph without being part of it.
fn is_setting(t: &Token) -> bool {
    match t {
        Token::AttrOn(_) => true,
        t if is_bookmark(t) => true,
        Token::RawVariable(v) => {
            matches!(v.group, 0xD1 | 0xD2 | 0xD3 | 0xD6 | 0xD8 | 0xD9) && !v.is_outline_item_off()
                || v.group == 0xD4 && matches!(v.subgroup, 0x00..=0x03 | 0x15..=0x1C | 0x1E | 0x23 | 0x24 | 0x2D)
        }
        Token::MarginLeft(_) | Token::MarginRight(_) | Token::MarginTop(_) | Token::MarginBottom(_) => true,
        t => t.is_unseen_mark(),
    }
}

fn is_margin(t: &Token) -> bool {
    match t {
        Token::RawVariable(v) => matches!((v.group, v.subgroup), (0xD1 | 0xD2, 0x00 | 0x01) | (0xD4, 0x25)),
        t => matches!(t, Token::MarginLeft(_) | Token::MarginRight(_) | Token::MarginTop(_) | Token::MarginBottom(_)),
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
            // A header with the same pages has another text.
            if group == 0xD6 {
                return false;
            }
            let value = |v: &RawVariableFunction| v.non_deletable_and_deletable().map(|(nd, _)| (nd.to_vec(), v.prefix_ids()));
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

    /// Behind the last of the margins that stand at `start`.
    fn behind_margins(&self, start: usize) -> usize {
        let codes = self.tokens().iter_range(start..self.tokens().len()).take_while(|t| is_margin(t) || t.is_unseen_mark());
        codes.enumerate().filter(|(_, t)| is_margin(t)).last().map_or(start, |(i, _)| start + i + 1)
    }

    /// Where the page of the cursor begins. `first`: its first token in the layout, which knows the pages that no
    /// code begins.
    fn page_start(&self, first: Option<usize>) -> usize {
        let hard = self.hard_page_start();
        let first = first.unwrap_or(hard);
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
    pub(crate) fn place_of_code(&self, group: u8, subgroup: u8, first: Option<usize>) -> usize {
        let min = self.min_cursor();
        match place(group, subgroup) {
            Place::Cursor => self.cursor(),
            Place::ParagraphFront => self.behind_margins(self.paragraph_start_at(self.cursor())),
            // A cursor between those codes is a place among them.
            Place::Paragraph => {
                let start = self.paragraph_start_at(self.cursor());
                self.behind_settings(start).min(self.cursor().max(start))
            }
            Place::PageFront => self.behind_margins(self.page_start(first)),
            Place::Page => {
                let start = self.page_start(first);
                self.behind_settings(start).min(self.cursor().max(start))
            }
        }
        .max(min)
    }

    /// Take the codes of this kind away that stand among the codes at `to`; returns how many were in front of it.
    fn remove_beside(&mut self, to: usize, group: u8, subgroup: u8) -> usize {
        let from = (self.min_cursor()..to).rev().take_while(|&i| self.tokens().get(i).is_some_and(|t| is_setting(&t))).last().unwrap_or(to);
        let mut in_front = 0;
        for i in (from..self.behind_settings(to)).rev() {
            if self.tokens().get(i).is_some_and(|t| is(&t, group, subgroup)) {
                self.remove_code(i);
                in_front += usize::from(i < to);
            }
        }
        in_front
    }

    /// The same for the cursor, which stays at its place.
    pub(crate) fn remove_codes_beside(&mut self, group: u8, subgroup: u8) {
        let at = self.cursor();
        let in_front = self.remove_beside(at, group, subgroup);
        self.set_cursor(at - in_front);
    }

    /// Discontinue of a header or footer: one that the same place has put in goes, and a code is written only where
    /// one from further in front is in force (live WP 8.1).
    pub fn header_off(&mut self, kind: HeaderFooterKind) {
        let subgroup = (0..4).find(|s| HeaderFooterKind::from_wpd_subgroup(*s) == Some(kind)).unwrap_or(0);
        let behind = self.tokens().len() - self.cursor();
        let place = self.place_of_code(0xD6, subgroup, None);
        self.set_cursor(place);
        self.remove_codes_beside(0xD6, subgroup);
        let on = CaretFormat::at(self, self.cursor()).header_occurrence(usize::from(subgroup));
        if on.is_some_and(|o| o != HeaderFooterOccurrence::Discontinue) {
            self.discontinue_header_footer(kind);
        }
        self.set_cursor(self.tokens().len().saturating_sub(behind));
    }

    /// The same for a watermark.
    pub fn watermark_off(&mut self, kind: WatermarkKind) {
        let subgroup = if kind == WatermarkKind::WatermarkA { 4 } else { 5 };
        let behind = self.tokens().len() - self.cursor();
        let place = self.place_of_code(0xD6, subgroup, None);
        self.set_cursor(place);
        self.remove_codes_beside(0xD6, subgroup);
        let on = self.tokens().iter_range(0..self.cursor()).rev().find_map(|t| match t {
            Token::RawVariable(v) if v.subgroup == subgroup => v.watermark_def().map(|d| d.1),
            _ => None,
        });
        if on.is_some_and(|o| o != HeaderFooterOccurrence::Discontinue) {
            self.discontinue_watermark(kind);
        }
        self.set_cursor(self.tokens().len().saturating_sub(behind));
    }

    /// All codes of this kind, in their order.
    pub(crate) fn codes_of_kind(&self, (group, subgroup): (u8, u8)) -> Vec<(usize, Token)> {
        let all = self.tokens().iter_range(self.min_cursor()..self.tokens().len()).enumerate();
        all.filter(|(_, t)| is(t, group, subgroup)).map(|(i, t)| (i + self.min_cursor(), t.clone())).collect()
    }

    /// Whether [`Self::settle_captured_codes`] has anything to do.
    pub fn has_captured_codes(&self) -> bool {
        self.captured_insertions(8).is_some_and(|new| new.iter().all(|(_, t)| kind_with_place(t).is_some()))
    }

    /// After an edit of the window that is being captured for Undo and that has put in nothing but codes for paragraphs
    /// or pages: put them where WP 8.1 puts them, wherever the cursor was in the paragraph.
    pub fn settle_captured_codes(&mut self, first_on_page: Option<usize>) {
        let Some(new) = self.captured_insertions(8) else { return };
        let Some(kinds) = new.iter().map(|(_, t)| kind_with_place(t)).collect::<Option<Vec<_>>>() else { return };
        let before: Vec<_> = kinds
            .iter()
            .zip(&new)
            .map(|(kind, (at, _))| self.codes_of_kind(*kind).into_iter().filter(|c| c.0 != *at).collect::<Vec<_>>())
            .collect();
        for (kind, before) in kinds.into_iter().zip(before) {
            self.settle_new_code(kind.0, kind.1, &before, first_on_page);
        }
    }

    /// A code of this kind is new since `before` ([`Self::codes_of_kind`]): put it where WP puts it, take those of its
    /// kind beside it away, and the code itself if it changes nothing.
    pub(crate) fn settle_new_code(&mut self, group: u8, subgroup: u8, before: &[(usize, Token)], first: Option<usize>) {
        let now = self.codes_of_kind((group, subgroup));
        let new = now.iter().enumerate().find(|(i, (_, t))| before.get(*i).is_none_or(|b| b.1 != *t));
        let Some(at) = new.filter(|_| now.len() >= before.len()).map(|(_, (at, _))| *at) else { return };
        let code = self.tokens()[at].clone();
        // The old value that codes carry is the one of the place where they stand.
        self.remove_code(at);
        let mut to = self.place_of_code(group, subgroup, first);
        to -= self.remove_beside(to, group, subgroup);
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
