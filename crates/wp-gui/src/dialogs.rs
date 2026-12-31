//! Classic Motif-style FLTK dialogs for `wordexact`.

use crate::icons::{apply_icon, IconId};
use crate::state::DocumentStats;
use fltk::app;
use fltk::browser::HoldBrowser;
use fltk::button::{Button, CheckButton, RadioRoundButton, ReturnButton};
use fltk::dialog::{self, FileDialog, FileDialogOptions, FileDialogType};
use fltk::enums::{Align, Color, FrameType};
use fltk::frame::Frame;
use fltk::group::{Group, Scroll, Tabs};
use fltk::input::{FloatInput, Input, IntInput, MultilineInput};
use fltk::menu::Choice;
use fltk::prelude::*;
use fltk::text::{TextBuffer, TextEditor};
use fltk::window::Window;
use crate::box_edit::EditPart;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wp_core::sheet::LabelForm;
use wp_core::{
    parse_macro, wp_charset_entries, wp_charset_info, wp_extended_char_to_unicode, AdvanceKind,
    Attribute, CenterPageMode, ColorScheme, ColumnType, CompareGranularity, CompareOptions,
    CounterAction, CounterPacketDef, CrossRefKind, DefList, DefToa, DefToc, DefaultViewPref,
    DefaultZoomPref, DocumentSummary, FindOptions, FootnoteOptions, HeaderFooterKind,
    HeaderFooterOccurrence, HyperlinkDef, InlineNumberKind, Justification, KeyboardProfile, MeasureUnit, NoteKind, PartNumber, PartNumberOp,
    OutlinePreset, PageNumberMethod, PageNumberPosition, Preferences, RawVariableFunction,
    RedlineMethod, SaveWorkspacePref, StyleDefinition, StyleKind, TabAlign, TabSetDef, TabStop,
    TocPageFormat, Token, WatermarkKind, Wpu, SUPPRESS_FOOTER_A, SUPPRESS_FOOTER_B,
    SUPPRESS_HEADER_A, SUPPRESS_HEADER_B, SUPPRESS_PAGE_NUMBER, SUPPRESS_PRINT_BOTTOM_CENTER,
    SUPPRESS_WATERMARK_A, SUPPRESS_WATERMARK_B, WP_CHARSET_COUNT,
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

/// `text` as one entry of a menu: these characters would divide it or mark a letter.
fn menu_text(text: &str) -> String {
    text.replace('|', " ").replace('\\', "\\\\").replace('/', "\\/").replace('&', "&&")
}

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

/// Prompt to choose a destination path for Save / Save As (`.wpd`, `.rtf`, `.html`, `.txt`).
pub fn save_file_dialog(suggested: Option<&Path>) -> Option<PathBuf> {
    let mut dlg = FileDialog::new(FileDialogType::BrowseSaveFile);
    dlg.set_title("Save Document");
    dlg.set_option(FileDialogOptions::SaveAsConfirm);
    dlg.set_filter(
        "WordPerfect Documents\t*.wpd\n\
         Rich Text Format\t*.rtf\n\
         HTML Documents\t*.html\n\
         Plain Text\t*.txt\n\
         All Files\t*",
    );
    if let Some(name) = suggested.and_then(Path::file_name).and_then(|n| n.to_str()) {
        dlg.set_preset_file(name);
    }
    if let Some(dir) = suggested.and_then(Path::parent).filter(|d| d.is_dir()) {
        let _ = dlg.set_directory(&dir);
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
/// Answer of a dialog that can also edit what is there.
#[derive(Debug, Clone)]
pub enum Created<T> {
    New(T),
    Edit(EditPart),
}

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
    win.show();
    while win.shown() {
        app::wait();
    }
    accepted.get()
}

fn button_dialog<const N: usize>(title: &str, msg: &str, buttons: [&str; N]) -> Option<usize> {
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
    win.show();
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
    win.show();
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

/// What to do when the file of a document was changed by something else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangedFileChoice {
    SaveAs,
    Overwrite,
    Cancel,
}

/// Warn that saving would replace changes this document does not have. Return saves under
/// another name.
pub fn show_changed_file_dialog(doc_name: &str) -> ChangedFileChoice {
    let msg = format!(
        "The file {doc_name} was changed by another window or program since it was opened here. \
         Overwriting it discards those changes."
    );
    match button_dialog("File Changed", &msg, ["&Save As...", "&Overwrite", "&Cancel"]) {
        Some(0) => ChangedFileChoice::SaveAs,
        Some(1) => ChangedFileChoice::Overwrite,
        _ => ChangedFileChoice::Cancel,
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
pub fn show_header_footer_dialog() -> Option<Created<HeaderFooterDialogResult>> {
    let result: Rc<RefCell<Option<Created<HeaderFooterDialogResult>>>> = Rc::new(RefCell::new(None));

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

    let mut edit = Button::new(14, 174, 110, 26, "Edit Existing...");
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let kc = kind_choice.clone();
        edit.set_callback(move |_| {
            *res.borrow_mut() = Some(Created::Edit(EditPart::Header(kc.value().clamp(0, 3) as u8)));
            w.hide();
        });
    }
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
            *res.borrow_mut() = Some(Created::New(HeaderFooterDialogResult {
                kind,
                occurrence,
                text: ti.value(),
            }));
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
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow_mut().take();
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

/// Result returned from the Columns modal dialog.
#[derive(Debug, Clone)]
pub enum ColumnsDialogResult {
    Define {
        col_type: ColumnType,
        num_cols: u8,
        gutter_in: f64,
    },
    Discontinue,
}

/// Result returned from the Styles modal dialog.
#[derive(Debug, Clone)]
pub enum StylesDialogResult {
    ApplyHeading(u8),
    ApplyExisting(u16),
    CreateAndApply {
        name: String,
        kind: StyleKind,
        bold: bool,
        italic: bool,
        underline: bool,
        justification: Option<Justification>,
    },
}

/// Show Motif Create Table dialog (default 3x3). Returns `Some((cols, rows))` on OK.
pub fn show_create_table_dialog() -> Option<(usize, usize)> {
    let result: Rc<RefCell<Option<(usize, usize)>>> = Rc::new(RefCell::new(None));

    let mut win = Window::default()
        .with_size(260, 150)
        .with_label("Create Table");
    win.make_modal(true);

    let mut cols_input = Input::new(115, 22, 120, 24, "Columns:");
    cols_input.set_value("3");
    let mut rows_input = Input::new(115, 56, 120, 24, "Rows:");
    rows_input.set_value("3");

    let mut ok = ReturnButton::new(72, 102, 78, 26, "OK");
    let mut cancel = Button::new(158, 102, 78, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let ci = cols_input.clone();
        let ri = rows_input.clone();
        ok.set_callback(move |_| {
            let cols = ci.value().trim().parse::<usize>().unwrap_or(3).clamp(1, 32);
            let rows = ri.value().trim().parse::<usize>().unwrap_or(3).clamp(1, 100);
            *res.borrow_mut() = Some((cols, rows));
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

/// Show Motif Columns dialog supporting Newspaper, Balanced Newspaper, Parallel, and Discontinue.
pub fn show_columns_dialog() -> Option<ColumnsDialogResult> {
    let result: Rc<RefCell<Option<ColumnsDialogResult>>> = Rc::new(RefCell::new(None));

    let mut win = Window::default()
        .with_size(340, 190)
        .with_label("Columns");
    win.make_modal(true);

    let mut type_choice = Choice::new(135, 18, 185, 24, "Type:");
    type_choice.add_choice("Newspaper|Balanced Newspaper|Parallel");
    type_choice.set_value(0);

    let mut num_input = Input::new(135, 52, 185, 24, "Columns:");
    num_input.set_value("2");

    let mut gutter_input = FloatInput::new(135, 86, 185, 24, "Spacing (in):");
    gutter_input.set_value("0.50");

    let mut discont = Button::new(14, 142, 102, 26, "Discontinue");
    let mut ok = ReturnButton::new(156, 142, 78, 26, "OK");
    let mut cancel = Button::new(242, 142, 78, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        discont.set_callback(move |_| {
            *res.borrow_mut() = Some(ColumnsDialogResult::Discontinue);
            w.hide();
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let tc = type_choice.clone();
        let ni = num_input.clone();
        let gi = gutter_input.clone();
        ok.set_callback(move |_| {
            let col_type = match tc.value() {
                1 => ColumnType::BalancedNewspaper,
                2 => ColumnType::Parallel,
                _ => ColumnType::Newspaper,
            };
            let num_cols = ni.value().trim().parse::<u8>().unwrap_or(2).clamp(2, 16);
            let gutter_in = gi.value().trim().parse::<f64>().unwrap_or(0.50).clamp(0.0, 2.0);
            *res.borrow_mut() = Some(ColumnsDialogResult::Define {
                col_type,
                num_cols,
                gutter_in,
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

/// Show Motif Styles dialog listing built-in Headings 1-5 plus existing document styles,
/// with a nested Create Style sub-dialog.
pub fn show_styles_dialog(existing: &[StyleDefinition]) -> Option<StylesDialogResult> {
    let result: Rc<RefCell<Option<StylesDialogResult>>> = Rc::new(RefCell::new(None));

    let mut win = Window::default()
        .with_size(390, 210)
        .with_label("Styles");
    win.make_modal(true);

    let mut entries: Vec<(String, StylesDialogResult)> = Vec::new();
    for lvl in 1..=5u8 {
        entries.push((
            format!("Heading {lvl} (Paragraph)"),
            StylesDialogResult::ApplyHeading(lvl),
        ));
    }
    for def in existing {
        if def.system_id == Some(0xA1)
            || (1..=5).any(|l| def.name == format!("Heading {l}"))
        {
            continue;
        }
        let klabel = match def.kind {
            StyleKind::Open => "Open",
            StyleKind::Character => "Character",
            StyleKind::Paragraph => "Paragraph",
        };
        entries.push((
            format!("{} ({klabel})", def.name),
            StylesDialogResult::ApplyExisting(def.pid),
        ));
    }

    let mut hint = Frame::new(14, 14, 362, 20, "Available Styles:");
    hint.set_align(Align::Left | Align::Inside);

    let mut choice = Choice::new(14, 38, 362, 26, "");
    for (lbl, _) in &entries {
        choice.add_choice(lbl);
    }
    choice.set_value(0);

    let mut create_btn = Button::new(14, 160, 100, 26, "Create...");
    let mut apply_btn = ReturnButton::new(208, 160, 78, 26, "Apply");
    let mut close_btn = Button::new(298, 160, 78, 26, "Close");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        create_btn.set_callback(move |_| {
            if let Some(created) = show_create_style_subdialog() {
                *res.borrow_mut() = Some(created);
                w.hide();
            }
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let ch = choice.clone();
        let ent = entries.clone();
        apply_btn.set_callback(move |_| {
            let idx = ch.value().max(0) as usize;
            if let Some((_, action)) = ent.get(idx) {
                *res.borrow_mut() = Some(action.clone());
            }
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        close_btn.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

fn show_create_style_subdialog() -> Option<StylesDialogResult> {
    let result: Rc<RefCell<Option<StylesDialogResult>>> = Rc::new(RefCell::new(None));

    let mut win = Window::default()
        .with_size(340, 232)
        .with_label("Create Style");
    win.make_modal(true);

    let mut name_input = Input::new(110, 16, 212, 24, "Style name:");
    name_input.set_value("CustomStyle");

    let mut type_choice = Choice::new(110, 48, 212, 24, "Type:");
    type_choice.add_choice("Paragraph|Character|Open");
    type_choice.set_value(0);

    let mut just_choice = Choice::new(110, 80, 212, 24, "Justification:");
    just_choice.add_choice("Unchanged|Left|Center|Right|Full");
    just_choice.set_value(0);

    let bold_cb = CheckButton::new(16, 114, 90, 22, "Bold");
    let italic_cb = CheckButton::new(120, 114, 90, 22, "Italic");
    let under_cb = CheckButton::new(220, 114, 100, 22, "Underline");

    let mut ok = ReturnButton::new(158, 186, 78, 26, "OK");
    let mut cancel = Button::new(244, 186, 78, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let ni = name_input.clone();
        let tc = type_choice.clone();
        let jc = just_choice.clone();
        let bc = bold_cb.clone();
        let ic = italic_cb.clone();
        let uc = under_cb.clone();
        ok.set_callback(move |_| {
            let kind = match tc.value() {
                1 => StyleKind::Character,
                2 => StyleKind::Open,
                _ => StyleKind::Paragraph,
            };
            let justification = match jc.value() {
                1 => Some(Justification::Left),
                2 => Some(Justification::Center),
                3 => Some(Justification::Right),
                4 => Some(Justification::Full),
                _ => None,
            };
            *res.borrow_mut() = Some(StylesDialogResult::CreateAndApply {
                name: ni.value(),
                kind,
                bold: bc.is_checked(),
                italic: ic.is_checked(),
                underline: uc.is_checked(),
                justification,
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

/// Result returned from the interactive Font modal dialog.
#[derive(Debug, Clone)]
pub struct FontDialogResult {
    pub family: String,
    pub size_pt: f64,
    pub color_rgb: Option<[u8; 3]>,
    pub attrs: Vec<Attribute>,
}

/// Interactive Motif Font chooser modeled on WordPerfect 8.1 (`F9`).
pub fn show_font_dialog(
    family: &str,
    size_50pt: u32,
    resolved: Option<&str>,
    active_attrs: &[Attribute],
) -> Option<FontDialogResult> {
    let result: Rc<RefCell<Option<FontDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(450, 345).with_label("Font");
    win.make_modal(true);

    let mut fam_choice = Choice::new(105, 16, 225, 24, "Font Face:");
    let families = ["Roman-WP", "Helve-WP", "Courier-WP", "Times New Roman", "Helvetica", "Courier"];
    let mut fam_idx = 0i32;
    for (idx, f) in families.iter().enumerate() {
        fam_choice.add_choice(f);
        if family.to_ascii_lowercase().contains(&f.to_ascii_lowercase())
            || f.eq_ignore_ascii_case(family)
        {
            fam_idx = idx as i32;
        }
    }
    fam_choice.set_value(fam_idx);

    let mut size_in = FloatInput::new(375, 16, 58, 24, "Size:");
    size_in.set_value(&format!("{:.1}", (size_50pt as f64) / 50.0));

    let res_text = format!(
        "Resolved Type 1: {}",
        resolved.unwrap_or("(fallback metrics)")
    );
    let mut res_lbl = Frame::new(16, 46, 418, 20, "");
    res_lbl.set_label(&res_text);
    res_lbl.set_align(Align::Left | Align::Inside);
    res_lbl.set_label_size(11);

    let mut hdr = Frame::new(16, 72, 200, 18, "Appearance / Position / Size:");
    hdr.set_align(Align::Left | Align::Inside);

    let make_chk = |x: i32, y: i32, label: &str, attr: Attribute| {
        let c = CheckButton::new(x, y, 138, 22, label);
        c.set_checked(active_attrs.contains(&attr));
        c
    };
    let chk_bold = make_chk(20, 96, "Bold", Attribute::Bold);
    let chk_italic = make_chk(20, 120, "Italic", Attribute::Italic);
    let chk_und = make_chk(20, 144, "Underline", Attribute::Underline);
    let chk_dbl = make_chk(20, 168, "Double Und.", Attribute::DoubleUnderline);
    let chk_strike = make_chk(20, 192, "Strikeout", Attribute::Strikeout);

    let chk_redline = make_chk(165, 96, "Redline", Attribute::Redline);
    let chk_smcaps = make_chk(165, 120, "Small Caps", Attribute::SmallCaps);
    let chk_outline = make_chk(165, 144, "Outline", Attribute::Outline);
    let chk_shadow = make_chk(165, 168, "Shadow", Attribute::Shadow);
    let chk_rev = make_chk(165, 192, "Reverse Video", Attribute::ReverseVideo);

    let chk_sup = make_chk(305, 96, "Superscript", Attribute::Superscript);
    let chk_sub = make_chk(305, 120, "Subscript", Attribute::Subscript);
    let chk_fine = make_chk(305, 144, "Fine", Attribute::FinePrint);
    let chk_small = make_chk(305, 168, "Small", Attribute::SmallPrint);
    let chk_large = make_chk(305, 192, "Large", Attribute::Large);
    let chk_vlarge = make_chk(305, 216, "Very Large", Attribute::VeryLarge);
    let chk_xlarge = make_chk(305, 240, "Extra Large", Attribute::ExtraLarge);

    let chk_set_color = CheckButton::new(20, 232, 130, 24, "Set Text Color:");
    let mut color_r = IntInput::new(150, 232, 42, 24, "R");
    color_r.set_value("0");
    let mut color_g = IntInput::new(208, 232, 42, 24, "G");
    color_g.set_value("0");
    let mut color_b = IntInput::new(266, 232, 42, 24, "B");
    color_b.set_value("0");

    let mut ok = ReturnButton::new(266, 296, 80, 26, "OK");
    let mut cancel = Button::new(354, 296, 80, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let fam = fam_choice
                .choice()
                .unwrap_or_else(|| "Roman-WP".to_string());
            let size_pt = size_in.value().trim().parse::<f64>().unwrap_or(12.0).clamp(4.0, 144.0);
            let mut attrs = Vec::new();
            for (chk, attr) in [
                (&chk_bold, Attribute::Bold),
                (&chk_italic, Attribute::Italic),
                (&chk_und, Attribute::Underline),
                (&chk_dbl, Attribute::DoubleUnderline),
                (&chk_strike, Attribute::Strikeout),
                (&chk_redline, Attribute::Redline),
                (&chk_smcaps, Attribute::SmallCaps),
                (&chk_outline, Attribute::Outline),
                (&chk_shadow, Attribute::Shadow),
                (&chk_rev, Attribute::ReverseVideo),
                (&chk_sup, Attribute::Superscript),
                (&chk_sub, Attribute::Subscript),
                (&chk_fine, Attribute::FinePrint),
                (&chk_small, Attribute::SmallPrint),
                (&chk_large, Attribute::Large),
                (&chk_vlarge, Attribute::VeryLarge),
                (&chk_xlarge, Attribute::ExtraLarge),
            ] {
                if chk.is_checked() {
                    attrs.push(attr);
                }
            }
            let color_rgb = if chk_set_color.is_checked() {
                let r = color_r.value().trim().parse::<i32>().unwrap_or(0).clamp(0, 255) as u8;
                let g = color_g.value().trim().parse::<i32>().unwrap_or(0).clamp(0, 255) as u8;
                let b = color_b.value().trim().parse::<i32>().unwrap_or(0).clamp(0, 255) as u8;
                Some([r, g, b])
            } else {
                None
            };
            *res.borrow_mut() = Some(FontDialogResult {
                family: fam,
                size_pt,
                color_rgb,
                attrs,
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

pub fn show_document_info_dialog(path: Option<&str>, stats: DocumentStats, wpu_info: &str) {
    let p = path.unwrap_or("(unsaved buffer)");
    let msg = format!(
        "File: {p}\n{wpu_info}\n\nPages: {}\nWords: {}\nCharacters: {}\nLines: {}\n\nTokens: {}  |  Codes: {}  |  Packets: {}",
        stats.pages,
        stats.words,
        stats.characters,
        stats.lines,
        stats.tokens,
        stats.formatting_codes,
        stats.packet_count
    );
    show_info_window("Document Information", &msg, 440, 240);
}

/// A small modal window with a row of buttons; returns the index of the button pressed.
fn run_buttons(win: &mut Window, buttons: &mut [&mut Button]) -> Option<usize> {
    let pressed: Rc<Cell<Option<usize>>> = Rc::new(Cell::new(None));
    for (i, b) in buttons.iter_mut().enumerate() {
        let mut w = win.clone();
        let p = Rc::clone(&pressed);
        b.set_callback(move |_| {
            p.set(Some(i));
            w.hide();
        });
    }
    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    pressed.get()
}

/// Edit > Paste Special: `Some(true)` for unformatted text, `Some(false)` for WordPerfect text.
pub fn show_paste_special_dialog() -> Option<bool> {
    let mut win = Window::default().with_size(300, 150).with_label("Paste Special");
    win.make_modal(true);
    let _ = Frame::new(12, 8, 276, 20, "Paste the clipboard as:").with_align(Align::Left | Align::Inside);
    let mut formatted = RadioRoundButton::new(24, 34, 250, 22, "WordPerfect text");
    let unformatted = RadioRoundButton::new(24, 58, 250, 22, "Unformatted text");
    formatted.set_value(true);
    let mut ok = Button::new(122, 108, 78, 26, "OK");
    let mut cancel = Button::new(210, 108, 78, 26, "Cancel");
    match run_buttons(&mut win, &mut [&mut ok, &mut cancel]) {
        Some(0) => Some(unformatted.value()),
        _ => None,
    }
}

/// What the Undo/Redo History dialog asks for: so many entries, undone or redone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryRequest {
    pub count: usize,
    pub redo: bool,
}

/// Edit > Undo/Redo History, laid out as WP's: the two lists with the next entry on top, and
/// Undo, Redo and Close. Choosing an entry takes the ones above it along.
pub fn show_undo_history_dialog(undo: &[&str], redo: &[&str]) -> Option<HistoryRequest> {
    let mut win = Window::default().with_size(320, 230).with_label("Undo/Redo History");
    win.make_modal(true);
    let _ = Frame::new(10, 6, 100, 18, "Undo:").with_align(Align::Left | Align::Inside);
    let _ = Frame::new(125, 6, 100, 18, "Redo:").with_align(Align::Left | Align::Inside);
    let mut undo_list = HoldBrowser::new(10, 26, 108, 150, "");
    let mut redo_list = HoldBrowser::new(125, 26, 108, 150, "");
    undo.iter().for_each(|n| undo_list.add(n));
    redo.iter().for_each(|n| redo_list.add(n));
    if !undo.is_empty() {
        undo_list.select(1);
    }
    if !redo.is_empty() {
        redo_list.select(1);
    }
    let mut undo_btn = Button::new(242, 26, 68, 24, "Undo");
    let mut redo_btn = Button::new(242, 56, 68, 24, "Redo");
    let mut close = Button::new(10, 194, 68, 26, "Close");
    if undo.is_empty() {
        undo_btn.deactivate();
    }
    if redo.is_empty() {
        redo_btn.deactivate();
    }
    match run_buttons(&mut win, &mut [&mut undo_btn, &mut redo_btn, &mut close]) {
        Some(0) => Some(HistoryRequest {
            count: undo_list.value().max(1) as usize,
            redo: false,
        }),
        Some(1) => Some(HistoryRequest {
            count: redo_list.value().max(1) as usize,
            redo: true,
        }),
        _ => None,
    }
}

/// Edit > Repeat Next Action: how many times. WP's dialog starts at 8.
pub fn show_repeat_dialog() -> Option<u32> {
    let mut win = Window::default().with_size(300, 110).with_label("Repeat");
    win.make_modal(true);
    let mut times = IntInput::new(232, 14, 50, 24, "Number of Times to Repeat Next Action:");
    times.set_value("8");
    let ok = ReturnButton::new(14, 70, 78, 26, "OK");
    let cancel = Button::new(208, 70, 78, 26, "Cancel");
    win.end();
    run_modal(win, ok, cancel).then(|| times.value().trim().parse::<u32>().unwrap_or(8).max(1))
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
    let cancel = Button::new(152, 198, 70, 26, "Cancel");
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
fn inches_to_wpu(text: &str) -> Option<i32> {
    let v: f64 = text.trim().trim_end_matches('"').trim().parse().ok()?;
    v.is_finite().then(|| (v * 1200.0).round() as i32)
}

fn wpu_to_inches(wpu: i32) -> String {
    let text = format!("{:.3}", f64::from(wpu) / 1200.0);
    format!("{}\"", text.trim_end_matches('0').trim_end_matches('.'))
}

/// Format > Line > Height, as WP's dialog: Auto, or Fixed with a height. Returns the height in
/// WPU, `0` for Auto.
pub fn show_line_height_dialog(current_wpu: u16) -> Option<u16> {
    let mut win = Window::default().with_size(230, 96).with_label("Line Height");
    win.make_modal(true);
    let mut auto = RadioRoundButton::new(10, 12, 60, 22, "Auto");
    let mut fixed = RadioRoundButton::new(74, 12, 62, 22, "Fixed");
    let mut height = Input::new(140, 12, 76, 24, "");
    auto.set_value(current_wpu == 0);
    fixed.set_value(current_wpu != 0);
    // WP offers the height of a 12 point line when none is set.
    height.set_value(&wpu_to_inches(if current_wpu == 0 { 224 } else { i32::from(current_wpu) }));
    let ok = ReturnButton::new(10, 58, 70, 26, "OK");
    let cancel = Button::new(146, 58, 70, 26, "Cancel");
    win.end();
    if !run_modal(win, ok, cancel) {
        return None;
    }
    if auto.value() {
        return Some(0);
    }
    inches_to_wpu(&height.value()).map(|w| w.clamp(1, 0xFFFF) as u16)
}

/// Format > Page > Force Page, with WP's four choices. `Some(None)` is "None".
pub fn show_force_page_dialog() -> Option<Option<wp_core::codes::ForcedPage>> {
    let mut win = Window::default().with_size(210, 190).with_label("Force Page");
    win.make_modal(true);
    let mut group = Group::new(8, 18, 194, 122, "Force");
    group.set_frame(FrameType::EngravedFrame);
    group.set_align(Align::TopLeft);
    let mut none = RadioRoundButton::new(18, 26, 170, 22, "None");
    let odd = RadioRoundButton::new(18, 52, 170, 22, "Current Page Odd");
    let even = RadioRoundButton::new(18, 78, 170, 22, "Current Page Even");
    let new_page = RadioRoundButton::new(18, 104, 170, 22, "New Page");
    none.set_value(true);
    group.end();
    let ok = ReturnButton::new(8, 152, 70, 26, "OK");
    let cancel = Button::new(132, 152, 70, 26, "Cancel");
    win.end();
    if !run_modal(win, ok, cancel) {
        return None;
    }
    Some(if odd.value() {
        Some(wp_core::codes::ForcedPage::Odd)
    } else if even.value() {
        Some(wp_core::codes::ForcedPage::Even)
    } else if new_page.value() {
        Some(wp_core::codes::ForcedPage::New)
    } else {
        None
    })
}

/// Format > Typesetting > Word/Letter Spacing: the two groups of WP's dialog. Returns
/// (letter, word): `0` Normal, `100` WordPerfect Optimal, else percent of optimal.
pub fn show_word_letter_spacing_dialog(current: (u16, u16)) -> Option<(u16, u16)> {
    let mut win = Window::default()
        .with_size(420, 180)
        .with_label("Word Spacing and Letterspacing");
    win.make_modal(true);
    let side = |x: i32, title: &str, value: u16| {
        let mut group = Group::new(x, 18, 198, 108, None);
        group.set_label(title);
        group.set_frame(FrameType::EngravedFrame);
        group.set_align(Align::TopLeft);
        let mut normal = RadioRoundButton::new(x + 10, 26, 170, 22, "Normal");
        let mut optimal = RadioRoundButton::new(x + 10, 50, 170, 22, "WordPerfect Optimal");
        let mut percent = RadioRoundButton::new(x + 10, 74, 128, 22, "Percent of Optimal:");
        normal.set_value(value == 0);
        optimal.set_value(value == 100);
        percent.set_value(value != 0 && value != 100);
        group.end();
        // Outside the group, so that Return in the field presses OK.
        let mut field = IntInput::new(x + 140, 74, 48, 24, "");
        field.set_value(&if value == 0 { 100 } else { value }.to_string());
        (normal, optimal, field)
    };
    let word = side(8, "Word Spacing", current.1);
    let letter = side(214, "Letterspacing", current.0);
    let ok = ReturnButton::new(8, 142, 70, 26, "OK");
    let cancel = Button::new(342, 142, 70, 26, "Cancel");
    win.end();
    if !run_modal(win, ok, cancel) {
        return None;
    }
    let value = |(normal, optimal, field): &(RadioRoundButton, RadioRoundButton, IntInput)| {
        if normal.value() {
            0
        } else if optimal.value() {
            100
        } else {
            // 0 and 100 mean Normal and Optimal; WP's field takes 50 to 250.
            field.value().trim().parse::<u16>().unwrap_or(100).clamp(50, 250)
        }
    };
    Some((value(&letter), value(&word)))
}

/// Format > Paragraph > Format, with the four fields of WP's dialog.
pub fn show_paragraph_format_dialog(
    current: &wp_core::format_codes::ParagraphFormatSpec,
) -> Option<wp_core::format_codes::ParagraphFormatSpec> {
    let mut win = Window::default().with_size(300, 216).with_label("Paragraph Format");
    win.make_modal(true);
    let mut first = Input::new(210, 12, 76, 24, "First Line Indent:");
    let mut spacing = FloatInput::new(210, 42, 76, 24, "Spacing Between Paragraphs:");
    // A frame, not a group: Return in a field inside a group moves on to the next field
    // instead of pressing OK.
    let mut border = Frame::new(8, 88, 284, 78, "Paragraph Adjustments");
    border.set_frame(FrameType::EngravedFrame);
    border.set_align(Align::TopLeft);
    let mut left = Input::new(210, 98, 76, 24, "Left Margin Adjustment:");
    let mut right = Input::new(210, 130, 76, 24, "Right Margin Adjustment:");
    first.set_value(&wpu_to_inches(i32::from(current.first_line_wpu)));
    left.set_value(&wpu_to_inches(i32::from(current.left_adjust_wpu)));
    right.set_value(&wpu_to_inches(i32::from(current.right_adjust_wpu)));
    let lines = f64::from(current.spacing_fp16) / 65536.0;
    spacing.set_value(format!("{lines:.3}").trim_end_matches('0').trim_end_matches('.'));
    let ok = ReturnButton::new(8, 178, 70, 26, "OK");
    let cancel = Button::new(222, 178, 70, 26, "Cancel");
    win.end();
    if !run_modal(win, ok, cancel) {
        return None;
    }
    let length = |field: &Input, old: i16| {
        inches_to_wpu(&field.value()).map_or(old, |w| w.clamp(-32000, 32000) as i16)
    };
    let lines: f64 = spacing.value().trim().parse().unwrap_or(lines);
    Some(wp_core::format_codes::ParagraphFormatSpec {
        first_line_wpu: length(&first, current.first_line_wpu),
        spacing_fp16: (lines.clamp(0.5, 100.0) * 65536.0).round() as u32,
        left_adjust_wpu: length(&left, current.left_adjust_wpu),
        right_adjust_wpu: length(&right, current.right_adjust_wpu),
    })
}

/// View > Toolbars: which bars are shown. The names are those of WP's list; "WordPerfect 8" is
/// its toolbar.
pub fn show_toolbars_dialog(shown: (bool, bool, bool)) -> Option<(bool, bool, bool)> {
    let mut win = Window::default().with_size(260, 170).with_label("Toolbars");
    win.make_modal(true);
    let _ = Frame::new(12, 8, 200, 20, "Available toolbars")
        .with_align(Align::Left | Align::Inside);
    let mut list = Frame::new(12, 30, 236, 84, "");
    list.set_frame(FrameType::DownBox);
    list.set_color(Color::White);
    let mut checks = Vec::new();
    for (i, (label, on)) in [
        ("Property Bar", shown.1),
        ("Application Bar", shown.2),
        ("WordPerfect 8", shown.0),
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = CheckButton::new(18, 36 + 24 * i as i32, 220, 22, label);
        c.set_color(Color::White);
        c.set_value(on);
        checks.push(c);
    }
    let mut ok = ReturnButton::new(12, 130, 78, 26, "OK");
    let mut cancel = Button::new(170, 130, 78, 26, "Cancel");
    let accepted = Rc::new(Cell::new(false));
    {
        let mut w = win.clone();
        let a = Rc::clone(&accepted);
        ok.set_callback(move |_| {
            a.set(true);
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
    accepted
        .get()
        .then(|| (checks[2].value(), checks[0].value(), checks[1].value()))
}

pub fn show_shortcuts_dialog() {
    // The keys of WP 8.1 for Linux, as pressed in the live program (docs/re/30-menu-inventory.md).
    let msg = "\
F1  Help            F2  Find and Replace
F3  Save As         F4  Open
F5  Print           F6  Bold
F7  Indent          F8  Select
F9  Font            F10 Save
F11 Image           F12 Table
Shift+F4  New       Shift+F5  Full Page
Shift+F7  Center    Shift+F9  Merge
Shift+F11 Edit Box
Ctrl+F1 Spell Check   Ctrl+F4 Close
Ctrl+F5 Draft         Ctrl+F7 Hanging Indent
Ctrl+F8 Margins       Ctrl+F9 Generate
Ctrl+F10 Record Macro Ctrl+F11 Horizontal Line
Shift+Ctrl (or Alt) with:
 F1 Thesaurus   F3 Reveal Codes   F5 Page
 F7 Flush Right F8 Styles         F9 Sort
 F10 Play Macro F11 Text Box
Shift+Ctrl+F4 Exit    Alt+Shift+F3 Ruler
Ctrl+L/R/E/J  Justify Left/Right/Center/Full
Ctrl+B/I/U    Bold/Italic/Underline
Ctrl+Z  Undo          Shift+Ctrl+R  Redo
Ctrl+S  Save          Shift+Ctrl+S  Save All
Ctrl+D  Date text     Ctrl+P  Page number
Ctrl+Q  Find QuickMark (Shift: set it)
Ctrl+G  Go To         Ctrl+W  Symbols
Ctrl+Enter Hard Page  Ctrl+Space Hard Space";
    show_info_window("Keyboard Shortcuts", msg, 430, 540);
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
    if title == "Keyboard Shortcuts" {
        // Columns of keys line up only in a fixed-pitch font.
        frame.set_label_font(fltk::enums::Font::Courier);
        frame.set_label_size(12);
    }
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

/// Format chosen in the Print / Export modal dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormatChoice {
    Pdf,
    PostScript,
    NativePrinter,
}

/// Result returned from the Motif Print / Export dialog.
#[derive(Debug, Clone)]
pub struct PrintExportDialogResult {
    pub format: ExportFormatChoice,
    pub options: wp_core::ExportOptions,
    pub printer_name: Option<String>,
    pub copies: u16,
    pub collate: bool,
    pub duplex: wp_core::DuplexMode,
    pub spool_to_file: Option<PathBuf>,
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

/// Show classic Motif Print / Export dialog (PDF 1.4, PostScript DSC 3.0, and Native OS Printer).
pub fn show_print_export_dialog(current_page: usize, total_pages: usize) -> Option<PrintExportDialogResult> {
    let result: Rc<RefCell<Option<PrintExportDialogResult>>> = Rc::new(RefCell::new(None));
    let printers = wp_core::list_printers();

    let mut win = Window::default()
        .with_size(420, 440)
        .with_label("Print / Export Document");
    win.make_modal(true);

    let mut fmt_choice = Choice::new(120, 16, 280, 24, "Destination:");
    fmt_choice.add_choice("PDF 1.4 (.pdf)");
    fmt_choice.add_choice("PostScript DSC 3.0 (.ps)");
    fmt_choice.add_choice("Native OS Printer");
    fmt_choice.set_value(0);

    let mut printer_choice = Choice::new(120, 48, 280, 24, "Printer:");
    printer_choice.add_choice("(System Default)");
    for p in &printers {
        printer_choice.add_choice(&p.name);
    }
    printer_choice.set_value(0);

    let mut copies_in = IntInput::new(120, 80, 72, 24, "Copies:");
    copies_in.set_value("1");
    let chk_collate = CheckButton::new(208, 80, 82, 24, "Collate");
    chk_collate.set_checked(true);
    let mut duplex_choice = Choice::new(300, 80, 100, 24, "");
    duplex_choice.add_choice("Simplex|Long Edge|Short Edge");
    duplex_choice.set_value(0);

    let spool_in = Input::new(120, 112, 280, 24, "Spool File:");

    let mut range_choice = Choice::new(120, 148, 280, 24, "Pages:");
    range_choice.add_choice(&format!("All Pages (1-{})", total_pages.max(1)));
    range_choice.add_choice(&format!("Current Page ({current_page})"));
    range_choice.add_choice("Custom Range");
    range_choice.add_choice("Odd Pages Only");
    range_choice.add_choice("Even Pages Only");
    range_choice.set_value(0);

    let mut range_input = Input::new(120, 180, 280, 24, "Custom:");
    range_input.set_value(&format!("1-{}", total_pages.max(1)));

    let chk_embed = CheckButton::new(120, 214, 260, 22, "Embed Type 1 Fonts");
    chk_embed.set_checked(true);
    let chk_reverse = CheckButton::new(120, 238, 260, 22, "Reverse Page Order");
    let chk_labels = CheckButton::new(120, 262, 260, 22, "Emit PDF Page Labels");
    chk_labels.set_checked(true);

    let title_input = Input::new(120, 294, 280, 24, "Title:");
    let author_input = Input::new(120, 326, 280, 24, "Author:");

    let mut ok = ReturnButton::new(236, 386, 78, 28, "Print / Go");
    let mut cancel = Button::new(322, 386, 78, 28, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w_close = win.clone();
        let printer_names: Vec<String> = printers.iter().map(|p| p.name.clone()).collect();
        ok.set_callback(move |_| {
            let format = match fmt_choice.value() {
                1 => ExportFormatChoice::PostScript,
                2 => ExportFormatChoice::NativePrinter,
                _ => ExportFormatChoice::Pdf,
            };
            let page_subset = match range_choice.value() {
                1 => wp_core::PageSubset::Pages(vec![current_page.max(1)]),
                2 => match wp_core::PageSubset::parse(&range_input.value()) {
                    Ok(s) => s,
                    Err(e) => {
                        show_error_dialog(&e.to_string());
                        return;
                    }
                },
                3 => wp_core::PageSubset::OddOnly,
                4 => wp_core::PageSubset::EvenOnly,
                _ => wp_core::PageSubset::All,
            };
            let title = {
                let s = title_input.value();
                let t = s.trim();
                if t.is_empty() { None } else { Some(t.to_string()) }
            };
            let author = {
                let s = author_input.value();
                let t = s.trim();
                if t.is_empty() { None } else { Some(t.to_string()) }
            };
            let p_idx = printer_choice.value();
            let printer_name = if p_idx > 0 {
                printer_names.get((p_idx - 1) as usize).cloned()
            } else {
                None
            };
            let copies = copies_in.value().trim().parse::<u16>().unwrap_or(1).clamp(1, 999);
            let duplex = match duplex_choice.value() {
                1 => wp_core::DuplexMode::LongEdge,
                2 => wp_core::DuplexMode::ShortEdge,
                _ => wp_core::DuplexMode::Simplex,
            };
            let spool_to_file = {
                let raw = spool_in.value();
                let tr = raw.trim();
                if tr.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(tr))
                }
            };
            *res.borrow_mut() = Some(PrintExportDialogResult {
                format,
                options: wp_core::ExportOptions {
                    font_embed_mode: if chk_embed.is_checked() {
                        wp_core::FontEmbedMode::EmbedType1
                    } else {
                        wp_core::FontEmbedMode::Base14
                    },
                    page_subset,
                    reverse_order: chk_reverse.is_checked(),
                    emit_page_labels: chk_labels.is_checked(),
                    metadata: wp_core::ExportMetadata {
                        title,
                        author,
                        ..wp_core::ExportMetadata::default()
                    },
                },
                printer_name,
                copies,
                collate: chk_collate.is_checked(),
                duplex,
                spool_to_file,
            });
            w_close.hide();
        });
    }
    {
        let mut w_close = win.clone();
        cancel.set_callback(move |_| w_close.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// Show classic Motif Page Size / Orientation dialog. Returns `Some((width_wpu, height_wpu))`.
pub fn show_page_size_dialog(cur_w_in: f64, cur_h_in: f64) -> Option<(i32, i32)> {
    let result: Rc<RefCell<Option<(i32, i32)>>> = Rc::new(RefCell::new(None));

    let mut win = Window::default()
        .with_size(340, 195)
        .with_label("Page Size");
    win.make_modal(true);

    let mut preset = Choice::new(105, 18, 215, 24, "Preset:");
    preset.add_choice("US Letter Portrait (8.5\" x 11\")");
    preset.add_choice("US Letter Landscape (11\" x 8.5\")");
    preset.add_choice("US Legal Portrait (8.5\" x 14\")");
    preset.add_choice("A4 Portrait (8.27\" x 11.69\")");
    preset.add_choice("A4 Landscape (11.69\" x 8.27\")");
    preset.add_choice("Custom");
    preset.set_value(0);

    let mut w_in = FloatInput::new(105, 58, 215, 24, "Width (in):");
    w_in.set_value(&format!("{cur_w_in:.2}"));
    let mut h_in = FloatInput::new(105, 90, 215, 24, "Height (in):");
    h_in.set_value(&format!("{cur_h_in:.2}"));

    {
        let mut wi = w_in.clone();
        let mut hi = h_in.clone();
        preset.set_callback(move |ch| match ch.value() {
            0 => { wi.set_value("8.50"); hi.set_value("11.00"); }
            1 => { wi.set_value("11.00"); hi.set_value("8.50"); }
            2 => { wi.set_value("8.50"); hi.set_value("14.00"); }
            3 => { wi.set_value("8.27"); hi.set_value("11.69"); }
            4 => { wi.set_value("11.69"); hi.set_value("8.27"); }
            _ => {}
        });
    }

    let mut ok = ReturnButton::new(158, 146, 76, 26, "OK");
    let mut cancel = Button::new(244, 146, 76, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w_close = win.clone();
        ok.set_callback(move |_| {
            let (wv, hv) = match preset.value() {
                0 => (10_200, 13_200),
                1 => (13_200, 10_200),
                2 => (10_200, 16_800),
                3 => (9_921, 14_031),
                4 => (14_031, 9_921),
                _ => {
                    let wf = w_in.value().trim().parse::<f64>().unwrap_or(0.0);
                    let hf = h_in.value().trim().parse::<f64>().unwrap_or(0.0);
                    if wf < 1.0 || hf < 1.0 || wf > 40.0 || hf > 40.0 {
                        show_error_dialog("Page width and height must be between 1.0 and 40.0 inches.");
                        return;
                    }
                    (wp_core::Wpu::from_inches(wf).0, wp_core::Wpu::from_inches(hf).0)
                }
            };
            *res.borrow_mut() = Some((wv, hv));
            w_close.hide();
        });
    }
    {
        let mut w_close = win.clone();
        cancel.set_callback(move |_| w_close.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = *result.borrow();
    out
}

// ---- Phase 5 Milestone 4 Dialogs ----

#[derive(Debug, Clone)]
pub enum FindReplaceAction {
    FindNext,
    FindPrev,
    Replace,
    ReplaceAll,
}

#[derive(Debug, Clone)]
pub struct FindReplaceDialogResult {
    pub action: FindReplaceAction,
    pub find: String,
    pub replace: String,
    pub opts: FindOptions,
}

pub fn show_find_replace_dialog(
    default_find: &str,
    default_replace: &str,
) -> Option<FindReplaceDialogResult> {
    let result: Rc<RefCell<Option<FindReplaceDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(400, 195)
        .with_label("Find and Replace");
    win.make_modal(true);

    let mut find_in = Input::new(95, 16, 288, 24, "Find:");
    find_in.set_value(default_find);
    let mut rep_in = Input::new(95, 48, 288, 24, "Replace:");
    rep_in.set_value(default_replace);

    let chk_case = CheckButton::new(20, 82, 120, 22, "Match case");
    let chk_word = CheckButton::new(145, 82, 120, 22, "Whole word");
    let chk_wrap = CheckButton::new(270, 82, 110, 22, "Wrap around");
    chk_wrap.set_checked(true);

    let mut btn_next = ReturnButton::new(16, 120, 86, 26, "Find Next");
    let mut btn_prev = Button::new(110, 120, 86, 26, "Find Prev");
    let mut btn_rep = Button::new(204, 120, 86, 26, "Replace");
    let mut btn_all = Button::new(298, 120, 86, 26, "Replace All");
    let mut btn_close = Button::new(298, 156, 86, 26, "Close");

    fn wire<W: WidgetExt>(
        btn: &mut W,
        action: FindReplaceAction,
        win: &Window,
        result: &Rc<RefCell<Option<FindReplaceDialogResult>>>,
        find_in: &Input,
        rep_in: &Input,
        chk_case: &CheckButton,
        chk_word: &CheckButton,
        chk_wrap: &CheckButton,
    ) {
        let res = Rc::clone(result);
        let mut w = win.clone();
        let fi = find_in.clone();
        let ri = rep_in.clone();
        let cc = chk_case.clone();
        let cw = chk_word.clone();
        let cwrap = chk_wrap.clone();
        btn.set_callback(move |_| {
            let find = fi.value();
            if find.is_empty() {
                show_error_dialog("Enter text to find.");
                return;
            }
            let backward = matches!(action, FindReplaceAction::FindPrev);
            *res.borrow_mut() = Some(FindReplaceDialogResult {
                action: action.clone(),
                find,
                replace: ri.value(),
                opts: FindOptions {
                    case_sensitive: cc.is_checked(),
                    whole_word: cw.is_checked(),
                    backward,
                    wrap: cwrap.is_checked(),
                },
            });
            w.hide();
        });
    }

    wire(
        &mut btn_next,
        FindReplaceAction::FindNext,
        &win,
        &result,
        &find_in,
        &rep_in,
        &chk_case,
        &chk_word,
        &chk_wrap,
    );
    wire(
        &mut btn_prev,
        FindReplaceAction::FindPrev,
        &win,
        &result,
        &find_in,
        &rep_in,
        &chk_case,
        &chk_word,
        &chk_wrap,
    );
    wire(
        &mut btn_rep,
        FindReplaceAction::Replace,
        &win,
        &result,
        &find_in,
        &rep_in,
        &chk_case,
        &chk_word,
        &chk_wrap,
    );
    wire(
        &mut btn_all,
        FindReplaceAction::ReplaceAll,
        &win,
        &result,
        &find_in,
        &rep_in,
        &chk_case,
        &chk_word,
        &chk_wrap,
    );
    {
        let mut w = win.clone();
        btn_close.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// Result returned from the Go To modal dialog (Page number or Bookmark jump).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoToDialogResult {
    Page(usize),
    Bookmark(String),
}

pub fn show_go_to_dialog(
    current_page: usize,
    total_pages: usize,
    bookmarks: &[String],
) -> Option<GoToDialogResult> {
    let result: Rc<RefCell<Option<GoToDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(300, 168).with_label("Go To");
    win.make_modal(true);

    let mut lbl = Frame::new(14, 12, 270, 20, "");
    lbl.set_label(&format!("Page number (1-{total_pages}):"));
    lbl.set_align(Align::Left | Align::Inside);

    let mut pg_in = IntInput::new(115, 36, 168, 24, "Page:");
    pg_in.set_value(&current_page.to_string());

    let mut bm_ch = Choice::new(115, 72, 168, 24, "Bookmark:");
    bm_ch.add_choice("(Use page number)");
    for b in bookmarks {
        let escaped = b.replace('/', "\\/");
        bm_ch.add_choice(&escaped);
    }
    bm_ch.set_value(0);
    let bm_list = bookmarks.to_vec();

    let mut ok = ReturnButton::new(122, 120, 76, 26, "OK");
    let mut cancel = Button::new(206, 120, 76, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let idx = bm_ch.value();
            if idx > 0 {
                if let Some(name) = bm_list.get((idx - 1) as usize) {
                    *res.borrow_mut() = Some(GoToDialogResult::Bookmark(name.clone()));
                    w.hide();
                    return;
                }
            }
            let n = pg_in.value().trim().parse::<usize>().unwrap_or(current_page);
            *res.borrow_mut() = Some(GoToDialogResult::Page(n.max(1)));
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

pub fn show_line_spacing_dialog(current: f64) -> Option<f64> {
    let result: Rc<RefCell<Option<f64>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(265, 115)
        .with_label("Line Spacing");
    win.make_modal(true);

    let mut sp_in = FloatInput::new(115, 22, 130, 24, "Spacing:");
    sp_in.set_value(&format!("{current:.2}"));

    let mut ok = ReturnButton::new(87, 68, 76, 26, "OK");
    let mut cancel = Button::new(171, 68, 76, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let v = sp_in.value().trim().parse::<f64>().unwrap_or(1.0);
            if !v.is_finite() || !(0.5..=8.0).contains(&v) {
                show_error_dialog("Line spacing must be between 0.5 and 8.0.");
                return;
            }
            *res.borrow_mut() = Some(v);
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

/// Color and shading for Tools > Highlight.
pub fn show_highlight_color_dialog(current: ([u8; 3], u8)) -> Option<([u8; 3], u8)> {
    let color = Rc::new(RefCell::new(current.0));
    let result = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(300, 115).with_label("Highlight Color");
    win.make_modal(true);

    let mut swatch = Button::new(75, 22, 32, 24, "Color:");
    swatch.set_align(Align::Left);
    let [r, g, b] = current.0;
    swatch.set_color(Color::from_rgb(r, g, b));
    let mut shade_in = IntInput::new(215, 22, 60, 24, "Shading %:");
    shade_in.set_value(&current.1.to_string());
    let mut ok = ReturnButton::new(122, 68, 76, 26, "OK");
    let mut cancel = Button::new(206, 68, 76, 26, "Cancel");

    swatch.set_callback({
        let color = Rc::clone(&color);
        move |s| {
            let [r, g, b] = *color.borrow();
            let picked = fltk::dialog::color_chooser_with_default(
                "Highlight Color",
                fltk::dialog::ColorMode::Rgb,
                (r, g, b),
            );
            *color.borrow_mut() = [picked.0, picked.1, picked.2];
            s.set_color(Color::from_rgb(picked.0, picked.1, picked.2));
            s.redraw();
        }
    });
    ok.set_callback({
        let (result, mut w) = (Rc::clone(&result), win.clone());
        move |_| match shade_in.value().trim().parse::<u8>() {
            Ok(shade @ 0..=100) => {
                *result.borrow_mut() = Some((*color.borrow(), shade));
                w.hide();
            }
            _ => show_error_dialog("Shading must be between 0 and 100 percent."),
        }
    });
    cancel.set_callback({
        let mut w = win.clone();
        move |_| w.hide()
    });

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = *result.borrow();
    out
}

pub fn show_document_summary_dialog(current: &DocumentSummary) -> Option<DocumentSummary> {
    let result: Rc<RefCell<Option<DocumentSummary>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(450, 395)
        .with_label("Document Summary");
    win.make_modal(true);

    let mut name_in = Input::new(145, 16, 288, 24, "Descriptive Name:");
    name_in.set_value(&current.descriptive_name);
    let mut type_in = Input::new(145, 46, 288, 24, "Descriptive Type:");
    type_in.set_value(&current.descriptive_type);
    let mut author_in = Input::new(145, 76, 288, 24, "Author:");
    author_in.set_value(&current.author);
    let mut typist_in = Input::new(145, 106, 288, 24, "Typist:");
    typist_in.set_value(&current.typist);
    let mut subj_in = Input::new(145, 136, 288, 24, "Subject:");
    subj_in.set_value(&current.subject);
    let mut acct_in = Input::new(145, 166, 288, 24, "Account:");
    acct_in.set_value(&current.account);
    let mut kw_in = Input::new(145, 196, 288, 24, "Keywords:");
    kw_in.set_value(&current.keywords);
    let mut abs_in = MultilineInput::new(145, 226, 288, 92, "Abstract:");
    abs_in.set_value(&current.abstract_text);

    let date_txt = format!(
        "Created: {}   Revised: {}",
        current
            .creation_date
            .map(|d| d.format_iso())
            .unwrap_or_else(|| "(none)".to_string()),
        current
            .revision_date
            .map(|d| d.format_iso())
            .unwrap_or_else(|| "(none)".to_string())
    );
    let mut date_lbl = Frame::new(16, 326, 418, 20, "");
    date_lbl.set_label(&date_txt);
    date_lbl.set_align(Align::Left | Align::Inside);
    date_lbl.set_label_size(11);

    let mut ok = ReturnButton::new(269, 356, 78, 26, "OK");
    let mut cancel = Button::new(355, 356, 78, 26, "Cancel");

    let base = current.clone();
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            *res.borrow_mut() = Some(DocumentSummary {
                descriptive_name: name_in.value(),
                descriptive_type: type_in.value(),
                creation_date: base.creation_date,
                revision_date: base.revision_date,
                author: author_in.value(),
                typist: typist_in.value(),
                subject: subj_in.value(),
                account: acct_in.value(),
                keywords: kw_in.value(),
                abstract_text: abs_in.value(),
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

pub fn show_macro_record_dialog(default_dir: &str) -> Option<PathBuf> {
    let mut dlg = FileDialog::new(FileDialogType::BrowseSaveFile);
    dlg.set_title("Record Macro");
    dlg.set_option(FileDialogOptions::SaveAsConfirm);
    dlg.set_filter("WordPerfect Macros\t*.wcm\nAll Files\t*");
    if !default_dir.is_empty() {
        let dir = PathBuf::from(default_dir);
        let _ = dlg.set_directory(&dir);
    }
    dlg.set_preset_file("recorded.wcm");
    dlg.show();
    let p = dlg.filename();
    if p.as_os_str().is_empty() {
        None
    } else {
        Some(p)
    }
}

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

pub fn show_macro_play_dialog(default_dir: &str) -> Option<PathBuf> {
    let mut dlg = FileDialog::new(FileDialogType::BrowseFile);
    dlg.set_title("Play Macro");
    dlg.set_filter("WordPerfect Macros\t*.{wcm,WCM}\nPerfectScript Text\t*.txt\nAll Files\t*");
    if !default_dir.is_empty() {
        let dir = PathBuf::from(default_dir);
        let _ = dlg.set_directory(&dir);
    }
    dlg.show();
    let p = dlg.filename();
    if p.as_os_str().is_empty() {
        None
    } else {
        Some(p)
    }
}

#[derive(Debug, Clone)]
pub enum MacroEditorAction {
    Play(String),
    Saved { path: PathBuf, bytes: usize },
}

/// Edit a macro. `loaded` is the content of the file at `default_path` when `initial_source`
/// came from it: only a file that still has this content is replaced without a question.
pub fn show_macro_editor_dialog(
    initial_source: &str,
    default_path: Option<&Path>,
    loaded: Option<Vec<u8>>,
) -> Option<MacroEditorAction> {
    let result: Rc<RefCell<Option<MacroEditorAction>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(560, 420)
        .with_label("Macro Editor");
    win.make_modal(true);

    let mut path_in = Input::new(82, 12, 464, 24, "Macro File:");
    if let Some(p) = default_path {
        path_in.set_value(&p.display().to_string());
    }

    let mut buf = TextBuffer::default();
    buf.set_text(initial_source);
    let mut ed = TextEditor::new(14, 44, 532, 326, "");
    ed.set_buffer(buf.clone());
    ed.set_text_font(fltk::enums::Font::Courier);
    ed.set_text_size(12);

    let mut btn_val = Button::new(14, 380, 90, 26, "Validate");
    let mut btn_save = Button::new(266, 380, 92, 26, "Save .wcm");
    let mut btn_play = ReturnButton::new(366, 380, 88, 26, "Play Now");
    let mut btn_close = Button::new(462, 380, 84, 26, "Close");

    let may_discard = {
        let b = buf.clone();
        let original = initial_source.to_string();
        move || {
            let msg = "The changes to this macro are not saved. Discard them?";
            b.text() == original || button_dialog("Macro Editor", msg, ["&Cancel", "&Discard"]) == Some(1)
        }
    };
    {
        let b = buf.clone();
        btn_val.set_callback(move |_| match parse_macro(&b.text()) {
            Ok(prog) => dialog::message_default(&format!(
                "Macro syntax OK ({} top-level statement(s)).",
                prog.statements.len()
            )),
            Err(e) => show_error_dialog(&format!("Syntax error: {e}")),
        });
    }
    {
        let b = buf.clone();
        let pi = path_in.clone();
        let res = Rc::clone(&result);
        let mut w = win.clone();
        btn_save.set_callback(move |_| {
            let src = b.text();
            if let Err(e) = parse_macro(&src) {
                show_error_dialog(&format!("Cannot save invalid macro: {e}"));
                return;
            }
            let target = if pi.value().trim().is_empty() {
                let mut dlg = FileDialog::new(FileDialogType::BrowseSaveFile);
                dlg.set_title("Save Macro (.wcm)");
                dlg.set_filter("WordPerfect Macros\t*.wcm\nAll Files\t*");
                dlg.set_preset_file("macro.wcm");
                dlg.show();
                let p = dlg.filename();
                if p.as_os_str().is_empty() {
                    return;
                }
                p
            } else {
                PathBuf::from(pi.value().trim())
            };
            if target.is_file() && std::fs::read(&target).ok() != loaded {
                let msg = format!("{} already exists. Replace it?", target.display());
                if button_dialog("Macro Editor", &msg, ["&Cancel", "&Replace"]) != Some(1) {
                    return;
                }
            }
            // Close only once the text is safely in the file.
            match crate::state::write_macro_file(&target, &src) {
                Ok(bytes) => {
                    *res.borrow_mut() = Some(MacroEditorAction::Saved {
                        path: target,
                        bytes,
                    });
                    w.hide();
                }
                Err(e) => show_error_dialog(&e),
            }
        });
    }
    {
        let b = buf.clone();
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let may_discard = may_discard.clone();
        btn_play.set_callback(move |_| {
            let src = b.text();
            if let Err(e) = parse_macro(&src) {
                show_error_dialog(&format!("Macro syntax error: {e}"));
                return;
            }
            // The editor closes to play the macro.
            if !may_discard() {
                return;
            }
            *res.borrow_mut() = Some(MacroEditorAction::Play(src));
            w.hide();
        });
    }
    {
        let close = {
            let mut w = win.clone();
            move || {
                if may_discard() {
                    w.hide();
                }
            }
        };
        let mut on_button = close.clone();
        btn_close.set_callback(move |_| on_button());
        // Escape and the window manager.
        let mut on_window = close;
        win.set_callback(move |_| on_window());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// 10-icon Motif Preferences Hub modeled on WordPerfect 8.1.
pub fn show_preferences_hub_dialog(
    current: &Preferences,
    default_save_path: &Path,
) -> Option<Preferences> {
    let draft = Rc::new(RefCell::new(current.clone()));
    let accepted = Rc::new(RefCell::new(false));

    let mut win = Window::default()
        .with_size(540, 305)
        .with_label("Preferences");
    win.make_modal(true);

    let mut hdr = Frame::new(16, 10, 508, 20, "Configure WordPerfect 8.1 / wordexact Preferences:");
    hdr.set_align(Align::Left | Align::Inside);

    let items = [
        ("Display", IconId::PrefDisplay, "Document, View/Zoom, Reveal Codes, and units"),
        ("Environment", IconId::PrefEnvironment, "User info, prompts, and workspace settings"),
        ("Files", IconId::PrefFiles, "Default document, backup, macro, and style folders"),
        ("Summary", IconId::PrefSummary, "Document Summary defaults"),
        ("Font", IconId::PrefFont, "Size attribute ratios and redline options"),
        ("Convert", IconId::PrefConvert, "Delimiter settings for file conversion"),
        ("App Bar", IconId::PrefAppBar, "Application Bar well visibility"),
        ("Keyboard", IconId::PrefKeyboard, "Keyboard mapping profile (XWP8 / WPWin8 / DOS)"),
        ("Colors", IconId::PrefColors, "Document and Reveal Codes color scheme"),
        ("Print", IconId::PrefPrint, "Default PDF/PostScript export options"),
    ];
    for (idx, (lbl, icon_id, tip)) in items.iter().enumerate() {
        let col = (idx % 5) as i32;
        let row = (idx / 5) as i32;
        let mut b = Button::new(16 + col * 103, 42 + row * 94, 96, 80, *lbl);
        b.set_frame(FrameType::UpBox);
        b.set_label_size(11);
        b.set_align(Align::Inside);
        b.visible_focus(false);
        b.set_tooltip(tip);
        apply_icon(&mut b, *icon_id);
        let d = Rc::clone(&draft);
        b.set_callback(move |_| {
            let cur = d.borrow().clone();
            let updated = match idx {
                0 => show_pref_display_dialog(&cur),
                1 => show_pref_environment_dialog(&cur),
                2 => show_pref_files_dialog(&cur),
                3 => show_pref_summary_dialog(&cur),
                4 => show_pref_font_dialog(&cur),
                5 => show_pref_convert_dialog(&cur),
                6 => show_pref_app_bar_dialog(&cur),
                7 => show_pref_keyboard_dialog(&cur),
                8 => show_pref_colors_dialog(&cur),
                _ => show_pref_print_dialog(&cur),
            };
            if let Some(next) = updated {
                *d.borrow_mut() = next;
            }
        });
    }

    let mut btn_load = Button::new(16, 256, 84, 28, "Load INI...");
    let mut btn_save = Button::new(108, 256, 84, 28, "Save INI...");
    let mut btn_reset = Button::new(200, 256, 108, 28, "Reset Defaults");
    let mut btn_ok = ReturnButton::new(360, 256, 78, 28, "OK");
    let mut btn_cancel = Button::new(446, 256, 78, 28, "Cancel");

    {
        let d = Rc::clone(&draft);
        btn_load.set_callback(move |_| {
            let mut dlg = FileDialog::new(FileDialogType::BrowseFile);
            dlg.set_title("Load Preferences INI");
            dlg.set_filter("INI Files\t*.ini\nAll Files\t*");
            dlg.show();
            let p = dlg.filename();
            if p.as_os_str().is_empty() {
                return;
            }
            match std::fs::read_to_string(&p) {
                Ok(raw) => match Preferences::from_ini_str(&raw) {
                    Ok(parsed) => *d.borrow_mut() = parsed,
                    Err(e) => show_error_dialog(&format!("Invalid INI: {e}")),
                },
                Err(e) => show_error_dialog(&format!("Failed to read {}: {e}", p.display())),
            }
        });
    }
    {
        let d = Rc::clone(&draft);
        let def_path = default_save_path.to_path_buf();
        btn_save.set_callback(move |_| {
            let mut dlg = FileDialog::new(FileDialogType::BrowseSaveFile);
            dlg.set_title("Save Preferences INI");
            dlg.set_filter("INI Files\t*.ini\nAll Files\t*");
            if let Some(name) = def_path.file_name().and_then(|s| s.to_str()) {
                dlg.set_preset_file(name);
            }
            if let Some(dir) = def_path.parent() {
                let db = dir.to_path_buf();
                let _ = dlg.set_directory(&db);
            }
            dlg.show();
            let p = dlg.filename();
            if p.as_os_str().is_empty() {
                return;
            }
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let ini = d.borrow().to_ini_string();
            if let Err(e) = wp_core::atomic_write(&p, ini.as_bytes()) {
                show_error_dialog(&format!("Failed to write {}: {e}", p.display()));
            }
        });
    }
    {
        let d = Rc::clone(&draft);
        btn_reset.set_callback(move |_| {
            *d.borrow_mut() = Preferences::default();
        });
    }
    {
        let acc = Rc::clone(&accepted);
        let mut w = win.clone();
        btn_ok.set_callback(move |_| {
            *acc.borrow_mut() = true;
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        btn_cancel.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    if *accepted.borrow() {
        Some(draft.borrow().clone())
    } else {
        None
    }
}

fn unit_to_idx(u: MeasureUnit) -> i32 {
    match u {
        MeasureUnit::Inches => 0,
        MeasureUnit::Centimeters => 1,
        MeasureUnit::Millimeters => 2,
        MeasureUnit::Points => 3,
        MeasureUnit::Wpu1200 => 4,
    }
}

fn idx_to_unit(i: i32) -> MeasureUnit {
    match i {
        1 => MeasureUnit::Centimeters,
        2 => MeasureUnit::Millimeters,
        3 => MeasureUnit::Points,
        4 => MeasureUnit::Wpu1200,
        _ => MeasureUnit::Inches,
    }
}

fn show_pref_display_dialog(cur: &Preferences) -> Option<Preferences> {
    let result: Rc<RefCell<Option<Preferences>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(400, 290)
        .with_label("Display Preferences");
    win.make_modal(true);

    let tabs = Tabs::new(12, 12, 376, 224, "");

    // Document tab
    let g_doc = Group::new(12, 36, 376, 200, "Document");
    let chk_guides = CheckButton::new(28, 54, 240, 24, "Show margin guidelines");
    chk_guides.set_checked(cur.display.show_margin_guides);
    let chk_grid = CheckButton::new(28, 84, 240, 24, "Show table gridlines");
    chk_grid.set_checked(cur.display.show_table_gridlines);
    let chk_blink = CheckButton::new(28, 114, 240, 24, "Blinking cursor");
    chk_blink.set_checked(cur.display.blinking_cursor);
    let mut u_meas = Choice::new(175, 148, 175, 24, "Units of measure:");
    u_meas.add_choice("Inches|Centimeters|Millimeters|Points|WPU (1200/in)");
    u_meas.set_value(unit_to_idx(cur.display.units_of_measure));
    let mut u_stat = Choice::new(175, 182, 175, 24, "Status bar units:");
    u_stat.add_choice("Inches|Centimeters|Millimeters|Points|WPU (1200/in)");
    u_stat.set_value(unit_to_idx(cur.display.status_bar_units));
    g_doc.end();

    // View/Zoom tab
    let g_view = Group::new(12, 36, 376, 200, "View/Zoom");
    let mut view_ch = Choice::new(160, 68, 190, 24, "Default view:");
    view_ch.add_choice("Page|Draft|Fit Page|Two Page");
    view_ch.set_value(match cur.display.default_view {
        DefaultViewPref::Page => 0,
        DefaultViewPref::Draft => 1,
        DefaultViewPref::FitPage => 2,
        DefaultViewPref::TwoPage => 3,
    });
    let mut zoom_ch = Choice::new(160, 106, 190, 24, "Default zoom:");
    zoom_ch.add_choice("50%|75%|100%|150%|200%|Full Page");
    zoom_ch.set_value(match cur.display.default_zoom {
        DefaultZoomPref::Pct50 => 0,
        DefaultZoomPref::Pct75 => 1,
        DefaultZoomPref::Pct100 => 2,
        DefaultZoomPref::Pct150 => 3,
        DefaultZoomPref::Pct200 => 4,
        DefaultZoomPref::FullPage => 5,
        DefaultZoomPref::Custom(_) => 2,
    });
    g_view.end();

    // Reveal Codes tab
    let g_rev = Group::new(12, 36, 376, 200, "Reveal Codes");
    let chk_rev_new = CheckButton::new(28, 56, 280, 24, "Show Reveal Codes on new document");
    chk_rev_new.set_checked(cur.display.show_reveal_codes_on_new);
    let chk_wrap = CheckButton::new(28, 86, 280, 24, "Wrap lines at window edge");
    chk_wrap.set_checked(cur.display.reveal_wrap_lines);
    let chk_diam = CheckButton::new(28, 116, 280, 24, "Show spaces as diamonds");
    chk_diam.set_checked(cur.display.reveal_show_spaces_as_diamonds);
    let mut ratio_in = IntInput::new(200, 152, 80, 24, "Window size (%):");
    ratio_in.set_value(&cur.display.reveal_codes_ratio_pct.to_string());
    g_rev.end();

    // Proofing tab
    let g_proof = Group::new(12, 36, 376, 200, "Proofing");
    let chk_sayg = CheckButton::new(28, 52, 290, 22, "Spell-As-You-Go wavy underlines");
    chk_sayg.set_checked(cur.proofing.spell_as_you_go);
    let chk_qc = CheckButton::new(28, 78, 290, 22, "Enable QuickCorrect as you type");
    chk_qc.set_checked(cur.proofing.quick_correct_enabled);
    let chk_qc_cap = CheckButton::new(28, 104, 290, 22, "Capitalize first letter of sentences");
    chk_qc_cap.set_checked(cur.proofing.quick_correct_caps_sentence);
    let chk_qc_two = CheckButton::new(28, 130, 290, 22, "Correct TWo INitial CApitals");
    chk_qc_two.set_checked(cur.proofing.quick_correct_two_caps);
    let chk_qc_q = CheckButton::new(28, 156, 290, 22, "Smart typographic quotes");
    chk_qc_q.set_checked(cur.proofing.quick_correct_smart_quotes);
    let chk_dup = CheckButton::new(28, 182, 290, 22, "Flag duplicate words");
    chk_dup.set_checked(cur.proofing.check_duplicate_words);
    g_proof.end();

    tabs.end();

    let mut ok = ReturnButton::new(226, 248, 76, 26, "OK");
    let mut cancel = Button::new(312, 248, 76, 26, "Cancel");

    let base = cur.clone();
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let mut next = base.clone();
            next.display.show_margin_guides = chk_guides.is_checked();
            next.display.show_table_gridlines = chk_grid.is_checked();
            next.display.blinking_cursor = chk_blink.is_checked();
            next.display.units_of_measure = idx_to_unit(u_meas.value());
            next.display.status_bar_units = idx_to_unit(u_stat.value());
            next.display.default_view = match view_ch.value() {
                1 => DefaultViewPref::Draft,
                2 => DefaultViewPref::FitPage,
                3 => DefaultViewPref::TwoPage,
                _ => DefaultViewPref::Page,
            };
            next.display.default_zoom = match zoom_ch.value() {
                0 => DefaultZoomPref::Pct50,
                1 => DefaultZoomPref::Pct75,
                3 => DefaultZoomPref::Pct150,
                4 => DefaultZoomPref::Pct200,
                5 => DefaultZoomPref::FullPage,
                _ => DefaultZoomPref::Pct100,
            };
            next.display.show_reveal_codes_on_new = chk_rev_new.is_checked();
            next.display.reveal_wrap_lines = chk_wrap.is_checked();
            next.display.reveal_show_spaces_as_diamonds = chk_diam.is_checked();
            next.display.reveal_codes_ratio_pct = ratio_in
                .value()
                .trim()
                .parse::<u8>()
                .unwrap_or(28)
                .clamp(12, 70);
            next.proofing.spell_as_you_go = chk_sayg.is_checked();
            next.proofing.quick_correct_enabled = chk_qc.is_checked();
            next.proofing.quick_correct_caps_sentence = chk_qc_cap.is_checked();
            next.proofing.quick_correct_two_caps = chk_qc_two.is_checked();
            next.proofing.quick_correct_smart_quotes = chk_qc_q.is_checked();
            next.proofing.check_duplicate_words = chk_dup.is_checked();
            *res.borrow_mut() = Some(next);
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

fn show_pref_environment_dialog(cur: &Preferences) -> Option<Preferences> {
    let result: Rc<RefCell<Option<Preferences>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(370, 290)
        .with_label("Environment Preferences");
    win.make_modal(true);

    let mut name_in = Input::new(125, 16, 225, 24, "User Name:");
    name_in.set_value(&cur.environment.user_name);
    let mut init_in = Input::new(125, 46, 120, 24, "Initials:");
    init_in.set_value(&cur.environment.user_initials);
    let chk_err = CheckButton::new(24, 82, 220, 22, "Beep on error");
    chk_err.set_checked(cur.environment.beep_on_error);
    let chk_find = CheckButton::new(24, 108, 220, 22, "Beep on find failure");
    chk_find.set_checked(cur.environment.beep_on_find_failure);
    let chk_del = CheckButton::new(24, 134, 260, 22, "Confirm deletion of codes");
    chk_del.set_checked(cur.environment.confirm_code_delete);
    let chk_ww = CheckButton::new(24, 160, 240, 22, "Select whole words");
    chk_ww.set_checked(cur.environment.select_whole_words);
    let chk_sc = CheckButton::new(24, 186, 240, 22, "Display shortcut keys");
    chk_sc.set_checked(cur.environment.display_shortcut_keys);
    let mut ws_ch = Choice::new(145, 214, 205, 24, "Save workspace:");
    ws_ch.add_choice("Always|Never|Prompt on Exit");
    ws_ch.set_value(match cur.environment.save_workspace {
        SaveWorkspacePref::Always => 0,
        SaveWorkspacePref::Never => 1,
        SaveWorkspacePref::PromptOnExit => 2,
    });

    let mut ok = ReturnButton::new(190, 250, 76, 26, "OK");
    let mut cancel = Button::new(274, 250, 76, 26, "Cancel");

    let base = cur.clone();
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let mut next = base.clone();
            next.environment.user_name = name_in.value();
            next.environment.user_initials = init_in.value();
            next.environment.beep_on_error = chk_err.is_checked();
            next.environment.beep_on_find_failure = chk_find.is_checked();
            next.environment.confirm_code_delete = chk_del.is_checked();
            next.environment.select_whole_words = chk_ww.is_checked();
            next.environment.display_shortcut_keys = chk_sc.is_checked();
            next.environment.save_workspace = match ws_ch.value() {
                0 => SaveWorkspacePref::Always,
                2 => SaveWorkspacePref::PromptOnExit,
                _ => SaveWorkspacePref::Never,
            };
            *res.borrow_mut() = Some(next);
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

fn show_pref_files_dialog(cur: &Preferences) -> Option<Preferences> {
    let result: Rc<RefCell<Option<Preferences>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(430, 285)
        .with_label("Files Preferences");
    win.make_modal(true);

    let mut def_dir = Input::new(155, 16, 258, 24, "Documents Dir:");
    def_dir.set_value(&cur.files.default_dir);
    let mut def_ext = Input::new(155, 46, 100, 24, "Default Ext:");
    def_ext.set_value(&cur.files.default_extension);
    let mut bak_dir = Input::new(155, 76, 258, 24, "Backup Dir:");
    bak_dir.set_value(&cur.files.backup_dir);
    let mut timed_in = IntInput::new(155, 106, 80, 24, "Timed Backup (min):");
    timed_in.set_value(&cur.files.timed_backup_minutes.to_string());
    let chk_orig = CheckButton::new(250, 106, 165, 24, "Original doc backup");
    chk_orig.set_checked(cur.files.original_doc_backup);
    let mut mac_dir = Input::new(155, 136, 258, 24, "Macros Dir:");
    mac_dir.set_value(&cur.files.macros_dir);
    let mut sup_dir = Input::new(155, 166, 258, 24, "Suppl. Macros Dir:");
    sup_dir.set_value(&cur.files.supplemental_macros_dir);
    let mut sty_dir = Input::new(155, 196, 258, 24, "Styles Dir:");
    sty_dir.set_value(&cur.files.styles_dir);

    let mut ok = ReturnButton::new(252, 242, 76, 26, "OK");
    let mut cancel = Button::new(337, 242, 76, 26, "Cancel");

    let base = cur.clone();
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let mut next = base.clone();
            next.files.default_dir = def_dir.value();
            next.files.default_extension = def_ext.value();
            next.files.backup_dir = bak_dir.value();
            next.files.timed_backup_minutes = timed_in
                .value()
                .trim()
                .parse::<u16>()
                .unwrap_or(10)
                .clamp(0, 1440);
            next.files.original_doc_backup = chk_orig.is_checked();
            next.files.macros_dir = mac_dir.value();
            next.files.supplemental_macros_dir = sup_dir.value();
            next.files.styles_dir = sty_dir.value();
            *res.borrow_mut() = Some(next);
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

fn show_pref_summary_dialog(cur: &Preferences) -> Option<Preferences> {
    let result: Rc<RefCell<Option<Preferences>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(390, 190)
        .with_label("Summary Preferences");
    win.make_modal(true);

    let mut subj_in = Input::new(170, 18, 200, 24, "Default Subject Prefix:");
    subj_in.set_value(&cur.summary.default_subject_text);
    let mut type_in = Input::new(170, 48, 200, 24, "Default Desc. Type:");
    type_in.set_value(&cur.summary.default_descriptive_type);
    let chk_names = CheckButton::new(24, 84, 300, 22, "Use descriptive names");
    chk_names.set_checked(cur.summary.use_descriptive_names);
    let chk_save = CheckButton::new(24, 110, 300, 22, "Create summary on save/exit");
    chk_save.set_checked(cur.summary.create_summary_on_save);

    let mut ok = ReturnButton::new(210, 148, 76, 26, "OK");
    let mut cancel = Button::new(294, 148, 76, 26, "Cancel");

    let base = cur.clone();
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let mut next = base.clone();
            next.summary.default_subject_text = subj_in.value();
            next.summary.default_descriptive_type = type_in.value();
            next.summary.use_descriptive_names = chk_names.is_checked();
            next.summary.create_summary_on_save = chk_save.is_checked();
            *res.borrow_mut() = Some(next);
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

fn show_pref_font_dialog(cur: &Preferences) -> Option<Preferences> {
    let result: Rc<RefCell<Option<Preferences>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(360, 290)
        .with_label("Font Preferences");
    win.make_modal(true);

    let mut fine_in = IntInput::new(165, 16, 70, 24, "Fine (%):");
    fine_in.set_value(&cur.font.size_ratios.fine_pct.to_string());
    let mut small_in = IntInput::new(165, 44, 70, 24, "Small (%):");
    small_in.set_value(&cur.font.size_ratios.small_pct.to_string());
    let mut large_in = IntInput::new(165, 72, 70, 24, "Large (%):");
    large_in.set_value(&cur.font.size_ratios.large_pct.to_string());
    let mut vlarge_in = IntInput::new(165, 100, 70, 24, "Very Large (%):");
    vlarge_in.set_value(&cur.font.size_ratios.very_large_pct.to_string());
    let mut xlarge_in = IntInput::new(165, 128, 70, 24, "Extra Large (%):");
    xlarge_in.set_value(&cur.font.size_ratios.extra_large_pct.to_string());
    let mut sup_in = IntInput::new(165, 156, 70, 24, "Super/Subscript (%):");
    sup_in.set_value(&cur.font.size_ratios.super_sub_pct.to_string());
    let mut red_ch = Choice::new(165, 188, 175, 24, "Redline Method:");
    red_ch.add_choice("Printer Dependent|Left Margin|Alternating|Right Margin");
    red_ch.set_value(match cur.font.redline_method {
        RedlineMethod::PrinterDependent => 0,
        RedlineMethod::MarkLeftMargin => 1,
        RedlineMethod::MarkAlternatingMargins => 2,
        RedlineMethod::MarkRightMargin => 3,
    });
    let mut rchar_in = Input::new(165, 218, 50, 24, "Redline Char:");
    rchar_in.set_value(&cur.font.redline_char.to_string());

    let mut ok = ReturnButton::new(180, 252, 76, 26, "OK");
    let mut cancel = Button::new(264, 252, 76, 26, "Cancel");

    let base = cur.clone();
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let p = |f: &IntInput, def: u16| f.value().trim().parse::<u16>().unwrap_or(def).clamp(25, 400);
            let mut next = base.clone();
            next.font.size_ratios.fine_pct = p(&fine_in, 60);
            next.font.size_ratios.small_pct = p(&small_in, 80);
            next.font.size_ratios.large_pct = p(&large_in, 120);
            next.font.size_ratios.very_large_pct = p(&vlarge_in, 150);
            next.font.size_ratios.extra_large_pct = p(&xlarge_in, 200);
            next.font.size_ratios.super_sub_pct = p(&sup_in, 60);
            next.font.redline_method = match red_ch.value() {
                1 => RedlineMethod::MarkLeftMargin,
                2 => RedlineMethod::MarkAlternatingMargins,
                3 => RedlineMethod::MarkRightMargin,
                _ => RedlineMethod::PrinterDependent,
            };
            next.font.redline_char = rchar_in.value().chars().next().unwrap_or('|');
            *res.borrow_mut() = Some(next);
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

fn show_pref_convert_dialog(cur: &Preferences) -> Option<Preferences> {
    let result: Rc<RefCell<Option<Preferences>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(340, 185)
        .with_label("Convert Preferences");
    win.make_modal(true);

    let mut f_in = Input::new(150, 16, 170, 24, "Field delimiter:");
    f_in.set_value(&cur.convert.field_delimiter);
    let mut r_in = Input::new(150, 46, 170, 24, "Record delimiter:");
    r_in.set_value(&cur.convert.record_delimiter);
    let mut e_in = Input::new(150, 76, 170, 24, "Encapsulated char:");
    e_in.set_value(&cur.convert.encapsulated_char);
    let mut s_in = Input::new(150, 106, 170, 24, "Strip characters:");
    s_in.set_value(&cur.convert.strip_chars);

    let mut ok = ReturnButton::new(160, 144, 76, 26, "OK");
    let mut cancel = Button::new(244, 144, 76, 26, "Cancel");

    let base = cur.clone();
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let mut next = base.clone();
            next.convert.field_delimiter = f_in.value();
            next.convert.record_delimiter = r_in.value();
            next.convert.encapsulated_char = e_in.value();
            next.convert.strip_chars = s_in.value();
            *res.borrow_mut() = Some(next);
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

fn show_pref_app_bar_dialog(cur: &Preferences) -> Option<Preferences> {
    let result: Rc<RefCell<Option<Preferences>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(300, 180)
        .with_label("Application Bar Preferences");
    win.make_modal(true);

    let c_font = CheckButton::new(24, 18, 220, 24, "Show Font well");
    c_font.set_checked(cur.app_bar.show_font);
    let c_mode = CheckButton::new(24, 46, 220, 24, "Show Mode / Reveal well");
    c_mode.set_checked(cur.app_bar.show_mode);
    let c_pos = CheckButton::new(24, 74, 220, 24, "Show Position well");
    c_pos.set_checked(cur.app_bar.show_position);
    let c_mac = CheckButton::new(24, 102, 220, 24, "Show Macro REC indicator");
    c_mac.set_checked(cur.app_bar.show_macro_status);

    let mut ok = ReturnButton::new(124, 138, 76, 26, "OK");
    let mut cancel = Button::new(208, 138, 76, 26, "Cancel");

    let base = cur.clone();
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let mut next = base.clone();
            next.app_bar.show_font = c_font.is_checked();
            next.app_bar.show_mode = c_mode.is_checked();
            next.app_bar.show_position = c_pos.is_checked();
            next.app_bar.show_macro_status = c_mac.is_checked();
            *res.borrow_mut() = Some(next);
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

fn show_pref_keyboard_dialog(cur: &Preferences) -> Option<Preferences> {
    let result: Rc<RefCell<Option<Preferences>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(320, 120)
        .with_label("Keyboard Preferences");
    win.make_modal(true);

    let mut ch = Choice::new(105, 22, 195, 24, "Profile:");
    ch.add_choice("_XWP8 (WP 8.1 Linux)|_WPWin8_ (Windows)|_WP60DOS_ (DOS)");
    ch.set_value(match cur.keyboard.profile {
        KeyboardProfile::Xwp8 => 0,
        KeyboardProfile::WpWin8 => 1,
        KeyboardProfile::Wp60Dos => 2,
    });

    let mut ok = ReturnButton::new(140, 72, 76, 26, "OK");
    let mut cancel = Button::new(224, 72, 76, 26, "Cancel");

    let base = cur.clone();
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let mut next = base.clone();
            next.keyboard.profile = match ch.value() {
                1 => KeyboardProfile::WpWin8,
                2 => KeyboardProfile::Wp60Dos,
                _ => KeyboardProfile::Xwp8,
            };
            *res.borrow_mut() = Some(next);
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

fn show_pref_colors_dialog(cur: &Preferences) -> Option<Preferences> {
    let result: Rc<RefCell<Option<Preferences>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(330, 125)
        .with_label("Colors Preferences");
    win.make_modal(true);

    let mut ch = Choice::new(115, 24, 195, 24, "Color Scheme:");
    ch.add_choice("WP Grey (Default)|WP Blue|Classic Paper");
    ch.set_value(match cur.colors.scheme {
        ColorScheme::WpGrey => 0,
        ColorScheme::WpBlue => 1,
        ColorScheme::ClassicPaper => 2,
    });

    let mut ok = ReturnButton::new(150, 76, 76, 26, "OK");
    let mut cancel = Button::new(234, 76, 76, 26, "Cancel");

    let base = cur.clone();
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let mut next = base.clone();
            let scheme = match ch.value() {
                1 => ColorScheme::WpBlue,
                2 => ColorScheme::ClassicPaper,
                _ => ColorScheme::WpGrey,
            };
            scheme.apply_to(&mut next.colors);
            *res.borrow_mut() = Some(next);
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

fn show_pref_print_dialog(cur: &Preferences) -> Option<Preferences> {
    let result: Rc<RefCell<Option<Preferences>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(320, 160)
        .with_label("Print Preferences");
    win.make_modal(true);

    let c_emb = CheckButton::new(24, 20, 260, 24, "Embed Type 1 fonts by default");
    c_emb.set_checked(cur.print.default_embed_fonts);
    let c_lbl = CheckButton::new(24, 48, 260, 24, "Emit PDF /PageLabels by default");
    c_lbl.set_checked(cur.print.default_emit_page_labels);
    let c_rev = CheckButton::new(24, 76, 260, 24, "Reverse page order by default");
    c_rev.set_checked(cur.print.default_reverse_order);

    let mut ok = ReturnButton::new(140, 118, 76, 26, "OK");
    let mut cancel = Button::new(224, 118, 76, 26, "Cancel");

    let base = cur.clone();
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let mut next = base.clone();
            next.print.default_embed_fonts = c_emb.is_checked();
            next.print.default_emit_page_labels = c_lbl.is_checked();
            next.print.default_reverse_order = c_rev.is_checked();
            *res.borrow_mut() = Some(next);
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
}

/// Result returned from the Delay Codes dialog.
#[derive(Debug, Clone)]
pub struct DelayCodesDialogResult {
    pub pages: u16,
    pub deferred_tokens: Vec<Token>,
}

/// WordPerfect 8.1 Symbols (`Ctrl+W`) dialog with all 15 character sets and a 16-column grid.
///
/// Clicking `Insert` invokes `on_insert(set, char_num)` without closing the dialog, or
/// `Insert & Close` inserts and closes.
pub fn show_wp_chars_dialog(on_insert: Rc<dyn Fn(u8, u8)>) {
    let cur_set = Rc::new(RefCell::new(4u8)); // Default Set 4: Typographic Symbols (classic WP 8.1)
    let cur_char = Rc::new(RefCell::new(34u8)); // Default em-dash (4,34)

    let mut win = Window::default()
        .with_size(468, 390)
        .with_label("Symbols (WordPerfect Characters)");
    win.make_modal(true);

    let mut set_ch = Choice::new(105, 12, 230, 24, "Character Set:");
    for id in 0..WP_CHARSET_COUNT {
        if let Some(info) = wp_charset_info(id as u8) {
            set_ch.add_choice(&format!("{}: {}", info.id, info.name.replace('/', "\\/")));
        }
    }
    set_ch.set_value(4);

    let mut preview = Frame::new(344, 10, 112, 28, "4,34  —");
    preview.set_frame(FrameType::DownBox);
    preview.set_color(fltk::enums::Color::White);
    preview.set_align(Align::Center | Align::Inside);

    let mut scroll = Scroll::new(12, 46, 444, 244, "");
    scroll.set_frame(FrameType::DownBox);
    scroll.set_color(fltk::enums::Color::White);
    scroll.end();

    let mut num_in = Input::new(82, 302, 92, 24, "Number:");
    num_in.set_value("4,34");

    let mut info_lbl = Frame::new(184, 302, 272, 24, "U+2014");
    info_lbl.set_align(Align::Left | Align::Inside);

    let mut btn_insert = ReturnButton::new(152, 344, 88, 28, "Insert");
    let mut btn_ins_close = Button::new(248, 344, 118, 28, "Insert & Close");
    let mut btn_close = Button::new(374, 344, 82, 28, "Close");

    let update_preview = {
        let preview = preview.clone();
        let num_in = num_in.clone();
        let info_lbl = info_lbl.clone();
        Rc::new(move |set: u8, ch_num: u8| {
            let mut p = preview.clone();
            let mut n = num_in.clone();
            let mut il = info_lbl.clone();
            n.set_value(&format!("{set},{ch_num}"));
            if let Some(ch) = wp_extended_char_to_unicode(set, ch_num) {
                p.set_label(&format!("{set},{ch_num}  {ch}"));
                il.set_label(&format!("U+{:04X}", ch as u32));
            } else {
                p.set_label(&format!("{set},{ch_num}"));
                il.set_label("(unmapped)");
            }
            p.redraw();
            il.redraw();
        })
    };

    let rebuild_grid = {
        let scroll = scroll.clone();
        let cur_set = Rc::clone(&cur_set);
        let cur_char = Rc::clone(&cur_char);
        let upd = Rc::clone(&update_preview);
        Rc::new(move |set_id: u8| {
            let mut sc = scroll.clone();
            sc.clear();
            sc.begin();
            let entries = wp_charset_entries(set_id);
            let cell = 26i32;
            let gx0 = sc.x() + 4;
            let gy0 = sc.y() + 4;
            for (idx, &(code, ch)) in entries.iter().enumerate() {
                let col = (idx % 16) as i32;
                let row = (idx / 16) as i32;
                let mut b = Button::new(gx0 + col * cell, gy0 + row * cell, cell - 1, cell - 1, "");
                let lbl = ch.to_string();
                b.set_label(&lbl);
                b.set_label_size(13);
                b.set_tooltip(&format!("{set_id},{code} (U+{:04X})", ch as u32));
                let cs = Rc::clone(&cur_set);
                let cc = Rc::clone(&cur_char);
                let u = Rc::clone(&upd);
                b.set_callback(move |_| {
                    *cs.borrow_mut() = set_id;
                    *cc.borrow_mut() = code;
                    u(set_id, code);
                });
            }
            sc.end();
            if let Some(&(first_code, _)) = entries.first() {
                *cur_set.borrow_mut() = set_id;
                *cur_char.borrow_mut() = first_code;
                upd(set_id, first_code);
            }
            sc.redraw();
        })
    };

    rebuild_grid(4);
    update_preview(4, 34);
    *cur_set.borrow_mut() = 4;
    *cur_char.borrow_mut() = 34;

    {
        let rg = Rc::clone(&rebuild_grid);
        set_ch.set_callback(move |ch| {
            let id = ch.value().max(0) as u8;
            rg(id);
        });
    }

    let parse_input = {
        let num_in = num_in.clone();
        let cur_set = Rc::clone(&cur_set);
        let cur_char = Rc::clone(&cur_char);
        Rc::new(move || -> (u8, u8) {
            let raw = num_in.value();
            if let Some((a, b)) = raw.trim().split_once(',') {
                if let (Ok(s), Ok(c)) = (a.trim().parse::<u8>(), b.trim().parse::<u8>()) {
                    if (s as usize) < WP_CHARSET_COUNT {
                        *cur_set.borrow_mut() = s;
                        *cur_char.borrow_mut() = c;
                        return (s, c);
                    }
                }
            }
            (*cur_set.borrow(), *cur_char.borrow())
        })
    };

    {
        let pi = Rc::clone(&parse_input);
        let oi = Rc::clone(&on_insert);
        let upd = Rc::clone(&update_preview);
        btn_insert.set_callback(move |_| {
            let (s, c) = pi();
            upd(s, c);
            oi(s, c);
        });
    }
    {
        let pi = Rc::clone(&parse_input);
        let oi = Rc::clone(&on_insert);
        let mut w = win.clone();
        btn_ins_close.set_callback(move |_| {
            let (s, c) = pi();
            oi(s, c);
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        btn_close.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
}

/// Format -> Line -> Tab Set dialog (stops, alignment, dot leaders, decimal char).
pub fn show_tab_set_dialog(initial: &TabSetDef) -> Option<TabSetDialogResult> {
    let result: Rc<RefCell<Option<TabSetDialogResult>>> = Rc::new(RefCell::new(None));
    let draft = Rc::new(RefCell::new(initial.clone()));

    let mut win = Window::default().with_size(430, 326).with_label("Tab Set");
    win.make_modal(true);

    let mut r_rel = RadioRoundButton::new(16, 12, 195, 22, "Position from left margin");
    let mut r_abs = RadioRoundButton::new(220, 12, 195, 22, "Position from left edge");
    if initial.relative {
        r_rel.set_value(true);
    } else {
        r_abs.set_value(true);
    }

    let list = HoldBrowser::new(16, 42, 195, 178, "");
    let refresh_list = {
        let list = list.clone();
        let draft = Rc::clone(&draft);
        Rc::new(move || {
            let mut l = list.clone();
            l.clear();
            let d = draft.borrow();
            for s in &d.stops {
                let inches = s.pos_wpu as f64 / 1200.0;
                let ty = match s.align {
                    TabAlign::Left => "Left",
                    TabAlign::Center => "Center",
                    TabAlign::Right => "Right",
                    TabAlign::Decimal => "Decimal",
                };
                let dot = if s.dot_leader { " (Dot)" } else { "" };
                l.add(&format!("{inches:.3}\"  {ty}{dot}"));
            }
        })
    };
    refresh_list();

    let mut pos_in = FloatInput::new(300, 48, 110, 24, "Position (in):");
    pos_in.set_value("1.000");

    let mut type_ch = Choice::new(300, 82, 110, 24, "Type:");
    type_ch.add_choice("Left|Center|Right|Decimal");
    type_ch.set_value(0);

    let dot_chk = CheckButton::new(226, 114, 180, 22, "Dot leader");

    let mut btn_add = Button::new(226, 146, 86, 26, "Add / Set");
    let mut btn_del = Button::new(324, 146, 86, 26, "Delete");
    let mut btn_clear = Button::new(226, 182, 86, 26, "Clear All");
    let mut btn_def = Button::new(324, 182, 86, 26, "Default 0.5\"");

    let mut dec_in = Input::new(138, 232, 42, 24, "Decimal align char:");
    dec_in.set_value(".");
    let mut ldr_in = Input::new(294, 232, 42, 24, "Dot leader char:");
    ldr_in.set_value(".");
    let mut sp_in = IntInput::new(386, 232, 30, 24, "Sp:");
    sp_in.set_value("0");

    let mut ok = ReturnButton::new(248, 282, 78, 26, "OK");
    let mut cancel = Button::new(334, 282, 78, 26, "Cancel");

    {
        let draft = Rc::clone(&draft);
        let rf = Rc::clone(&refresh_list);
        let pos_in = pos_in.clone();
        let type_ch = type_ch.clone();
        let dot_chk = dot_chk.clone();
        btn_add.set_callback(move |_| {
            let inches = pos_in.value().trim().parse::<f64>().unwrap_or(0.0);
            if inches <= 0.0 || inches > 20.0 {
                return;
            }
            let pos_wpu = Wpu::from_inches(inches).0.clamp(1, u16::MAX as i32) as u16;
            let align = match type_ch.value() {
                1 => TabAlign::Center,
                2 => TabAlign::Right,
                3 => TabAlign::Decimal,
                _ => TabAlign::Left,
            };
            let dot_leader = dot_chk.is_checked();
            {
                let mut d = draft.borrow_mut();
                d.stops.retain(|s| s.pos_wpu != pos_wpu);
                d.stops.push(TabStop {
                    pos_wpu,
                    align,
                    dot_leader,
                });
                d.stops.sort_by_key(|s| s.pos_wpu);
            }
            rf();
        });
    }
    {
        let draft = Rc::clone(&draft);
        let rf = Rc::clone(&refresh_list);
        let list_c = list.clone();
        btn_del.set_callback(move |_| {
            let sel = list_c.value();
            if sel > 0 {
                let idx = (sel - 1) as usize;
                let mut d = draft.borrow_mut();
                if idx < d.stops.len() {
                    d.stops.remove(idx);
                }
            }
            rf();
        });
    }
    {
        let draft = Rc::clone(&draft);
        let rf = Rc::clone(&refresh_list);
        btn_clear.set_callback(move |_| {
            draft.borrow_mut().stops.clear();
            rf();
        });
    }
    {
        let draft = Rc::clone(&draft);
        let rf = Rc::clone(&refresh_list);
        btn_def.set_callback(move |_| {
            let mut d = draft.borrow_mut();
            d.stops = (1u16..=16)
                .map(|i| TabStop {
                    pos_wpu: i * 600,
                    align: TabAlign::Left,
                    dot_leader: false,
                })
                .collect();
            rf();
        });
    }
    {
        let res = Rc::clone(&result);
        let draft = Rc::clone(&draft);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let mut ts = draft.borrow().clone();
            ts.relative = r_rel.value();
            let decimal_char = dec_in.value().chars().next();
            let dot_leader = ldr_in.value().chars().next().map(|ch| {
                let spaces = sp_in.value().trim().parse::<u8>().unwrap_or(0);
                (ch, spaces)
            });
            *res.borrow_mut() = Some(TabSetDialogResult {
                tab_set: ts,
                decimal_char,
                dot_leader,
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

/// Format -> Line -> Hyphenation dialog.
pub fn show_hyphenation_dialog() -> Option<HyphenationDialogResult> {
    let result: Rc<RefCell<Option<HyphenationDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(300, 174)
        .with_label("Line Hyphenation");
    win.make_modal(true);

    let chk_on = CheckButton::new(20, 16, 250, 24, "Turn hyphenation on");
    chk_on.set_checked(true);
    let mut left_in = IntInput::new(190, 52, 80, 24, "Percent left H-Zone:");
    left_in.set_value("10");
    let mut right_in = IntInput::new(190, 84, 80, 24, "Percent right H-Zone:");
    right_in.set_value("4");

    let mut ok = ReturnButton::new(122, 128, 74, 26, "OK");
    let mut cancel = Button::new(206, 128, 74, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let left_pct = left_in.value().trim().parse::<u8>().unwrap_or(10).min(100);
            let right_pct = right_in.value().trim().parse::<u8>().unwrap_or(4).min(100);
            *res.borrow_mut() = Some(HyphenationDialogResult {
                enabled: chk_on.is_checked(),
                left_pct,
                right_pct,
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
    let out = *result.borrow();
    out
}

/// Format -> Keep Text Together dialog (`Ctrl+F5`).
pub fn show_keep_together_dialog() -> Option<KeepTogetherDialogResult> {
    let result: Rc<RefCell<Option<KeepTogetherDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(340, 206)
        .with_label("Keep Text Together");
    win.make_modal(true);

    let chk_wo = CheckButton::new(20, 16, 290, 24, "Widow/Orphan: Prevent first/last lines");
    let chk_cond = CheckButton::new(20, 52, 210, 24, "Conditional end of page:");
    let mut lines_in = IntInput::new(236, 52, 56, 24, "");
    lines_in.set_value("3");
    let mut bp_ch = Choice::new(150, 96, 160, 24, "Block protect:");
    bp_ch.add_choice("Unchanged|Turn On|Turn Off");
    bp_ch.set_value(0);

    let mut ok = ReturnButton::new(162, 156, 74, 26, "OK");
    let mut cancel = Button::new(246, 156, 74, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let widow_orphan = chk_wo.is_checked().then_some(true);
            let cond_eop_lines = if chk_cond.is_checked() {
                Some(lines_in.value().trim().parse::<u8>().unwrap_or(3).max(1))
            } else {
                None
            };
            let block_protect = match bp_ch.value() {
                1 => Some(true),
                2 => Some(false),
                _ => None,
            };
            *res.borrow_mut() = Some(KeepTogetherDialogResult {
                widow_orphan,
                cond_eop_lines,
                block_protect,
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
    let out = *result.borrow();
    out
}

/// Format -> Page -> Center dialog (`Alt+F5`).
pub fn show_center_page_dialog() -> Option<CenterPageMode> {
    let result: Rc<RefCell<Option<CenterPageMode>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(310, 178)
        .with_label("Center Page(s)");
    win.make_modal(true);

    let mut r_cur_on = RadioRoundButton::new(24, 18, 250, 22, "Current page (On)");
    let r_pages_on = RadioRoundButton::new(24, 44, 250, 22, "Current and subsequent pages (On)");
    let r_cur_off = RadioRoundButton::new(24, 70, 250, 22, "Current page (Off)");
    let r_pages_off = RadioRoundButton::new(24, 96, 250, 22, "No centering (Off)");
    r_cur_on.set_value(true);

    let mut ok = ReturnButton::new(134, 134, 74, 26, "OK");
    let mut cancel = Button::new(218, 134, 74, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let mode = if r_pages_on.value() {
                CenterPageMode::PagesOn
            } else if r_cur_off.value() {
                CenterPageMode::CurrentOff
            } else if r_pages_off.value() {
                CenterPageMode::PagesOff
            } else {
                CenterPageMode::CurrentOn
            };
            *res.borrow_mut() = Some(mode);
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

/// Format -> Typesetting -> Advance dialog (all 6 modes).
pub fn show_advance_dialog() -> Option<AdvanceDialogResult> {
    let result: Rc<RefCell<Option<AdvanceDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(320, 160).with_label("Advance");
    win.make_modal(true);

    let mut mode_ch = Choice::new(136, 20, 160, 24, "Direction / Mode:");
    mode_ch.add_choice(
        "Left from insertion|Right from insertion|From left edge|Up from insertion|Down from insertion|From top edge",
    );
    mode_ch.set_value(4); // Down from insertion

    let mut dist_in = FloatInput::new(136, 58, 110, 24, "Distance (in):");
    dist_in.set_value("0.50");

    let mut ok = ReturnButton::new(142, 112, 74, 26, "OK");
    let mut cancel = Button::new(226, 112, 74, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let kind = match mode_ch.value() {
                0 => AdvanceKind::Left,
                1 => AdvanceKind::Right,
                2 => AdvanceKind::FromLeftEdge,
                3 => AdvanceKind::Up,
                4 => AdvanceKind::Down,
                _ => AdvanceKind::FromTopEdge,
            };
            let inches = dist_in.value().trim().parse::<f64>().unwrap_or(0.5);
            let amount_wpu = Wpu::from_inches(inches.max(0.0)).0;
            *res.borrow_mut() = Some(AdvanceDialogResult { kind, amount_wpu });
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

/// Format -> Page -> Delay Codes dialog (`0xD1 0x15` + `0x08` subdocument).
pub fn show_delay_codes_dialog() -> Option<DelayCodesDialogResult> {
    let result: Rc<RefCell<Option<DelayCodesDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(350, 200)
        .with_label("Delay Codes");
    win.make_modal(true);

    let mut pages_in = IntInput::new(178, 18, 70, 24, "Number of pages to delay:");
    pages_in.set_value("1");

    let mut code_ch = Choice::new(178, 56, 150, 24, "Deferred code:");
    code_ch.add_choice("Center Page On|Hyphenation On|Justification: Full|Justification: Center|Left Margin 1.5\"|Right Margin 1.5\"");
    code_ch.set_value(0);

    let mut ok = ReturnButton::new(172, 148, 74, 26, "OK");
    let mut cancel = Button::new(256, 148, 74, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let pages = pages_in.value().trim().parse::<u16>().unwrap_or(1).max(1);
            let tok = match code_ch.value() {
                0 => Token::RawVariable(RawVariableFunction::center_page_code(
                    CenterPageMode::PagesOn,
                )),
                1 => Token::RawVariable(RawVariableFunction::hyphenation_code(true)),
                2 => Token::RawVariable(RawVariableFunction::justification(1)),
                3 => Token::RawVariable(RawVariableFunction::justification(2)),
                4 => Token::MarginLeft(Wpu::from_inches(1.5)),
                _ => Token::MarginRight(Wpu::from_inches(1.5)),
            };
            *res.borrow_mut() = Some(DelayCodesDialogResult {
                pages,
                deferred_tokens: vec![tok],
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

/// Result returned from `show_footnote_endnote_dialog`.
#[derive(Debug, Clone)]
pub struct NoteDialogResult {
    pub body_text: Option<String>,
    pub set_number: Option<u16>,
    pub method: Option<wp_core::NoteNumbering>,
    pub footnote_options: Option<FootnoteOptions>,
}

/// Insert -> Footnote / Endnote modal dialog.
pub fn show_footnote_endnote_dialog(kind: NoteKind) -> Option<Created<NoteDialogResult>> {
    let title = match kind {
        NoteKind::Footnote => "Footnote",
        NoteKind::Endnote => "Endnote",
    };
    let result: Rc<RefCell<Option<Created<NoteDialogResult>>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(400, 315).with_label(title);
    win.make_modal(true);

    let mut lbl = Frame::new(14, 10, 370, 20, "Note text (supports [Pg #] and [Total Pgs]):");
    lbl.set_align(Align::Left | Align::Inside);
    let text_in = MultilineInput::new(14, 32, 372, 92, "");

    let num_in = IntInput::new(165, 134, 80, 24, "Set number (opt):");
    let mut method_ch = Choice::new(165, 166, 200, 24, "Numbering method:");
    method_ch.add_choice("(Unchanged)|Numbers (1, 2, 3)|Lowercase Letters (a, b, c)|Uppercase Letters (A, B, C)|Lowercase Roman (i, ii)|Uppercase Roman (I, II)|Characters");
    method_ch.set_value(0);
    let mut chars_in = Input::new(315, 134, 70, 24, "Chars:");
    chars_in.set_value("*");

    let mut opt_restart = CheckButton::new(14, 200, 200, 22, "Restart footnotes each page");
    let mut opt_sep = FloatInput::new(165, 226, 80, 24, "Separator width (in):");
    opt_sep.set_value("2.00");
    let mut opt_gap = IntInput::new(315, 226, 70, 24, "Gap (WPU):");
    opt_gap.set_value("200");
    if kind == NoteKind::Endnote {
        opt_restart.deactivate();
        opt_sep.deactivate();
        opt_gap.deactivate();
    }

    let mut edit = Button::new(14, 270, 110, 26, "Edit Existing...");
    edit.set_tooltip("Edit the note after the cursor");
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        edit.set_callback(move |_| {
            *res.borrow_mut() = Some(Created::Edit(EditPart::Note(kind)));
            w.hide();
        });
    }
    let mut ok = ReturnButton::new(222, 270, 76, 26, "OK");
    let mut cancel = Button::new(308, 270, 76, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let txt = text_in.value();
            let body_text = if txt.is_empty() { None } else { Some(txt) };
            let set_number = num_in.value().trim().parse::<u16>().ok().filter(|&v| v > 0);
            let method = match method_ch.value() {
                1 => Some(PageNumberMethod::Arabic.into()),
                2 => Some(PageNumberMethod::LowerAlpha.into()),
                3 => Some(PageNumberMethod::UpperAlpha.into()),
                4 => Some(PageNumberMethod::LowerRoman.into()),
                5 => Some(PageNumberMethod::UpperRoman.into()),
                6 => wp_core::NoteNumbering::characters(chars_in.value().trim().chars()),
                _ => None,
            };
            let footnote_options = if kind == NoteKind::Footnote && opt_restart.is_checked() {
                let sep_in = opt_sep.value().trim().parse::<f64>().unwrap_or(2.0).max(0.0);
                let gap = opt_gap.value().trim().parse::<i32>().unwrap_or(200).max(0);
                Some(FootnoteOptions {
                    restart_each_page: true,
                    separator_width_wpu: Wpu::from_inches(sep_in).0,
                    space_between_notes_wpu: gap,
                    ..FootnoteOptions::default()
                })
            } else if kind == NoteKind::Footnote {
                let sep_in = opt_sep.value().trim().parse::<f64>().unwrap_or(2.0).max(0.0);
                let gap = opt_gap.value().trim().parse::<i32>().unwrap_or(200).max(0);
                if (sep_in - 2.0).abs() > 0.01 || gap != 200 {
                    Some(FootnoteOptions {
                        restart_each_page: false,
                        separator_width_wpu: Wpu::from_inches(sep_in).0,
                        space_between_notes_wpu: gap,
                        ..FootnoteOptions::default()
                    })
                } else {
                    None
                }
            } else {
                None
            };
            *res.borrow_mut() = Some(Created::New(NoteDialogResult {
                body_text,
                set_number,
                method,
                footnote_options,
            }));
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

/// Result returned from `show_watermark_dialog`.
#[derive(Debug, Clone)]
pub struct WatermarkDialogResult {
    pub kind: WatermarkKind,
    pub occurrence: HeaderFooterOccurrence,
    pub text: String,
    pub shading_pct: u8,
}

/// Insert -> Watermark dialog (Watermark A/B, occurrence, shading %).
pub fn show_watermark_dialog() -> Option<Created<WatermarkDialogResult>> {
    let result: Rc<RefCell<Option<Created<WatermarkDialogResult>>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(360, 235).with_label("Watermark");
    win.make_modal(true);

    let mut slot_ch = Choice::new(135, 16, 200, 24, "Watermark:");
    slot_ch.add_choice("Watermark A|Watermark B");
    slot_ch.set_value(0);

    let mut occ_ch = Choice::new(135, 48, 200, 24, "Placement:");
    occ_ch.add_choice("Every Page|Odd Pages|Even Pages|Discontinue");
    occ_ch.set_value(0);

    let mut shade_in = IntInput::new(135, 80, 70, 24, "Text shading (%):");
    shade_in.set_value("25");

    let mut text_in = Input::new(135, 114, 200, 24, "Watermark text:");
    text_in.set_value("DRAFT");

    let mut edit = Button::new(16, 182, 110, 26, "Edit Existing...");
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let slot = slot_ch.clone();
        edit.set_callback(move |_| {
            *res.borrow_mut() = Some(Created::Edit(EditPart::Header(4 + slot.value().clamp(0, 1) as u8)));
            w.hide();
        });
    }
    let mut ok = ReturnButton::new(182, 182, 76, 26, "OK");
    let mut cancel = Button::new(268, 182, 76, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let kind = if slot_ch.value() == 1 {
                WatermarkKind::WatermarkB
            } else {
                WatermarkKind::WatermarkA
            };
            let occurrence = match occ_ch.value() {
                1 => HeaderFooterOccurrence::Odd,
                2 => HeaderFooterOccurrence::Even,
                3 => HeaderFooterOccurrence::Discontinue,
                _ => HeaderFooterOccurrence::Every,
            };
            let shading_pct = shade_in.value().trim().parse::<u8>().unwrap_or(25).clamp(1, 100);
            *res.borrow_mut() = Some(Created::New(WatermarkDialogResult {
                kind,
                occurrence,
                text: text_in.value(),
                shading_pct,
            }));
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

/// Result returned from `show_comment_dialog`.
#[derive(Debug, Clone)]
pub enum CommentDialogResult {
    Save(String),
    ConvertToText,
}

/// Insert/Edit non-printing Comment dialog.
pub fn show_comment_dialog(existing_text: Option<&str>) -> Option<CommentDialogResult> {
    let is_edit = existing_text.is_some();
    let result: Rc<RefCell<Option<CommentDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(380, 210)
        .with_label(if is_edit { "Edit Comment" } else { "Insert Comment" });
    win.make_modal(true);

    let mut lbl = Frame::new(14, 10, 350, 20, "Comment text (non-printing):");
    lbl.set_align(Align::Left | Align::Inside);
    let mut text_in = MultilineInput::new(14, 32, 352, 118, "");
    if let Some(txt) = existing_text {
        text_in.set_value(txt);
    }

    let mut conv_btn = Button::new(14, 166, 130, 26, "Convert to Text");
    if !is_edit {
        conv_btn.deactivate();
    }
    let mut ok = ReturnButton::new(204, 166, 76, 26, "OK");
    let mut cancel = Button::new(290, 166, 76, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        conv_btn.set_callback(move |_| {
            *res.borrow_mut() = Some(CommentDialogResult::ConvertToText);
            w.hide();
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            *res.borrow_mut() = Some(CommentDialogResult::Save(text_in.value()));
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

/// Result returned from `show_bookmark_dialog`.
#[derive(Debug, Clone)]
pub enum BookmarkDialogResult {
    Create(String),
    GoTo(String),
    Delete(String),
}

/// Insert -> Bookmark dialog (create point/selected, jump to, or delete).
pub fn show_bookmark_dialog(existing: &[String]) -> Option<BookmarkDialogResult> {
    let result: Rc<RefCell<Option<BookmarkDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(360, 260).with_label("Bookmark");
    win.make_modal(true);

    let name_in = Input::new(112, 16, 232, 24, "Bookmark name:");
    let mut browser = HoldBrowser::new(14, 52, 332, 140, "");
    for b in existing {
        browser.add(b);
    }

    let mut create_btn = ReturnButton::new(14, 210, 78, 26, "Create");
    let mut goto_btn = Button::new(98, 210, 72, 26, "Go To");
    let mut del_btn = Button::new(176, 210, 72, 26, "Delete");
    let mut close_btn = Button::new(268, 210, 76, 26, "Close");

    let list_goto = existing.to_vec();
    let list_del = existing.to_vec();

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let ni = name_in.clone();
        create_btn.set_callback(move |_| {
            let n = ni.value().trim().to_string();
            if !n.is_empty() {
                *res.borrow_mut() = Some(BookmarkDialogResult::Create(n));
                w.hide();
            }
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let br = browser.clone();
        goto_btn.set_callback(move |_| {
            let idx = br.value();
            if idx > 0 {
                if let Some(n) = list_goto.get((idx - 1) as usize) {
                    *res.borrow_mut() = Some(BookmarkDialogResult::GoTo(n.clone()));
                    w.hide();
                }
            }
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let br = browser.clone();
        del_btn.set_callback(move |_| {
            let idx = br.value();
            if idx > 0 {
                if let Some(n) = list_del.get((idx - 1) as usize) {
                    *res.borrow_mut() = Some(BookmarkDialogResult::Delete(n.clone()));
                    w.hide();
                }
            }
        });
    }
    {
        let mut w = win.clone();
        close_btn.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// Result returned from `show_hyperlink_dialog`.
#[derive(Debug, Clone)]
pub enum HyperlinkDialogResult {
    Apply { def: HyperlinkDef, label: String },
    Remove,
}

/// Insert -> Hyperlink dialog (external URL/file or internal bookmark).
pub fn show_hyperlink_dialog(bookmarks: &[String]) -> Option<HyperlinkDialogResult> {
    let result: Rc<RefCell<Option<HyperlinkDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(390, 235).with_label("Hyperlink");
    win.make_modal(true);

    let target_in = Input::new(130, 18, 242, 24, "Document / URL:");
    let mut bm_in = Input::new(130, 50, 242, 24, "Bookmark (opt):");
    if let Some(first) = bookmarks.first() {
        bm_in.set_value(first);
    }
    let label_in = Input::new(130, 82, 242, 24, "Link text (opt):");

    let mut rem_btn = Button::new(14, 182, 112, 26, "Remove Link");
    let mut ok = ReturnButton::new(212, 182, 76, 26, "OK");
    let mut cancel = Button::new(296, 182, 76, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        rem_btn.set_callback(move |_| {
            *res.borrow_mut() = Some(HyperlinkDialogResult::Remove);
            w.hide();
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let def = HyperlinkDef {
                target: target_in.value().trim().to_string(),
                bookmark: bm_in.value().trim().to_string(),
            };
            if !def.target.is_empty() || !def.bookmark.is_empty() {
                *res.borrow_mut() = Some(HyperlinkDialogResult::Apply {
                    def,
                    label: label_in.value(),
                });
                w.hide();
            }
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

/// Result returned from `show_outline_bullets_dialog`.
#[derive(Debug, Clone)]
pub enum OutlineBulletsDialogResult {
    Define(OutlinePreset),
    InsertItem { level: u8, is_bullet: bool },
}

/// Insert -> Outline / Bullets dialog.
pub fn show_outline_bullets_dialog() -> Option<OutlineBulletsDialogResult> {
    let result: Rc<RefCell<Option<OutlineBulletsDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(340, 200)
        .with_label("Outline / Bullets");
    win.make_modal(true);

    let mut preset_ch = Choice::new(125, 18, 195, 24, "Outline style:");
    preset_ch.add_choice("Paragraph|Outline|Legal|Legal 2|Numbers|Bullets|Headings");
    preset_ch.set_value(2); // Legal

    let mut lvl_in = IntInput::new(125, 54, 70, 24, "Item level (1-8):");
    lvl_in.set_value("1");

    let bullet_chk = CheckButton::new(125, 86, 170, 22, "Insert bullet item");

    let mut def_btn = Button::new(14, 146, 118, 26, "Define Outline");
    let mut ins_btn = ReturnButton::new(146, 146, 98, 26, "Insert Item");
    let mut cancel = Button::new(252, 146, 74, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let pch = preset_ch.clone();
        def_btn.set_callback(move |_| {
            let preset = OutlinePreset::from_u8(pch.value().max(0) as u8)
                .unwrap_or(OutlinePreset::Legal);
            *res.borrow_mut() = Some(OutlineBulletsDialogResult::Define(preset));
            w.hide();
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ins_btn.set_callback(move |_| {
            let level = lvl_in.value().trim().parse::<u8>().unwrap_or(1).clamp(1, 8);
            *res.borrow_mut() = Some(OutlineBulletsDialogResult::InsertItem {
                level,
                is_bullet: bullet_chk.is_checked(),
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

/// Result returned from `show_counter_dialog`.
#[derive(Debug, Clone)]
pub enum CounterDialogResult {
    Define(CounterPacketDef),
    Op {
        name: String,
        level: u8,
        action: CounterAction,
    },
}

/// Insert -> Counter dialog.
pub fn show_counter_dialog() -> Option<CounterDialogResult> {
    let result: Rc<RefCell<Option<CounterDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(360, 240).with_label("Counters");
    win.make_modal(true);

    let mut name_in = Input::new(132, 16, 208, 24, "Counter name:");
    name_in.set_value("Figure");
    let mut levels_in = IntInput::new(132, 48, 70, 24, "Levels (1-5):");
    levels_in.set_value("2");
    let mut op_lvl_in = IntInput::new(132, 80, 70, 24, "Target level:");
    op_lvl_in.set_value("1");
    let mut action_ch = Choice::new(132, 112, 208, 24, "Action:");
    action_ch.add_choice("Increase & Display|Display Only|Increase Only|Decrease Only|Set Value");
    action_ch.set_value(0);
    let mut val_in = IntInput::new(132, 144, 90, 24, "Set value:");
    val_in.set_value("1");

    let mut def_btn = Button::new(14, 192, 112, 26, "Define New");
    let mut ins_btn = ReturnButton::new(136, 192, 124, 26, "Insert Action");
    let mut cancel = Button::new(268, 192, 76, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let ni = name_in.clone();
        let li = levels_in.clone();
        def_btn.set_callback(move |_| {
            let name = ni.value().trim().to_string();
            if name.is_empty() {
                return;
            }
            let levels = li.value().trim().parse::<u8>().unwrap_or(1).clamp(1, 5);
            *res.borrow_mut() = Some(CounterDialogResult::Define(CounterPacketDef {
                name,
                levels,
                methods: [PageNumberMethod::Arabic; 5],
                initial_values: [1; 5],
            }));
            w.hide();
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ins_btn.set_callback(move |_| {
            let name = name_in.value().trim().to_string();
            if name.is_empty() {
                return;
            }
            let level = op_lvl_in.value().trim().parse::<u8>().unwrap_or(1).clamp(1, 5);
            let value = val_in.value().trim().parse::<u32>().unwrap_or(1);
            let action = match action_ch.value() {
                1 => CounterAction::Display,
                2 => CounterAction::Increase,
                3 => CounterAction::Decrease,
                4 => CounterAction::Set { value },
                _ => CounterAction::IncreaseAndDisplay,
            };
            *res.borrow_mut() = Some(CounterDialogResult::Op {
                name,
                level,
                action,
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

/// Result returned from `show_mark_text_dialog`.
#[derive(Debug, Clone)]
pub enum MarkTextDialogResult {
    MarkToc { level: u8 },
    MarkIndex { heading: String, subheading: String },
    MarkToaFull { section: String, short_form: String, full_text: String },
    MarkToaShort { short_form: String },
    MarkList { name: String },
    DefList(DefList),
    CrossRefTarget(String),
    CrossRef { kind: CrossRefKind, target: String },
    DefToc(DefToc),
    DefIndex(TocPageFormat),
    DefToa(DefToa),
}

/// Tools -> Reference / Mark Text dialog (TOC, Index, TOA, Cross-References & Definitions).
pub fn show_mark_text_dialog() -> Option<MarkTextDialogResult> {
    let result: Rc<RefCell<Option<MarkTextDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(400, 270)
        .with_label("Reference / Mark Text");
    win.make_modal(true);

    let mut kind_ch = Choice::new(130, 16, 250, 24, "Action:");
    kind_ch.add_choice(
        "Mark TOC (Selection)|Mark Index Entry|Mark TOA Full Form|Mark TOA Short Form|Cross-Ref Target|Insert Cross-Ref|Define Table of Contents|Define Index|Define Table of Authorities|Mark List (Selection)|Define List",
    );
    kind_ch.set_value(0);

    let f1 = Input::new(130, 54, 250, 24, "Text / Target:");
    let f2 = Input::new(130, 86, 250, 24, "Sub / Full Form:");
    let mut num_in = IntInput::new(130, 118, 90, 24, "Level:");
    num_in.set_value("1");

    let mut fmt_ch = Choice::new(130, 150, 250, 24, "Page Format:");
    fmt_ch.add_choice("Flush Right ... #|Flush Right #|Follows Entry|Follows ( # )|None");
    fmt_ch.set_value(0);

    let mut sec_in = Input::new(130, 182, 250, 24, "Section / List:");
    sec_in.set_value(&DefToa::section_name(1));

    let mut ok = ReturnButton::new(222, 224, 76, 26, "OK");
    let mut cancel = Button::new(308, 224, 76, 26, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let fmt = match fmt_ch.value() {
                1 => TocPageFormat::FlushRight,
                2 => TocPageFormat::FollowsEntry,
                3 => TocPageFormat::FollowsEntryParens,
                4 => TocPageFormat::None,
                _ => TocPageFormat::FlushRightDotLeader,
            };
            let lvl = num_in.value().trim().parse::<u8>().unwrap_or(1).clamp(1, 5);
            let s1 = f1.value().trim().to_string();
            let s2 = f2.value().trim().to_string();
            let section = sec_in.value().trim().to_string();
            let picked = match kind_ch.value() {
                0 => Some(MarkTextDialogResult::MarkToc { level: lvl }),
                1 if !s1.is_empty() => Some(MarkTextDialogResult::MarkIndex {
                    heading: s1,
                    subheading: s2,
                }),
                2 if !s1.is_empty() => Some(MarkTextDialogResult::MarkToaFull {
                    section,
                    short_form: s1,
                    full_text: s2,
                }),
                3 if !s1.is_empty() => Some(MarkTextDialogResult::MarkToaShort { short_form: s1 }),
                4 if !s1.is_empty() => Some(MarkTextDialogResult::CrossRefTarget(s1)),
                5 if !s1.is_empty() => Some(MarkTextDialogResult::CrossRef {
                    kind: CrossRefKind::Page,
                    target: s1,
                }),
                6 => Some(MarkTextDialogResult::DefToc(DefToc {
                    num_levels: lvl,
                    formats: [fmt; 5],
                    wrap_last_level: false,
                })),
                7 => Some(MarkTextDialogResult::DefIndex(fmt)),
                8 => Some(MarkTextDialogResult::DefToa(DefToa {
                    section,
                    format: fmt,
                    ..DefToa::default()
                })),
                9 if !section.is_empty() => Some(MarkTextDialogResult::MarkList { name: section }),
                10 if !section.is_empty() => Some(MarkTextDialogResult::DefList(DefList {
                    name: section,
                    format: fmt,
                })),
                _ => None,
            };
            if let Some(p) = picked {
                *res.borrow_mut() = Some(p);
                w.hide();
            }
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

/// Result returned from `show_master_doc_dialog`.
#[derive(Debug, Clone)]
pub enum MasterDocDialogResult {
    InsertLink(String),
    Expand,
    Condense { save_subdocs: bool },
}

/// Tools -> Master Document dialog.
pub fn show_master_doc_dialog() -> Option<MasterDocDialogResult> {
    let result: Rc<RefCell<Option<MasterDocDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(400, 195)
        .with_label("Master Document");
    win.make_modal(true);

    let path_in = Input::new(110, 20, 202, 24, "Subdoc path:");
    let mut browse = Button::new(318, 20, 68, 24, "Browse");
    let save_chk = CheckButton::new(110, 56, 250, 22, "Save subdocuments when condensing");
    // On by default, as in WP 8.1.
    save_chk.set_checked(true);

    let mut ins_btn = Button::new(14, 102, 118, 26, "Insert Subdoc");
    let mut exp_btn = Button::new(140, 102, 118, 26, "Expand Master");
    let mut cond_btn = Button::new(266, 102, 120, 26, "Condense Master");
    let mut cancel = Button::new(310, 150, 76, 26, "Close");

    {
        let mut pi = path_in.clone();
        browse.set_callback(move |_| {
            if let Some(p) = open_file_dialog() {
                pi.set_value(&p.to_string_lossy());
            }
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ins_btn.set_callback(move |_| {
            let p = path_in.value().trim().to_string();
            if !p.is_empty() {
                *res.borrow_mut() = Some(MasterDocDialogResult::InsertLink(p));
                w.hide();
            }
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        exp_btn.set_callback(move |_| {
            *res.borrow_mut() = Some(MasterDocDialogResult::Expand);
            w.hide();
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        cond_btn.set_callback(move |_| {
            *res.borrow_mut() = Some(MasterDocDialogResult::Condense {
                save_subdocs: save_chk.is_checked(),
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

/// Result returned from `show_document_compare_dialog`.
#[derive(Debug, Clone)]
pub struct CompareDialogResult {
    pub original_path: PathBuf,
    pub options: CompareOptions,
}

/// File -> Document -> Add Compare Markings dialog.
pub fn show_document_compare_dialog() -> Option<CompareDialogResult> {
    let result: Rc<RefCell<Option<CompareDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default()
        .with_size(400, 185)
        .with_label("Add Compare Markings");
    win.make_modal(true);

    let path_in = Input::new(118, 20, 194, 24, "Original .wpd:");
    let mut browse = Button::new(318, 20, 68, 24, "Browse");

    let mut gran_ch = Choice::new(118, 56, 194, 24, "Compare by:");
    gran_ch.add_choice("Word|Phrase|Sentence|Paragraph");
    gran_ch.set_value(0);

    let moved_chk = CheckButton::new(118, 90, 210, 22, "Mark moved text blocks");

    let mut ok = ReturnButton::new(222, 138, 76, 26, "OK");
    let mut cancel = Button::new(308, 138, 76, 26, "Cancel");

    {
        let mut pi = path_in.clone();
        browse.set_callback(move |_| {
            if let Some(p) = open_file_dialog() {
                pi.set_value(&p.to_string_lossy());
            }
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let p = path_in.value().trim().to_string();
            if p.is_empty() {
                return;
            }
            let granularity = match gran_ch.value() {
                1 => CompareGranularity::Phrase,
                2 => CompareGranularity::Sentence,
                3 => CompareGranularity::Paragraph,
                _ => CompareGranularity::Word,
            };
            *res.borrow_mut() = Some(CompareDialogResult {
                original_path: PathBuf::from(p),
                options: CompareOptions {
                    granularity,
                    mark_moved_text: moved_chk.is_checked(),
                },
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

// ============================================================================
// Phase 9 M3: Graphics Boxes, Vector Draw, Chart, Equation & Table Pro Dialogs
// ============================================================================

#[derive(Debug, Clone)]
pub struct ImageBoxDialogResult {
    pub bytes: Vec<u8>,
    pub def: wp_core::GraphicsBoxDef,
    pub caption: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TextBoxDialogResult {
    pub body: String,
    pub def: wp_core::GraphicsBoxDef,
    pub caption: Option<String>,
}

#[derive(Debug, Clone)]
pub struct VectorDrawDialogResult {
    pub scene: wp_core::VectorScene,
    pub def: wp_core::GraphicsBoxDef,
    pub caption: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ChartDialogResult {
    pub chart: wp_core::ChartSpec,
    pub def: wp_core::GraphicsBoxDef,
    pub caption: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EquationDialogResult {
    pub source: String,
    pub def: wp_core::GraphicsBoxDef,
    pub inline: bool,
    pub caption: Option<String>,
}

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

pub(crate) fn border_choice(style: wp_core::BorderLineStyle) -> wp_core::BorderEdgeStyle {
    wp_core::BorderEdgeStyle { style, thickness_wpu: 12, rgb: [0; 3] }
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

fn choice_to_wrap_type(idx: i32) -> wp_core::BoxWrapType {
    match idx {
        1 => wp_core::BoxWrapType::SquareLeft,
        2 => wp_core::BoxWrapType::SquareRight,
        3 => wp_core::BoxWrapType::SquareLargest,
        4 => wp_core::BoxWrapType::NeitherSide,
        5 => wp_core::BoxWrapType::NoWrapBehind,
        6 => wp_core::BoxWrapType::NoWrapInFront,
        7 => wp_core::BoxWrapType::ContourBoth,
        _ => wp_core::BoxWrapType::SquareBoth,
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

fn make_preview_frame(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    rgba_rc: Rc<RefCell<Vec<u8>>>,
) -> Frame {
    let mut fr = Frame::new(x, y, w, h, "");
    fr.set_frame(FrameType::DownBox);
    fr.draw(move |f| {
        let bx = f.x() + 2;
        let by = f.y() + 2;
        let bw = (f.w() - 4).max(1);
        let bh = (f.h() - 4).max(1);
        let bytes = rgba_rc.borrow();
        let expected = (bw as usize) * (bh as usize) * 4;
        if bytes.len() == expected {
            let _ = fltk::draw::draw_image(&bytes, bx, by, bw, bh, fltk::enums::ColorDepth::Rgba8);
        }
    });
    fr
}

fn make_preview_doc_with_wpu(w_wpu: i32, h_wpu: i32) -> wp_core::Document {
    let mut doc = wp_core::Document::new();
    doc.set_page_geometry(wp_core::PageGeometry {
        width: Wpu(w_wpu.max(1200)),
        height: Wpu(h_wpu.max(1200)),
        margin_left: Wpu(0),
        margin_right: Wpu(0),
        margin_top: Wpu(0),
        margin_bottom: Wpu(0),
    });
    doc
}

/// Insert Image Box (`0xDB 0x80`) from a WPG/BMP/PNG/JPEG/TIFF/EPS file.
pub fn show_insert_image_box_dialog() -> Option<ImageBoxDialogResult> {
    let mut win = Window::default().with_size(430, 290).with_label("Insert Image Box");
    win.make_modal(true);

    let path_in = Input::new(95, 16, 245, 24, "Image File:");
    let mut browse_btn = Button::new(346, 16, 68, 24, "Browse...");
    {
        let mut p_in = path_in.clone();
        browse_btn.set_callback(move |_| {
            let mut fd = FileDialog::new(FileDialogType::BrowseFile);
            fd.set_title("Select Graphic File");
            fd.set_filter("Graphics\t*.{wpg,bmp,png,jpg,jpeg,tif,tiff,eps,wmf}");
            fd.show();
            let chosen = fd.filename();
            if !chosen.as_os_str().is_empty() {
                p_in.set_value(&chosen.to_string_lossy());
            }
        });
    }

    let mut anchor_ch = Choice::new(95, 50, 120, 24, "Anchor:");
    anchor_ch.add_choice("Paragraph|Page|Character");
    anchor_ch.set_value(0);

    let mut align_ch = Choice::new(294, 50, 120, 24, "Align:");
    align_ch.add_choice("Left|Center|Right|Full");
    align_ch.set_value(0);

    let mut wrap_ch = Choice::new(95, 84, 160, 24, "Wrap:");
    wrap_ch.add_choice("Square Both|Square Left|Square Right|Square Largest|Neither Side|Behind Text|In Front|Contour Both");
    wrap_ch.set_value(1);

    let mut border_ch = Choice::new(320, 84, 94, 24, "Border:");
    border_ch.add_choice("None|Single|Double|Thick|Dashed|Dotted");
    border_ch.set_value(1);

    let mut w_in = FloatInput::new(95, 118, 90, 24, "Width (in):");
    w_in.set_value("2.5");
    let mut h_in = FloatInput::new(294, 118, 90, 24, "Height (in):");
    h_in.set_value("0");

    let mut cap_pos_ch = Choice::new(95, 152, 130, 24, "Caption Pos:");
    cap_pos_ch.add_choice("None|Bottom Outside|Top Outside|Bottom Inside|Top Inside");
    cap_pos_ch.set_value(1);
    let cap_in = Input::new(95, 186, 319, 24, "Caption:");

    let mut ok = ReturnButton::new(244, 240, 80, 28, "OK");
    let mut cancel = Button::new(334, 240, 80, 28, "Cancel");

    let result: Rc<RefCell<Option<ImageBoxDialogResult>>> = Rc::new(RefCell::new(None));
    {
        let res = result.clone();
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let p = path_in.value();
            if p.trim().is_empty() {
                show_error_dialog("Please choose an image or vector graphic file.");
                return;
            }
            let bytes = match std::fs::read(p.trim()) {
                Ok(b) => b,
                Err(e) => {
                    show_error_dialog(&format!("Failed to read file: {e}"));
                    return;
                }
            };
            if let Err(e) = wp_core::decode_graphic(&bytes) {
                show_error_dialog(&format!("Unsupported or invalid graphic: {e}"));
                return;
            }
            let width_wpu = Wpu::from_inches(w_in.value().parse::<f64>().unwrap_or(2.5).max(0.1)).0;
            let h_raw = h_in.value().parse::<f64>().unwrap_or(0.0);
            let height_wpu = if h_raw > 0.05 { Wpu::from_inches(h_raw).0 } else { 0 };
            let cap_pos = match cap_pos_ch.value() {
                1 => wp_core::CaptionPosition::BottomOutside,
                2 => wp_core::CaptionPosition::TopOutside,
                3 => wp_core::CaptionPosition::BottomInside,
                4 => wp_core::CaptionPosition::TopInside,
                _ => wp_core::CaptionPosition::None,
            };
            let caption = {
                let s = cap_in.value();
                if s.trim().is_empty() { None } else { Some(s) }
            };
            let def = wp_core::GraphicsBoxDef {
                kind: wp_core::GraphicsBoxKind::Image,
                anchor: match anchor_ch.value() {
                    1 => wp_core::BoxAnchor::Page,
                    2 => wp_core::BoxAnchor::Character,
                    _ => wp_core::BoxAnchor::Paragraph,
                },
                horiz_align: match align_ch.value() {
                    1 => wp_core::BoxHorizAlign::Center,
                    2 => wp_core::BoxHorizAlign::Right,
                    3 => wp_core::BoxHorizAlign::Full,
                    _ => wp_core::BoxHorizAlign::Left,
                },
                wrap: choice_to_wrap_type(wrap_ch.value()),
                width_wpu,
                height_wpu,
                border: wp_core::BorderEdgeStyle {
                    style: choice_to_border_style(border_ch.value()),
                    thickness_wpu: 12,
                    rgb: [0, 0, 0],
                },
                caption_pos: if caption.is_some() { cap_pos } else { wp_core::CaptionPosition::None },
                caption_label: caption.clone().unwrap_or_default(),
                ..wp_core::GraphicsBoxDef::default()
            };
            *res.borrow_mut() = Some(ImageBoxDialogResult { bytes, def, caption });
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

/// Insert a shaded/bordered Text Box (`0xDB 0x80`).
pub fn show_text_box_dialog() -> Option<TextBoxDialogResult> {
    let mut win = Window::default().with_size(420, 310).with_label("Insert Text Box");
    win.make_modal(true);

    let mut body_in = MultilineInput::new(90, 16, 314, 96, "Text:");
    body_in.set_value("Callout text box");

    let mut w_in = FloatInput::new(90, 124, 90, 24, "Width (in):");
    w_in.set_value("3.0");
    let mut h_in = FloatInput::new(284, 124, 90, 24, "Height (in):");
    h_in.set_value("1.0");

    let mut border_ch = Choice::new(90, 158, 120, 24, "Border:");
    border_ch.add_choice("None|Single|Double|Thick|Dashed|Dotted");
    border_ch.set_value(1);
    let mut fill_in = Input::new(284, 158, 90, 24, "Fill RGB:");
    fill_in.set_value("#F0F4FA");

    let mut wrap_ch = Choice::new(90, 192, 160, 24, "Wrap:");
    wrap_ch.add_choice("Square Both|Square Left|Square Right|Square Largest|Neither Side|Behind Text|In Front|Contour Both");
    wrap_ch.set_value(0);
    let cap_in = Input::new(90, 226, 314, 24, "Caption:");

    let mut ok = ReturnButton::new(234, 266, 80, 28, "OK");
    let mut cancel = Button::new(324, 266, 80, 28, "Cancel");

    let result: Rc<RefCell<Option<TextBoxDialogResult>>> = Rc::new(RefCell::new(None));
    {
        let res = result.clone();
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let cap = {
                let s = cap_in.value();
                if s.trim().is_empty() { None } else { Some(s) }
            };
            let def = wp_core::GraphicsBoxDef {
                kind: wp_core::GraphicsBoxKind::TextBox,
                anchor: wp_core::BoxAnchor::Paragraph,
                wrap: choice_to_wrap_type(wrap_ch.value()),
                width_wpu: Wpu::from_inches(w_in.value().parse::<f64>().unwrap_or(3.0).max(0.5)).0,
                height_wpu: {
                    let h = h_in.value().parse::<f64>().unwrap_or(1.0);
                    if h > 0.1 { Wpu::from_inches(h).0 } else { 0 }
                },
                border: wp_core::BorderEdgeStyle {
                    style: choice_to_border_style(border_ch.value()),
                    thickness_wpu: 12,
                    rgb: [0, 0, 0],
                },
                fill_rgb: parse_rgb_hex(&fill_in.value()),
                caption_pos: if cap.is_some() {
                    wp_core::CaptionPosition::BottomOutside
                } else {
                    wp_core::CaptionPosition::None
                },
                caption_label: cap.clone().unwrap_or_default(),
                ..wp_core::GraphicsBoxDef::default()
            };
            *res.borrow_mut() = Some(TextBoxDialogResult {
                body: body_in.value(),
                def,
                caption: cap,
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

/// Interactive clean-room Vector Draw editor (`xwpdraw` equivalent) compiling to WPG 2.0.
pub fn show_vector_draw_dialog(
    render_preview: Rc<dyn Fn(&wp_core::Document, u32, u32) -> Vec<u8>>,
) -> Option<VectorDrawDialogResult> {
    let mut win = Window::default().with_size(520, 390).with_label("Vector Drawing Editor (WPG 2.0)");
    win.make_modal(true);

    let mut shape_ch = Choice::new(72, 16, 120, 24, "Shape:");
    shape_ch.add_choice("Rect|Ellipse|Line|Arrow|Polygon|Text");
    shape_ch.set_value(0);

    let mut color_in = Input::new(252, 16, 86, 24, "Color:");
    color_in.set_value("#2A62A8");
    let mut text_in = Input::new(72, 48, 266, 24, "Label:");
    text_in.set_value("Diagram");

    let mut add_btn = Button::new(348, 16, 74, 24, "Add Shape");
    let mut clear_btn = Button::new(430, 16, 74, 24, "Clear");

    let preview_w = 488u32;
    let preview_h = 216u32;
    let scene_rc = Rc::new(RefCell::new(wp_core::VectorScene {
        width_wpu: 3600,
        height_wpu: 2000,
        bg_rgb: Some([250, 250, 252]),
        shapes: vec![wp_core::VectorShape::Rect {
            x: 240,
            y: 260,
            w: 1200,
            h: 820,
            radius_wpu: 80,
            fill_rgb: Some([205, 224, 248]),
            stroke_rgb: Some([42, 98, 168]),
            stroke_wpu: 24,
        }],
    }));
    let rgba_rc = Rc::new(RefCell::new(Vec::<u8>::new()));
    let refresh = {
        let sc = scene_rc.clone();
        let rb = rgba_rc.clone();
        let r_fn = render_preview.clone();
        Rc::new(move || {
            let mut d = make_preview_doc_with_wpu(3600, 2000);
            d.insert_vector_box(
                &sc.borrow(),
                wp_core::GraphicsBoxDef {
                    kind: wp_core::GraphicsBoxKind::VectorDrawing,
                    anchor: wp_core::BoxAnchor::Page,
                    horiz_align: wp_core::BoxHorizAlign::Left,
                    vert_align: wp_core::BoxVertAlign::Top,
                    wrap: wp_core::BoxWrapType::SquareBoth,
                    width_wpu: 3600,
                    height_wpu: 2000,
                    inside_pad_wpu: 0,
                    outside_space_wpu: 0,
                    border: wp_core::BorderEdgeStyle::none(),
                    ..wp_core::GraphicsBoxDef::default()
                },
                None,
            );
            *rb.borrow_mut() = r_fn(&d, preview_w, preview_h);
        })
    };
    refresh();

    let preview = make_preview_frame(16, 82, preview_w as i32 + 4, preview_h as i32 + 4, rgba_rc.clone());
    {
        let sc = scene_rc.clone();
        let rf = refresh.clone();
        let mut pv = preview.clone();
        let s_ch = shape_ch.clone();
        let c_in = color_in.clone();
        let t_in = text_in.clone();
        add_btn.set_callback(move |_| {
            let rgb = parse_rgb_hex(&c_in.value()).unwrap_or([42, 98, 168]);
            let n = sc.borrow().shapes.len() as i32;
            let ox = (n * 240) % 2000;
            let oy = (n * 140) % 900;
            let shape = match s_ch.value() {
                1 => wp_core::VectorShape::Ellipse {
                    cx: 1200 + ox / 2,
                    cy: 1000 + oy / 2,
                    rx: 500,
                    ry: 320,
                    fill_rgb: Some(rgb),
                    stroke_rgb: Some([20, 20, 20]),
                    stroke_wpu: 18,
                },
                2 => wp_core::VectorShape::Line {
                    x0: 200 + ox,
                    y0: 1500 - oy / 2,
                    x1: 1400 + ox,
                    y1: 500 + oy / 2,
                    stroke_rgb: rgb,
                    stroke_wpu: 24,
                    arrow_end: false,
                    dashed: false,
                },
                3 => wp_core::VectorShape::Line {
                    x0: 400 + ox / 2,
                    y0: 1000,
                    x1: 1800 + ox / 2,
                    y1: 1000,
                    stroke_rgb: rgb,
                    stroke_wpu: 24,
                    arrow_end: true,
                    dashed: false,
                },
                4 => wp_core::VectorShape::Polygon {
                    points: vec![[900 + ox / 2, 300], [1400 + ox / 2, 1100], [400 + ox / 2, 1100]],
                    fill_rgb: Some(rgb),
                    stroke_rgb: Some([0, 0, 0]),
                    stroke_wpu: 18,
                },
                5 => wp_core::VectorShape::Text {
                    x: 400 + ox / 2,
                    y: 1200 + oy / 3,
                    text: t_in.value(),
                    size_50pt: 700,
                    rgb,
                    bold: true,
                },
                _ => wp_core::VectorShape::Rect {
                    x: 240 + ox / 2,
                    y: 260 + oy / 2,
                    w: 960,
                    h: 640,
                    radius_wpu: 60,
                    fill_rgb: Some(rgb),
                    stroke_rgb: Some([20, 20, 20]),
                    stroke_wpu: 18,
                },
            };
            sc.borrow_mut().shapes.push(shape);
            rf();
            pv.redraw();
        });
    }
    {
        let sc = scene_rc.clone();
        let rf = refresh.clone();
        let mut pv = preview.clone();
        clear_btn.set_callback(move |_| {
            sc.borrow_mut().shapes.clear();
            rf();
            pv.redraw();
        });
    }

    let cap_in = Input::new(72, 312, 432, 24, "Caption:");
    let mut ok = ReturnButton::new(334, 348, 80, 28, "Insert");
    let mut cancel = Button::new(424, 348, 80, 28, "Cancel");

    let result: Rc<RefCell<Option<VectorDrawDialogResult>>> = Rc::new(RefCell::new(None));
    {
        let res = result.clone();
        let sc = scene_rc.clone();
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let cap = {
                let s = cap_in.value();
                if s.trim().is_empty() { None } else { Some(s) }
            };
            let scene = sc.borrow().clone();
            let def = wp_core::GraphicsBoxDef {
                kind: wp_core::GraphicsBoxKind::VectorDrawing,
                anchor: wp_core::BoxAnchor::Paragraph,
                wrap: wp_core::BoxWrapType::SquareBoth,
                width_wpu: scene.width_wpu,
                height_wpu: scene.height_wpu,
                border: wp_core::BorderEdgeStyle::default(),
                caption_pos: if cap.is_some() {
                    wp_core::CaptionPosition::BottomOutside
                } else {
                    wp_core::CaptionPosition::None
                },
                caption_label: cap.clone().unwrap_or_default(),
                ..wp_core::GraphicsBoxDef::default()
            };
            *res.borrow_mut() = Some(VectorDrawDialogResult { scene, def, caption: cap });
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

/// Interactive Chart editor (`Bar`, `Stacked Bar`, `Line`, `Pie`, `Area`, `Scatter`) compiling to WPG 2.0.
pub fn show_chart_dialog(
    render_preview: Rc<dyn Fn(&wp_core::Document, u32, u32) -> Vec<u8>>,
    table_grid: Option<Vec<Vec<String>>>,
) -> Option<ChartDialogResult> {
    let mut win = Window::default().with_size(520, 420).with_label("Insert Chart (WPG 2.0)");
    win.make_modal(true);

    let mut type_ch = Choice::new(82, 16, 130, 24, "Chart Type:");
    type_ch.add_choice("Bar|Stacked Bar|Line|Pie|Area|Scatter");
    type_ch.set_value(0);
    let mut title_in = Input::new(264, 16, 240, 24, "Title:");
    title_in.set_value("Quarterly Revenue");

    let mut cats_in = Input::new(82, 48, 290, 24, "Categories:");
    cats_in.set_value("Q1,Q2,Q3,Q4");
    let mut load_btn = Button::new(382, 48, 122, 24, "Load from Table");
    let mut series_in = Input::new(82, 80, 422, 24, "Series 1:");
    series_in.set_value("Sales:120,185,160,240");

    let preview_w = 488u32;
    let preview_h = 200u32;
    let rgba_rc = Rc::new(RefCell::new(Vec::<u8>::new()));
    let build_spec = {
        let tch = type_ch.clone();
        let ti = title_in.clone();
        let ci = cats_in.clone();
        let si = series_in.clone();
        Rc::new(move || -> wp_core::ChartSpec {
            let ct = match tch.value() {
                1 => wp_core::ChartType::StackedBar,
                2 => wp_core::ChartType::Line,
                3 => wp_core::ChartType::Pie,
                4 => wp_core::ChartType::Area,
                5 => wp_core::ChartType::Scatter,
                _ => wp_core::ChartType::Bar,
            };
            let cats: Vec<String> = ci
                .value()
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let raw_s = si.value();
            let (sname, vals_str) = raw_s.split_once(':').unwrap_or(("Series 1", raw_s.as_str()));
            let values_milli: Vec<i64> = vals_str
                .split(',')
                .map(|v| wp_core::chart::parse_milli_int(v.trim()))
                .collect();
            wp_core::ChartSpec {
                chart_type: ct,
                title: ti.value(),
                x_label: String::new(),
                y_label: String::new(),
                categories: cats,
                series: vec![wp_core::ChartSeries {
                    name: sname.trim().to_string(),
                    values_milli,
                    rgb: wp_core::DEFAULT_CHART_PALETTE[0],
                }],
                width_wpu: 4200,
                height_wpu: 2400,
            }
        })
    };

    let refresh = {
        let bs = build_spec.clone();
        let rb = rgba_rc.clone();
        let r_fn = render_preview.clone();
        Rc::new(move || {
            let ch = bs();
            let mut d = make_preview_doc_with_wpu(4200, 2400);
            d.insert_chart_box(
                &ch,
                wp_core::GraphicsBoxDef {
                    kind: wp_core::GraphicsBoxKind::Chart,
                    anchor: wp_core::BoxAnchor::Page,
                    width_wpu: 4200,
                    height_wpu: 2400,
                    inside_pad_wpu: 0,
                    outside_space_wpu: 0,
                    border: wp_core::BorderEdgeStyle::none(),
                    ..wp_core::GraphicsBoxDef::default()
                },
                None,
            );
            *rb.borrow_mut() = r_fn(&d, preview_w, preview_h);
        })
    };
    refresh();
    let preview = make_preview_frame(16, 114, preview_w as i32 + 4, preview_h as i32 + 4, rgba_rc);
    let mut prev_btn = Button::new(16, 378, 96, 28, "Preview");
    {
        let rf = refresh.clone();
        let mut pv = preview.clone();
        prev_btn.set_callback(move |_| {
            rf();
            pv.redraw();
        });
    }
    if let Some(grid) = table_grid {
        let mut ci = cats_in.clone();
        let mut si = series_in.clone();
        let rf = refresh.clone();
        let mut pv = preview.clone();
        load_btn.set_callback(move |_| {
            let spec = wp_core::ChartSpec::from_table_grid(wp_core::ChartType::Bar, "Table Data", &grid);
            if !spec.categories.is_empty() {
                ci.set_value(&spec.categories.join(","));
            }
            if let Some(first) = spec.series.first() {
                let vals: Vec<String> = first
                    .values_milli
                    .iter()
                    .map(|m| format!("{}.{:03}", m / 1000, (m % 1000).abs()))
                    .collect();
                si.set_value(&format!("{}:{}", first.name, vals.join(",")));
            }
            rf();
            pv.redraw();
        });
    } else {
        load_btn.deactivate();
    }

    let cap_in = Input::new(82, 336, 422, 24, "Caption:");
    let mut ok = ReturnButton::new(334, 378, 80, 28, "Insert");
    let mut cancel = Button::new(424, 378, 80, 28, "Cancel");

    let result: Rc<RefCell<Option<ChartDialogResult>>> = Rc::new(RefCell::new(None));
    {
        let res = result.clone();
        let bs = build_spec.clone();
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let cap = {
                let s = cap_in.value();
                if s.trim().is_empty() { None } else { Some(s) }
            };
            let chart = bs();
            let def = wp_core::GraphicsBoxDef {
                kind: wp_core::GraphicsBoxKind::Chart,
                anchor: wp_core::BoxAnchor::Paragraph,
                wrap: wp_core::BoxWrapType::SquareBoth,
                width_wpu: chart.width_wpu,
                height_wpu: chart.height_wpu,
                border: wp_core::BorderEdgeStyle::default(),
                caption_pos: if cap.is_some() {
                    wp_core::CaptionPosition::BottomOutside
                } else {
                    wp_core::CaptionPosition::None
                },
                caption_label: cap.clone().unwrap_or_default(),
                ..wp_core::GraphicsBoxDef::default()
            };
            *res.borrow_mut() = Some(ChartDialogResult { chart, def, caption: cap });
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

/// Interactive WP Equation Editor dialog with command/symbol palette and live `wp-render` preview.
pub fn show_equation_dialog(
    render_preview: Rc<dyn Fn(&wp_core::Document, u32, u32) -> Vec<u8>>,
) -> Option<EquationDialogResult> {
    let mut win = Window::default().with_size(520, 390).with_label("Equation Editor");
    win.make_modal(true);

    let mut src_in = MultilineInput::new(16, 16, 488, 72, "");
    src_in.set_value("x = {-b +- SQRT {b^2 - 4ac}} OVER {2a}");

    let palette: [(&str, &str); 8] = [
        ("OVER", " {a} OVER {b} "),
        ("SQRT", " SQRT {x} "),
        ("SUM", " SUM FROM {i=1} TO n "),
        ("INT", " INT FROM a TO b "),
        ("MATRIX", " MATRIX { 1 & 0 # 0 & 1 } "),
        ("alpha", " alpha "),
        ("pi", " pi "),
        ("+-", " +- "),
    ];
    let rgba_rc = Rc::new(RefCell::new(Vec::<u8>::new()));
    let preview_w = 488u32;
    let preview_h = 132u32;

    let refresh = {
        let si = src_in.clone();
        let rb = rgba_rc.clone();
        let r_fn = render_preview.clone();
        Rc::new(move || {
            let mut d = make_preview_doc_with_wpu(5000, 1800);
            d.insert_equation_box(
                &si.value(),
                wp_core::GraphicsBoxDef {
                    kind: wp_core::GraphicsBoxKind::Equation,
                    anchor: wp_core::BoxAnchor::Page,
                    horiz_align: wp_core::BoxHorizAlign::Center,
                    vert_align: wp_core::BoxVertAlign::Center,
                    width_wpu: 4800,
                    height_wpu: 1600,
                    inside_pad_wpu: 60,
                    outside_space_wpu: 0,
                    border: wp_core::BorderEdgeStyle::none(),
                    ..wp_core::GraphicsBoxDef::default()
                },
                false,
                None,
            );
            *rb.borrow_mut() = r_fn(&d, preview_w, preview_h);
        })
    };
    refresh();
    let preview = make_preview_frame(16, 134, preview_w as i32 + 4, preview_h as i32 + 4, rgba_rc);

    let mut bx = 16;
    for (lbl, snippet) in palette {
        let mut btn = Button::new(bx, 98, 58, 26, lbl);
        let mut si = src_in.clone();
        let rf = refresh.clone();
        let mut pv = preview.clone();
        btn.set_callback(move |_| {
            let mut cur = si.value();
            cur.push_str(snippet);
            si.set_value(&cur);
            rf();
            pv.redraw();
        });
        bx += 61;
    }

    let inline_chk = CheckButton::new(16, 282, 160, 24, "Inline with text");
    let cap_in = Input::new(236, 282, 268, 24, "Caption:");
    let mut prev_btn = Button::new(16, 336, 96, 28, "Preview");
    {
        let rf = refresh.clone();
        let mut pv = preview.clone();
        prev_btn.set_callback(move |_| {
            rf();
            pv.redraw();
        });
    }
    let mut ok = ReturnButton::new(334, 336, 80, 28, "Insert");
    let mut cancel = Button::new(424, 336, 80, 28, "Cancel");

    let result: Rc<RefCell<Option<EquationDialogResult>>> = Rc::new(RefCell::new(None));
    {
        let res = result.clone();
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let inline = inline_chk.is_checked();
            let cap = {
                let s = cap_in.value();
                if inline || s.trim().is_empty() { None } else { Some(s) }
            };
            let def = wp_core::GraphicsBoxDef {
                kind: if inline {
                    wp_core::GraphicsBoxKind::InlineEquation
                } else {
                    wp_core::GraphicsBoxKind::Equation
                },
                anchor: if inline {
                    wp_core::BoxAnchor::Character
                } else {
                    wp_core::BoxAnchor::Paragraph
                },
                horiz_align: wp_core::BoxHorizAlign::Center,
                wrap: wp_core::BoxWrapType::NeitherSide,
                width_wpu: if inline { 0 } else { 4800 },
                height_wpu: if inline { 0 } else { 1500 },
                border: if inline {
                    wp_core::BorderEdgeStyle::none()
                } else {
                    wp_core::BorderEdgeStyle::default()
                },
                caption_pos: if cap.is_some() {
                    wp_core::CaptionPosition::BottomOutside
                } else {
                    wp_core::CaptionPosition::None
                },
                caption_label: cap.clone().unwrap_or_default(),
                ..wp_core::GraphicsBoxDef::default()
            };
            *res.borrow_mut() = Some(EquationDialogResult {
                source: src_in.value(),
                def,
                inline,
                caption: cap,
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
    win.show();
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
    win.show();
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
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

// ---- Phase 9 M4 Motif Modal Dialogs ----

/// Action returned from the Spell Checker modal dialog.
#[derive(Debug, Clone)]
pub enum SpellDialogAction {
    Replace {
        start: usize,
        end: usize,
        replacement: String,
    },
    AddWord(String),
    IgnoreAll(String),
    LoadHunspell {
        dic_path: PathBuf,
        aff_path: Option<PathBuf>,
    },
}

/// Interactive Motif Spell Checker dialog.
pub fn show_spell_checker_dialog(
    issues: &[wp_core::SpellIssue],
) -> Option<SpellDialogAction> {
    let result: Rc<RefCell<Option<SpellDialogAction>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(450, 310).with_label("Spell Checker");
    win.make_modal(true);

    let Some(first) = issues.first() else {
        let _lbl = Frame::new(20, 28, 410, 48, "Spell check complete: no issues found.")
            .with_align(Align::Center | Align::Inside);
        let mut close = ReturnButton::new(185, 110, 80, 28, "Close");
        win.set_size(450, 160);
        let mut w = win.clone();
        close.set_callback(move |_| w.hide());
        win.end();
        win.show();
        while win.shown() {
            app::wait();
        }
        return None;
    };

    let kind_lbl = match first.kind {
        wp_core::SpellIssueKind::Misspelled => "Not found:",
        wp_core::SpellIssueKind::DuplicateWord => "Duplicate word:",
        wp_core::SpellIssueKind::IrregularCase => "Irregular capitalization:",
    };
    let mut word_in = Input::new(130, 16, 200, 24, kind_lbl);
    word_in.set_value(&first.word);

    let mut rep_in = Input::new(130, 48, 200, 24, "Replace with:");
    if let Some(s) = first.suggestions.first() {
        rep_in.set_value(s);
    }

    let mut sug_browser = HoldBrowser::new(16, 92, 314, 170, "Suggestions:");
    sug_browser.set_align(Align::TopLeft);
    for s in &first.suggestions {
        sug_browser.add(s);
    }
    if !first.suggestions.is_empty() {
        sug_browser.select(1);
    }

    let mut btn_replace = ReturnButton::new(342, 16, 94, 26, "Replace");
    let mut btn_skip = Button::new(342, 48, 94, 26, "Skip All");
    let mut btn_add = Button::new(342, 80, 94, 26, "Add");
    let mut btn_load = Button::new(342, 118, 94, 26, "Load Dict...");
    let mut btn_close = Button::new(342, 236, 94, 26, "Close");

    let count_msg = format!("{} issue(s) remaining in document", issues.len());
    let _footer = Frame::new(16, 272, 314, 24, "").with_label(&count_msg);

    {
        let mut r_in = rep_in.clone();
        let sb = sug_browser.clone();
        sug_browser.set_callback(move |_| {
            let idx = sb.value();
            if idx > 0 {
                if let Some(t) = sb.text(idx) {
                    r_in.set_value(&t);
                }
            }
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let (st, en) = (first.start_tok, first.end_tok);
        let r_in = rep_in.clone();
        btn_replace.set_callback(move |_| {
            let rep = r_in.value();
            *res.borrow_mut() = Some(SpellDialogAction::Replace {
                start: st,
                end: en,
                replacement: rep,
            });
            w.hide();
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let word = first.word.clone();
        btn_skip.set_callback(move |_| {
            *res.borrow_mut() = Some(SpellDialogAction::IgnoreAll(word.clone()));
            w.hide();
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let word = first.word.clone();
        btn_add.set_callback(move |_| {
            *res.borrow_mut() = Some(SpellDialogAction::AddWord(word.clone()));
            w.hide();
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        btn_load.set_callback(move |_| {
            let mut fd = FileDialog::new(FileDialogType::BrowseFile);
            fd.set_title("Load Hunspell Dictionary (.dic)");
            fd.set_filter("Hunspell Dictionaries\t*.{dic,txt}\nAll Files\t*");
            fd.show();
            let dic_path = fd.filename();
            if !dic_path.as_os_str().is_empty() {
                let candidate_aff = dic_path.with_extension("aff");
                let aff_path = candidate_aff.is_file().then_some(candidate_aff);
                *res.borrow_mut() = Some(SpellDialogAction::LoadHunspell { dic_path, aff_path });
                w.hide();
            }
        });
    }
    {
        let mut w = win.clone();
        btn_close.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// Action returned from the QuickCorrect modal dialog.
#[derive(Debug, Clone)]
pub enum QuickCorrectDialogResult {
    Add { from: String, to: String },
    Delete(String),
    RunBatch,
    ToggleEnabled(bool),
}

/// Classic Motif QuickCorrect editor & batch runner dialog.
pub fn show_quick_correct_dialog(
    entries: &std::collections::BTreeMap<String, String>,
    enabled: bool,
) -> Option<QuickCorrectDialogResult> {
    let result: Rc<RefCell<Option<QuickCorrectDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(450, 340).with_label("QuickCorrect");
    win.make_modal(true);

    let chk_enabled = CheckButton::new(16, 12, 260, 22, "Replace words as you type");
    chk_enabled.set_checked(enabled);

    let from_in = Input::new(72, 42, 130, 24, "Replace:");
    let to_in = Input::new(252, 42, 180, 24, "With:");

    let mut list = HoldBrowser::new(16, 78, 314, 210, "Entries:");
    list.set_align(Align::TopLeft);
    for (k, v) in entries.iter().take(200) {
        list.add(&format!("{k} -> {v}"));
    }

    let mut btn_add = ReturnButton::new(342, 78, 94, 26, "Add Entry");
    let mut btn_del = Button::new(342, 110, 94, 26, "Delete");
    let mut btn_run = Button::new(342, 148, 94, 26, "Check Doc");
    let mut btn_ok = Button::new(342, 262, 94, 26, "Close");

    let mut toggle_cb = chk_enabled.clone();
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        toggle_cb.set_callback(move |b| {
            *res.borrow_mut() = Some(QuickCorrectDialogResult::ToggleEnabled(b.is_checked()));
            w.hide();
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let fi = from_in.clone();
        let ti = to_in.clone();
        btn_add.set_callback(move |_| {
            let f = fi.value().trim().to_string();
            let t = ti.value().to_string();
            if !f.is_empty() {
                *res.borrow_mut() = Some(QuickCorrectDialogResult::Add { from: f, to: t });
                w.hide();
            }
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let lb = list.clone();
        btn_del.set_callback(move |_| {
            let idx = lb.value();
            if idx > 0 {
                if let Some(txt) = lb.text(idx) {
                    if let Some((k, _)) = txt.split_once(" -> ") {
                        *res.borrow_mut() = Some(QuickCorrectDialogResult::Delete(k.to_string()));
                        w.hide();
                    }
                }
            }
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        btn_run.set_callback(move |_| {
            *res.borrow_mut() = Some(QuickCorrectDialogResult::RunBatch);
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        btn_ok.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// Interactive Motif Thesaurus dialog with recursive drill-down and Back history.
pub fn show_thesaurus_dialog(
    thesaurus: &wp_core::Thesaurus,
    initial_word: &str,
) -> Option<String> {
    let result: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let history: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));

    let mut win = Window::default().with_size(460, 340).with_label("Thesaurus");
    win.make_modal(true);

    let mut word_in = Input::new(82, 16, 200, 24, "Word:");
    word_in.set_value(initial_word);
    let mut btn_lookup = Button::new(290, 16, 76, 24, "Look Up");
    let mut btn_back = Button::new(372, 16, 72, 24, "Back");

    let rep_in = Input::new(82, 48, 200, 24, "Replace:");
    let mut list = HoldBrowser::new(16, 92, 330, 200, "Synonyms / Antonyms:");
    list.set_align(Align::TopLeft);

    let populate = {
        let th = thesaurus.clone();
        let lb_ref = list.clone();
        let ri_ref = rep_in.clone();
        Rc::new(move |word: &str| {
            let mut lb = lb_ref.clone();
            let mut ri = ri_ref.clone();
            lb.clear();
            let entries = th.lookup(word);
            if entries.is_empty() {
                lb.add("(no entries found)");
                return;
            }
            for e in entries {
                lb.add(&format!("--- {} ({}) ---", e.headword, e.pos));
                for s in e.synonyms {
                    lb.add(&s);
                }
                for a in e.antonyms {
                    lb.add(&format!("[ant] {a}"));
                }
            }
            if lb.size() >= 2 {
                if let Some(first) = lb.text(2) {
                    if !first.starts_with("---") && !first.starts_with("[ant] ") {
                        ri.set_value(&first);
                    }
                }
            }
        })
    };
    populate(initial_word);

    let mut btn_replace = ReturnButton::new(358, 92, 86, 26, "Replace");
    let mut btn_drill = Button::new(358, 124, 86, 26, "Drill Down");
    let mut btn_close = Button::new(358, 266, 86, 26, "Close");

    {
        let pop = Rc::clone(&populate);
        let hist = Rc::clone(&history);
        let wi = word_in.clone();
        btn_lookup.set_callback(move |_| {
            let next = wi.value().trim().to_string();
            if !next.is_empty() {
                hist.borrow_mut().push(next.clone());
                pop(&next);
            }
        });
    }
    {
        let pop = Rc::clone(&populate);
        let hist = Rc::clone(&history);
        let mut wi = word_in.clone();
        btn_back.set_callback(move |_| {
            let prev = {
                let mut h = hist.borrow_mut();
                if h.len() >= 2 {
                    h.pop();
                    h.last().cloned()
                } else {
                    None
                }
            };
            if let Some(w) = prev {
                wi.set_value(&w);
                pop(&w);
            }
        });
    }
    {
        let lb = list.clone();
        let mut ri = rep_in.clone();
        list.set_callback(move |_| {
            let idx = lb.value();
            if idx > 0 {
                if let Some(txt) = lb.text(idx) {
                    if !txt.starts_with("---") && !txt.starts_with('(') {
                        let clean = txt.trim_start_matches("[ant] ").to_string();
                        ri.set_value(&clean);
                    }
                }
            }
        });
    }
    {
        let pop = Rc::clone(&populate);
        let hist = Rc::clone(&history);
        let mut wi = word_in.clone();
        let ri = rep_in.clone();
        btn_drill.set_callback(move |_| {
            let target = ri.value().trim().to_string();
            if !target.is_empty() {
                hist.borrow_mut().push(target.clone());
                wi.set_value(&target);
                pop(&target);
            }
        });
    }
    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        let ri = rep_in.clone();
        btn_replace.set_callback(move |_| {
            let val = ri.value().trim().to_string();
            if !val.is_empty() {
                *res.borrow_mut() = Some(val);
            }
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        btn_close.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// Action returned from the Merge dialog.
#[derive(Debug, Clone)]
pub enum MailMergeDialogResult {
    /// Insert a merge command with the parameters typed for it.
    InsertCommand { command: u8, params: String },
    Display(wp_core::merge_codes::MergeDisplay),
    RunMerge {
        data_path: PathBuf,
        remove_blank_lines: bool,
    },
}

/// Merge dialog: insert merge codes, choose how they show, or run a merge into a new document.
pub fn show_mail_merge_dialog(display: wp_core::merge_codes::MergeDisplay) -> Option<MailMergeDialogResult> {
    use wp_core::merge_codes::{cmd, merge_command_by_name, merge_command_names};
    type Answer = Rc<RefCell<Option<MailMergeDialogResult>>>;
    let result: Answer = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(470, 330).with_label("Merge");
    win.make_modal(true);

    let names = merge_command_names();
    let mut command_ch = Choice::new(110, 18, 200, 24, "Merge Code:");
    for name in &names {
        command_ch.add_choice(name);
    }
    command_ch.set_value(names.iter().position(|n| *n == "FIELD").unwrap_or(0) as i32);
    let params_in = Input::new(110, 50, 200, 24, "Parameters:");
    let mut btn_insert = Button::new(322, 34, 130, 24, "Insert Code");

    let mut btn_endf = Button::new(16, 88, 140, 24, "End Field");
    let mut btn_endr = Button::new(164, 88, 140, 24, "End Record");
    let mut btn_names = Button::new(312, 88, 140, 24, "Field Names...");

    let mut display_ch = Choice::new(110, 126, 200, 24, "Display:");
    display_ch.add_choice("Show Codes|Show Codes as Markers|Hide Codes");
    display_ch.set_value(match display {
        wp_core::merge_codes::MergeDisplay::Show => 0,
        wp_core::merge_codes::MergeDisplay::Marker => 1,
        wp_core::merge_codes::MergeDisplay::Hide => 2,
    });

    let data_in = Input::new(110, 180, 240, 24, "Data File:");
    let mut btn_browse = Button::new(360, 180, 92, 24, "Browse...");
    let chk_blank = CheckButton::new(110, 212, 320, 22, "Remove blank lines for empty fields");
    chk_blank.set_checked(true);

    let mut btn_run = ReturnButton::new(252, 280, 100, 28, "Merge");
    let mut btn_cancel = Button::new(360, 280, 92, 28, "Cancel");

    let finish = |win: &Window| {
        let (res, mut win) = (Rc::clone(&result), win.clone());
        move |answer: MailMergeDialogResult| {
            *res.borrow_mut() = Some(answer);
            win.hide();
        }
    };
    {
        let mut di = data_in.clone();
        btn_browse.set_callback(move |_| {
            let mut fd = FileDialog::new(FileDialogType::BrowseFile);
            fd.set_title("Select Merge Data File");
            fd.set_filter("Merge Data\t*.{wpd,dat,csv,tsv,txt}\nAll Files\t*");
            fd.show();
            let p = fd.filename();
            if !p.as_os_str().is_empty() {
                di.set_value(&p.display().to_string());
            }
        });
    }
    {
        let mut done = finish(&win);
        let (choice, params) = (command_ch.clone(), params_in.clone());
        btn_insert.set_callback(move |_| {
            if let Some(command) = choice.choice().and_then(|n| merge_command_by_name(&n)) {
                let params = params.value();
                done(MailMergeDialogResult::InsertCommand { command, params });
            }
        });
    }
    for (btn, command) in [(&mut btn_endf, cmd::ENDFIELD), (&mut btn_endr, cmd::ENDRECORD)] {
        let mut done = finish(&win);
        btn.set_callback(move |_| {
            done(MailMergeDialogResult::InsertCommand { command, params: String::new() });
        });
    }
    {
        let mut done = finish(&win);
        btn_names.set_callback(move |_| {
            let names = fltk::dialog::input_default("Field names, separated by semicolons:", "");
            if let Some(params) = names.filter(|n| !n.trim().is_empty()) {
                done(MailMergeDialogResult::InsertCommand { command: cmd::FIELDNAMES, params });
            }
        });
    }
    {
        let mut done = finish(&win);
        display_ch.set_callback(move |choice| {
            done(MailMergeDialogResult::Display(match choice.value() {
                1 => wp_core::merge_codes::MergeDisplay::Marker,
                2 => wp_core::merge_codes::MergeDisplay::Hide,
                _ => wp_core::merge_codes::MergeDisplay::Show,
            }));
        });
    }
    {
        let mut done = finish(&win);
        btn_run.set_callback(move |_| {
            let p = data_in.value().trim().to_string();
            if p.is_empty() {
                show_error_dialog("Please choose a merge data file.");
                return;
            }
            done(MailMergeDialogResult::RunMerge {
                data_path: PathBuf::from(p),
                remove_blank_lines: chk_blank.is_checked(),
            });
        });
    }
    {
        let mut w = win.clone();
        btn_cancel.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// What a merge asks the person: `KEYBOARD` and `GETSTRING`. Files come from `folder`.
pub struct DialogMergeHost(pub wp_core::merge_engine::FolderMergeHost);

impl wp_core::merge_engine::MergeHost for DialogMergeHost {
    fn read_document(&mut self, name: &str) -> Option<wp_core::Document> {
        self.0.read_document(name)
    }

    fn keyboard(&mut self, prompt: &str) -> Option<String> {
        self.get_string(prompt, "")
    }

    fn get_string(&mut self, prompt: &str, _title: &str) -> Option<String> {
        let prompt = if prompt.trim().is_empty() { "Enter text for the merge:" } else { prompt };
        fltk::dialog::input_default(&prompt.replace('@', "@@"), "")
    }
}

/// Result returned from the Envelope modal dialog.
#[derive(Debug, Clone)]
pub struct EnvelopeDialogResult {
    pub spec: wp_core::EnvelopeSpec,
    pub append_to_active: bool,
}

/// Classic Motif Envelope dialog pre-filled with auto-detected mailing address.
pub fn show_envelope_dialog(detected_mailing: Option<&str>) -> Option<EnvelopeDialogResult> {
    let result: Rc<RefCell<Option<EnvelopeDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(430, 320).with_label("Envelope");
    win.make_modal(true);

    let mut size_ch = Choice::new(120, 16, 286, 24, "Envelope Size:");
    size_ch.add_choice("#10 Commercial (9.5 x 4.125 in)|#9 Commercial|Monarch|ISO DL");
    size_ch.set_value(0);

    let mut ret_in = MultilineInput::new(120, 50, 286, 68, "Return Address:");
    ret_in.set_value("");
    let mut mail_in = MultilineInput::new(120, 128, 286, 82, "Mailing Address:");
    if let Some(addr) = detected_mailing {
        mail_in.set_value(addr);
    }
    let chk_postnet = CheckButton::new(120, 218, 240, 22, "Include POSTNET barcode");
    chk_postnet.set_checked(true);
    let chk_append = CheckButton::new(120, 242, 240, 22, "Append to current document");

    let mut ok = ReturnButton::new(236, 276, 80, 28, "Create");
    let mut cancel = Button::new(326, 276, 80, 28, "Cancel");

    {
        let res = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let size = match size_ch.value() {
                1 => wp_core::EnvelopeSize::Com9,
                2 => wp_core::EnvelopeSize::Monarch,
                3 => wp_core::EnvelopeSize::Dl,
                _ => wp_core::EnvelopeSize::Com10,
            };
            *res.borrow_mut() = Some(EnvelopeDialogResult {
                spec: wp_core::EnvelopeSpec {
                    size,
                    return_address: ret_in.value(),
                    mailing_address: mail_in.value(),
                    include_postnet: chk_postnet.is_checked(),
                    postnet_zip: None,
                },
                append_to_active: chk_append.is_checked(),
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

/// Result returned from the Labels modal dialog.
#[derive(Debug, Clone)]
pub struct LabelsDialogResult {
    /// Make a new document with `entries`, or else use `form` from the current page on.
    pub new_document: bool,
    /// `None` ends the labels.
    pub form: Option<LabelForm>,
    pub entries: Vec<String>,
}

/// Labels dialog. Offers the built-in Avery forms or those of one of WP 8.1's label files.
pub fn show_labels_dialog() -> Option<LabelsDialogResult> {
    use wp_core::LabelPreset as P;
    let result: Rc<RefCell<Option<LabelsDialogResult>>> = Rc::new(RefCell::new(None));
    let built_in = [
        P::Avery5160, P::Avery5161, P::Avery5162, P::Avery5163, P::Avery5164, P::Avery5167, P::Avery5371,
    ];
    let forms = Rc::new(RefCell::new(built_in.map(|p| p.spec().form()).to_vec()));
    let mut win = Window::default().with_size(430, 310).with_label("Labels");
    win.make_modal(true);

    let mut choice = Choice::new(115, 16, 198, 24, "Label:");
    for form in forms.borrow().iter() {
        choice.add_choice(&menu_text(&form.name));
    }
    choice.set_value(0);
    let mut file = Button::new(321, 16, 88, 24, "Label File...");

    let mut entries_in = MultilineInput::new(115, 52, 294, 196, "Labels (blank line\nseparates):");
    entries_in.set_value("Alice Smith\n123 Main St\nAnytown, CA 90210\n\nBob Jones\n456 Oak Ave\nPortland, OR 97201");

    let mut here = Button::new(16, 264, 120, 28, "Use in Document");
    let mut off = Button::new(144, 264, 80, 28, "Off");
    let mut ok = ReturnButton::new(236, 264, 80, 28, "Create");
    let mut cancel = Button::new(326, 264, 80, 28, "Cancel");

    file.set_callback({
        let (forms, mut choice) = (Rc::clone(&forms), choice.clone());
        move |_| {
            let mut dlg = FileDialog::new(FileDialogType::BrowseFile);
            dlg.set_title("Label File");
            dlg.set_filter("Label Files\t*.{lab,LAB}\nAll Files\t*");
            dlg.show();
            let path = dlg.filename();
            if path.as_os_str().is_empty() {
                return;
            }
            let read = std::fs::read(&path).ok().and_then(|b| wp_core::sheet::read_label_file(&b));
            let Some(found) = read.filter(|f| !f.is_empty()) else {
                return show_error_dialog("The file holds no labels.");
            };
            choice.clear();
            for form in &found {
                choice.add_choice(&menu_text(&form.name));
            }
            choice.set_value(0);
            choice.redraw();
            *forms.borrow_mut() = found;
        }
    });
    let chosen = {
        let choice = choice.clone();
        move || forms.borrow().get(usize::try_from(choice.value()).ok()?).cloned()
    };
    here.set_callback({
        let (res, mut w, chosen) = (Rc::clone(&result), win.clone(), chosen.clone());
        move |_| {
            let form = chosen();
            *res.borrow_mut() = Some(LabelsDialogResult { new_document: false, form, entries: Vec::new() });
            w.hide();
        }
    });
    off.set_callback({
        let (res, mut w) = (Rc::clone(&result), win.clone());
        move |_| {
            *res.borrow_mut() =
                Some(LabelsDialogResult { new_document: false, form: None, entries: Vec::new() });
            w.hide();
        }
    });
    ok.set_callback({
        let (res, mut w) = (Rc::clone(&result), win.clone());
        move |_| {
            let raw = entries_in.value().replace("\r\n", "\n");
            let entries: Vec<String> = raw
                .split("\n\n")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            *res.borrow_mut() = Some(LabelsDialogResult { new_document: true, form: chosen(), entries });
            w.hide();
        }
    });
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

/// Subdivide Page dialog. Returns columns and rows; 1 by 1 ends the subdivision.
pub fn show_subdivide_dialog(current: (u8, u8)) -> Option<(u8, u8)> {
    let result: Rc<RefCell<Option<(u8, u8)>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(320, 140).with_label("Subdivide Page");
    win.make_modal(true);
    let mut cols_in = IntInput::new(170, 18, 70, 24, "Number of columns:");
    cols_in.set_value(&current.0.max(1).to_string());
    let mut rows_in = IntInput::new(170, 50, 70, 24, "Number of rows:");
    rows_in.set_value(&current.1.max(1).to_string());
    let mut ok = ReturnButton::new(30, 96, 80, 28, "OK");
    let mut off = Button::new(120, 96, 80, 28, "Off");
    let mut cancel = Button::new(210, 96, 80, 28, "Cancel");
    {
        let (res, mut w) = (Rc::clone(&result), win.clone());
        ok.set_callback(move |_| {
            let count = |s: String| s.trim().parse::<u8>().ok().filter(|n| (1..=50).contains(n));
            match (count(cols_in.value()), count(rows_in.value())) {
                (Some(cols), Some(rows)) => {
                    *res.borrow_mut() = Some((cols, rows));
                    w.hide();
                }
                _ => show_error_dialog("Columns and rows must be from 1 to 50."),
            }
        });
    }
    {
        let (res, mut w) = (Rc::clone(&result), win.clone());
        off.set_callback(move |_| {
            *res.borrow_mut() = Some((1, 1));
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

/// Date/Time dialog result.
#[derive(Debug, Clone)]
pub struct DateDialogResult {
    pub format: Vec<u16>,
    pub automatic: bool,
}

/// Date/Time dialog: a format, and whether the date stays up to date.
pub fn show_date_dialog(current: &[u16]) -> Option<DateDialogResult> {
    use wp_core::dates::{date_format_from_text, date_format_to_text, DateTime};
    const FORMATS: [&str; 10] = [
        "[Month] [Day(#)], [Year(4#)]",
        "[Weekday], [Month] [Day(#)], [Year(4#)]",
        "[Day(#)] [Month], [Year(4#)]",
        "[Month(#)]/[Day(#)]/[Year(2#)]",
        "[Month(#)]/[Day(#)]/[Year(4#)]",
        "[Mth] [Day(#)], [Year(4#)]",
        "[Month] [Year(4#)]",
        "[Hour(12)]:[Minute(0#)] [AM]",
        "[Hour(24)]:[Minute(0#)]",
        "[Month] [Day(#)], [Year(4#)] [Hour(12)]:[Minute(0#)] [AM]",
    ];
    let now = DateTime::now();
    let result: Rc<RefCell<Option<DateDialogResult>>> = Rc::new(RefCell::new(None));
    let mut win = Window::default().with_size(440, 330).with_label("Date/Time");
    win.make_modal(true);
    let mut list = HoldBrowser::new(16, 16, 408, 170, "");
    for format in FORMATS {
        list.add(&now.format(&date_format_from_text(format)));
    }
    let mut custom = Input::new(90, 200, 334, 24, "Format:");
    custom.set_value(&date_format_to_text(current));
    let auto = CheckButton::new(90, 236, 300, 22, "Automatic update");
    let mut ok = ReturnButton::new(252, 284, 80, 28, "Insert");
    let mut cancel = Button::new(344, 284, 80, 28, "Cancel");
    {
        let mut custom = custom.clone();
        list.set_callback(move |b| {
            let row = usize::try_from(b.value() - 1).ok();
            if let Some(format) = row.and_then(|i| FORMATS.get(i)) {
                custom.set_value(format);
            }
        });
    }
    {
        let (res, mut w) = (Rc::clone(&result), win.clone());
        ok.set_callback(move |_| {
            let format = date_format_from_text(&custom.value());
            if format.is_empty() {
                show_error_dialog("Please choose a date format.");
                return;
            }
            *res.borrow_mut() = Some(DateDialogResult { format, automatic: auto.is_checked() });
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
    win.show();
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
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}
