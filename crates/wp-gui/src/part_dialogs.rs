//! The dialogs WP 8.1 shows before a header, footer, watermark or note is edited, rebuilt from
//! captures of the live program (docs/re/33-editing-parts.md).

use fltk::app;
use fltk::button::{Button, RadioRoundButton, ReturnButton};
use fltk::enums::{Align, FrameType};
use fltk::frame::Frame;
use fltk::group::Group;
use fltk::input::IntInput;
use fltk::menu::Choice;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::Cell;
use std::rc::Rc;
use wp_core::{HeaderFooterOccurrence, NoteKind};

/// The button that closed a Headers/Footers or Watermark dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartChoice {
    Create,
    Edit,
    Discontinue,
}

/// What a Headers/Footers or Watermark dialog answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartAnswer {
    /// Index of the chosen name.
    pub which: usize,
    pub choice: PartChoice,
    /// The pages a new one appears on. WP sets this from the property bar of its editing
    /// window; wordexact asks here.
    pub occurrence: HeaderFooterOccurrence,
    /// Shading of a new watermark in percent (WP: the Shading button of its editing window).
    pub shading_pct: u8,
}

/// WP's Help button: opens the page about the dialog it is in.
pub fn help_button(x: i32, y: i32, w: i32, h: i32) -> Button {
    let mut b = Button::new(x, y, w, h, "Help");
    b.set_callback(|b| {
        let title = b.window().map(|w| w.label()).unwrap_or_default();
        crate::help::show(&crate::help::topic_for_dialog(&title));
    });
    b
}

/// WP's Headers/Footers dialog (`names` = Header A, Header B, Footer A, Footer B) and its
/// Watermark dialog (Watermark A, Watermark B): a Select group of radio buttons with Create,
/// Edit and Discontinue beside it, Cancel and Help below.
pub fn show_select_part_dialog(title: &str, names: &[&str], with_shading: bool) -> Option<PartAnswer> {
    let rows = names.len() as i32;
    let group_h = 22 + 26 * rows;
    let extra = if with_shading { 60 } else { 32 };
    let mut win = Window::default().with_size(250, group_h + extra + 66).with_label(title);
    win.make_modal(true);

    let mut group = Group::new(8, 18, 128, group_h, "Select");
    group.set_frame(FrameType::EngravedFrame);
    group.set_align(Align::TopLeft);
    let mut radios = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let mut r = RadioRoundButton::new(14, 28 + 26 * i as i32, 116, 22, None).with_label(name);
        r.set_value(i == 0);
        radios.push(r);
    }
    group.end();

    let mut create = ReturnButton::new(146, 18, 96, 24, "Create");
    let mut edit = Button::new(146, 46, 96, 24, "Edit");
    let mut discontinue = Button::new(146, 74, 96, 24, "Discontinue");

    let y = 18 + group_h + 8;
    let mut occ = Choice::new(70, y, 172, 24, "Pages:");
    occ.add_choice("Every Page|Odd Pages|Even Pages");
    occ.set_value(0);
    occ.set_tooltip("Where a new one appears (in WP: the Pages button of the editing window)");
    let mut shade = IntInput::new(70, y + 28, 60, 24, "Shading:");
    shade.set_value("25");
    shade.set_tooltip("Percent of black of a new watermark (in WP: the Shading button of the editing window)");
    if !with_shading {
        shade.hide();
    }

    let by = group_h + extra + 30;
    let mut sep = Frame::new(0, by - 10, 250, 2, "");
    sep.set_frame(FrameType::EngravedFrame);
    let mut cancel = Button::new(8, by, 70, 26, "Cancel");
    let _help = help_button(172, by, 70, 26);

    let choice: Rc<Cell<Option<PartChoice>>> = Rc::new(Cell::new(None));
    on_click(&mut create, &win, &choice, PartChoice::Create);
    on_click(&mut edit, &win, &choice, PartChoice::Edit);
    on_click(&mut discontinue, &win, &choice, PartChoice::Discontinue);
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }

    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let which = radios.iter().position(|r| r.value()).unwrap_or(0);
    let occurrence = match occ.value() {
        1 => HeaderFooterOccurrence::Odd,
        2 => HeaderFooterOccurrence::Even,
        _ => HeaderFooterOccurrence::Every,
    };
    let shading_pct = shade.value().trim().parse::<u8>().unwrap_or(25).clamp(1, 100);
    choice.get().map(|choice| PartAnswer { which, choice, occurrence, shading_pct })
}

fn on_click<W: WidgetExt>(button: &mut W, win: &Window, choice: &Rc<Cell<Option<PartChoice>>>, what: PartChoice) {
    let choice = Rc::clone(choice);
    let mut w = win.clone();
    button.set_callback(move |_| {
        choice.set(Some(what));
        w.hide();
    });
}

fn note_name(kind: NoteKind) -> &'static str {
    match kind {
        NoteKind::Footnote => "Footnote",
        NoteKind::Endnote => "Endnote",
    }
}

/// WP's Edit Footnote / Edit Endnote dialog: the number of the note to edit.
pub fn show_edit_note_dialog(kind: NoteKind, suggested: u16) -> Option<u16> {
    let name = note_name(kind);
    let mut win = Window::default().with_size(193, 86).with_label(&format!("Edit {name}"));
    win.make_modal(true);
    let mut number = IntInput::new(100, 8, 84, 22, None).with_label(&format!("{name} Number:"));
    number.set_value(&suggested.to_string());
    let mut sep = Frame::new(0, 40, 193, 2, "");
    sep.set_frame(FrameType::EngravedFrame);
    let ok = ReturnButton::new(8, 52, 52, 26, "OK");
    let cancel = Button::new(74, 52, 52, 26, "Cancel");
    let _help = help_button(136, 52, 48, 26);
    let _ = number.take_focus();
    let _ = number.set_position(0);
    let _ = number.set_mark(number.value().len() as i32);
    crate::dialogs::run_modal(win, ok, cancel).then(|| number.value().trim().parse::<u16>().ok()).flatten()
}

/// WP's Footnote Number / Endnote Number dialog. Only New Number is offered: the codes WP
/// writes for Increase and Decrease have not been read from the live program.
pub fn show_note_number_dialog(kind: NoteKind) -> Option<u16> {
    let name = note_name(kind);
    let mut win = Window::default().with_size(193, 166).with_label(&format!("{name} Number"));
    win.make_modal(true);
    let mut group = Group::new(8, 18, 177, 72, "Existing Number");
    group.set_frame(FrameType::EngravedFrame);
    group.set_align(Align::TopLeft);
    let mut inc = RadioRoundButton::new(14, 26, 120, 22, "Increase");
    let mut dec = RadioRoundButton::new(14, 52, 120, 22, "Decrease");
    for b in [&mut inc, &mut dec] {
        b.set_tooltip("Not available: wordexact does not know the code WP writes for this yet");
        b.deactivate();
    }
    group.end();
    let number = IntInput::new(88, 96, 96, 22, "New Number:");
    let mut sep = Frame::new(0, 124, 193, 2, "");
    sep.set_frame(FrameType::EngravedFrame);
    let ok = ReturnButton::new(8, 132, 52, 26, "OK");
    let cancel = Button::new(74, 132, 52, 26, "Cancel");
    let _help = help_button(136, 132, 48, 26);
    let mut n = number.clone();
    let _ = n.take_focus();
    crate::dialogs::run_modal(win, ok, cancel)
        .then(|| number.value().trim().parse::<u16>().ok().filter(|v| *v > 0))
        .flatten()
}
