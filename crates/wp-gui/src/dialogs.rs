//! Classic Motif-style FLTK dialogs for `wordexact`.

use fltk::app;
use fltk::button::{Button, CheckButton, RadioRoundButton, ReturnButton};
use fltk::dialog::{self, FileDialog, FileDialogOptions, FileDialogType};
use fltk::enums::{Align, Font, FrameType};
use fltk::frame::Frame;
use fltk::group::Group;
use fltk::input::{Input, IntInput};
use fltk::menu::Choice;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wp_core::{
    AdvanceKind,
    Attribute, InlineNumberKind, PartNumber, PartNumberOp,
    PageNumberMethod, RawVariableFunction,
    TabSetDef,
    Token, };

/// Prompt to open a WordPerfect or convertible document file.
pub fn open_file_dialog() -> Option<PathBuf> {
    let mut dlg = FileDialog::new(FileDialogType::BrowseFile);
    dlg.set_title("Open Document");
    dlg.set_filter(
        "WordPerfect Documents\t*.{wpd,WPD,wp,WP,wp5,wp4,doc}\n\
         Rich Text Format\t*.{rtf,RTF}\n\
         HTML Documents\t*.{html,htm,HTML,HTM}\n\
         Plain Text\t*.{txt,TXT,csv,tsv}\n\
         All Files\t*",
    );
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

/// WP 8.1's "Save changes to ...?" prompt. Return answers Yes (save).
pub fn confirm_unsaved_dialog(doc_name: &str) -> UnsavedChoice {
    let msg = format!("Save changes to {doc_name}?");
    match button_dialog("WordPerfect", &msg, ["&Yes", "&No", "&Cancel"]) {
        Some(0) => UnsavedChoice::Save,
        Some(1) => UnsavedChoice::Discard,
        _ => UnsavedChoice::Cancel,
    }
}

/// Modal question with up to three equally spaced buttons. The first one is the default, which
/// is what Return activates; Escape and closing the window answer `None`.
/// Show a dialog until one of its two buttons is pressed. Returns `true` for `ok`.
pub(crate) fn run_modal(mut win: Window, mut ok: ReturnButton, mut cancel: Button) -> bool {
    let accepted = Rc::new(Cell::new(false));
    {
        let accepted = Rc::clone(&accepted);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            accepted.set(true);
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }
    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    accepted.get()
}

pub(crate) fn button_dialog<const N: usize>(title: &str, msg: &str, buttons: [&str; N]) -> Option<usize> {
    const BTN_W: i32 = 84;
    let answer: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
    let msg = wrap_long_words(msg, 56);
    let lines = msg.split('\n').map(|l| 1 + l.chars().count() as i32 / 56).sum::<i32>();
    let w = 380;
    let h = 86 + 16 * lines.max(1);
    let mut win = Window::default().with_size(w, h).with_label(title);
    win.make_modal(true);
    // Escaped: FLTK labels treat '@' as the start of a symbol.
    let label = msg.replace('@', "@@");
    let _msg = Frame::new(16, 12, w - 32, h - 68, None)
        .with_label(&label)
        .with_align(Align::Center | Align::Inside | Align::Wrap);
    let slot = (w - 16) / N as i32;
    for (i, text) in buttons.iter().enumerate() {
        let x = 8 + slot * i as i32 + (slot - BTN_W) / 2;
        let ans = Rc::clone(&answer);
        let mut dlg = win.clone();
        let cb = move || {
            *ans.borrow_mut() = Some(i);
            dlg.hide();
        };
        if i == 0 {
            let mut b = ReturnButton::new(x, h - 40, BTN_W, 28, None).with_label(text);
            let mut cb = cb;
            b.set_callback(move |_| cb());
            let _ = b.take_focus();
        } else {
            let mut b = Button::new(x, h - 40, BTN_W, 28, None).with_label(text);
            let mut cb = cb;
            b.set_callback(move |_| cb());
        }
    }
    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    let out = *answer.borrow();
    out
}

/// Break words longer than `max` characters (long paths) so that a label can wrap them.
fn wrap_long_words(msg: &str, max: usize) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut run = 0usize;
    for ch in msg.chars() {
        if ch.is_whitespace() {
            run = 0;
        } else {
            if run == max {
                out.push('\n');
                run = 0;
            }
            run += 1;
        }
        out.push(ch);
    }
    out
}

/// Answer to the format question asked when saving over a file in another format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFormatChoice {
    WordPerfect68,
    Original,
    /// Pick a name and type in the Save As dialog.
    Other,
}

/// WP 8.1's "File: ... was originally in ... format. Save file in:" dialog.
pub fn show_save_format_dialog(
    file_name: &str,
    original: wp_core::DocumentFormat,
    can_write_original: bool,
) -> Option<SaveFormatChoice> {
    let result: Rc<RefCell<Option<SaveFormatChoice>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(380, 226).with_label("Save Format");
    win.make_modal(true);

    let text = format!(
        "File: {} was originally in\n{} format. Save file in:",
        wrap_long_words(file_name, 44),
        original.display_name()
    )
    .replace('@', "@@");
    let _msg = Frame::new(14, 8, 352, 48, None)
        .with_label(&text)
        .with_align(Align::Left | Align::Inside | Align::Wrap);

    let mut group = Group::new(14, 74, 352, 96, "Format");
    group.set_frame(FrameType::EngravedFrame);
    group.set_align(Align::TopLeft);
    let mut rb_wp = RadioRoundButton::new(24, 80, 330, 24, "WordPerfect 6.x/7/8");
    let orig_label = if can_write_original {
        original.display_name().to_string()
    } else {
        format!("{} (cannot be written)", original.display_name())
    };
    let mut rb_orig = RadioRoundButton::new(24, 108, 330, 24, None).with_label(&orig_label);
    if !can_write_original {
        rb_orig.deactivate();
    }
    let rb_other = RadioRoundButton::new(24, 136, 330, 24, "Other...");
    rb_wp.set_value(true);
    group.end();

    let mut ok = ReturnButton::new(196, 184, 80, 28, "OK");
    let mut cancel = Button::new(286, 184, 80, 28, "Cancel");
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            *res.borrow_mut() = Some(if rb_other.value() {
                SaveFormatChoice::Other
            } else if rb_orig.value() {
                SaveFormatChoice::Original
            } else {
                SaveFormatChoice::WordPerfect68
            });
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }
    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    let out = *result.borrow();
    out
}

/// Ask whether a copy of a password-protected document keeps its password.
pub fn confirm_keep_password_dialog(doc_name: &str) -> Option<bool> {
    let msg = format!("{doc_name} is password-protected.\nKeep the password on the saved file?");
    match button_dialog("Password Protection", &msg, ["&Yes", "&No", "&Cancel"]) {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

/// Question before a password-protected document is saved in a format that has no password.
/// Return keeps it from being written.
pub fn confirm_drop_password_dialog(doc_name: &str, format: wp_core::DocumentFormat) -> bool {
    let msg = format!(
        "{doc_name} is password-protected, but {} files cannot be.\n\
         Save an unprotected copy that anyone can read?",
        format.display_name()
    );
    button_dialog("Password Protection", &msg, ["&Cancel", "&Save"]) == Some(1)
}

/// What to do with letters that become question marks in WordPerfect's formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LostLetters {
    Save,
    SaveAs,
}

/// Ask before letters are lost for which WordPerfect's formats have no place. `None`: do not save.
pub fn show_lost_letters_dialog(doc_name: &str, count: usize, first: &str) -> Option<LostLetters> {
    let what = if count == 1 { "1 letter".to_string() } else { format!("{count} letters") };
    let msg = format!(
        "{doc_name} has {what} that WordPerfect's format has no place for:\n{first}\n\
         They become question marks in the file. Word, RTF, HTML and plain text files can hold them."
    );
    match button_dialog("Save", &msg, ["&Cancel", "&Save", "Save &As..."])? {
        1 => Some(LostLetters::Save),
        2 => Some(LostLetters::SaveAs),
        _ => None,
    }
}

/// Ask whether condensing may replace subdocument files that were changed by something else.
pub fn show_changed_subdocuments_dialog(paths: &[String]) -> bool {
    let msg = format!(
        "Changed by another window or program since the master document was expanded:\n{}\n\
         Overwriting discards those changes. Otherwise the text stays expanded.",
        paths.join("\n")
    );
    button_dialog("File Changed", &msg, ["&Cancel", "&Overwrite"]) == Some(1)
}

/// Decision about expanded text that is not in the files of its subdocuments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedSubdocs {
    Save,
    Discard,
    /// Leave the text expanded.
    Keep,
}

/// Ask what to do with changed subdocuments when condensing was not to save them.
pub fn show_unsaved_subdocuments_dialog(paths: &[String]) -> UnsavedSubdocs {
    let msg = format!(
        "The text of these subdocuments is not saved in their files:\n{}\n\
         Cancel leaves it expanded.",
        paths.join("\n")
    );
    match button_dialog("Save Subdocuments", &msg, ["&Save", "&Discard", "&Cancel"]) {
        Some(0) => UnsavedSubdocs::Save,
        Some(1) => UnsavedSubdocs::Discard,
        _ => UnsavedSubdocs::Keep,
    }
}

/// Decision about one document found in the Timed Backup folder at startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoverChoice {
    Open,
    Delete,
    /// Decide later; the document is offered again at the next start.
    Later,
}

/// Offer a Timed Backup left over by a session that did not exit cleanly. Return opens it.
pub fn show_recover_dialog(
    title: &str,
    original: Option<&Path>,
    age: Option<std::time::Duration>,
) -> RecoverChoice {
    let mut msg = format!("wordexact did not close properly. A timed backup of {title} exists.");
    if let Some(p) = original {
        msg.push_str(&format!("\nFile: {}", p.display()));
    }
    if let Some(age) = age {
        let mins = age.as_secs() / 60;
        let when = match mins {
            0 => "less than a minute ago".to_string(),
            1..=119 => format!("{mins} minute(s) ago"),
            120..=2879 => format!("{} hours ago", mins / 60),
            _ => format!("{} days ago", mins / 1440),
        };
        msg.push_str(&format!("\nBacked up {when}."));
    }
    match button_dialog("Timed Backup", &msg, ["&Open", "&Delete", "&Later"]) {
        Some(0) => RecoverChoice::Open,
        Some(1) => RecoverChoice::Delete,
        _ => RecoverChoice::Later,
    }
}

/// Tell that a timed backup cannot be reached now. True when it should not be offered again;
/// Return keeps it.
pub fn show_missing_backup_dialog(title: &str, data: &Path) -> bool {
    let msg = format!(
        "wordexact did not close properly. The timed backup of {title} cannot be found now:\n{}\n\
         If it is on a drive that is not connected, connect it and start wordexact again.",
        data.display()
    );
    button_dialog("Timed Backup", &msg, ["&Keep", "&Forget"]) == Some(1)
}

/// Second question before a recovery copy is deleted for good. Return keeps it.
pub fn confirm_delete_backup_dialog(title: &str) -> bool {
    let msg = format!("Delete the timed backup of {title}? This cannot be undone.");
    button_dialog("Timed Backup", &msg, ["&Keep", "&Delete"]) == Some(1)
}

pub fn show_error_dialog(msg: &str) {
    dialog::alert_default(msg);
}

/// Show the Number Values dialog. Returns the codes that make the changes.
pub fn show_number_values_dialog() -> Option<Vec<Token>> {
    let result = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(420, 236).with_label("Number Values");
    win.make_modal(true);

    for (x, label) in [(110, "New number"), (210, "Add or take"), (300, "Written as")] {
        let mut head = Frame::new(x, 10, 100, 20, label);
        head.set_align(Align::Left | Align::Inside);
    }
    let kinds = [
        ("Page:", InlineNumberKind::PageNumber),
        ("Secondary:", InlineNumberKind::Part(PartNumber::SecondaryPage)),
        ("Chapter:", InlineNumberKind::Part(PartNumber::Chapter)),
        ("Volume:", InlineNumberKind::Part(PartNumber::Volume)),
        ("Total pages:", InlineNumberKind::TotalPages),
    ];
    let mut rows = Vec::new();
    for ((label, kind), y) in kinds.into_iter().zip((34..).step_by(30)) {
        let mut value = Input::new(110, y, 80, 24, label);
        let mut change = Input::new(210, y, 70, 24, "");
        if kind == InlineNumberKind::TotalPages {
            value.deactivate();
            change.deactivate();
        }
        let mut method = Choice::new(300, y, 104, 24, "");
        method.add_choice("(as before)|1, 2, 3|a, b, c|A, B, C|i, ii, iii|I, II, III");
        method.set_value(0);
        rows.push((kind, value, change, method));
    }
    let mut ok = ReturnButton::new(236, 196, 78, 26, "OK");
    let mut cancel = Button::new(326, 196, 78, 26, "Cancel");

    ok.set_callback({
        let (result, mut w) = (Rc::clone(&result), win.clone());
        move |_| {
            let mut codes = Vec::new();
            for (kind, value, change, method) in &rows {
                let part = match kind {
                    InlineNumberKind::Part(part) => Some(*part),
                    _ => None,
                };
                let method = match method.value() {
                    1 => Some(PageNumberMethod::Arabic),
                    2 => Some(PageNumberMethod::LowerAlpha),
                    3 => Some(PageNumberMethod::UpperAlpha),
                    4 => Some(PageNumberMethod::LowerRoman),
                    5 => Some(PageNumberMethod::UpperRoman),
                    _ => None,
                };
                codes.extend(method.map(|m| match kind {
                    InlineNumberKind::PageNumber => RawVariableFunction::page_number_method_code(m),
                    InlineNumberKind::TotalPages => RawVariableFunction::total_pages_method_code(m),
                    _ => RawVariableFunction::part_number_code(part, PartNumberOp::Method(m)),
                }));
                let (value, change) = (value.value(), change.value());
                if !value.trim().is_empty() {
                    match value.trim().parse::<u16>() {
                        Ok(n) if n > 0 || part.is_some() => {
                            codes.push(RawVariableFunction::part_number_code(part, PartNumberOp::Set(n)));
                        }
                        _ => return show_error_dialog("Numbers must be between 1 and 65535."),
                    }
                }
                if !change.trim().is_empty() {
                    let Ok(n @ -100..=100) = change.trim().parse::<i32>() else {
                        return show_error_dialog("At most 100 can be added or taken.");
                    };
                    let step = if n > 0 { PartNumberOp::Increase } else { PartNumberOp::Decrease };
                    codes.extend((0..n.abs()).map(|_| RawVariableFunction::part_number_code(part, step)));
                }
            }
            if !codes.is_empty() {
                *result.borrow_mut() = Some(codes.into_iter().map(Token::RawVariable).collect());
            }
            w.hide();
        }
    });
    cancel.set_callback({
        let mut w = win.clone();
        move |_| w.hide()
    });

    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    let out = result.borrow_mut().take();
    out
}

/// Result returned from the interactive Font modal dialog.
#[derive(Debug, Clone)]
pub struct FontDialogResult {
    pub family: String,
    pub size_pt: f64,
    pub color_rgb: Option<[u8; 3]>,
    pub attrs: Vec<Attribute>,
    pub hidden: bool,
    /// Underline Options: spaces, tabs.
    pub underlined: [bool; 2],
    /// A new initial font of the document and its size in points.
    pub initial: Option<(String, f64)>,
}

/// Edit > Paste Special: `Some(true)` for unformatted text, `Some(false)` for WordPerfect text.
pub fn show_paste_special_dialog() -> Option<bool> {
    let form = crate::format_forms::Form::new("Paste Special", 196, 136);
    form.frame(6, 18, 184, 60, "Paste type:");
    let what = form.radios(&[(12, 24, "WordPerfect formatted text"), (12, 50, "Unformatted Text Only")], 0);
    form.run(88).then(|| what.chosen() == 1)
}

/// View > Zoom, with the choices of WP's Set Zoom dialog.
pub fn show_zoom_dialog(current: crate::state::ZoomChoice) -> Option<crate::state::ZoomChoice> {
    use crate::state::ZoomChoice as Z;
    let mut win = Window::default().with_size(230, 236).with_label("Set Zoom");
    win.make_modal(true);
    let mut group = Group::new(8, 18, 214, 164, "Zoom");
    group.set_frame(FrameType::EngravedFrame);
    group.set_align(Align::TopLeft);
    let choices = [
        ("50%", Z::Percent(50), 16, 28),
        ("75%", Z::Percent(75), 16, 54),
        ("100%", Z::Percent(100), 16, 80),
        ("150%", Z::Percent(150), 16, 106),
        ("200%", Z::Percent(200), 110, 28),
        ("Margin Width", Z::MarginWidth, 110, 54),
        ("Page Width", Z::PageWidth, 110, 80),
        ("Full Page", Z::FullPage, 110, 106),
    ];
    let mut radios = Vec::new();
    for (label, choice, x, y) in choices {
        let mut r = RadioRoundButton::new(x, y, 104, 22, label);
        r.set_value(choice == current);
        radios.push((r, choice));
    }
    let mut other = RadioRoundButton::new(16, 142, 60, 22, "Other:");
    let known = radios.iter().any(|(r, _)| r.value());
    other.set_value(!known);
    let _ = Frame::new(132, 142, 20, 24, "%");
    group.end();
    // Outside the group: Return in a field inside a group moves on to the next field instead of
    // pressing OK.
    let mut pct = IntInput::new(80, 142, 50, 24, "");
    pct.set_value(&match current {
        Z::Percent(p) => p.to_string(),
        _ => "100".to_string(),
    });
    let ok = ReturnButton::new(8, 198, 70, 26, "OK");
    let cancel = Button::new(84, 198, 70, 26, "Cancel");
    let _help = crate::part_dialogs::help_button(166, 198, 56, 26);
    win.end();
    if !run_modal(win, ok, cancel) {
        return None;
    }
    let picked = radios.iter().find(|(r, _)| r.value()).map(|(_, c)| *c);
    Some(picked.unwrap_or_else(|| {
        Z::Percent(pct.value().trim().parse::<u16>().unwrap_or(100).clamp(25, 400))
    }))
}

/// Inches typed into a field (with or without the `"`) as WPU, 1200 to the inch.
pub(crate) fn inches_to_wpu(text: &str) -> Option<i32> {
    let v: f64 = text.trim().trim_end_matches('"').trim().parse().ok()?;
    v.is_finite().then(|| (v * 1200.0).round() as i32)
}

pub(crate) fn wpu_to_inches(wpu: i32) -> String {
    let text = format!("{:.3}", f64::from(wpu) / 1200.0);
    format!("{}\"", text.trim_end_matches('0').trim_end_matches('.'))
}

/// WP's Toolbars dialog: a list of bars with check boxes. Returns which are on, in the same order.
pub fn show_toolbars_dialog(bars: &[(&str, bool)]) -> Option<Vec<bool>> {
    let mut win = Window::default().with_size(260, 258).with_label("Toolbars");
    win.make_modal(true);
    let mut title = Frame::new(6, 4, 200, 20, "Available toolbars");
    title.set_align(Align::Left | Align::Inside);
    title.set_label_font(Font::HelveticaBold);
    title.set_label_size(12);
    let mut list = fltk::browser::CheckBrowser::new(6, 26, 248, 176, None);
    crate::reference_forms::use_keys(&mut list);
    list.set_text_size(12);
    for (name, on) in bars {
        list.add(name, *on);
    }
    let mut sep = Frame::new(0, 208, 260, 2, None);
    sep.set_frame(FrameType::EngravedFrame);
    let ok = ReturnButton::new(8, 220, 56, 26, "OK");
    let cancel = Button::new(103, 220, 54, 26, "Cancel");
    let _help = crate::part_dialogs::help_button(202, 220, 50, 26);
    if !run_modal(win, ok, cancel) {
        return None;
    }
    let on: Vec<bool> = (1..=bars.len() as i32).map(|i| list.checked(i)).collect();
    // Two of the names are the property bar and the application bar.
    if on.iter().skip(3).filter(|&&b| b).count() > crate::toolbars::MOST {
        show_error_dialog("The most toolbars that can be shown has been reached. Close one of them first.");
        return None;
    }
    Some(on)
}

pub fn show_about_dialog() {
    let msg = concat!(
        "wordexact ",
        env!("CARGO_PKG_VERSION"),
        "\n\nA word processor for WordPerfect documents, written anew after WordPerfect 8.1 for Linux. \
         An independent program without any code of the original.\n\n\
         License: MIT OR Apache-2.0. Based in part on the work of the FLTK project \
         (https://www.fltk.org) and of the FreeType Team (https://www.freetype.org)."
    );
    while let Some(more) = show_info_window("About wordexact", msg, 420, 215, &["License...", "Copyright..."]) {
        if more == 0 {
            show_info_window("License", include_str!("../../../LICENSE-MIT"), 560, 420, &[]);
        } else {
            let text = "Copyright (c) 2026 The wordexact contributors.\n\n\
                 FLTK: Copyright (c) 1998-2026 Bill Spitzak and others.\n\
                 FreeType: Copyright (c) 1996-2026 The FreeType Project.\n\
                 Bitstream Charter and Courier 10 Pitch: Copyright (c) 1989-1992 Bitstream Inc., Cambridge, MA.\n\n\
                 WordPerfect is a trademark of its owner, who has no part in this program.";
            show_info_window("Copyright", text, 480, 250, &[]);
        }
    }
}

/// Text with OK, and with other buttons in front of it; the answer is which of those was pressed.
fn show_info_window(title: &str, body: &str, w: i32, h: i32, more: &[&str]) -> Option<usize> {
    let mut win = Window::default().with_size(w, h).with_label(title);
    win.make_modal(true);
    let mut frame = Frame::new(14, 12, w - 28, h - 58, "");
    frame.set_frame(FrameType::ThinDownBox);
    frame.set_align(Align::Left | Align::Top | Align::Inside | Align::Wrap);
    frame.set_label(body);
    let pressed = Rc::new(std::cell::Cell::new(None));
    for (i, name) in more.iter().enumerate() {
        let mut b = Button::new(14 + 100 * i as i32, h - 38, 92, 26, None).with_label(name);
        let (pressed, mut win) = (pressed.clone(), win.clone());
        b.set_callback(move |_| {
            pressed.set(Some(i));
            win.hide();
        });
    }
    let mut ok = ReturnButton::new(w - 92, h - 38, 78, 26, "OK");
    {
        let mut w_close = win.clone();
        ok.set_callback(move |_| w_close.hide());
    }
    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    pressed.get()
}

/// Result returned from the Motif Print / Export dialog.
#[derive(Debug, Clone)]
pub struct PrintExportDialogResult {
    pub options: wp_core::ExportOptions,
    pub printer_name: Option<String>,
    pub copies: u16,
    pub collate: bool,
    pub duplex: wp_core::DuplexMode,
    pub spool_to_file: Option<PathBuf>,
    pub what: PrintWhat,
    /// Multiple Pages.
    pub range: Option<wp_core::PrintRange>,
    pub quality: wp_core::PrintQuality,
    pub black_only: bool,
    pub no_graphics: bool,
    /// The document summary as well.
    pub with_summary: bool,
}

/// Print Selection of the Print dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrintWhat {
    Document,
    /// Document on Disk: a file that stays closed.
    File(PathBuf),
    Summary,
    SelectedText,
}

/// Prompt to choose a destination `.pdf` path.
pub fn save_pdf_file_dialog(default_name: Option<&str>) -> Option<PathBuf> {
    let mut dlg = FileDialog::new(FileDialogType::BrowseSaveFile);
    dlg.set_title("Export PDF 1.4");
    dlg.set_option(FileDialogOptions::SaveAsConfirm);
    dlg.set_filter("PDF Documents\t*.pdf\nAll Files\t*");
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

/// Prompt to choose a destination `.ps` path.
pub fn save_ps_file_dialog(default_name: Option<&str>) -> Option<PathBuf> {
    let mut dlg = FileDialog::new(FileDialogType::BrowseSaveFile);
    dlg.set_title("Export PostScript (DSC 3.0)");
    dlg.set_option(FileDialogOptions::SaveAsConfirm);
    dlg.set_filter("PostScript Documents\t*.ps\nAll Files\t*");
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

// ---- Phase 5 Milestone 4 Dialogs ----

/// Ask what to do with a recording that could not be written; `None` throws it away.
pub fn show_unsaved_recording_dialog(reason: &str) -> Option<PathBuf> {
    let msg = format!("{reason}\nThe recorded macro has not been saved.");
    loop {
        match button_dialog("Record Macro", &msg, ["&Save As...", "&Discard"]) {
            Some(1) => return None,
            // Closing the question is not an answer: the recording exists only here.
            None => {}
            Some(_) => {
                let mut dlg = FileDialog::new(FileDialogType::BrowseSaveFile);
                dlg.set_title("Save Macro (.wcm)");
                dlg.set_option(FileDialogOptions::SaveAsConfirm);
                dlg.set_filter("WordPerfect Macros\t*.wcm\nAll Files\t*");
                dlg.set_preset_file("recorded.wcm");
                dlg.show();
                let p = dlg.filename();
                if !p.as_os_str().is_empty() {
                    return Some(p);
                }
            }
        }
    }
}

// ---- Phase 9 M1 Motif Dialogs ----

/// Result returned from the Tab Set dialog.
#[derive(Debug, Clone)]
pub struct TabSetDialogResult {
    pub tab_set: TabSetDef,
    pub decimal_char: Option<char>,
    pub dot_leader: Option<(char, u8)>,
}

/// Result returned from the Hyphenation dialog.
#[derive(Debug, Clone, Copy)]
pub struct HyphenationDialogResult {
    pub enabled: bool,
    pub left_pct: u8,
    pub right_pct: u8,
}

/// Result returned from the Keep Text Together dialog.
#[derive(Debug, Clone, Copy)]
pub struct KeepTogetherDialogResult {
    pub widow_orphan: Option<bool>,
    pub cond_eop_lines: Option<u8>,
    pub block_protect: Option<bool>,
}

/// Result returned from the Advance dialog.
#[derive(Debug, Clone, Copy)]
pub struct AdvanceDialogResult {
    pub kind: AdvanceKind,
    pub amount_wpu: i32,
    /// From Top of Page: the line stands on the place, and not below it.
    pub text_above: bool,
}

// ============================================================================
// Phase 9 M3: Graphics Boxes, Vector Draw, Chart, Equation & Table Pro Dialogs
// ============================================================================

#[derive(Debug, Clone)]
pub struct TableBordersShadingDialogResult {
    pub meta: wp_core::TableProMeta,
    pub cell_style: Option<wp_core::TableCellStyle>,
}

#[derive(Debug, Clone)]
pub struct TableFormulaDialogResult {
    pub formula: String,
    pub num_format: wp_core::CellNumberFormat,
}

#[derive(Debug, Clone)]
pub struct FloatingCellDialogResult {
    pub name: String,
    pub formula: String,
    pub num_format: wp_core::CellNumberFormat,
}

pub(crate) fn parse_rgb_hex(s: &str) -> Option<[u8; 3]> {
    let t = s.trim().trim_start_matches('#');
    if t.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&t[0..2], 16).ok()?;
    let g = u8::from_str_radix(&t[2..4], 16).ok()?;
    let b = u8::from_str_radix(&t[4..6], 16).ok()?;
    Some([r, g, b])
}

pub(crate) fn choice_to_border_style(idx: i32) -> wp_core::BorderLineStyle {
    match idx {
        0 => wp_core::BorderLineStyle::None,
        2 => wp_core::BorderLineStyle::Double,
        3 => wp_core::BorderLineStyle::Thick,
        4 => wp_core::BorderLineStyle::Dashed,
        5 => wp_core::BorderLineStyle::Dotted,
        6 => wp_core::BorderLineStyle::ThinThick,
        7 => wp_core::BorderLineStyle::ThickThin,
        _ => wp_core::BorderLineStyle::Single,
    }
}

fn choice_to_num_format(tag: i32, dec: u8) -> wp_core::CellNumberFormat {
    wp_core::CellNumberFormat::from_bytes(tag.max(0) as u8, dec)
}

pub fn render_box_preview_rgba(
    renderer: &wp_render::PageRenderer,
    doc: &wp_core::Document,
    w: u32,
    h: u32,
) -> Vec<u8> {
    let cfg = wp_render::RenderConfig {
        width_px: w,
        height_px: h,
        dpi: 72,
        zoom_percent: 100,
        show_reveal_codes: false,
        show_margin_guides: false,
        show_cursor: false,
        show_comments: false,
        show_table_gridlines: true,
        ..wp_render::RenderConfig::default()
    };
    let rendered = renderer.render(doc, &cfg);
    rendered.as_bytes().to_vec()
}

/// Ask for a text file to read, or to write.
pub(crate) fn choose_text_file(save: bool) -> Option<std::path::PathBuf> {
    let kind = if save { FileDialogType::BrowseSaveFile } else { FileDialogType::BrowseFile };
    let mut fd = FileDialog::new(kind);
    fd.set_title(if save { "Save As" } else { "Insert File" });
    fd.show();
    Some(fd.filename()).filter(|p| !p.as_os_str().is_empty())
}

/// Insert Image Box (`0xDB 0x80`) from a WPG/BMP/PNG/JPEG/TIFF/EPS file.
/// Ask for a picture file.
pub(crate) fn choose_picture_file() -> Option<std::path::PathBuf> {
    let mut fd = FileDialog::new(FileDialogType::BrowseFile);
    fd.set_title("Select Graphic File");
    fd.set_filter("Graphics\t*.{wpg,bmp,png,jpg,jpeg,tif,tiff,eps,wmf}");
    fd.show();
    Some(fd.filename()).filter(|p| !p.as_os_str().is_empty())
}

/// Table Pro Borders, Fill & Shading dialog.
pub fn show_table_borders_shading_dialog() -> Option<TableBordersShadingDialogResult> {
    let mut win = Window::default().with_size(400, 290).with_label("Table Borders & Fill");
    win.make_modal(true);

    let name_in = Input::new(135, 16, 240, 24, "Table Name:");
    let mut hdr_rows_in = IntInput::new(135, 50, 60, 24, "Header Rows:");
    hdr_rows_in.set_value("1");

    let mut border_ch = Choice::new(135, 84, 150, 24, "Border Style:");
    border_ch.add_choice("None|Single|Double|Thick|Dashed|Dotted|ThinThick|ThickThin");
    border_ch.set_value(2);
    let mut thick_in = IntInput::new(315, 84, 60, 24, "W:");
    thick_in.set_value("18");

    let mut hdr_fill_in = Input::new(135, 118, 96, 24, "Header Fill:");
    hdr_fill_in.set_value("#D0D8E8");
    let mut alt_fill_in = Input::new(135, 152, 96, 24, "Alt Row Fill:");
    alt_fill_in.set_value("#F2F4F8");

    let cell_fill_in = Input::new(135, 186, 96, 24, "Cell Fill:");
    let mut valign_ch = Choice::new(295, 186, 80, 24, "VAlign:");
    valign_ch.add_choice("Top|Center|Bottom");
    valign_ch.set_value(0);

    let mut ok = ReturnButton::new(205, 240, 80, 28, "OK");
    let mut cancel = Button::new(295, 240, 80, 28, "Cancel");

    let result: Rc<RefCell<Option<TableBordersShadingDialogResult>>> = Rc::new(RefCell::new(None));
    {
        let res = result.clone();
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let meta = wp_core::TableProMeta {
                name: name_in.value().trim().to_string(),
                header_rows: hdr_rows_in.value().parse::<u8>().unwrap_or(0),
                default_border: wp_core::BorderEdgeStyle {
                    style: choice_to_border_style(border_ch.value()),
                    thickness_wpu: thick_in.value().parse::<u16>().unwrap_or(12).max(6),
                    rgb: [0, 0, 0],
                },
                header_fill_rgb: parse_rgb_hex(&hdr_fill_in.value()),
                header_shading_pct: 0,
                alt_row_fill_rgb: parse_rgb_hex(&alt_fill_in.value()),
                alt_row_shading_pct: 0,
            };
            let cfill = parse_rgb_hex(&cell_fill_in.value());
            let va = match valign_ch.value() {
                1 => wp_core::TableVertAlign::Center,
                2 => wp_core::TableVertAlign::Bottom,
                _ => wp_core::TableVertAlign::Top,
            };
            let cell_style = if cfill.is_some() || va != wp_core::TableVertAlign::Top {
                Some(wp_core::TableCellStyle {
                    fill_rgb: cfill,
                    vert_align: va,
                    ..wp_core::TableCellStyle::default()
                })
            } else {
                None
            };
            *res.borrow_mut() = Some(TableBordersShadingDialogResult { meta, cell_style });
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }

    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// Table Pro Formula dialog.
pub fn show_table_formula_dialog() -> Option<TableFormulaDialogResult> {
    let mut win = Window::default().with_size(420, 210).with_label("Table Formula");
    win.make_modal(true);

    let mut form_in = Input::new(90, 18, 312, 24, "Formula:");
    form_in.set_value("=SUM(B2:B5)");

    let mut bx = 90;
    for (lbl, snip) in [
        ("SUM", "SUM(A1:A5)"),
        ("AVE", "AVE(A1:A5)"),
        ("IF", "IF(A1>0, 1, 0)"),
        ("PMT", "PMT(0.05/12, 1000, 12, 0)"),
    ] {
        let mut b = Button::new(bx, 52, 72, 24, lbl);
        let mut fi = form_in.clone();
        b.set_callback(move |_| fi.set_value(snip));
        bx += 78;
    }

    let mut fmt_ch = Choice::new(90, 92, 160, 24, "Format:");
    fmt_ch.add_choice("General|Fixed|Currency|Commas|Percent|Integer|Accounting|Scientific");
    fmt_ch.set_value(2);
    let mut dec_in = IntInput::new(342, 92, 60, 24, "Decimals:");
    dec_in.set_value("2");

    let mut ok = ReturnButton::new(232, 156, 80, 28, "Apply");
    let mut cancel = Button::new(322, 156, 80, 28, "Cancel");

    let result: Rc<RefCell<Option<TableFormulaDialogResult>>> = Rc::new(RefCell::new(None));
    {
        let res = result.clone();
        let mut w = win.clone();
        ok.set_callback(move |_| {
            *res.borrow_mut() = Some(TableFormulaDialogResult {
                formula: form_in.value().trim().to_string(),
                num_format: choice_to_num_format(
                    fmt_ch.value(),
                    dec_in.value().parse::<u8>().unwrap_or(2),
                ),
            });
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }

    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// Insert Floating Cell dialog.
pub fn show_floating_cell_dialog() -> Option<FloatingCellDialogResult> {
    let mut win = Window::default().with_size(400, 190).with_label("Insert Floating Cell");
    win.make_modal(true);

    let mut name_in = Input::new(95, 18, 284, 24, "Name:");
    name_in.set_value("TotalCell");
    let mut form_in = Input::new(95, 52, 284, 24, "Formula:");
    form_in.set_value("TABLE_A.D5");

    let mut fmt_ch = Choice::new(95, 86, 150, 24, "Format:");
    fmt_ch.add_choice("General|Fixed|Currency|Commas|Percent|Integer|Accounting|Scientific");
    fmt_ch.set_value(2);
    let mut dec_in = IntInput::new(320, 86, 59, 24, "Dec:");
    dec_in.set_value("2");

    let mut ok = ReturnButton::new(209, 138, 80, 28, "Insert");
    let mut cancel = Button::new(299, 138, 80, 28, "Cancel");

    let result: Rc<RefCell<Option<FloatingCellDialogResult>>> = Rc::new(RefCell::new(None));
    {
        let res = result.clone();
        let mut w = win.clone();
        ok.set_callback(move |_| {
            *res.borrow_mut() = Some(FloatingCellDialogResult {
                name: name_in.value().trim().to_string(),
                formula: form_in.value().trim().to_string(),
                num_format: choice_to_num_format(
                    fmt_ch.value(),
                    dec_in.value().parse::<u8>().unwrap_or(2),
                ),
            });
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }

    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

// ---- Phase 9 M4 Motif Modal Dialogs ----

/// Date/Time dialog result.
#[derive(Debug, Clone)]
pub struct DateDialogResult {
    pub format: Vec<u16>,
    pub automatic: bool,
}

/// Classic Motif Multi-Key Sort dialog.
pub fn show_sort_dialog() -> Option<wp_core::SortOptions> {
    let result: Rc<RefCell<Option<wp_core::SortOptions>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(380, 230).with_label("Sort Document");
    win.make_modal(true);

    let mut rt_ch = Choice::new(120, 18, 240, 24, "Sort By:");
    rt_ch.add_choice("Lines|Paragraphs|Merge Records|Table Rows");
    rt_ch.set_value(0);

    let mut kt_ch = Choice::new(120, 52, 240, 24, "Key Type:");
    kt_ch.add_choice("Alphanumeric|Numeric");
    kt_ch.set_value(0);

    let mut ord_ch = Choice::new(120, 86, 240, 24, "Order:");
    ord_ch.add_choice("Ascending|Descending");
    ord_ch.set_value(0);

    let mut field_in = IntInput::new(120, 120, 72, 24, "Field:");
    field_in.set_value("1");
    let mut word_in = IntInput::new(288, 120, 72, 24, "Word:");
    word_in.set_value("1");

    let chk_case = CheckButton::new(120, 152, 220, 22, "Case sensitive");

    let mut ok = ReturnButton::new(190, 188, 80, 28, "Sort");
    let mut cancel = Button::new(280, 188, 80, 28, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let record_type = match rt_ch.value() {
                1 => wp_core::SortRecordType::Paragraph,
                2 => wp_core::SortRecordType::MergeRecord,
                3 => wp_core::SortRecordType::TableRow,
                _ => wp_core::SortRecordType::Line,
            };
            let key_type = if kt_ch.value() == 1 {
                wp_core::SortKeyType::Numeric
            } else {
                wp_core::SortKeyType::Alpha
            };
            let order = if ord_ch.value() == 1 {
                wp_core::SortOrder::Descending
            } else {
                wp_core::SortOrder::Ascending
            };
            let field = field_in.value().trim().parse::<usize>().unwrap_or(1).max(1);
            let word = word_in.value().trim().parse::<i32>().unwrap_or(1).max(1);
            *res.borrow_mut() = Some(wp_core::SortOptions {
                record_type,
                keys: vec![wp_core::SortKey {
                    key_type,
                    order,
                    field,
                    line: 1,
                    word,
                }],
                case_sensitive: chk_case.is_checked(),
                ..wp_core::SortOptions::default()
            });
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }

    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// Prompt for a document encryption/decryption password.
pub fn show_password_dialog(title: &str, prompt: &str) -> Option<String> {
    let result: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(340, 140).with_label(title);
    win.make_modal(true);

    let _lbl = Frame::new(14, 14, 312, 24, prompt).with_align(Align::Left | Align::Inside);
    let pw_in = fltk::input::SecretInput::new(94, 46, 232, 24, "Password:");

    let mut ok = ReturnButton::new(156, 94, 80, 28, "OK");
    let mut cancel = Button::new(246, 94, 80, 28, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let v = pw_in.value();
            if !v.is_empty() {
                *res.borrow_mut() = Some(v);
            }
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }

    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}
