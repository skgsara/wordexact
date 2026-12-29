//! Classic Motif-style FLTK dialogs for `wordexact`.

use crate::state::DocumentStats;
use fltk::app;
use fltk::button::{Button, CheckButton, ReturnButton};
use fltk::dialog::{self, FileDialog, FileDialogOptions, FileDialogType};
use fltk::enums::{Align, FrameType};
use fltk::frame::Frame;
use fltk::input::{FloatInput, Input};
use fltk::menu::Choice;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use wp_core::{
    HeaderFooterKind, HeaderFooterOccurrence, PageNumberMethod, PageNumberPosition,
    SUPPRESS_FOOTER_A, SUPPRESS_FOOTER_B, SUPPRESS_HEADER_A, SUPPRESS_HEADER_B,
    SUPPRESS_PAGE_NUMBER, SUPPRESS_PRINT_BOTTOM_CENTER, SUPPRESS_WATERMARK_A, SUPPRESS_WATERMARK_B,
};

/// Result returned from the Header/Footer modal dialog.
#[derive(Debug, Clone)]
pub struct HeaderFooterDialogResult {
    pub kind: HeaderFooterKind,
    pub occurrence: HeaderFooterOccurrence,
    pub text: String,
}

/// Result returned from the Page Numbering modal dialog.
#[derive(Debug, Clone)]
pub struct PageNumberingDialogResult {
    pub position: PageNumberPosition,
    pub method: PageNumberMethod,
    pub new_page_number: Option<u16>,
    pub format: Option<String>,
}

/// Prompt to open a WordPerfect (`.wpd`) file.
pub fn open_file_dialog() -> Option<PathBuf> {
    let mut dlg = FileDialog::new(FileDialogType::BrowseFile);
    dlg.set_title("Open WordPerfect Document");
    dlg.set_filter("WordPerfect Documents\t*.{wpd,WPD}\nAll Files\t*");
    dlg.show();
    let path = dlg.filename();
    if path.as_os_str().is_empty() {
        None
    } else {
        Some(path)
    }
}

/// Prompt to choose a destination `.wpd` path for Save / Save As.
pub fn save_file_dialog(default_name: Option<&str>) -> Option<PathBuf> {
    let mut dlg = FileDialog::new(FileDialogType::BrowseSaveFile);
    dlg.set_title("Save WordPerfect Document");
    dlg.set_option(FileDialogOptions::SaveAsConfirm);
    dlg.set_filter("WordPerfect Documents\t*.wpd\nAll Files\t*");
    if let Some(name) = default_name {
        dlg.set_preset_file(name);
    }
    dlg.show();
    let path = dlg.filename();
    if path.as_os_str().is_empty() {
        None
    } else {
        Some(path)
    }
}

/// Unsaved changes decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedChoice {
    Save,
    Discard,
    Cancel,
}

pub fn confirm_unsaved_dialog(doc_name: &str) -> UnsavedChoice {
    let msg = format!("Save changes to {doc_name} before continuing?");
    match dialog::choice2_default(&msg, "Cancel", "Discard", "Save") {
        Some(2) => UnsavedChoice::Save,
        Some(1) => UnsavedChoice::Discard,
        _ => UnsavedChoice::Cancel,
    }
}

pub fn show_error_dialog(msg: &str) {
    dialog::alert_default(msg);
}

/// Show classic Motif Margins dialog (values in inches). Returns `Some((l, r, t, b))` on OK.
pub fn show_margins_dialog(
    left_in: f64,
    right_in: f64,
    top_in: f64,
    bottom_in: f64,
) -> Option<(f64, f64, f64, f64)> {
    let result: Rc<RefCell<Option<(f64, f64, f64, f64)>>> = Rc::new(RefCell::new(None));

    let mut win = Window::default()
        .with_size(290, 210)
        .with_label("Margins");
    win.make_modal(true);

    let mut hdr = Frame::new(14, 10, 262, 22, "Page Margins (inches)");
    hdr.set_align(Align::Left | Align::Inside);

    let mut left_in_field = FloatInput::new(115, 42, 150, 24, "Left margin:");
    left_in_field.set_value(&format!("{left_in:.2}"));
    let mut right_in_field = FloatInput::new(115, 72, 150, 24, "Right margin:");
    right_in_field.set_value(&format!("{right_in:.2}"));
    let mut top_in_field = FloatInput::new(115, 102, 150, 24, "Top margin:");
    top_in_field.set_value(&format!("{top_in:.2}"));
    let mut bottom_in_field = FloatInput::new(115, 132, 150, 24, "Bottom margin:");
    bottom_in_field.set_value(&format!("{bottom_in:.2}"));

    let mut ok = ReturnButton::new(105, 168, 76, 26, "OK");
    let mut cancel = Button::new(189, 168, 76, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let l = left_in_field.clone();
        let r = right_in_field.clone();
        let t = top_in_field.clone();
        let b = bottom_in_field.clone();
        ok.set_callback(move |_| {
            let lv = l.value().parse::<f64>().unwrap_or(left_in);
            let rv = r.value().parse::<f64>().unwrap_or(right_in);
            let tv = t.value().parse::<f64>().unwrap_or(top_in);
            let bv = b.value().parse::<f64>().unwrap_or(bottom_in);
            *res.borrow_mut() = Some((lv, rv, tv, bv));
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| {
            w.hide();
        });
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = *result.borrow();
    out
}

/// Show Motif Header/Footer dialog supporting creation and discontinuation.
pub fn show_header_footer_dialog() -> Option<HeaderFooterDialogResult> {
    let result: Rc<RefCell<Option<HeaderFooterDialogResult>>> = Rc::new(RefCell::new(None));

    let mut win = Window::default()
        .with_size(400, 220)
        .with_label("Headers/Footers");
    win.make_modal(true);

    let mut kind_choice = Choice::new(115, 18, 260, 24, "Header/Footer:");
    kind_choice.add_choice("Header A|Header B|Footer A|Footer B");
    kind_choice.set_value(0);

    let mut occ_choice = Choice::new(115, 52, 260, 24, "Placement:");
    occ_choice.add_choice("Every Page|Odd Pages|Even Pages|Discontinue");
    occ_choice.set_value(0);

    let mut hint = Frame::new(14, 84, 372, 20, "Text (supports [Pg #] and [Total Pgs]):");
    hint.set_align(Align::Left | Align::Inside);

    let mut text_input = Input::new(14, 108, 372, 26, "");
    text_input.set_value("Page [Pg #] of [Total Pgs]");

    let mut ok = ReturnButton::new(220, 174, 78, 26, "OK");
    let mut cancel = Button::new(308, 174, 78, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let kc = kind_choice.clone();
        let oc = occ_choice.clone();
        let ti = text_input.clone();
        ok.set_callback(move |_| {
            let kind = match kc.value() {
                1 => HeaderFooterKind::HeaderB,
                2 => HeaderFooterKind::FooterA,
                3 => HeaderFooterKind::FooterB,
                _ => HeaderFooterKind::HeaderA,
            };
            let occurrence = match oc.value() {
                1 => HeaderFooterOccurrence::Odd,
                2 => HeaderFooterOccurrence::Even,
                3 => HeaderFooterOccurrence::Discontinue,
                _ => HeaderFooterOccurrence::Every,
            };
            *res.borrow_mut() = Some(HeaderFooterDialogResult {
                kind,
                occurrence,
                text: ti.value(),
            });
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// Show Motif Page Numbering dialog (position, method, optional reset value, format).
pub fn show_page_numbering_dialog() -> Option<PageNumberingDialogResult> {
    let result: Rc<RefCell<Option<PageNumberingDialogResult>>> = Rc::new(RefCell::new(None));

    let mut win = Window::default()
        .with_size(400, 232)
        .with_label("Page Numbering");
    win.make_modal(true);

    let mut pos_choice = Choice::new(135, 18, 240, 24, "Position:");
    pos_choice.add_choice(
        "No Page Numbers|Top Left|Top Center|Top Right|Alternating Top|Bottom Left|Bottom Center|Bottom Right|Alternating Bottom",
    );
    pos_choice.set_value(7); // Bottom Right default

    let mut method_choice = Choice::new(135, 52, 240, 24, "Numbering Method:");
    method_choice.add_choice("1, 2, 3|a, b, c|A, B, C|i, ii, iii|I, II, III");
    method_choice.set_value(0);

    let value_input = Input::new(135, 86, 240, 24, "Set Page Number:");
    let mut fmt_input = Input::new(135, 120, 240, 24, "Format:");
    fmt_input.set_value("[Pg #]");

    let mut hint = Frame::new(14, 150, 372, 18, "Leave Set Page Number blank to keep current sequence.");
    hint.set_align(Align::Left | Align::Inside);

    let mut ok = ReturnButton::new(220, 186, 78, 26, "OK");
    let mut cancel = Button::new(308, 186, 78, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let pc = pos_choice.clone();
        let mc = method_choice.clone();
        let vi = value_input.clone();
        let fi = fmt_input.clone();
        ok.set_callback(move |_| {
            let position = match pc.value() {
                0 => PageNumberPosition::None,
                1 => PageNumberPosition::TopLeft,
                2 => PageNumberPosition::TopCenter,
                3 => PageNumberPosition::TopRight,
                4 => PageNumberPosition::AlternatingTop,
                5 => PageNumberPosition::BottomLeft,
                6 => PageNumberPosition::BottomCenter,
                7 => PageNumberPosition::BottomRight,
                8 => PageNumberPosition::AlternatingBottom,
                _ => PageNumberPosition::BottomRight,
            };
            let method = match mc.value() {
                1 => PageNumberMethod::LowerAlpha,
                2 => PageNumberMethod::UpperAlpha,
                3 => PageNumberMethod::LowerRoman,
                4 => PageNumberMethod::UpperRoman,
                _ => PageNumberMethod::Arabic,
            };
            let trimmed_val = vi.value().trim().to_string();
            let new_page_number = if trimmed_val.is_empty() {
                None
            } else {
                trimmed_val.parse::<u16>().ok().filter(|&v| v >= 1)
            };
            let trimmed_fmt = fi.value();
            let format = if trimmed_fmt.trim().is_empty() {
                None
            } else {
                Some(trimmed_fmt)
            };
            *res.borrow_mut() = Some(PageNumberingDialogResult {
                position,
                method,
                new_page_number,
                format,
            });
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// Show Motif Suppress Page Characteristics dialog returning the 8-bit `0xD1 0x02` mask.
pub fn show_suppress_dialog() -> Option<u8> {
    let result: Rc<RefCell<Option<u8>>> = Rc::new(RefCell::new(None));

    let mut win = Window::default()
        .with_size(320, 272)
        .with_label("Suppress");
    win.make_modal(true);

    let items: [(u8, &str); 8] = [
        (SUPPRESS_PAGE_NUMBER, "Page numbering"),
        (SUPPRESS_PRINT_BOTTOM_CENTER, "Print page number at bottom center"),
        (SUPPRESS_HEADER_A, "Header A"),
        (SUPPRESS_HEADER_B, "Header B"),
        (SUPPRESS_FOOTER_A, "Footer A"),
        (SUPPRESS_FOOTER_B, "Footer B"),
        (SUPPRESS_WATERMARK_A, "Watermark A"),
        (SUPPRESS_WATERMARK_B, "Watermark B"),
    ];
    let mut checks: Vec<(u8, CheckButton)> = Vec::with_capacity(8);
    for (i, (bit, label)) in items.into_iter().enumerate() {
        let cb = CheckButton::new(16, 16 + (i as i32) * 24, 288, 22, label);
        checks.push((bit, cb));
    }

    let mut ok = ReturnButton::new(140, 228, 78, 26, "OK");
    let mut cancel = Button::new(228, 228, 78, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let mut mask = 0u8;
            for (bit, cb) in &checks {
                if cb.is_checked() {
                    mask |= *bit;
                }
            }
            *res.borrow_mut() = Some(mask);
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = *result.borrow();
    out
}

pub fn show_font_info_dialog(family: &str, size_50pt: u32, resolved: Option<&str>) {
    let pt = size_50pt as f32 / 50.0;
    let res = resolved.unwrap_or("(fallback metrics — no Type 1 font loaded)");
    let msg = format!(
        "Document Initial Font\n\nFamily: {family}\nSize: {pt:.1} pt ({size_50pt} / 50 pt)\nResolved Type 1 face: {res}\n\nNote: Use F6 (Bold), F7 (Italic), F8 (Underline) or Format toolbar toggles for inline styling."
    );
    show_info_window("Font", &msg, 420, 175);
}

pub fn show_word_count_dialog(stats: DocumentStats) {
    let msg = format!(
        "Pages: {}\nWords: {}\nCharacters: {}\nVisual lines: {}\nTokens: {}\nFormatting codes: {}\nWPD prefix packets: {}",
        stats.pages,
        stats.words,
        stats.characters,
        stats.lines,
        stats.tokens,
        stats.formatting_codes,
        stats.packet_count
    );
    show_info_window("Word Count", &msg, 280, 195);
}

pub fn show_document_info_dialog(path: Option<&str>, stats: DocumentStats, wpu_info: &str) {
    let p = path.unwrap_or("(unsaved buffer)");
    let msg = format!(
        "File: {p}\n{wpu_info}\n\nPages: {}  |  Tokens: {}  |  Codes: {}  |  Packets: {}",
        stats.pages, stats.tokens, stats.formatting_codes, stats.packet_count
    );
    show_info_window("Document Information", &msg, 440, 175);
}

pub fn show_shortcuts_dialog() {
    let msg = "\
Alt+F3        Toggle Reveal Codes
Ctrl+N/O/S    New / Open / Save (.wpd)
Ctrl+Z / Y    Undo / Redo
Ctrl+X/C/V    Cut / Copy / Paste
Ctrl+A        Select All
F6 / Ctrl+B   Bold
F7 / Ctrl+I   Italic
F8 / Ctrl+U   Underline
F9            Font Information
Ctrl+Space    Hard Space [HSpc]
Ctrl+Enter    Hard Page [HPg]
Shift+Arrows  Extend Selection
Double-click  Select Word
Triple-click  Select Line/Paragraph
Drag Divider  Resize Reveal Codes Pane";
    show_info_window("Keyboard Shortcuts", msg, 360, 315);
}

pub fn show_about_dialog() {
    let msg = "\
wordexact 0.1.0\n\
Clean-room Rust reimplementation of WordPerfect 8.1 for Linux\n\n\
Architecture:\n\
• wp-core: Headless WPU (1200 units/in) & .wpd codec\n\
• wp-render: FreeType deterministic RGBA software renderer\n\
• wp-gui: fltk-rs Motif-style shell via fl_draw_image()\n\n\
License: MIT OR Apache-2.0";
    show_info_window("About wordexact", msg, 420, 215);
}

fn show_info_window(title: &str, body: &str, w: i32, h: i32) {
    let mut win = Window::default().with_size(w, h).with_label(title);
    win.make_modal(true);
    let mut frame = Frame::new(14, 12, w - 28, h - 58, "");
    frame.set_frame(FrameType::ThinDownBox);
    frame.set_align(Align::Left | Align::Top | Align::Inside | Align::Wrap);
    frame.set_label(body);
    let mut ok = ReturnButton::new(w - 92, h - 38, 78, 26, "OK");
    {
        let mut w_close = win.clone();
        ok.set_callback(move |_| w_close.hide());
    }
    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
}
