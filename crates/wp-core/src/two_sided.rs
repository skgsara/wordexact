//! Format > Page > Page Setup > Two-Sided Printing: the binding offset (`0xD1 0x0F`) and which
//! side the sheet is turned at (`0xD1 0x13`). Read from files of live WP 8.1
//! (docs/re/37-format-commands.md).

use crate::codes::{RawVariableFunction, Token};
use crate::document::Document;
use crate::print::DuplexMode;

/// What the dialog is set to. `edge` is 0 left, 1 right, 2 top, 3 bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TwoSided {
    pub edge: u8,
    pub offset_wpu: u16,
    pub duplex: DuplexMode,
}

impl RawVariableFunction {
    pub fn duplex(&self) -> Option<DuplexMode> {
        let (data, _) = self.non_deletable_and_deletable().filter(|_| (self.group, self.subgroup) == (0xD1, 0x13))?;
        Some(match data.first()? {
            0 => DuplexMode::Simplex,
            3 => DuplexMode::ShortEdge,
            _ => DuplexMode::LongEdge,
        })
    }

    fn duplex_code(mode: DuplexMode, old: DuplexMode) -> Self {
        let byte = |mode| match mode {
            DuplexMode::Simplex => 0,
            DuplexMode::LongEdge => 1,
            DuplexMode::ShortEdge => 3,
        };
        Self::new(0xD1, 0x13, vec![0, 1, 0, byte(mode), byte(old)])
    }

    fn binding_code(new: (u8, u16), old: (u8, u16)) -> Self {
        let mut body = vec![0, 3, 0];
        for (edge, width) in [new, old] {
            body.push(edge);
            body.extend(width.to_le_bytes());
        }
        Self::new(0xD1, 0x0F, body)
    }
}

impl Document {
    /// The settings in force on the page that starts at token `page_start`.
    pub fn two_sided_at(&self, page_start: usize) -> TwoSided {
        let mut now = TwoSided { edge: 0, offset_wpu: 0, duplex: DuplexMode::Simplex };
        let tokens = self.tokens();
        for at in 0..tokens.len() {
            match &tokens[at] {
                Token::RawVariable(rv) => {
                    if let Some((edge, width)) = rv.binding_offset() {
                        (now.edge, now.offset_wpu) = (edge.min(3), width.clamp(0, 0xFFFF) as u16);
                    } else if let Some(mode) = rv.duplex() {
                        now.duplex = mode;
                    }
                }
                // The codes of a page stand in front of its text.
                t if at >= page_start && t.to_plain_text().is_some() => break,
                _ => {}
            }
        }
        now
    }

    /// Two-sided printing of the first page, for the printer.
    pub fn duplex(&self) -> DuplexMode {
        self.two_sided_at(0).duplex
    }

    pub fn set_two_sided(&mut self, new: TwoSided, page_start: usize) {
        let at = page_start.clamp(self.min_cursor(), self.tokens().len());
        let old = self.two_sided_at(at);
        let mut codes = Vec::new();
        if (new.edge, new.offset_wpu) != (old.edge, old.offset_wpu) {
            codes.push(RawVariableFunction::binding_code((new.edge, new.offset_wpu), (old.edge, old.offset_wpu)));
        }
        if new.duplex != old.duplex {
            codes.push(RawVariableFunction::duplex_code(new.duplex, old.duplex));
        }
        self.put_page_codes(codes, at);
    }

    /// Take away the codes `old` names from the start of the page to its text, or to the cursor
    /// where that is further on: there they would win over new ones at the start.
    pub(crate) fn remove_page_codes(&mut self, page_start: usize, old: impl Fn(&Self, &RawVariableFunction) -> bool) {
        let mut next = page_start;
        while let Some(token) = self.tokens().get(next) {
            match token {
                Token::RawVariable(rv) if old(self, rv) => self.remove_code(next),
                Token::RawVariable(_) => next += 1,
                _ if next < self.cursor() => next += 1,
                _ => break,
            }
        }
    }

    /// Put codes for a whole page where its text begins, as WP does, in place of those of the same
    /// kind that stand there.
    pub(crate) fn put_page_codes(&mut self, codes: Vec<RawVariableFunction>, page_start: usize) {
        if codes.is_empty() {
            return;
        }
        let at = page_start.clamp(self.min_cursor(), self.tokens().len());
        let replaced = |_: &Self, rv: &RawVariableFunction| {
            codes.iter().any(|c| (c.group, c.subgroup) == (rv.group, rv.subgroup))
        };
        self.remove_page_codes(at, replaced);
        let cursor = self.cursor();
        self.set_cursor(at);
        let count = codes.len();
        self.insert_tokens(&codes.into_iter().map(Token::RawVariable).collect::<Vec<_>>());
        self.set_cursor(if cursor >= at { cursor + count } else { cursor });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(doc: &Document) -> Vec<String> {
        let hex = |rv: &RawVariableFunction| rv.body.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");
        (0..doc.tokens().len())
            .filter_map(|i| match &doc.tokens()[i] {
                Token::RawVariable(rv) if rv.group == 0xD1 => Some(format!("{:02X} {}", rv.subgroup, hex(rv))),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_codes_are_those_of_wp_and_are_replaced_on_their_page() {
        let mut doc = Document::new();
        doc.insert_str("a");
        let new = TwoSided { edge: 0, offset_wpu: 600, duplex: DuplexMode::ShortEdge };
        doc.set_two_sided(new, 0);
        assert_eq!(codes(&doc), ["0F 00 03 00 00 58 02 00 00 00", "13 00 01 00 03 00"]);
        assert_eq!(doc.two_sided_at(0), new);
        doc.set_two_sided(TwoSided { duplex: DuplexMode::LongEdge, ..new }, 0);
        assert_eq!(codes(&doc).len(), 2);
        assert_eq!(doc.duplex(), DuplexMode::LongEdge);
        assert_eq!(doc.reveal_codes_string().matches("[Dbl-Sided Print]").count(), 1);
    }
}
