//! The smaller dialogs of WP's Format menu, laid out like captures of live WP 8.1
//! (docs/re/37-format-commands.md). `Form` holds what they have in common.

use crate::dialogs::{inches_to_wpu, run_modal, wpu_to_inches};
use crate::part_dialogs::help_button;
use crate::wp_dialogs;
use fltk::button::{Button, CheckButton, RadioRoundButton, ReturnButton};
use fltk::app;
use fltk::enums::{Align, Color, Event, Font, FrameType, Key};
use fltk::frame::Frame;
use fltk::group::Group;
use fltk::input::{Input, IntInput};
use fltk::browser::HoldBrowser;
use fltk::menu::Choice;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wp_core::line_number::{LineNumberFont, LineNumbering};
use wp_core::print::DuplexMode;
use wp_core::two_sided::TwoSided;
use wp_core::typesetting::PrinterCommand;
use wp_core::{AdvanceKind, PageNumberMethod, RedlineMethod};

/// Letters of the size WP's dialogs have.
const PX: i32 = 12;

/// A modal dialog being built, and the parts WP's dialogs are made of.
pub(crate) struct Form {
    win: Window,
    width: i32,
    /// Where Cancel stands, if not in the middle.
    cancel_x: Option<i32>,
    /// The OK button once it is there, for the Return key.
    ok: Rc<RefCell<Option<ReturnButton>>>,
}

/// A name as one line of a menu: FLTK makes a submenu of `/`, an underline of `&`, and two lines
/// of a text with `|`, after which the lines would no longer be those of the list.
pub(crate) fn menu_text(name: &str) -> String {
    name.replace('\\', "\\\\").replace('/', "\\/").replace('&', "&&").replace('|', "\u{A6}")
}

impl Form {
    pub(crate) fn new(title: &str, width: i32, height: i32) -> Self {
        let mut win = Window::default().with_size(width, height).with_label(title);
        win.make_modal(true);
        Self { win, width, cancel_x: None, ok: Rc::default() }
    }

    /// An engraved frame with its title on the top line.
    pub(crate) fn frame(&self, x: i32, y: i32, w: i32, h: i32, title: &str) {
        let mut f = Frame::new(x, y, w, h, None).with_label(title);
        f.set_frame(FrameType::EngravedFrame);
        f.set_align(Align::TopLeft);
        f.set_label_font(Font::HelveticaBold);
        f.set_label_size(PX);
    }

    pub(crate) fn check(&self, x: i32, y: i32, label: &str, on: bool) -> CheckButton {
        let mut b = CheckButton::new(x, y, 9 * label.len() as i32 / 2 + 60, 22, None).with_label(label);
        b.set_value(on);
        b.set_label_size(PX);
        b
    }

    /// A group that leaves the Return key to the OK button; FLTK's takes it for Down.
    pub(crate) fn group(&self, x: i32, y: i32, w: i32, h: i32) -> Group {
        let mut group = Group::new(x, y, w, h, None);
        let ok = self.ok.clone();
        group.handle(move |_, event| {
            let enter = matches!(app::event_key(), Key::Enter | Key::KPEnter);
            let button = ok.borrow().clone().filter(|_| event == Event::Shortcut && enter);
            button.map(|mut ok| ok.do_callback()).is_some()
        });
        group
    }

    /// Buttons of which one is chosen. They get a group of their own.
    pub(crate) fn radios(&self, rows: &[(i32, i32, &str)], chosen: usize) -> Radios {
        let x0 = rows.iter().map(|r| r.0).min().unwrap_or(0);
        let y0 = rows.iter().map(|r| r.1).min().unwrap_or(0);
        let width = |label: &str| 9 * label.len() as i32 / 2 + 44;
        let x1 = rows.iter().map(|r| r.0 + width(r.2)).max().unwrap_or(1);
        let y1 = rows.iter().map(|r| r.1 + 22).max().unwrap_or(1);
        let group = self.group(x0, y0, x1 - x0, y1 - y0);
        let buttons = rows
            .iter()
            .enumerate()
            .map(|(i, &(x, y, label))| {
                let mut b = RadioRoundButton::new(x, y, width(label), 22, None).with_label(label);
                b.set_value(i == chosen);
                b.set_label_size(PX);
                b
            })
            .collect();
        group.end();
        // A group of FLTK takes the Return key for Down.
        self.return_ends(&group);
        Radios(buttons)
    }

    /// Presses OK, for a control that takes the Return key itself. `false` while there is no OK.
    pub(crate) fn press_ok(&self) -> impl Fn() -> bool + 'static {
        let ok = self.ok.clone();
        move || {
            let button = ok.borrow().clone();
            button.map(|mut ok| ok.do_callback()).is_some()
        }
    }

    /// Return in a control of `group` presses OK, as it does elsewhere in the dialog. A group in a
    /// window would take the key to go to its next control.
    pub(crate) fn return_ends(&self, group: &Group) {
        let ok = self.ok.clone();
        group.clone().handle(move |_, event| {
            let enter = matches!(app::event_key(), Key::Enter | Key::KPEnter);
            let asked = matches!(event, Event::Shortcut | Event::KeyDown) && enter;
            let button = ok.borrow().clone().filter(|_| asked);
            button.map(|mut ok| ok.do_callback()).is_some()
        });
    }

    /// A field for a whole number, its label to the left.
    pub(crate) fn number(&self, x: i32, y: i32, w: i32, label: &str, value: i64) -> IntInput {
        let mut f = IntInput::new(x, y, w, 22, None).with_label(label);
        f.set_label_size(PX);
        f.set_text_size(PX);
        f.set_value(&value.to_string());
        f
    }

    /// A field for a length, shown in inches.
    pub(crate) fn length(&self, x: i32, y: i32, w: i32, label: &str, wpu: i32) -> Input {
        let mut f = Input::new(x, y, w, 22, None).with_label(label);
        f.set_label_size(PX);
        f.set_text_size(PX);
        f.set_value(&wpu_to_inches(wpu));
        f
    }

    /// Two small arrows behind a field, which change it and run its callback.
    fn arrows<F: InputExt + Clone + 'static>(&self, field: &F, step: impl Fn(&str, i32) -> Option<String> + Clone + 'static) {
        let (x, y, h) = (field.x() + field.w(), field.y(), field.h());
        for (up, at) in [(1, y), (-1, y + h / 2)] {
            let mut b = Button::new(x, at, 13, h / 2, if up > 0 { "@-58>" } else { "@-52>" });
            b.set_label_size(8);
            b.clear_visible_focus();
            let (mut field, step) = (field.clone(), step.clone());
            b.set_callback(move |_| {
                if let Some(new) = step(&field.value(), up).filter(|_| field.active_r()) {
                    field.set_value(&new);
                    field.do_callback();
                }
            });
        }
    }

    /// [`Self::number`] with WP's arrows behind it.
    pub(crate) fn spin(&self, x: i32, y: i32, w: i32, label: &str, value: i64, range: (i64, i64)) -> IntInput {
        let f = self.number(x, y, w - 13, label, value);
        self.arrows(&f, move |now, up| {
            let n: i64 = now.trim().parse().unwrap_or(range.0);
            Some((n + i64::from(up)).clamp(range.0, range.1).to_string())
        });
        f
    }

    /// [`Self::length`] with WP's arrows behind it: a tenth of an inch each time.
    pub(crate) fn spin_length(&self, x: i32, y: i32, w: i32, label: &str, wpu: i32, range: (i32, i32)) -> Input {
        let f = self.length(x, y, w - 13, label, wpu);
        self.arrows(&f, move |now, up| inches_to_wpu(now).map(|n| wpu_to_inches((n + 120 * up).clamp(range.0, range.1))));
        f
    }

    /// WP's arrows behind a field with a decimal number.
    pub(crate) fn step(&self, field: &Input, by: f64, range: (f64, f64)) {
        self.arrows(field, move |now, up| {
            let n: f64 = now.trim().trim_end_matches('%').parse().ok()?;
            let text = format!("{:.2}", (n + by * f64::from(up)).clamp(range.0, range.1));
            Some(text.trim_end_matches('0').trim_end_matches('.').to_string())
        });
    }

    /// A plain button; its callback is set by the caller.
    pub(crate) fn button(&self, x: i32, y: i32, w: i32, label: &str) -> Button {
        let mut b = Button::new(x, y, w, 22, None).with_label(label);
        b.set_label_size(PX);
        b
    }

    /// The button with a folder that WP has behind a field for a file name.
    pub(crate) fn file_button(&self, x: i32, y: i32) -> Button {
        let mut b = Button::new(x, y, 26, 22, None);
        crate::icons::apply_icon(&mut b, crate::icons::IconId::Open);
        b.set_tooltip("Browse");
        b
    }

    /// A small picture drawn by `draw`, which gets the place and size of it.
    pub(crate) fn preview(&self, x: i32, y: i32, w: i32, h: i32, mut draw: impl FnMut(i32, i32, i32, i32) + 'static) -> Frame {
        let mut f = Frame::new(x, y, w, h, None);
        f.set_tooltip("Preview");
        f.draw(move |f| draw(f.x(), f.y(), f.w(), f.h()));
        f
    }

    pub(crate) fn text(&self, x: i32, y: i32, w: i32, label: &str, value: &str) -> Input {
        let mut f = Input::new(x, y, w, 22, None).with_label(label);
        f.set_label_size(PX);
        f.set_text_size(PX);
        f.set_value(value);
        f
    }

    pub(crate) fn choice<S: AsRef<str>>(&self, x: i32, y: i32, w: i32, label: &str, items: &[S], chosen: usize) -> Choice {
        let mut c = Choice::new(x, y, w, 22, None).with_label(label);
        for item in items {
            c.add_choice(&menu_text(item.as_ref()));
        }
        c.set_value(chosen as i32);
        c.set_label_size(PX);
        c.set_text_size(PX);
        c
    }

    pub(crate) fn note(&self, x: i32, y: i32, w: i32, h: i32, text: &str) {
        let mut f = Frame::new(x, y, w, h, None).with_label(text);
        f.set_align(Align::Left | Align::Inside | Align::Wrap);
        f.set_label_size(PX);
    }

    /// A centred line of text.
    pub(crate) fn caption(&self, x: i32, y: i32, w: i32, text: &str) {
        let mut f = Frame::new(x, y, w, 18, None).with_label(text);
        f.set_align(Align::Center | Align::Inside);
        f.set_label_size(PX);
    }

    /// A small button that shows a colour, its label to the left.
    pub(crate) fn color_button(&self, x: i32, y: i32, label: &str) -> Button {
        let mut b = Button::new(x, y, 18, 18, None);
        b.set_frame(FrameType::DownBox);
        b.set_label_size(PX);
        b.set_label(label);
        b.set_align(Align::Left);
        b
    }

    /// A button that ends the dialog by itself. The cell says whether it did.
    pub(crate) fn end_button(&self, x: i32, y: i32, w: i32, label: &str) -> Rc<Cell<bool>> {
        self.end_button_if(true, x, y, w, label)
    }

    /// [`Self::end_button`], grey unless `active`.
    pub(crate) fn end_button_if(&self, active: bool, x: i32, y: i32, w: i32, label: &str) -> Rc<Cell<bool>> {
        let mut b = Button::new(x, y, w, 22, None).with_label(label);
        b.set_label_size(PX);
        if !active {
            b.deactivate();
        }
        let pressed = Rc::new(Cell::new(false));
        let (out, mut win) = (pressed.clone(), self.win.clone());
        b.set_callback(move |_| {
            pressed.set(true);
            win.hide();
        });
        out
    }

    /// The window of the dialog, for a control that closes it.
    /// The button that answers yes, once the dialog is shown.
    pub(crate) fn ok_button(&self) -> Rc<RefCell<Option<ReturnButton>>> {
        self.ok.clone()
    }

    pub(crate) fn window(&self) -> Window {
        self.win.clone()
    }

    /// A list of which one line is chosen.
    pub(crate) fn list<S: AsRef<str>>(&self, x: i32, y: i32, w: i32, h: i32, items: &[S], chosen: usize) -> HoldBrowser {
        let mut b = HoldBrowser::new(x, y, w, h, None);
        b.set_text_size(PX);
        items.iter().for_each(|i| b.add(i.as_ref()));
        b.select(chosen as i32 + 1);
        b
    }

    /// The same with Close in place of OK and Cancel, for a window whose buttons act at once.
    pub(crate) fn run_close(self, y: i32) {
        self.run_close_as(y, "Close");
    }

    pub(crate) fn run_close_as(mut self, y: i32, label: &str) {
        let w = self.width;
        self.win.set_size(w, y + 43);
        let mut sep = Frame::new(0, y, w, 2, "");
        sep.set_frame(FrameType::EngravedFrame);
        let ok = ReturnButton::new(8, y + 9, 66, 26, None).with_label(label);
        *self.ok.borrow_mut() = Some(ok.clone());
        let mut cancel = Button::new(0, 0, 0, 0, "");
        cancel.hide();
        let _help = help_button(w - 58, y + 9, 50, 26);
        run_modal(self.win, ok, cancel);
    }

    /// The line above the buttons, then OK, Cancel and Help. Shows the dialog; `true` for OK.
    pub(crate) fn run(self, y: i32) -> bool {
        self.run_as(y, Some("OK"), "Cancel")
    }

    /// [`Self::run`] with Cancel further to the right, for a row of four buttons.
    pub(crate) fn run_at(mut self, y: i32, cancel_x: i32) -> bool {
        self.cancel_x = Some(cancel_x);
        self.run(y)
    }

    /// [`Self::run`] with other names on the two buttons; without a first name that one is grey.
    pub(crate) fn run_as(mut self, y: i32, first: Option<&str>, second: &str) -> bool {
        let w = self.width;
        self.win.set_size(w, y + 43);
        let mut sep = Frame::new(0, y, w, 2, "");
        sep.set_frame(FrameType::EngravedFrame);
        let mut ok = ReturnButton::new(8, y + 9, 56.max(8 * first.unwrap_or("OK").len() as i32 + 30), 26, None).with_label(first.unwrap_or("Insert"));
        if first.is_none() {
            ok.deactivate();
        }
        *self.ok.borrow_mut() = Some(ok.clone());
        let cancel = Button::new(self.cancel_x.unwrap_or((w - 54) / 2), y + 9, 54, 26, None).with_label(second);
        let _help = help_button(w - 58, y + 9, 50, 26);
        run_modal(self.win, ok, cancel)
    }

    /// [`Self::run`] with one button only, for dialogs whose work is done by their other controls.
    pub(crate) fn run_until(mut self, y: i32, label: &str) {
        let w = self.width;
        self.win.set_size(w, y + 43);
        let mut sep = Frame::new(0, y, w, 2, "");
        sep.set_frame(FrameType::EngravedFrame);
        // Return must not close a dialog in which other buttons are meant.
        let mut unused = ReturnButton::new(0, 0, 0, 0, None);
        unused.hide();
        let close = Button::new(8, y + 9, 60, 26, None).with_label(label);
        let _help = help_button(w - 58, y + 9, 50, 26);
        run_modal(self.win, unused, close);
    }
}

#[derive(Clone)]
pub(crate) struct Radios(Vec<RadioRoundButton>);

impl Radios {
    /// Call `done` with the button that is chosen.
    pub(crate) fn on_choose(&self, done: impl FnMut(usize) + Clone + 'static) {
        for (i, b) in self.0.iter().enumerate() {
            let mut done = done.clone();
            b.clone().set_callback(move |_| done(i));
        }
    }

    pub(crate) fn choose(&self, which: usize) {
        for (i, b) in self.0.iter().enumerate() {
            b.clone().set_value(i == which);
        }
    }

    /// Run `change` when button `which` is chosen.
    pub(crate) fn on_choice(&self, which: usize, mut change: impl FnMut() + 'static) {
        if let Some(b) = self.0.get(which) {
            b.clone().set_callback(move |_| change());
        }
    }

    /// Call `then` with the number of a button when it is chosen.
    pub(crate) fn on_any(&self, then: impl Fn(usize) + Clone + 'static) {
        for (i, b) in self.0.iter().enumerate() {
            let then = then.clone();
            b.clone().set_callback(move |_| then(i));
        }
    }

    pub(crate) fn enable(&self, which: usize, on: bool) {
        if let Some(b) = self.0.get(which) {
            if on { b.clone().activate() } else { b.clone().deactivate() }
        }
    }

    pub(crate) fn chosen(&self) -> usize {
        self.0.iter().position(|b| b.value()).unwrap_or(0)
    }
}

pub(crate) fn whole(field: &IntInput, low: i64, high: i64, old: i64) -> i64 {
    field.value().trim().parse::<i64>().map_or(old, |n| n.clamp(low, high))
}

pub(crate) fn wpu(field: &Input, low: i32, high: i32, old: i32) -> i32 {
    // The field shows thousandths of an inch; what was not touched keeps its exact value.
    if field.value() == wpu_to_inches(old) {
        return old.clamp(low, high);
    }
    inches_to_wpu(&field.value()).map_or(old, |n| n.clamp(low, high))
}

/// Names of the numbering methods in the order of their codes.
const METHODS: [&str; 5] = ["Number", "Lowercase Letter", "Uppercase Letter", "Lowercase Roman", "Uppercase Roman"];

/// A font chosen for line numbers, by the name of its face.
#[derive(Debug, Clone, PartialEq)]
pub struct NumberFont {
    pub family: String,
    pub font: LineNumberFont,
}

/// What the Line Numbering dialog is set to.
#[derive(Debug, Clone, PartialEq)]
pub struct LineNumberingChoice {
    pub numbering: LineNumbering,
    pub method: PageNumberMethod,
    pub start: u16,
    /// Set with the Font button.
    pub font: Option<NumberFont>,
}

/// WP's Line Numbering dialog: Turn Line Numbering On, Font..., Numbering Options, Position of
/// Numbers, the three check boxes and a sample.
pub fn line_numbering(now: &LineNumberingChoice, faces: &[String], body: (&str, u32)) -> Option<LineNumberingChoice> {
    let form = Form::new("Line Numbering", 430, 307);
    let old = &now.numbering;
    let on = form.check(8, 6, "Turn Line Numbering On", old.on);
    let mut font_button = Button::new(336, 6, 58, 22, "Font...");
    font_button.set_label_size(PX);
    form.frame(6, 46, 240, 98, "Numbering Options");
    let method = form.choice(122, 50, 120, "Numbering Method:", &METHODS, usize::from(now.method.to_wpd_code()));
    let start = form.number(200, 74, 42, "Starting Line Number:", now.start.into());
    let first = form.number(200, 97, 42, "First Printing Line Number:", old.first.into());
    let interval = form.number(200, 120, 42, "Numbering Interval:", old.interval.into());
    form.frame(6, 164, 240, 50, "Position of Numbers");
    let edge = form.radios(&[(10, 166, "From Left Edge of Page"), (10, 189, "Left of Margin")], old.from_margin.into());
    let position = form.length(194, 178, 48, "", old.position_wpu.into());
    let mut sample = Frame::new(254, 46, 138, 168, "");
    sample.set_frame(FrameType::BorderBox);
    sample.set_color(Color::White);
    sample.set_align(Align::Left | Align::Inside | Align::Top);
    sample.set_label_size(PX);
    let restart = form.check(6, 218, "Restart Numbering on Each Page", old.restart_each_page);
    let columns = form.check(212, 218, "Number all Newspaper Columns", old.all_columns);
    let blank = form.check(6, 240, "Count Blank Lines", old.count_blank_lines);
    let mut show = {
        let (on, method, start, first, interval) =
            (on.clone(), method.clone(), start.clone(), first.clone(), interval.clone());
        let mut sample = sample.clone();
        move || {
            let method = PageNumberMethod::from_wpd_code(method.value().max(0) as u8).unwrap_or_default();
            let (start, first) = (whole(&start, 1, 9999, 1), whole(&first, 1, 9999, 1));
            let step = whole(&interval, 1, 255, 1);
            let rows = (start..start + 8).map(|n| {
                let shown = on.value() && n >= first && (n - first) % step == 0;
                let number = if shown { method.format_number(n as u32) } else { String::new() };
                format!("{number}\tLine Numbering Sample\n")
            });
            sample.set_label(&rows.collect::<String>().replace('\t', "  "));
        }
    };
    show();
    for mut w in [start.clone(), first.clone(), interval.clone()] {
        let mut show = show.clone();
        w.set_trigger(fltk::enums::CallbackTrigger::Changed);
        w.set_callback(move |_| show());
    }
    {
        let (mut m, mut o) = (method.clone(), on.clone());
        let (mut s1, mut s2) = (show.clone(), show);
        m.set_callback(move |_| s1());
        o.set_callback(move |_| s2());
    }
    let font = Rc::new(RefCell::new(now.font.clone()));
    {
        let font = Rc::clone(&font);
        let (faces, body) = (faces.to_vec(), (body.0.to_string(), body.1));
        font_button.set_callback(move |_| {
            let (family, size) = match font.borrow().as_ref() {
                Some(f) => (f.family.clone(), f.font.size_50pt.into()),
                None => body.clone(),
            };
            let Some(new) = wp_dialogs::show_font_dialog(&faces, &family, size, &[]) else { return };
            *font.borrow_mut() = Some(NumberFont {
                family: new.family,
                font: LineNumberFont {
                    face_pid: 0,
                    size_50pt: (new.size_pt * 50.0).round().clamp(50.0, 60_000.0) as u16,
                    attributes: new.attrs.iter().fold(0, |bits, a| bits | 1 << a.to_wpd_code()),
                    rgb: new.color_rgb.unwrap_or_default(),
                    shade_pct: 100,
                },
            });
        });
    }
    form.run(266).then(|| LineNumberingChoice {
        numbering: LineNumbering {
            on: on.value(),
            restart_each_page: restart.value(),
            count_blank_lines: blank.value(),
            all_columns: columns.value(),
            from_margin: edge.chosen() == 1,
            position_wpu: wpu(&position, 0, 0xFFFF, old.position_wpu.into()) as u16,
            first: whole(&first, 1, 0xFFFF, 1) as u16,
            interval: whole(&interval, 1, 255, 1) as u8,
            font: old.font.clone(),
        },
        method: PageNumberMethod::from_wpd_code(method.value().max(0) as u8).unwrap_or_default(),
        start: whole(&start, 1, 0xFFFF, 1) as u16,
        font: font.borrow().clone(),
    })
}

/// What the Overstrike dialog asks for.
pub enum OverstrikeAnswer {
    Characters(String),
    /// Show the code before or behind the one shown.
    Go { forward: bool },
}

/// WP's Overstrike dialog. Previous and Next are there when the document has a code.
pub fn overstrike(shown: Option<&str>, others: bool) -> Option<OverstrikeAnswer> {
    let form = Form::new("Overstrike", 360, 116);
    form.frame(6, 18, 348, 36, "Overstrike Characters");
    let mut field = form.text(82, 25, 230, "Characters:", shown.unwrap_or_default());
    let _ = field.take_focus();
    // WP's list of sizes and looks that the characters can have.
    let mut codes = fltk::menu::MenuButton::new(318, 25, 30, 22, "");
    codes.set_tooltip("Codes");
    codes.set_text_size(PX);
    {
        let field = field.clone();
        for (name, _) in wp_core::overstrike::OVERSTRIKE_ATTRIBUTES {
            let mut field = field.clone();
            codes.add(name, fltk::enums::Shortcut::None, fltk::menu::MenuFlag::Normal, move |_| {
                let (from, to) = (field.position().min(field.mark()), field.position().max(field.mark()));
                let text = field.value();
                let (on, off) = (format!("[{name} On]"), format!("[{name} Off]"));
                let inside = text.get(from as usize..to as usize).unwrap_or("").to_string();
                let _ = field.replace(from, to, &format!("{on}{inside}{off}"));
                let _ = field.set_position(from + (on.len() + inside.len()) as i32);
                let _ = field.take_focus();
            });
        }
    }
    let moves = [form.end_button_if(others, 152, 74, 62, "Previous"), form.end_button_if(others, 220, 74, 62, "Next")];
    if !form.run_at(64, 88) {
        let [previous, next] = moves;
        return (previous.get() || next.get()).then(|| OverstrikeAnswer::Go { forward: next.get() });
    }
    Some(field.value()).filter(|t| !t.trim().is_empty()).map(OverstrikeAnswer::Characters)
}

/// WP's Printer Command dialog.
pub fn printer_command() -> Option<PrinterCommand> {
    let form = Form::new("Printer Command", 330, 130);
    form.frame(8, 18, 314, 62, "Sent to Printer");
    let kind = form.radios(&[(14, 24, "Command"), (110, 24, "Filename"), (200, 24, "Pause Printer")], 0);
    let mut field = form.text(14, 50, 270, "", "");
    {
        let (mut field, kind) = (field.clone(), kind.clone());
        form.file_button(288, 50).set_callback(move |_| {
            if let Some(p) = crate::file_dialog::choose_file(None) {
                field.set_value(&p.display().to_string());
                kind.choose(1);
            }
        });
    }
    let _ = field.take_focus();
    if !form.run(92) {
        return None;
    }
    if kind.chosen() == 2 {
        return Some(PrinterCommand::Pause);
    }
    let text = Some(field.value()).filter(|t| !t.is_empty())?;
    Some(if kind.chosen() == 0 { PrinterCommand::Text(text) } else { PrinterCommand::File(text) })
}

/// Units of WP's Manual Kerning dialog, in WP units.
const UNITS: [(&str, f64); 4] = [("Inches", 1200.0), ("Centimeters", 1200.0 / 2.54), ("Points", 1200.0 / 72.0), ("1200ths", 1.0)];

/// WP's Manual Kerning dialog: how far the next letter is moved, right or left (negative).
pub fn manual_kerning() -> Option<(AdvanceKind, i32)> {
    let form = Form::new("Manual Kerning", 220, 120);
    form.frame(8, 18, 84, 40, "Amount");
    let mut amount = form.text(16, 26, 66, "", "0");
    form.frame(100, 18, 112, 40, "Units");
    let units = form.choice(106, 26, 100, "", &UNITS.map(|u| u.0), 0);
    let _ = amount.take_focus();
    if !form.run(70) {
        return None;
    }
    let number = amount.value().trim().trim_end_matches('"').replace(',', ".").parse::<f64>().ok()?;
    let wpu = (number * UNITS.get(units.value().max(0) as usize)?.1).round().clamp(-32_767.0, 32_767.0) as i32;
    let kind = if wpu < 0 { AdvanceKind::Left } else { AdvanceKind::Right };
    (wpu != 0).then_some((kind, wpu.abs()))
}

/// What WP's Word Spacing and Letterspacing dialog is set to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Typesetting {
    /// Letter and word spacing: 0 Normal, 100 Optimal, else percent of optimal.
    pub spacing: (u16, u16),
    pub limits: (u16, u16),
    pub leading_wpu: i16,
    pub kerning: bool,
    pub baseline: bool,
}

/// Letters to the inch where a character `width` WPU wide gets `percent` of that, as WP shows it.
fn pitch_of(width: i32, percent: i64) -> String {
    let wide = (i64::from(width) * percent / 100).max(1);
    let pitch = format!("{:.2}", 1200.0 / wide as f64);
    pitch.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The percentage for `pitch` letters to the inch. WP 8.1 works it out from a whole number of WPU, rounded down.
fn percent_of(width: i32, pitch: f64) -> i64 {
    (1200.0 / pitch).round() as i64 * 100 / i64::from(width.max(1))
}

/// WP's Word Spacing and Letterspacing dialog. `widths`: the average letter and the space of the font,
/// in WPU. Set Pitch counts letters to the inch and only changes the percentage.
pub fn word_letter_spacing(now: &Typesetting, widths: (i32, i32)) -> Option<Typesetting> {
    let form = Form::new("Word Spacing and Letterspacing", 430, 330);
    let side = |x: i32, title: &str, value: u16, width: i32| {
        form.frame(x, 18, 200, 106, title);
        let chosen = match value {
            0 => 0,
            100 => 1,
            _ => 2,
        };
        let rows = [(x + 6, 22, "Normal"), (x + 6, 46, "WordPerfect Optimal"), (x + 6, 70, "Percent of Optimal:")];
        let radios = form.radios(&rows, chosen);
        let start = if value == 0 { 100 } else { value.into() };
        let percent = form.spin(x + 140, 70, 56, "", start, (50, 250));
        let shown = move |percent: i64| pitch_of(width, percent);
        let pitch = 1200.0 / f64::from(width.max(1));
        let set = form.text(x + 140, 96, 43, "Set Pitch:", &shown(start));
        form.step(&set, -0.1, (pitch / 2.5, pitch * 2.0));
        let busy = Rc::new(Cell::new(false));
        {
            let (mut set, busy) = (set.clone(), busy.clone());
            let mut percent = percent.clone();
            percent.set_trigger(fltk::enums::CallbackTrigger::Changed);
            percent.set_callback(move |p| {
                if !busy.replace(true) {
                    set.set_value(&shown(whole(p, 1, 999, 100)));
                    busy.set(false);
                }
            });
        }
        {
            let (mut percent, mut set) = (percent.clone(), set.clone());
            set.set_trigger(fltk::enums::CallbackTrigger::Changed);
            set.set_callback(move |s| {
                if let Some(p) = s.value().trim().replace(',', ".").parse::<f64>().ok().filter(|p| *p > 0.0 && !busy.get()) {
                    busy.set(true);
                    percent.set_value(&format!("{}", percent_of(width, p).clamp(1, 999)));
                    busy.set(false);
                }
            });
        }
        let active = {
            let (mut percent, mut set) = (percent.clone(), set.clone());
            move |which: usize| {
                if which == 2 {
                    percent.activate();
                    set.activate();
                } else {
                    percent.deactivate();
                    set.deactivate();
                }
            }
        };
        active.clone()(chosen);
        radios.on_choose(active);
        (radios, percent)
    };
    let word = side(8, "Word Spacing", now.spacing.1, widths.1);
    let letter = side(222, "Letterspacing", now.spacing.0, widths.0);
    form.frame(8, 144, 200, 82, "Word Spacing Justification Limits");
    form.note(14, 148, 90, 34, "Compressed to:\n[0% to 100%]");
    let least = form.spin(140, 152, 56, "", now.limits.0.into(), (0, 100));
    form.note(14, 186, 100, 34, "Expanded to:\n[100% to 9999%]");
    let most = form.spin(140, 190, 56, "", now.limits.1.into(), (100, 9999));
    form.frame(222, 144, 200, 82, "Line Height [Leading] Adjustment");
    let mut adjust = form.check(228, 152, "Adjust Leading", now.leading_wpu != 0);
    let mut leading = form.spin_length(340, 190, 64, "Between Lines:", now.leading_wpu.into(), (-1200, 9999));
    {
        let mut field = leading.clone();
        adjust.set_callback(move |c| if c.value() { field.activate() } else { field.deactivate() });
        if !adjust.value() {
            leading.deactivate();
        }
    }
    let kerning = form.check(8, 234, "Automatic Kerning", now.kerning);
    let baseline = form.check(8, 258, "Baseline Placement for Typesetting", now.baseline);
    if !form.run(284) {
        return None;
    }
    let value = |(kind, field): &(Radios, IntInput)| match kind.chosen() {
        0 => 0,
        1 => 100,
        // 0 and 100 mean Normal and Optimal; WP's field takes 50 to 250.
        _ => whole(field, 50, 250, 100) as u16,
    };
    Some(Typesetting {
        spacing: (value(&letter), value(&word)),
        limits: (whole(&least, 0, 100, 60) as u16, whole(&most, 100, 9999, 400) as u16),
        leading_wpu: if adjust.value() { wpu(&leading, -1200, 9999, now.leading_wpu.into()) as i16 } else { 0 },
        kerning: kerning.value(),
        baseline: baseline.value(),
    })
}

/// WP's Redline Method dialog.
pub fn redline_method(now: (RedlineMethod, char)) -> Option<(RedlineMethod, char)> {
    const ALL: [RedlineMethod; 4] = [
        RedlineMethod::PrinterDependent,
        RedlineMethod::MarkLeftMargin,
        RedlineMethod::MarkAlternatingMargins,
        RedlineMethod::MarkRightMargin,
    ];
    let form = Form::new("Redline Method", 250, 190);
    form.frame(8, 18, 234, 102, "Redline Method");
    let names = ["Printer Dependent", "Mark Left Margin", "Mark Alternating Margins", "Mark Right Margin"];
    let rows: [(i32, i32, &str); 4] = std::array::from_fn(|i| (14, 22 + 24 * i as i32, names[i]));
    let method = form.radios(&rows, ALL.iter().position(|m| *m == now.0).unwrap_or(0));
    let mark = form.text(140, 128, 40, "Redline Character:", &now.1.to_string());
    form.run(158).then(|| (ALL[method.chosen().min(3)], mark.value().chars().next().unwrap_or(now.1)))
}

/// WP's Two-Sided Printing dialog.
pub fn two_sided(now: TwoSided) -> Option<TwoSided> {
    let form = Form::new("Two-Sided Printing", 193, 234);
    form.frame(6, 12, 181, 108, "Binding Width");
    let edges = [(12, 24, "Left"), (12, 50, "Right"), (80, 24, "Top"), (80, 50, "Bottom")];
    let edge = form.radios(&edges, now.edge.into());
    let amount = form.length(66, 90, 60, "Amount:", now.offset_wpu.into());
    form.frame(6, 136, 181, 42, "Print Options");
    let modes = [DuplexMode::Simplex, DuplexMode::ShortEdge, DuplexMode::LongEdge];
    let chosen = modes.iter().position(|m| *m == now.duplex).unwrap_or(0);
    let duplex = form.choice(70, 146, 112, "Duplexing:", &["Off", "From Short Edge", "From Long Edge"], chosen);
    form.run(188).then(|| TwoSided {
        edge: edge.chosen() as u8,
        offset_wpu: wpu(&amount, 0, 0xFFFF, now.offset_wpu.into()) as u16,
        duplex: modes[duplex.value().clamp(0, 2) as usize],
    })
}

/// What QuickFormat copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickFormatWhat {
    Attributes,
    Styles,
    Both,
}

/// WP's QuickFormat dialog.
pub fn quick_format() -> Option<QuickFormatWhat> {
    let form = Form::new("QuickFormat", 300, 180);
    form.note(8, 6, 284, 50, "Give text you select next the look of the text at the cursor:");
    let rows = [(14, 60, "Fonts and Attributes"), (14, 84, "Paragraph Styles"), (14, 108, "Both")];
    let what = form.radios(&rows, 2);
    form.run(140).then(|| match what.chosen() {
        0 => QuickFormatWhat::Attributes,
        1 => QuickFormatWhat::Styles,
        _ => QuickFormatWhat::Both,
    })
}

/// The warning of View > Web Page. The answer says whether it was given for the last time; `None` is No.
pub fn web_page_warning() -> Option<bool> {
    let form = Form::new("Web View", 386, 200);
    form.note(46, 10, 330, 36, "This document will be shown as a page of the Web: as wide as the window and without page ends.");
    form.note(46, 52, 330, 18, "WARNING");
    form.note(46, 74, 330, 36, "The codes of a Web page are put into the document. Any other view takes them out again. Continue?");
    let no_more = form.check(12, 122, "Do not show me this message next time I choose Web View", false);
    form.run_as(154, Some("Yes"), "No").then(|| no_more.value())
}

/// WP's Guidelines dialog: Table, Margins, Columns, Headers/Footers, and whether to use them as the
/// default.
pub fn guidelines(now: [bool; 4]) -> Option<([bool; 4], bool)> {
    let form = Form::new("Guidelines", 196, 224);
    form.frame(6, 18, 184, 122, "Turn Guidelines On");
    let names = ["Table", "Margins", "Columns", "Headers/Footers"];
    let boxes: Vec<_> = (0..4).map(|i| form.check(14, 24 + 28 * i as i32, names[i], now[i])).collect();
    let default = form.check(8, 148, "Use as Default", false);
    form.run(178).then(|| (std::array::from_fn(|i| boxes[i].value()), default.value()))
}

/// What WP's Count Pages says.
pub fn count_pages(pages: usize) {
    let mut win = Window::default().with_size(256, 76).with_label("Count Pages");
    win.make_modal(true);
    let mut text = Frame::new(8, 6, 240, 20, None).with_label(&format!("Count updated to:  {pages}"));
    text.set_align(Align::Left | Align::Inside);
    text.set_label_size(PX);
    let mut line = Frame::new(0, 32, 256, 2, "");
    line.set_frame(FrameType::EngravedFrame);
    let close = ReturnButton::new(8, 41, 60, 26, "Close");
    let _help = help_button(198, 41, 50, 26);
    // There is nothing to cancel: this one only takes the Escape key.
    let hidden = Button::new(256, 76, 1, 1, None);
    run_modal(win, close, hidden);
}

#[cfg(test)]
mod tests {
    /// The fields of live WP 8.1 for 12 point ITC Galliard (letter 82 WPU, space 67 WPU).
    #[test]
    fn pitch_and_percentage_are_two_ways_to_say_the_same() {
        assert_eq!((super::pitch_of(67, 100), super::pitch_of(82, 100)), ("17.91".into(), "14.63".into()));
        assert_eq!(super::pitch_of(67, 130), "13.79");
        assert_eq!(super::percent_of(82, 12.0), 121);
    }
}
