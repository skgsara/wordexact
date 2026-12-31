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
            Token::MarginLeft(_) => self.margin_left_wpu = before.margin_left_wpu,
            Token::MarginRight(_) => self.margin_right_wpu = before.margin_right_wpu,
            // Attributes are counted, so an Off undoes the On of the style and nothing else.
            Token::AttrOff(_) | Token::AttrOn(_) => {
                self.apply_inline_formatting_token(code, doc);
            }
            Token::RawVariable(v) => {
                if v.font_face_pid().is_some() {
                    self.base_family = before.base_family.clone();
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
