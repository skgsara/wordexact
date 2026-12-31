//! What the end of a style changes. WP 8.1 runs the Off codes of the style's prefix packet there,
//! also when the document has none between `0xDD 0x02` and `0x03`. See `docs/re/27-line-breaking.md`.

use super::LayoutState;
use crate::codes::{RawVariableFunction, Token};
use crate::document::Document;
use std::sync::Arc;

/// With this flag of the style the Off codes hold as they stand. Without it each of them brings back
/// what was in force before the style.
const OFF_CODES_AS_WRITTEN: u8 = 0x10;

/// A style that has begun and not ended yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OpenStyle {
    pid: Option<u16>,
    before: Arc<LayoutState>,
    /// State at the start of the end codes.
    at_end: Option<Arc<LayoutState>>,
}

impl LayoutState {
    /// Move the token numbers above `old_end` by `delta`. `false` if one is in the edited part.
    pub(super) fn shift_tokens(&mut self, lo: usize, old_end: usize, delta: isize) -> bool {
        let has_token = |s: &LayoutState| s.table_resume.is_some() || s.forced_page_at.is_some();
        let mut exact = true;
        let table = self.table_resume.as_mut().map(|t| &mut t.table_start_tok);
        for tok in table.into_iter().chain(&mut self.forced_page_at) {
            if *tok > old_end {
                *tok = tok.wrapping_add_signed(delta);
            } else {
                exact &= *tok < lo;
            }
        }
        for style in &mut self.open_styles {
            for state in std::iter::once(&mut style.before).chain(&mut style.at_end) {
                if has_token(state) {
                    exact &= Arc::make_mut(state).shift_tokens(lo, old_end, delta);
                }
            }
        }
        exact
    }

    /// Follow the beginning and end of character styles. Paragraph styles (`0xDD 0x04`..`0x07`) end
    /// with codes in the document wherever something changes.
    pub(super) fn follow_style(&mut self, code: &RawVariableFunction, doc: &Document) {
        if code.group != 0xDD {
            return;
        }
        match code.subgroup {
            0x00 => {
                let mut before = self.clone();
                before.open_styles.clear();
                let pid = code.style_marker().and_then(|(_, pid)| pid);
                self.open_styles.push(OpenStyle { pid, before: Arc::new(before), at_end: None });
            }
            0x02 => {
                let mut now = self.clone();
                now.open_styles.clear();
                if let Some(style) = self.open_styles.last_mut() {
                    style.at_end = Some(Arc::new(now));
                }
            }
            0x03 => {
                let Some(style) = self.open_styles.pop() else { return };
                let (Some(pid), Some(at_end)) = (style.pid, style.at_end) else { return };
                // The document's own end codes say the same thing if there are any.
                let open_styles = std::mem::take(&mut self.open_styles);
                let unchanged = *self == *at_end;
                self.open_styles = open_styles;
                if unchanged {
                    self.run_off_codes(pid, &style.before, doc);
                }
            }
            _ => {}
        }
    }

    fn run_off_codes(&mut self, pid: u16, before: &LayoutState, doc: &Document) {
        let Some(packet) = doc.wpd_prefix().and_then(|p| p.packet_by_id(pid)) else { return };
        let Some(style) = packet.parse_style_data() else { return };
        let as_written = packet.data.get(27).is_some_and(|f| f & OFF_CODES_AS_WRITTEN != 0);
        for code in style.off_part1.iter().chain(&style.off_part2) {
            if as_written {
                self.apply_inline_formatting_token(code, doc);
            } else {
                self.restore(code, before, doc);
            }
        }
    }

    /// Set what `code` sets to its value in `before`.
    fn restore(&mut self, code: &Token, before: &LayoutState, doc: &Document) {
        match code {
            Token::MarginLeft(_) => {
                self.margin_left_wpu = before.margin_left_wpu - before.bound[0] + self.bound[0];
            }
            Token::MarginRight(_) => {
                self.margin_right_wpu = before.margin_right_wpu - before.bound[1] + self.bound[1];
            }
            // Attributes are counted, so an Off undoes the On of the style and nothing else.
            Token::AttrOff(_) | Token::AttrOn(_) => {
                self.apply_inline_formatting_token(code, doc);
            }
            Token::RawVariable(v) => {
                if v.font_face_pid().is_some() {
                    self.base_family = before.base_family;
                }
                if v.font_size_50pt().is_some() {
                    self.base_size_50pt = before.base_size_50pt;
                }
                if v.justification_code().is_some() {
                    self.justification = before.justification;
                }
                if v.line_spacing_fp16().is_some() {
                    self.line_spacing_fp16 = before.line_spacing_fp16;
                }
                if v.fixed_line_height().is_some() {
                    self.fixed_line_wpu = before.fixed_line_wpu;
                }
                if v.text_color_rgb().is_some() {
                    self.text_color_rgb = before.text_color_rgb;
                }
                if v.tab_set_def().is_some() {
                    self.tab_set.clone_from(&before.tab_set);
                }
                if v.letter_word_spacing().is_some() {
                    self.letter_word_spacing = before.letter_word_spacing;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::OFF_CODES_AS_WRITTEN;
    use crate::codes::{Attribute, RawVariableFunction, Token};
    use crate::document::Document;
    use crate::wpd::prefix::StyleKind;
    use crate::layout::{layout_document_pages, FallbackMetrics, LayoutOptions};

    fn marker(subgroup: u8, pid: u16) -> Token {
        let [lo, hi] = pid.to_le_bytes();
        Token::RawVariable(RawVariableFunction::new(0xDD, subgroup, vec![0x80, 1, lo, hi, 0, 0]))
    }

    /// Size and weight of `a`, before a style, `b` in it and `c` after it.
    fn letters(flag: bool, on: &[Token], off: &[Token]) -> Vec<(u32, bool)> {
        let mut doc = Document::new();
        let pid = doc.create_style("Probe", StyleKind::Character, on, off);
        let packet = doc.ensure_wpd_prefix_mut().packets.iter_mut().find(|p| p.id == pid).expect("style");
        packet.data[27] = if flag { OFF_CODES_AS_WRITTEN } else { 0 };
        doc.insert_tokens(&[Token::Char('a'), marker(0x00, pid)]);
        doc.insert_tokens(on);
        doc.insert_tokens(&[marker(0x01, pid), Token::Char('b'), marker(0x02, pid), marker(0x03, pid), Token::Char('c')]);
        let layout = layout_document_pages(&doc, &FallbackMetrics, &LayoutOptions::default());
        let items = &layout.pages[0].lines[0].glyphs;
        items.iter().map(|g| (g.style.size_50pt, g.style.bold)).collect()
    }

    fn size(size: u32) -> Token {
        Token::RawVariable(RawVariableFunction::font_size(size))
    }

    #[test]
    fn off_codes_run_as_the_flag_of_the_style_says() {
        let on = [size(900)];
        assert_eq!(letters(true, &on, &[size(300)]).last(), Some(&(300, false)));
        assert_eq!(letters(false, &on, &[size(300)]).last(), Some(&(600, false)));
        // What the end of the style does not name stays in force.
        let spacing = Token::RawVariable(RawVariableFunction::line_spacing(2 << 16));
        assert_eq!(letters(false, &on, &[spacing]).last(), Some(&(900, false)));
    }

    #[test]
    fn an_attribute_ends_with_the_style_if_it_says_so() {
        let bold = [Token::AttrOn(Attribute::Bold)];
        let expect = [(600, false), (600, true), (600, false)];
        assert_eq!(letters(false, &bold, &[Token::AttrOff(Attribute::Bold)]), expect);
        let still = letters(false, &bold, &[size(600)]);
        assert_eq!(still.last(), Some(&(600, true)));
    }
}
