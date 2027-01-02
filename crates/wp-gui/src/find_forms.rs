//! Edit > Find and Replace with its menu bar, after captures of live WP 8.1 (docs/re/42-menu-gate.md). The
//! dialog stays until Close.

use crate::format_forms::{whole, Form};
use crate::state::AppState;
use fltk::app;
use fltk::button::{Button, ReturnButton};
use fltk::enums::{CallbackTrigger, FrameType, Shortcut};
use fltk::frame::Frame;
use fltk::input::Input;
use fltk::menu::{MenuBar, MenuFlag};
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wp_core::FindOptions;

type State = Rc<RefCell<AppState>>;
const PX: i32 = 12;
const NOTHING: &str = "<Nothing>";

/// What happens at the place that was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AtMatch {
    #[default]
    Select,
    Before,
    After,
    Extend,
}

/// The settings of the menus; they stay while the program runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindSettings {
    pub whole_word: bool,
    pub case_sensitive: bool,
    pub action: AtMatch,
    pub from_top: bool,
    pub wrap: bool,
    pub within: bool,
    /// Limit Number of Changes; 0 is no limit.
    pub most: usize,
}

impl Default for FindSettings {
    fn default() -> Self {
        Self { whole_word: false, case_sensitive: false, action: AtMatch::Select, from_top: false, wrap: true, within: false, most: 0 }
    }
}

impl FindSettings {
    pub fn options(&self, backward: bool) -> FindOptions {
        FindOptions { case_sensitive: self.case_sensitive, whole_word: self.whole_word, backward, wrap: self.wrap }
    }
}

thread_local! {
    static SETTINGS: Cell<FindSettings> = Cell::new(FindSettings::default());
}

/// Choose a code of the document by its name in Reveal Codes.
fn choose_code(state: &State, title: &str) -> Option<String> {
    let names = state.borrow().document().code_names();
    let form = Form::new(title, 240, 280);
    form.note(8, 4, 200, 18, "Find Codes:");
    let list = form.list(8, 24, 224, 196, &names, 0);
    form.run_as(234, Some("Insert"), "Cancel").then(|| names.get(usize::try_from(list.value() - 1).ok()?).cloned()).flatten()
}

fn insert(field: &Input, text: &str) {
    let mut f = field.clone();
    let _ = f.replace(f.position().min(f.mark()), f.position().max(f.mark()), text);
    let _ = f.take_focus();
}

/// The dialog (361 x 238). `after` shows the document after each search.
pub fn show(state: &State, after: Rc<dyn Fn()>) {
    let (last, last_new) = {
        let st = state.borrow();
        (st.last_find().to_string(), st.last_replace().to_string())
    };
    let limits = state.borrow().selection_pair().map(|(a, b)| (a.min(b), a.max(b)));
    let mut win = Window::default().with_size(380, 236).with_label("Find and Replace Text");
    win.make_modal(true);
    let mut menu = MenuBar::new(0, 0, 380, 24, None);
    menu.set_frame(FrameType::UpBox);
    menu.set_text_size(PX);
    let field = |y: i32, label: &str, value: &str| {
        let mut f = Input::new(8, y, 262, 24, None).with_label(label);
        f.set_align(fltk::enums::Align::TopLeft);
        f.set_label_size(PX);
        f.set_text_size(PX);
        f.set_value(value);
        f
    };
    let mut find = field(50, "Find:", &last);
    let mut new = field(118, "Replace With:", if last_new.is_empty() { NOTHING } else { &last_new });
    let mut said = Frame::new(8, 150, 362, 20, None);
    said.set_align(fltk::enums::Align::Left | fltk::enums::Align::Inside);
    said.set_label_size(PX);
    let mut next = ReturnButton::new(284, 34, 88, 26, "Find Next");
    let plain = |y: i32, label: &str| {
        let mut b = Button::new(284, y, 88, 26, None).with_label(label);
        b.set_label_size(PX);
        b
    };
    next.set_label_size(PX);
    let (mut prev, mut one, mut all) = (plain(64, "Find Prev"), plain(94, "Replace"), plain(124, "Replace All"));
    let mut line = Frame::new(0, 178, 380, 2, None);
    line.set_frame(FrameType::EngravedFrame);
    let mut close = Button::new(8, 192, 60, 26, "Close");
    close.set_label_size(PX);
    let _help = crate::part_dialogs::help_button(318, 192, 54, 26);

    let activate = {
        let (find, buttons) = (find.clone(), [prev.clone(), one.clone(), all.clone()]);
        let next = next.clone();
        move || {
            let on = !find.value().is_empty();
            for mut b in buttons.clone() {
                if on { b.activate() } else { b.deactivate() }
            }
            let mut next = next.clone();
            if on { next.activate() } else { next.deactivate() }
        }
    };
    activate();
    {
        let activate = activate.clone();
        find.set_trigger(CallbackTrigger::Changed);
        find.set_callback(move |_| activate());
    }

    let run = {
        let (state, find, new) = (state.clone(), find.clone(), new.clone());
        let said = RefCell::new(said);
        let limits = Cell::new(limits);
        Rc::new(move |what: u8| {
            let mut settings = SETTINGS.get();
            let text = find.value();
            if text.is_empty() {
                return;
            }
            let with = new.value();
            let with = if with == NOTHING { String::new() } else { with };
            let within = if settings.within { limits.get() } else { None };
            let before = state.borrow().document().tokens().len();
            let answer = match what {
                0 | 1 => state.borrow_mut().find_and(&text, settings.options(what == 1), &settings, within),
                2 => state.borrow_mut().replace_and(&text, &with, &settings, within),
                _ => {
                    let most = if settings.most == 0 { usize::MAX } else { settings.most };
                    let n = state.borrow_mut().replace_all_and(&text, &with, settings.options(false), within, most);
                    Err(format!("{n} replaced."))
                }
            };
            // The limits move with the text that was changed inside them.
            if let Some((a, b)) = within {
                let now = state.borrow().document().tokens().len();
                limits.set(Some((a, (b + now).saturating_sub(before).max(a))));
            }
            // Begin Find at Top counts for the first search only.
            settings.from_top = false;
            SETTINGS.set(settings);
            said.borrow_mut().set_label(&answer.err().unwrap_or_default().replace('@', "@@"));
            after();
        })
    };
    for (b, what) in [(&mut prev, 1u8), (&mut one, 2), (&mut all, 3)] {
        let run = run.clone();
        b.set_callback(move |_| run(what));
    }
    {
        let run = run.clone();
        next.set_callback(move |_| run(0));
    }
    {
        let mut win = win.clone();
        close.set_callback(move |_| win.hide());
    }
    // <Nothing> goes when something is typed.
    new.set_trigger(CallbackTrigger::Changed);
    new.set_callback(|n| {
        let v = n.value();
        if v != NOTHING && v.contains(NOTHING) {
            n.set_value(&v.replace(NOTHING, ""));
        }
    });

    let now = SETTINGS.get();
    let plain = MenuFlag::Normal;
    let check = |on: bool| if on { MenuFlag::Toggle | MenuFlag::Value } else { MenuFlag::Toggle };
    let radio = |on: bool| if on { MenuFlag::Radio | MenuFlag::Value } else { MenuFlag::Radio };
    menu.add("&Type/&Text", Shortcut::None, radio(true), |_| ());
    for path in ["&Type/&Specific Codes...", "&Match/C&odes..."] {
        let (state, find, activate) = (state.clone(), find.clone(), activate.clone());
        menu.add(path, Shortcut::None, plain, move |_| {
            if let Some(name) = choose_code(&state, "Codes") {
                insert(&find, &format!("[{name}]"));
                activate();
            }
        });
    }
    let mut toggle = |path: &str, flags: MenuFlag, change: fn(&mut FindSettings)| {
        menu.add(path, Shortcut::None, flags, move |_| {
            let mut s = SETTINGS.get();
            change(&mut s);
            SETTINGS.set(s);
        });
    };
    toggle("&Match/&Whole Word", check(now.whole_word), |s| s.whole_word ^= true);
    toggle("&Match/&Case Sensitive", check(now.case_sensitive), |s| s.case_sensitive ^= true);
    toggle("&Action/&Select Match", radio(now.action == AtMatch::Select), |s| s.action = AtMatch::Select);
    toggle("&Action/Position &Before", radio(now.action == AtMatch::Before), |s| s.action = AtMatch::Before);
    toggle("&Action/Position &After", radio(now.action == AtMatch::After), |s| s.action = AtMatch::After);
    toggle("&Action/&Extend Selection", radio(now.action == AtMatch::Extend), |s| s.action = AtMatch::Extend);
    toggle("&Options/&Begin Find at Top of Document", check(now.from_top), |s| s.from_top ^= true);
    toggle("&Options/&Wrap at Beg.\\/End of Document", check(now.wrap), |s| s.wrap ^= true);
    let within = if limits.is_some() { check(now.within) } else { MenuFlag::Inactive };
    toggle("&Options/&Limit Find Within Selection", within, |s| s.within ^= true);
    menu.add("&Options/Limit &Number of Changes...", Shortcut::None, plain, |_| {
        let mut s = SETTINGS.get();
        let form = Form::new("Limit Number of Changes", 270, 90);
        let n = form.spin(190, 14, 70, "Changes (0 for no limit):", s.most as i64, (0, 99_999));
        if form.run(46) {
            s.most = whole(&n, 0, 99_999, 0) as usize;
            SETTINGS.set(s);
        }
    });
    win.end();
    let _ = find.take_focus();
    let _ = find.set_position(0);
    let _ = find.set_mark(find.value().len() as i32);
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
}
