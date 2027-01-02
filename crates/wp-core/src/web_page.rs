//! View > Web Page: the document as a page of the Web, as wide as the window and without page ends.
//!
//! WP 8.1 keeps this in the file: byte 6 (from 0) of the packet `6D` is 1, and the style the document begins with holds top
//! and bottom margins of 300 WPU, a paragraph border without lines that keeps the paragraphs 200 WPU apart,
//! and Times New Roman 12 pt (docs/re/39-editing-selections.md, section 15).

use crate::codes::{RawVariableFunction, Token};
use crate::document::Document;
use crate::units::Wpu;
use crate::wpd::WpdPrefix;

const PACKET_WEB: u8 = 0x6D;
const PACKET_BORDER: u8 = 0x44;
const IS_WEB_PAGE: usize = 6;
/// Left and right margin in the window.
pub(crate) const SIDE_MARGIN_WPU: i32 = 120;
/// Space above every paragraph: the 200 of the border and 20 more, whatever the size of the letters. Measured in
/// WP's window with nine paragraphs of each of 8, 10, 12, 18, 24 and 36 point.
pub(crate) const PARAGRAPH_SPACE_WPU: i32 = 220;

/// The packet as WP writes it into a new document.
pub(crate) fn web_settings() -> Vec<u8> {
    let mut data = vec![0; 23];
    data[0] = 0x02;
    data[13..18].copy_from_slice(&[0xFF, 0x55, 0x1A, 0x8B, 0xFF]);
    data[20..].fill(0xC0);
    data
}

/// A border without lines, with a space of 200 on every side.
const NO_LINES: [u8; 43] = [
    0, 0, 0x27, 0, 4, 0, 0, 0, 0, 0, 0x1F, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xC8, 0, 0xC8, 0, 0xC8, 0, 0xC8, 0, 0, 0,
    0, 0x64, 0, 0x78, 0, 0, 0, 0, 0x64,
];

/// The codes that WP puts into the style, by group and subgroup.
const WEB_CODES: [(u8, u8); 5] = [(0xD1, 0x00), (0xD1, 0x01), (0xD3, 0x0F), (0xD4, 0x1A), (0xD4, 0x1B)];

fn code_of(token: &Token) -> Option<(u8, u8)> {
    match token {
        Token::MarginTop(w) if w.0 == 300 => Some((0xD1, 0x00)),
        Token::MarginBottom(w) if w.0 == 300 => Some((0xD1, 0x01)),
        Token::RawVariable(v) => Some((v.group, v.subgroup)),
        _ => None,
    }
}

impl Document {
    pub fn is_web_page(&self) -> bool {
        let packet = self.wpd_prefix().and_then(|p| p.packets.iter().find(|p| p.packet_type == PACKET_WEB));
        packet.and_then(|p| p.data.get(IS_WEB_PAGE)).is_some_and(|&b| b == 1)
    }

    /// Make the document a page of the Web, or take back what made it one. All other codes stay, where WP drops
    /// those that a page of the Web cannot have.
    pub fn set_web_page(&mut self, on: bool) {
        if on == self.is_web_page() {
            return;
        }
        let codes = self.initial_codes();
        let found = codes.windows(WEB_CODES.len()).position(|w| w.iter().map(code_of).eq(WEB_CODES.map(Some)));
        if on && found.is_none() {
            let web = self.web_codes();
            self.set_initial_codes(&[codes, web].concat());
        } else if let Some(at) = found.filter(|_| !on) {
            self.set_initial_codes(&[&codes[..at], &codes[at + WEB_CODES.len()..]].concat());
        }
        self.change_prefix(|prefix| {
            let at = prefix.packets.iter().position(|p| p.packet_type == PACKET_WEB);
            let at = at.unwrap_or_else(|| {
                prefix.append_packet(0x09, PACKET_WEB, 1, web_settings());
                prefix.packets.len() - 1
            });
            let data = &mut prefix.packets[at].data;
            data.resize(data.len().max(IS_WEB_PAGE + 1), 0);
            data[IS_WEB_PAGE] = u8::from(on);
        });
    }

    fn web_codes(&mut self) -> Vec<Token> {
        let font = self.font_packet_for("Times New Roman");
        let mut border = 0;
        self.change_prefix(|prefix| {
            let same = |p: &&crate::wpd::PrefixPacket| p.packet_type == PACKET_BORDER && p.data == NO_LINES;
            border = match prefix.packets.iter().find(same).map(|p| p.id) {
                Some(pid) => pid,
                None => prefix.append_packet(0x09, PACKET_BORDER, 1, NO_LINES.to_vec()),
            };
        });
        let [lo, hi] = border.to_le_bytes();
        let mut frame = vec![0x80, 0x02, lo, hi, 0, 0, 0x28, 0];
        frame.extend([0; 14]);
        frame.extend([0x18, 0, 0, 0x80, 0x14, 0, 0, 0x58, 0x02, 0x02, 0, 0, 0, 0, 0, 0, 0, 0]);
        frame.extend([0x78, 0, 0x78, 0, 0x78, 0, 0x78, 0]);
        frame.extend([0; 20]);
        vec![
            Token::MarginTop(Wpu(300)),
            Token::MarginBottom(Wpu(300)),
            Token::RawVariable(RawVariableFunction::new(0xD3, 0x0F, frame)),
            Token::RawVariable(RawVariableFunction::font_face(font, 600)),
            Token::RawVariable(RawVariableFunction::font_size(600)),
        ]
    }

    fn change_prefix(&mut self, change: impl FnOnce(&mut WpdPrefix)) {
        change(self.wpd_prefix_for_edit());
        self.note_prefix_mutated();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{layout_document_pages, FallbackMetrics, LayoutOptions};

    #[test]
    fn a_web_page_is_as_wide_as_the_window_and_goes_back() {
        let mut doc = Document::new();
        doc.insert_str(&format!("first\n{}\nlast", "word ".repeat(40)));
        let before = (doc.to_wpd_bytes(), doc.initial_codes());
        doc.set_web_page(true);
        let again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        assert!(doc.is_web_page() && again.is_web_page());
        // The packet of a file that WP saved.
        let packet = again.wpd_prefix().unwrap().packets.iter().find(|p| p.packet_type == PACKET_WEB).unwrap();
        let wp = [2, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0xFF, 0x55, 0x1A, 0x8B, 0xFF, 0, 0, 0xC0, 0xC0, 0xC0];
        assert_eq!(packet.data, wp);
        let codes: Vec<_> = again.initial_codes().iter().filter_map(code_of).collect();
        assert_eq!(codes, WEB_CODES);

        let lines = |width: i32| {
            let options = LayoutOptions { web_width_wpu: width, ..Default::default() };
            let page = layout_document_pages(&again, &FallbackMetrics, &options).pages[0].clone();
            page.lines.iter().map(|l| (l.x_start_wpu, l.y_top_wpu)).collect::<Vec<_>>()
        };
        let (wide, narrow) = (lines(40_000), lines(8000));
        assert_eq!(wide.len(), 3);
        assert!(narrow.len() > 3);
        // 220 above every paragraph, as measured in WP's window, and lines of 12 pt.
        assert_eq!(wide[0], (120, 220));
        let line = narrow[2].1 - narrow[1].1;
        assert_eq!(wide[1].1 - wide[0].1, line + 220);

        doc.set_web_page(false);
        assert!(!doc.is_web_page());
        assert_eq!(doc.initial_codes(), before.1);
        assert_eq!(Document::from_wpd_bytes(&before.0).unwrap().plain_text(), doc.plain_text());
    }

    #[test]
    fn a_page_wide_as_nothing_still_has_lines() {
        let mut doc = Document::new();
        doc.insert_str("some words in a window without any width");
        for width in [1, 200, 260] {
            let options = LayoutOptions { web_width_wpu: width, ..Default::default() };
            assert!(layout_document_pages(&doc, &FallbackMetrics, &options).pages.len() < 9);
        }
    }
}
