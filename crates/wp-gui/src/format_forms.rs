//! The smaller dialogs of WP's Format menu, laid out like captures of live WP 8.1
//! (docs/re/35-format-commands.md). `Form` holds what they have in common.

use crate::dialogs::{inches_to_wpu, run_modal, wpu_to_inches};
use crate::part_dialogs::help_button;
use crate::wp_dialogs;
use fltk::button::{Button, CheckButton, RadioRoundButton, ReturnButton};
use fltk::enums::{Align, Color, Font, FrameType};
use fltk::frame::Frame;
use fltk::group::Group;
use fltk::input::{Input, IntInput};
use fltk::menu::Choice;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::line_number::{LineNumberFont, LineNumbering};
use wp_core::PageNumberMethod;

/// Letters of the size WP's dialogs have.
const PX: i32 = 12;

/// A modal dialog being built, and the parts WP's dialogs are made of.
struct Form {
    win: Window,
    width: i32,
}

impl Form {
    fn new(title: &str, width: i32, height: i32) -> Self {
        let mut win = Window::default().with_size(width, height).with_label(title);
        win.make_modal(true);
        Self { win, width }
    }

    /// An engraved frame with its title on the top line.
    fn frame(&self, x: i32, y: i32, w: i32, h: i32, title: &str) {
        let mut f = Frame::new(x, y, w, h, None).with_label(title);
        f.set_frame(FrameType::EngravedFrame);
        f.set_align(Align::TopLeft);
        f.set_label_font(Font::HelveticaBold);
        f.set_label_size(PX);
    }

    fn check(&self, x: i32, y: i32, label: &str, on: bool) -> CheckButton {
        let mut b = CheckButton::new(x, y, 9 * label.len() as i32 / 2 + 60, 22, None).with_label(label);
        b.set_value(on);
        b.set_label_size(PX);
        b
    }

    /// Buttons of which one is chosen. They get a group of their own.
    fn radios(&self, rows: &[(i32, i32, &str)], chosen: usize) -> Radios {
        let x0 = rows.iter().map(|r| r.0).min().unwrap_or(0);
        let y0 = rows.iter().map(|r| r.1).min().unwrap_or(0);
        let width = |label: &str| 9 * label.len() as i32 / 2 + 44;
        let x1 = rows.iter().map(|r| r.0 + width(r.2)).max().unwrap_or(1);
        let y1 = rows.iter().map(|r| r.1 + 22).max().unwrap_or(1);
        let group = Group::new(x0, y0, x1 - x0, y1 - y0, None);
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
        Radios(buttons)
    }

    /// A field for a whole number, its label to the left.
    fn number(&self, x: i32, y: i32, w: i32, label: &str, value: i64) -> IntInput {
        let mut f = IntInput::new(x, y, w, 22, None).with_label(label);
        f.set_label_size(PX);
        f.set_text_size(PX);
        f.set_value(&value.to_string());
        f
    }

    /// A field for a length, shown in inches.
    fn length(&self, x: i32, y: i32, w: i32, label: &str, wpu: i32) -> Input {
        let mut f = Input::new(x, y, w, 22, None).with_label(label);
        f.set_label_size(PX);
        f.set_text_size(PX);
        f.set_value(&wpu_to_inches(wpu));
        f
    }

    fn text(&self, x: i32, y: i32, w: i32, label: &str, value: &str) -> Input {
        let mut f = Input::new(x, y, w, 22, None).with_label(label);
        f.set_label_size(PX);
        f.set_text_size(PX);
        f.set_value(value);
        f
    }

    fn choice<S: AsRef<str>>(&self, x: i32, y: i32, w: i32, label: &str, items: &[S], chosen: usize) -> Choice {
        let mut c = Choice::new(x, y, w, 22, None).with_label(label);
        for item in items {
            c.add_choice(&item.as_ref().replace('/', "\\/"));
        }
        c.set_value(chosen as i32);
        c.set_label_size(PX);
        c.set_text_size(PX);
        c
    }

    fn note(&self, x: i32, y: i32, w: i32, h: i32, text: &str) {
        let mut f = Frame::new(x, y, w, h, None).with_label(text);
        f.set_align(Align::Left | Align::Inside | Align::Wrap);
        f.set_label_size(PX);
    }

    /// The line above the buttons, then OK, Cancel and Help. Shows the dialog; `true` for OK.
    fn run(mut self, y: i32) -> bool {
        let w = self.width;
        self.win.set_size(w, y + 43);
        let mut sep = Frame::new(0, y, w, 2, "");
        sep.set_frame(FrameType::EngravedFrame);
        let ok = ReturnButton::new(8, y + 9, 56, 26, "OK");
        let cancel = Button::new((w - 54) / 2, y + 9, 54, 26, "Cancel");
        let _help = help_button(w - 58, y + 9, 50, 26);
        run_modal(self.win, ok, cancel)
    }
}

struct Radios(Vec<RadioRoundButton>);

impl Radios {
    fn chosen(&self) -> usize {
        self.0.iter().position(|b| b.value()).unwrap_or(0)
    }
}

fn whole(field: &IntInput, low: i64, high: i64, old: i64) -> i64 {
    field.value().trim().parse::<i64>().map_or(old, |n| n.clamp(low, high))
}

fn wpu(field: &Input, low: i32, high: i32, old: i32) -> i32 {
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
                format!("{number}\tLine of text\n")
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
