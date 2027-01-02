//! Dialogs of the Format menu rebuilt from captures of live WP 8.1
//! (docs/re/32-format-menu-codes.md).

use crate::part_dialogs::help_button;
use fltk::app;
use fltk::button::{Button, CheckButton, RadioRoundButton, ReturnButton};
use fltk::enums::{Align, FrameType};
use fltk::frame::Frame;
use fltk::group::Group;
use fltk::input::Input;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::Cell;
use std::rc::Rc;

/// WP's Make It Fit dialog: Pages (current number, desired number of filled pages) and Items to
/// Adjust (the four margins, Font Size, Line Spacing; the last two are on when it opens).
pub fn show_make_it_fit_dialog(current_pages: usize) -> Option<(usize, wp_core::fit::FitItems)> {
    let mut win = Window::default().with_size(232, 226).with_label("Make It Fit");
    win.make_modal(true);
    let mut pages = Group::new(8, 18, 216, 62, "Pages");
    pages.set_frame(FrameType::EngravedFrame);
    pages.set_align(Align::TopLeft);
    let mut current = Frame::new(14, 24, 200, 20, None).with_label(&format!("Current Number of Pages:  {current_pages}"));
    current.set_align(Align::Left | Align::Inside);
    let mut desired = fltk::misc::Spinner::new(176, 50, 44, 22, "Desired Number of Filled Pages:");
    desired.set_range(1.0, 999.0);
    desired.set_step(1.0);
    desired.set_value(current_pages as f64);
    pages.end();
    let mut items = Group::new(8, 98, 216, 84, "Items to Adjust");
    items.set_frame(FrameType::EngravedFrame);
    items.set_align(Align::TopLeft);
    let left = CheckButton::new(14, 104, 100, 22, "Left Margin");
    let right = CheckButton::new(114, 104, 106, 22, "Right Margin");
    let top = CheckButton::new(14, 128, 100, 22, "Top Margin");
    let bottom = CheckButton::new(114, 128, 106, 22, "Bottom Margin");
    let mut font = CheckButton::new(14, 152, 100, 22, "Font Size");
    let mut spacing = CheckButton::new(114, 152, 106, 22, "Line Spacing");
    font.set_value(true);
    spacing.set_value(true);
    items.end();
    let mut sep = Frame::new(0, 188, 232, 2, "");
    sep.set_frame(FrameType::EngravedFrame);
    let ok = ReturnButton::new(8, 194, 52, 26, "OK");
    let cancel = Button::new(98, 194, 52, 26, "Cancel");
    let _help = help_button(176, 194, 48, 26);
    crate::dialogs::run_modal(win, ok, cancel).then(|| {
        let items = wp_core::fit::FitItems {
            left_margin: left.value(),
            right_margin: right.value(),
            top_margin: top.value(),
            bottom_margin: bottom.value(),
            font_size: font.value(),
            line_spacing: spacing.value(),
        };
        ((desired.value().round() as usize).max(1), items)
    })
}

/// A button of WP's Undelete bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndeleteButton {
    Restore,
    Next,
    Previous,
    Cancel,
}

/// WP's Undelete bar: Restore, Next, Previous, Cancel and Help in one row. `pressed` is called
/// for Next and Previous while the bar stays open; the button that closes it is returned.
pub fn show_undelete_bar(mut pressed: impl FnMut(UndeleteButton)) -> UndeleteButton {
    let mut win = Window::default().with_size(375, 51).with_label("Undelete");
    win.make_modal(true);
    let mut restore = ReturnButton::new(8, 14, 62, 24, "Restore");
    let mut next = Button::new(86, 14, 52, 24, "Next");
    let mut previous = Button::new(160, 14, 56, 24, "Previous");
    let mut cancel = Button::new(232, 14, 52, 24, "Cancel");
    let _help = help_button(310, 14, 52, 24);
    let last: Rc<Cell<Option<UndeleteButton>>> = Rc::new(Cell::new(None));
    for (mut b, what) in [
        (restore.as_base_widget(), UndeleteButton::Restore),
        (next.as_base_widget(), UndeleteButton::Next),
        (previous.as_base_widget(), UndeleteButton::Previous),
        (cancel.as_base_widget(), UndeleteButton::Cancel),
    ] {
        let last = Rc::clone(&last);
        b.set_callback(move |_| last.set(Some(what)));
    }
    let _ = (&mut restore, &mut next, &mut previous, &mut cancel);
    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
        match last.take() {
            Some(b @ (UndeleteButton::Restore | UndeleteButton::Cancel)) => {
                win.hide();
                return b;
            }
            Some(b) => pressed(b),
            None => {}
        }
    }
    UndeleteButton::Cancel
}

/// A code of WP's Other Codes dialog (Ctrl+F6, Format > Line > Other Codes...).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtherCode {
    /// A hard tab: 0 left, 1 centre, 2 right, 3 decimal; with dot leaders if `true`.
    HardTab(u8, bool),
    Hyphen,
    HyphenCharacter,
    SoftHyphen,
    HyphenationSoftReturn,
    CancelHyphenation,
    HardSpace,
    /// Where centred or aligned text ends.
    EndAlignment,
    /// The character of the dialog's field.
    ThousandsSeparator(char),
}

/// The codes in the order of the dialog's radio buttons, columns first, with WP's labels.
pub const OTHER_CODES: [(&str, OtherCode); 16] = [
    ("Left [Hd Left Tab]", OtherCode::HardTab(0, false)),
    ("Center [Hd Center Tab]", OtherCode::HardTab(1, false)),
    ("Right [Hd Right Tab]", OtherCode::HardTab(2, false)),
    ("Decimal [Hd Dec Tab]", OtherCode::HardTab(3, false)),
    ("Left [...Hd Left Tab]", OtherCode::HardTab(0, true)),
    ("Center [...Hd Center Tab]", OtherCode::HardTab(1, true)),
    ("Right [...Hd Right Tab]", OtherCode::HardTab(2, true)),
    ("Decimal [...Hd Dec Tab]", OtherCode::HardTab(3, true)),
    ("Hyphen [- Hyphen]", OtherCode::Hyphen),
    ("Hyphen Character -", OtherCode::HyphenCharacter),
    ("Soft Hyphen [- Soft Hyphen]", OtherCode::SoftHyphen),
    ("Hyphenation Soft Return [HyphSRt]", OtherCode::HyphenationSoftReturn),
    ("Cancel Hyphenation of Word [Cancel Hyph]", OtherCode::CancelHyphenation),
    ("Hard Space [HSpace]", OtherCode::HardSpace),
    ("End Centering/Alignment [End Cntr/Align]", OtherCode::EndAlignment),
    ("Thousands Separator:", OtherCode::ThousandsSeparator(',')),
];

/// WP's Other Codes dialog: four framed lists of radio buttons (one choice among all of them),
/// Insert, Cancel and Help.
pub fn show_other_codes_dialog() -> Option<OtherCode> {
    let mut win = Window::default().with_size(480, 332).with_label("Other Codes");
    win.make_modal(true);
    for (x, y, w, h, title) in [
        (8, 20, 232, 104, "Hard Tab Codes:"),
        (248, 20, 224, 104, "Hard Tab Codes with Dot Leaders:"),
        (8, 146, 232, 132, "Hyphenation Codes:"),
        (248, 146, 224, 76, "Other Codes:"),
    ] {
        let mut frame = Frame::new(x, y, w, h, title);
        frame.set_frame(FrameType::EngravedFrame);
        frame.set_align(Align::TopLeft);
        frame.set_label_font(fltk::enums::Font::HelveticaBold);
    }
    let mut radios = Vec::new();
    for (i, (label, _)) in OTHER_CODES.iter().enumerate() {
        let (x, y) = match i {
            0..=3 => (14, 23 + 26 * i as i32),
            4..=7 => (254, 23 + 26 * (i as i32 - 4)),
            8..=12 => (14, 148 + 26 * (i as i32 - 8)),
            _ => (254, 148 + 24 * (i as i32 - 13)),
        };
        // The field for the separator stands behind its label.
        let w = if i == 15 { 128 } else { 216 };
        let mut r = RadioRoundButton::new(x, y, w, 22, None).with_label(label);
        r.set_value(i == 0);
        radios.push(r);
    }
    let mut separator = Input::new(384, 197, 22, 20, None);
    separator.set_value(",");
    separator.set_maximum_size(1);
    let insert = ReturnButton::new(8, 294, 58, 28, "Insert");
    let cancel = Button::new(214, 296, 52, 26, "Cancel");
    let _help = help_button(424, 296, 48, 26);
    crate::dialogs::run_modal(win, insert, cancel)
        .then(|| radios.iter().position(|r| r.value()).map(|i| OTHER_CODES[i].1))
        .flatten()
        .and_then(|code| match code {
            OtherCode::ThousandsSeparator(_) => separator.value().chars().next().map(OtherCode::ThousandsSeparator),
            code => Some(code),
        })
}
