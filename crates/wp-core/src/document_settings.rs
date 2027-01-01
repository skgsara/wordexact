//! Settings WP keeps in the document itself: the prefix packet `0x02`, and the codes that go with
//! them (hidden text, `0xD4 0x42` and `0x43`).
//!
//! Byte 0 of the packet: bit 0 is Baseline Placement for Typesetting, bits 1 and 2 are the redline
//! method, bit 3 was set in every file seen. Byte 2 and 3 are the redline character and its
//! character set. Bit 1 of byte 14 means that hidden text is not shown. Found by changing each
//! setting in live WP 8.1 and comparing the files (docs/re/37-format-commands.md).

use crate::codes::{RawVariableFunction, Token};
use crate::document::Document;
use crate::prefs::RedlineMethod;
use crate::wpd::prefix::WpdPrefix;

const PACKET_SETTINGS: u8 = 0x02;
/// The packet of a new document.
const NEW_DOCUMENT: [u8; 15] = [0x08, 0x33, 0x7C, 0, 0x78, 0, 1, 2, 0, 0, 1, 0, 0, 0, 3];
const BASELINE: u8 = 0x01;
const REDLINE: u8 = 0x06;
const HIDES_TEXT: u8 = 0x02;

fn settings(prefix: &WpdPrefix) -> Option<&[u8]> {
    let packet = prefix.packets.iter().find(|p| p.packet_type == PACKET_SETTINGS)?;
    Some(&packet.data).filter(|d| d.len() >= NEW_DOCUMENT.len()).map(Vec::as_slice)
}

pub(crate) fn shows_hidden_text(prefix: &WpdPrefix) -> bool {
    settings(prefix).is_some_and(|d| d[14] & HIDES_TEXT == 0)
}

pub(crate) fn baseline_placement(prefix: &WpdPrefix) -> bool {
    settings(prefix).is_some_and(|d| d[0] & BASELINE != 0)
}

/// Where redlined text is marked, and the character that marks it in the margin.
pub fn redline(prefix: Option<&WpdPrefix>) -> (RedlineMethod, char) {
    let data = prefix.and_then(settings).unwrap_or(&NEW_DOCUMENT);
    let method = match data[0] & REDLINE {
        0x02 => RedlineMethod::MarkRightMargin,
        0x04 => RedlineMethod::MarkLeftMargin,
        0x06 => RedlineMethod::MarkAlternatingMargins,
        _ => RedlineMethod::PrinterDependent,
    };
    let character = match data[3] {
        0 => char::from(data[2]),
        set => crate::wp_charsets::wp_extended_char_to_unicode(set, data[2]).unwrap_or('|'),
    };
    (method, character)
}

impl RawVariableFunction {
    /// Hidden text begins (`true`) or ends here.
    pub fn hidden_text(&self) -> Option<bool> {
        match (self.group, self.subgroup) {
            (0xD4, 0x42) => Some(true),
            (0xD4, 0x43) => Some(false),
            _ => None,
        }
    }

    /// The code at the beginning or end of hidden text, as WP writes it while hidden text is shown.
    pub fn hidden_text_code(begins: bool) -> Self {
        if begins {
            Self::new(0xD4, 0x42, vec![1, 0, 0])
        } else {
            Self::new(0xD4, 0x43, vec![1, 0, 0, 0, 0, 0, 0])
        }
    }
}

impl Document {
    fn change_settings(&mut self, change: impl FnOnce(&mut [u8])) {
        let prefix = self.wpd_prefix_for_edit();
        let at = match prefix.packets.iter().position(|p| p.packet_type == PACKET_SETTINGS) {
            Some(at) => at,
            None => {
                prefix.append_packet(0, PACKET_SETTINGS, 1, NEW_DOCUMENT.to_vec());
                prefix.packets.len() - 1
            }
        };
        let data = &mut prefix.packets[at].data;
        if data.len() < NEW_DOCUMENT.len() {
            data.extend_from_slice(&NEW_DOCUMENT[data.len()..]);
        }
        change(data);
        self.note_prefix_mutated();
    }

    /// View > Hidden Text.
    pub fn shows_hidden_text(&self) -> bool {
        self.wpd_prefix().is_some_and(shows_hidden_text)
    }

    pub fn show_hidden_text(&mut self, show: bool) {
        if show != self.shows_hidden_text() {
            self.change_settings(|d| d[14] = if show { d[14] & !HIDES_TEXT } else { d[14] | HIDES_TEXT });
            self.count_notes_again();
        }
    }

    /// Baseline Placement for Typesetting, of the Word/Letter Spacing dialog.
    pub fn baseline_placement(&self) -> bool {
        self.wpd_prefix().is_some_and(baseline_placement)
    }

    pub fn set_baseline_placement(&mut self, on: bool) {
        if on != self.baseline_placement() {
            self.change_settings(|d| d[0] = d[0] & !BASELINE | u8::from(on));
        }
    }

    /// The style WP calls InitialStyle and shows as File > Document > Current Document Style.
    fn initial_style(&self) -> Option<u16> {
        let Some(Token::RawVariable(first)) = self.tokens().get(0) else { return None };
        first.is_open_style_on().then(|| first.prefix_ids().first().copied()).flatten()
    }

    /// The codes the whole document starts with.
    pub fn initial_codes(&self) -> Vec<Token> {
        let pid = self.initial_style();
        let style = pid.and_then(|pid| self.styles().into_iter().find(|s| s.pid == pid));
        style.map(|s| s.on_part1.into_iter().chain(s.on_part2).collect()).unwrap_or_default()
    }

    pub fn set_initial_codes(&mut self, codes: &[Token]) -> bool {
        self.wpd_prefix_for_edit();
        let Some(pid) = self.initial_style() else { return false };
        let (cursor, before) = (self.cursor(), self.min_cursor());
        let done = self.update_style(pid, codes, &[]);
        let after = self.min_cursor();
        self.set_cursor(cursor.saturating_sub(before) + after);
        done
    }

    /// File > Document > Default Font: the font of all text that no code gives another.
    pub fn set_initial_font(&mut self, family: &str, size_50pt: u16) {
        use crate::wpd::prefix::{PrefixPacket, PACKET_INITIAL_FONT};
        let now = self.wpd_prefix().and_then(WpdPrefix::initial_font);
        if now.is_some_and(|(f, s)| f == family && s == u32::from(size_50pt)) {
            return;
        }
        let face = self.font_packet_for(family).to_le_bytes();
        let size = size_50pt.max(50).to_le_bytes();
        let prefix = self.wpd_prefix_for_edit();
        let is_font = |p: &&mut PrefixPacket| p.packet_type == PACKET_INITIAL_FONT && p.data.len() >= 6;
        if let Some(packet) = prefix.packets.iter_mut().find(is_font) {
            packet.data[2..6].copy_from_slice(&[face[0], face[1], size[0], size[1]]);
        } else {
            let data = vec![1, 0, face[0], face[1], size[0], size[1]];
            prefix.append_packet(0, PACKET_INITIAL_FONT, 1, data);
        }
        self.note_prefix_mutated();
    }

    /// File > Document > Redline Method.
    pub fn redline_method(&self) -> (RedlineMethod, char) {
        redline(self.wpd_prefix())
    }

    pub fn set_redline_method(&mut self, method: RedlineMethod, character: char) {
        if (method, character) == self.redline_method() {
            return;
        }
        let bits = match method {
            RedlineMethod::PrinterDependent => 0,
            RedlineMethod::MarkRightMargin => 2,
            RedlineMethod::MarkLeftMargin => 4,
            RedlineMethod::MarkAlternatingMargins => 6,
        };
        let code = match character {
            ' '..='~' => [character as u8, 0],
            _ => crate::wp_charsets::unicode_to_wp_extended_char(character).map_or([b'|', 0], |(set, n)| [n, set]),
        };
        self.change_settings(|d| {
            d[0] = d[0] & !REDLINE | bits;
            d[2..4].copy_from_slice(&code);
        });
    }

    /// Whether the text at the cursor is hidden text, and the place of the code it starts with.
    pub fn hidden_text_at(&self, at: usize) -> Option<usize> {
        let tokens = self.tokens();
        (0..at.min(tokens.len())).rev().find_map(|i| match &tokens[i] {
            Token::RawVariable(rv) => rv.hidden_text().map(|on| on.then_some(i)),
            _ => None,
        })?
    }

    /// Make the tokens from `from` to `to` hidden text, or shown text again if they begin inside
    /// of hidden text.
    pub fn toggle_hidden_text(&mut self, from: usize, to: usize) {
        let from = from.min(to);
        self.set_hidden_text(from, to.max(from), self.hidden_text_at(from).is_none());
    }

    /// Make the tokens from `from` to `to` hidden text or not. What stands around them stays as it is.
    pub fn set_hidden_text(&mut self, from: usize, to: usize, hidden: bool) {
        let from = from.clamp(self.min_cursor(), self.tokens().len());
        let to = to.clamp(from, self.tokens().len());
        let before = self.hidden_text_at(from).is_some();
        let after = self.hidden_text_at(to).is_some();
        let inside: Vec<usize> = (from..to)
            .filter(|&i| matches!(&self.tokens()[i], Token::RawVariable(rv) if rv.hidden_text().is_some()))
            .collect();
        let mut end = to - inside.len();
        for at in inside.into_iter().rev() {
            self.delete_range(at, at + 1);
        }
        let code = |begins| Token::RawVariable(RawVariableFunction::hidden_text_code(begins));
        if after != hidden {
            self.set_cursor(end);
            self.insert_tokens(&[code(after)]);
        }
        if before != hidden {
            self.set_cursor(from);
            self.insert_tokens(&[code(hidden)]);
            end += 1;
        }
        self.set_cursor(end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{layout_document_pages, FallbackMetrics, LayoutOptions};

    fn shown(doc: &Document) -> Vec<String> {
        let layout = layout_document_pages(doc, &FallbackMetrics, &LayoutOptions::default());
        layout.pages[0].lines.iter().map(|l| l.text()).collect()
    }

    #[test]
    fn hidden_text_takes_no_room_until_it_is_shown() {
        let mut doc = Document::new();
        doc.insert_str("one hidden two\nnext\nlast");
        doc.toggle_hidden_text(4, 11);
        assert_eq!(doc.reveal_codes_string(), "one [Hidden On]hidden [Hidden Off]two[HRt]next[HRt]last");
        assert_eq!(shown(&doc), ["one two", "next", "last"]);
        doc.show_hidden_text(true);
        assert_eq!(shown(&doc), ["one hidden two", "next", "last"]);
        let again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        assert!(again.shows_hidden_text());
        assert_eq!(shown(&again), shown(&doc));
        doc.show_hidden_text(false);
        // A paragraph end can be hidden too.
        let (from, to) = (doc.tokens().len() - 9, doc.tokens().len() - 4);
        doc.toggle_hidden_text(from, to);
        assert_eq!(shown(&doc), ["one two", "last"]);
        // Hidden text may be the first thing on a page.
        let mut first = Document::new();
        first.insert_str("seen and");
        first.toggle_hidden_text(0, 5);
        assert_eq!(shown(&first), ["and"]);
        // Showing a part of hidden text leaves the rest hidden.
        let at = doc.min_cursor() + 6;
        doc.toggle_hidden_text(at, at + 2);
        let codes = doc.reveal_codes_string();
        assert!(codes.contains("one [Hidden On]h[Hidden Off]id[Hidden On]den [Hidden Off]two"), "{codes}");
    }

    #[test]
    fn settings_are_kept_where_wp_keeps_them() {
        let mut doc = Document::new();
        assert_eq!(doc.redline_method(), (RedlineMethod::PrinterDependent, '|'));
        doc.set_redline_method(RedlineMethod::MarkRightMargin, '#');
        doc.set_baseline_placement(true);
        let doc = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        let packet = doc.wpd_prefix().unwrap().packets.iter().find(|p| p.packet_type == PACKET_SETTINGS).unwrap();
        // WP wrote 0A 33 23 00 for this method and character, and 01 more in byte 0 for the baseline.
        assert_eq!(packet.data[..4], [0x0B, 0x33, 0x23, 0x00]);
        assert_eq!(doc.redline_method(), (RedlineMethod::MarkRightMargin, '#'));
        assert!(doc.baseline_placement() && !doc.shows_hidden_text());
    }
    #[test]
    fn the_default_font_is_that_of_all_plain_text() {
        use crate::layout::{layout_document_pages, FallbackMetrics, LayoutOptions};
        let mut doc = Document::new();
        doc.insert_str("text");
        doc.set_initial_font("Courier-WP", 700);
        assert_eq!(doc.wpd_prefix().and_then(WpdPrefix::initial_font), Some(("Courier-WP".into(), 700)));
        let back = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        let layout = layout_document_pages(&back, &FallbackMetrics, &LayoutOptions::default());
        let style = &layout.pages[0].lines[0].glyphs[0].style;
        assert_eq!((style.family.as_ref(), style.size_50pt), ("Courier-WP", 700));
    }
    #[test]
    fn the_codes_of_the_document_style_hold_from_the_first_page() {
        let mut doc = Document::new();
        doc.insert_str("text");
        assert!(doc.set_initial_codes(&[Token::MarginLeft(crate::units::Wpu(2400))]));
        let back = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        for doc in [&doc, &back] {
            assert_eq!(doc.page().margin_left.0, 2400);
            assert_eq!(doc.initial_codes().len(), 1);
            assert_eq!(doc.plain_text(), "text");
        }
        assert_eq!(doc.cursor(), doc.tokens().len());
    }
}
