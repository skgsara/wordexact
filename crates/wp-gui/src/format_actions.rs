//! Commands of the Format menu and related ones: what their dialogs ask for, done to the document
//! and recorded as WP's macro commands. See docs/re/35-format-commands.md.

use crate::format_forms::{self as forms, LineNumberingChoice};
use crate::state::AppState;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::line_number::LineNumbering;
use wp_core::{Attribute, Document, PageNumberMethod};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatAction {
    LineNumbering,
}

/// Inches for a macro command, from WP units.
fn inches(wpu: i32) -> String {
    let text = format!("{:.4}", f64::from(wpu) / 1200.0);
    let text = text.trim_end_matches('0');
    format!("{}{}\"", text, if text.ends_with('.') { "0" } else { "" })
}

fn on_off(on: bool) -> &'static str {
    if on { "On!" } else { "Off!" }
}

impl AppState {
    /// One step for Undo, recorded as `command`.
    fn format_edit(&mut self, title: &str, command: String, change: impl FnOnce(&mut Document, &mut Option<usize>)) {
        self.apply_m1_edit(title, change);
        self.record_command(command);
    }

    fn line_numbering_choice(&self) -> LineNumberingChoice {
        let doc = self.document();
        LineNumberingChoice {
            numbering: doc.line_numbering_at_cursor().unwrap_or_default(),
            method: doc.line_number_method_at_cursor(),
            start: doc.line_number_set_at_cursor(),
            font: None,
        }
    }

    pub fn set_line_numbering(&mut self, old: &LineNumberingChoice, new: LineNumberingChoice) {
        let command = line_numbering_command(&new);
        let (method, start) = (new.method, new.start);
        self.format_edit("Line Numbering", command, |doc, _| {
            let mut numbering = new.numbering;
            if let Some(mut f) = new.font {
                f.font.face_pid = doc.font_packet_for(&f.family);
                numbering.font = Some(f.font);
            }
            doc.set_line_numbering(&numbering);
            doc.set_line_number_method(method);
            if start != old.start {
                doc.set_line_number(start);
            }
        });
        if method != old.method {
            self.record_command(format!("LineNumberingMethod (NumberingMethod: {})", method_name(method)));
        }
        if start != old.start {
            self.record_command(format!("LineNumberSet (Number: {start})"));
        }
    }
}

fn method_name(method: PageNumberMethod) -> &'static str {
    match method {
        PageNumberMethod::Arabic => "Numbers!",
        PageNumberMethod::LowerAlpha => "LowerLetters!",
        PageNumberMethod::UpperAlpha => "UpperLetters!",
        PageNumberMethod::LowerRoman => "LowerRoman!",
        PageNumberMethod::UpperRoman => "UpperRoman!",
    }
}

fn line_numbering_command(new: &LineNumberingChoice) -> String {
    let l: &LineNumbering = &new.numbering;
    let n = |on: bool| u8::from(on);
    let mut text = format!(
        "LineNumbering (State: {}; RestartAtNewPage: {}; CountBlankLines: {}; NumberColumns: {}; \
         PositionRelativeToLeftEdge: {}; Position: {}; FirstPrintingNumber: {}; NumberInterval: {}; Default: ",
        on_off(l.on),
        n(l.restart_each_page),
        n(l.count_blank_lines),
        n(l.all_columns),
        n(l.from_margin),
        inches(l.position_wpu.into()),
        l.first,
        l.interval,
    );
    match &new.font {
        Some(f) => {
            let [r, g, b] = f.font.rgb;
            text += &format!("DontUseDefaultValues!; FontFace: \"{}\"; FontSize: {}", f.family, f.font.size_50pt / 3);
            text += &format!("; Red: {r}; Green: {g}; Blue: {b}; Shading: {}", f.font.shade_pct);
            if f.font.has(Attribute::Bold) {
                text += "; AttributesOn: Bold!";
            }
        }
        None => text += "UseDefaultValues!",
    }
    text + ")"
}

/// Run a command; `true` when the window has to be drawn again.
pub fn run(action: FormatAction, state: &Rc<RefCell<AppState>>) -> bool {
    match action {
        FormatAction::LineNumbering => {
            let (now, faces) = (state.borrow().line_numbering_choice(), state.borrow().font_faces());
            let (family, size) = state.borrow().initial_font();
            let Some(new) = forms::line_numbering(&now, &faces, (&family, size)) else { return false };
            state.borrow_mut().set_line_numbering(&now, new);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_are_written_for_macros_in_inches() {
        assert_eq!([720, 1200, 0, -100].map(inches), ["0.6\"", "1.0\"", "0.0\"", "-0.0833\""]);
    }
}
