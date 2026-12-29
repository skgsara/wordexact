//! Classic Motif-style FLTK dialogs for `wordexact`.

use crate::state::DocumentStats;
use fltk::app;
use fltk::button::{Button, ReturnButton};
use fltk::dialog::{self, FileDialog, FileDialogOptions, FileDialogType};
use fltk::enums::{Align, FrameType};
use fltk::frame::Frame;
use fltk::input::FloatInput;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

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
        "Words: {}\nCharacters: {}\nVisual lines: {}\nTokens: {}\nFormatting codes: {}\nWPD prefix packets: {}",
        stats.words,
        stats.characters,
        stats.lines,
        stats.tokens,
        stats.formatting_codes,
        stats.packet_count
    );
    show_info_window("Word Count", &msg, 280, 175);
}

pub fn show_document_info_dialog(path: Option<&str>, stats: DocumentStats, wpu_info: &str) {
    let p = path.unwrap_or("(unsaved buffer)");
    let msg = format!(
        "File: {p}\n{wpu_info}\n\nTokens: {}  |  Codes: {}  |  Packets: {}",
        stats.tokens, stats.formatting_codes, stats.packet_count
    );
    show_info_window("Document Information", &msg, 420, 165);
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
