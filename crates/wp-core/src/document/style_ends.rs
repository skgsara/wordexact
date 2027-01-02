//! What a style ends with. WP 8.1 closes a paired style with the codes it begins with, in the same order: an
//! attribute is switched off, and a code with a value (font, margin, justification and so on) comes again with the
//! value from in front of the style. In the packet of the style the code stands twice with the same value; only in
//! the text it gets the other one. Read from files of live WP 8.1 (docs/re/40-tools-menu.md, "Styles Editor").

use super::*;
use crate::codes::StyleMarkerKind as Kind;
use crate::native_table::{CellJustify, ColumnFormat};

/// Group and subgroup of a code whose value comes back where a style ends.
type Setting = (u8, u8);

fn setting(t: &Token) -> Option<Setting> {
    match t {
        Token::MarginLeft(_) => Some((0xD2, 0x00)),
        Token::MarginRight(_) => Some((0xD2, 0x01)),
        Token::MarginTop(_) => Some((0xD1, 0x00)),
        Token::MarginBottom(_) => Some((0xD1, 0x01)),
        Token::RawVariable(v) => matches!(
            (v.group, v.subgroup),
            (0xD1 | 0xD2, 0x00 | 0x01) | (0xD1, 0x03) | (0xD3, 0x01 | 0x04..=0x06 | 0x0A..=0x0D) | (0xD4, 0x18 | 0x1A..=0x1C)
        )
        .then_some((v.group, v.subgroup)),
        _ => None,
    }
}

pub(crate) fn is_style_setting(t: &Token) -> bool {
    setting(t).is_some()
}

/// The codes that end a style which begins with `codes`, as they stand in its packet.
pub(crate) fn closing(codes: &[Token]) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    for t in codes {
        match t {
            Token::AttrOn(a) if !out.contains(&Token::AttrOff(*a)) => out.push(Token::AttrOff(*a)),
            Token::AttrOff(_) => out.retain(|o| o != t),
            t => {
                let Some(kind) = setting(t) else { continue };
                match out.iter_mut().find(|o| setting(o) == Some(kind)) {
                    Some(old) => *old = t.clone(),
                    None => out.push(t.clone()),
                }
            }
        }
    }
    out
}

fn nd(t: &Token) -> Vec<u8> {
    match t {
        Token::RawVariable(v) => v.non_deletable_and_deletable().map(|(nd, _)| nd.to_vec()).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Packet and size of the font that `t` sets, as far as it does.
fn font(t: &Token) -> (Option<u16>, Option<u32>) {
    match (crate::wpd::complete::font_of(t), t) {
        (Some((pid, size)), _) => (Some(pid), Some(size)),
        (None, Token::RawVariable(v)) => (v.font_face_pid(), v.font_size_50pt()),
        _ => (None, None),
    }
}

fn page_number(t: &Token) -> Option<PageNumberPosition> {
    if let Token::RawVariable(v) = t { v.page_number_position().map(|p| p.0) } else { None }
}

/// Whether two codes of one kind set the same.
fn same(a: &Token, b: &Token) -> bool {
    match setting(a) {
        Some((0xD4, 0x1A)) => font(a).0 == font(b).0,
        Some((0xD4, 0x1B)) => font(a).1 == font(b).1,
        Some((0xD1, 0x03)) => page_number(a) == page_number(b),
        Some((0xD1 | 0xD2, _)) => *a.typed() == *b.typed(),
        // WP adds the signs of numbers to the language.
        Some((0xD4, 0x1C)) => nd(a).get(..2) == nd(b).get(..2),
        _ => nd(a) == nd(b),
    }
}

/// Whether wordexact has written the code: WP's own always have the value that was in force before.
fn is_ours(t: &Token) -> bool {
    match t {
        Token::RawVariable(v) if matches!((v.group, v.subgroup), (0xD4, 0x1A | 0x1B)) => crate::wpd::complete::font_of(t).is_none(),
        Token::RawVariable(v) => v.non_deletable_and_deletable().is_none_or(|(_, old)| old.is_empty() || v.group == 0xD4 && old.len() == 3),
        _ => true,
    }
}

/// The last code of each kind. What is missing was not set yet.
#[derive(Clone)]
struct Values {
    set: std::collections::BTreeMap<Setting, Token>,
    /// Packet and size of the font, and whether its code is ours.
    font: (u16, u32, bool),
}

impl Values {
    fn pass(&mut self, t: &Token) {
        match setting(t) {
            Some((0xD4, 0x1A | 0x1B)) => {
                let (pid, size) = font(t);
                self.font = (pid.unwrap_or(self.font.0), size.unwrap_or(self.font.1), is_ours(t));
            }
            Some(kind) => _ = self.set.insert(kind, t.clone()),
            None => {}
        }
    }

    /// The code that brings back what these values are for the kind of `end`, which stands where `inside` is in force.
    /// `None` if `end` does so already, or if WP has worked out something else from codes of its own.
    fn back(&self, end: &Token, inside: &Values) -> Option<Token> {
        let kind = setting(end)?;
        let usual = Wpu(crate::units::DEFAULT_MARGIN_WPU);
        let raw = |v| Token::RawVariable(v);
        let before = self.set.get(&kind);
        let code = match kind {
            // A code for the face leaves the size as it is; the one for the size follows.
            (0xD4, 0x1A) => raw(RawVariableFunction::font_face(self.font.0, inside.font.1)),
            (0xD4, 0x1B) => raw(RawVariableFunction::font_size(self.font.1)),
            (0xD1, 0x03) => match before {
                Some(t) => t.clone(),
                None => raw(RawVariableFunction::page_number_pos(PageNumberPosition::None, self.font.1)),
            },
            (0xD1 | 0xD2, _) if before.is_some() => before?.typed().into_owned(),
            (0xD2, 0x00) => Token::MarginLeft(usual),
            (0xD2, _) => Token::MarginRight(usual),
            (0xD1, 0x00) => Token::MarginTop(usual),
            (0xD1, _) => Token::MarginBottom(usual),
            _ if before.is_some() => raw(RawVariableFunction::from_nd(kind.0, kind.1, &nd(before?))),
            (0xD3, 0x01 | 0x0A) => raw(RawVariableFunction::from_nd(kind.0, kind.1, &0x1_0000u32.to_le_bytes())),
            (0xD3, 0x04) => raw(RawVariableFunction::tab_set(&crate::codes::TabSetDef::default())),
            (0xD3, 0x05 | 0x06) => raw(RawVariableFunction::from_nd(kind.0, kind.1, &[0])),
            (0xD4, 0x18) => raw(RawVariableFunction::text_color(0, 0, 0)),
            (0xD4, _) => raw(crate::language::language_code(*b"US", *b"US")),
            _ => raw(RawVariableFunction::from_nd(kind.0, kind.1, &[0, 0])),
        };
        let (changes_nothing, ours) = match kind {
            (0xD4, 0x1A) => (font(end).0 == Some(inside.font.0), self.font.2),
            (0xD4, 0x1B) => (font(end).1 == Some(inside.font.1), self.font.2),
            _ => (inside.set.get(&kind).is_some_and(|t| same(t, end)), before.is_some_and(is_ours)),
        };
        (!same(end, &code) && (changes_nothing || ours)).then_some(code)
    }
}

/// The justification that the cells of a table begin with.
#[derive(Default)]
struct Cells {
    columns: Vec<CellJustify>,
    column: usize,
}

impl Cells {
    /// The code for the justification of a cell that begins with `t`.
    fn begin(&mut self, t: &Token) -> Option<Token> {
        let Token::RawVariable(v) = t else { return None };
        match (v.group, v.subgroup) {
            (0xD4, 0x2A) => *self = Self::default(),
            (0xD4, 0x2C) => self.columns.extend(ColumnFormat::parse(v).map(|c| c.justify)),
            (0xD0, 0x0A | 0x0B | 0x10) => {
                let cell = CellCode::parse(v);
                if v.subgroup != 0x0A {
                    self.column = 0;
                }
                let of_column = self.columns.get(self.column).copied().unwrap_or_default();
                self.column += usize::from(crate::native_table::cell_span(v).col_span.max(1));
                let justify = cell.and_then(|c| c.text_format().justify).unwrap_or(of_column);
                let code = match justify {
                    CellJustify::Left | CellJustify::Decimal => 0,
                    CellJustify::Full => 1,
                    CellJustify::Center => 2,
                    CellJustify::Right => 3,
                    CellJustify::FullAll => 4,
                };
                return Some(Token::RawVariable(RawVariableFunction::justification(code)));
            }
            _ => {}
        }
        None
    }
}

impl Document {
    /// Write the values that come back where styles end as they are now, after an edit of codes.
    pub(super) fn settle_style_ends(&mut self) {
        let ends = |t: &Token| matches!(t, Token::RawVariable(v) if matches!(v.style_marker(), Some((Kind::CharEndOn | Kind::ParaEndOn, _))));
        if !self.tokens.non_chars().fold(false, |found, (_, t)| found || ends(t)) {
            return;
        }
        let Some((pid, size)) = self.wpd_prefix().map(|p| p.initial_font_id_and_size()) else { return };
        let mut now = Values { set: Default::default(), font: (pid, size.into(), false) };
        let mut cells = Cells::default();
        let mut open: Vec<Values> = Vec::new();
        // The values from in front of the style whose end is being read.
        let mut end: Option<Values> = None;
        let (mut undone, mut edits) = (0usize, Vec::new());
        self.tokens.non_chars().for_each(|(i, t)| {
            match Self::undo_mark(t) {
                Some(0) => undone += 1,
                Some(1) => undone = undone.saturating_sub(1),
                _ => {}
            }
            if undone > 0 {
                return;
            }
            let marker = match t {
                Token::RawVariable(v) => v.style_marker().map(|m| m.0),
                _ => None,
            };
            match marker {
                Some(Kind::CharBeginOn | Kind::ParaBeginOn1) => {
                    // Styles are not nested deeper than this; a damaged file may have beginnings without an end.
                    if open.len() >= 16 {
                        open.remove(0);
                    }
                    open.push(now.clone());
                }
                Some(Kind::CharEndOn | Kind::ParaEndOn) => end = open.pop(),
                Some(Kind::CharEndOff | Kind::ParaEndOff) => end = None,
                _ => {}
            }
            if let Some(just) = cells.begin(t) {
                now.pass(&just);
            }
            let new = end.as_ref().and_then(|before| before.back(t, &now));
            now.pass(new.as_ref().unwrap_or(t));
            edits.extend(new.map(|n| (i, n)));
        });
        for (i, t) in edits {
            self.splice_tokens_raw(i, i + 1, vec![t]);
        }
    }

    /// Whether adding or removing `t` can change what a style ends with.
    pub(super) fn touches_style_ends(t: &Token) -> bool {
        setting(t).is_some() || matches!(t, Token::RawVariable(v) if v.group == 0xDD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every file that WP or wordexact has written brings the right values back already.
    #[test]
    fn files_are_not_changed() {
        for file in std::fs::read_dir("../../tests/fixtures").unwrap().flatten() {
            let Ok(mut doc) = Document::from_wpd_bytes(&std::fs::read(file.path()).unwrap()) else { continue };
            let before: Vec<Token> = doc.tokens.iter().cloned().collect();
            doc.settle_style_ends();
            assert!(doc.tokens.iter().eq(before.iter()), "{:?}", file.path());
        }
    }
}
