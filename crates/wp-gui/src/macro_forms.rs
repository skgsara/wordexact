//! WP's Play Macro and Record Macro dialogs, and its Command Inserter (docs/re/40-tools-menu.md).

use crate::format_forms::Form;
use crate::reference_forms::{push, rows};
use fltk::button::Button;
use fltk::enums::{Align, CallbackTrigger, FrameType};
use fltk::frame::Frame;
use fltk::input::{Input, MultilineInput};
use fltk::menu::Choice;
use fltk::misc::{InputChoice, Spinner};
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wp_core::macro_dialogs::{ControlKind, MacroDialog, CANCEL, OK};

const PX: i32 = 12;

/// The file a macro name stands for: `.wcm` is added, and a name without a folder is looked for in
/// the macro folder.
fn macro_path(name: &str, folder: &Path) -> Option<PathBuf> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let mut path = PathBuf::from(name);
    if path.extension().is_none() {
        path.set_extension("wcm");
    }
    Some(if path.is_absolute() { path } else { folder.join(path) })
}

/// WP's Play Macro: a name, or a file from the file dialog. Also used for the macro to edit.
pub fn choose_macro(title: &str, action: &str, folder: &Path) -> Option<PathBuf> {
    let form = Form::new(title, 340, 110);
    form.note(8, 6, 200, 18, "Macro Name:");
    let mut name = form.text(8, 28, 256, "", "");
    let mut browse = push(270, 28, 60, "Find...");
    {
        let (mut field, folder) = (name.clone(), folder.to_path_buf());
        browse.set_callback(move |_| {
            if let Some(path) = crate::file_dialog::choose_file(Some(&folder)) {
                field.set_value(&path.to_string_lossy());
            }
        });
    }
    let _ = name.take_focus();
    form.run_as(62, Some(action), "Cancel").then(|| macro_path(&name.value(), folder)).flatten()
}

/// WP's Record Macro: the name, and whether to open the macro afterwards.
pub fn record_macro(folder: &Path) -> Option<(PathBuf, bool)> {
    let form = Form::new("Record Macro", 340, 130);
    form.note(8, 6, 200, 18, "Macro Name:");
    let mut name = form.text(8, 28, 256, "", "");
    let mut browse = push(270, 28, 60, "Find...");
    {
        let (mut field, folder) = (name.clone(), folder.to_path_buf());
        browse.set_callback(move |_| {
            if let Some(path) = crate::file_dialog::choose_file(Some(&folder)) {
                field.set_value(&path.to_string_lossy());
            }
        });
    }
    let edit = form.check(8, 56, "Edit After Recording Macro", false);
    let _ = name.take_focus();
    if !form.run_as(86, Some("Record"), "Cancel") {
        return None;
    }
    let path = macro_path(&name.value(), folder)?;
    if path.exists() {
        let text = format!("{} exists already. Record over it?", path.display());
        if crate::dialogs::button_dialog("Record Macro", &text, ["&Replace", "&Cancel"]) != Some(0) {
            return None;
        }
    }
    Some((path, edit.value()))
}

/// WP's Macro Command Inserter: the commands wordexact carries out, with their parameters.
pub fn command_inserter() -> Option<String> {
    let form = Form::new("Macro Command Inserter", 520, 330);
    form.note(8, 4, 200, 18, "Commands");
    form.note(262, 4, 200, 18, "Parameters");
    let all: Vec<(&str, &str)> = wp_core::macro_commands::COMMANDS.to_vec();
    let names: Vec<String> = all.iter().map(|c| c.0.to_string()).collect();
    let list = rows(8, 24, 246, 160, &names, 0);
    let parameters = rows(262, 24, 250, 160, &[], 0);
    form.note(8, 190, 140, 18, "Search/Selection");
    let mut search = form.text(8, 210, 246, "", "");
    form.note(8, 238, 140, 18, "Command Edit");
    let edit = form.text(8, 258, 504, "", "");
    let show = {
        let (mut parameters, mut edit) = (parameters.clone(), edit.clone());
        let all = all.clone();
        move |at: usize| {
            let Some((name, given)) = all.get(at) else { return };
            parameters.clear();
            let given: Vec<&str> = given.split("; ").filter(|p| !p.is_empty()).collect();
            given.iter().for_each(|p| parameters.add(&format!("@.{p}")));
            let inside: Vec<String> = given.iter().map(|p| format!("{}: ", p.split(" (").next().unwrap_or(p))).collect();
            edit.set_value(&format!("{name} ({})", inside.join("; ").trim_end()));
        }
    };
    let show = Rc::new(RefCell::new(show));
    (*show.borrow_mut())(0);
    list.clone().set_callback({
        let show = Rc::clone(&show);
        move |l| (*show.borrow_mut())((l.value() - 1).max(0) as usize)
    });
    search.set_trigger(CallbackTrigger::Changed);
    search.set_callback({
        let (mut list, show) = (list.clone(), Rc::clone(&show));
        move |s| {
            let typed = s.value().to_lowercase();
            if let Some(at) = names.iter().position(|n| n.to_lowercase().starts_with(&typed)) {
                list.select(at as i32 + 1);
                list.middle_line(at as i32 + 1);
                (*show.borrow_mut())(at);
            }
        }
    });
    let _ = search.take_focus();
    form.run_as(288, Some("Insert"), "Close").then(|| format!("{}\n", edit.value().trim())).filter(|t| t.len() > 1)
}

/// A dialog a macro has made with `XDialogDefine`. WP counts in units of a quarter of a letter; here
/// one is a pixel and a bit, so that the texts of WP's own macros have room.
pub fn show_dialog(dialog: &mut MacroDialog) -> Option<String> {
    enum Shown {
        Nothing,
        Check(fltk::button::CheckButton),
        Radio(fltk::button::RadioRoundButton),
        Edit(Input),
        Lines(MultilineInput),
        List(fltk::browser::HoldBrowser),
        Pick(Choice),
        Typed(InputChoice),
        Count(Spinner),
    }
    let unit = |n: i32| n * 5 / 4;
    let (w, h) = (unit(dialog.size[0]).clamp(160, 1000), unit(dialog.size[1]).clamp(40, 800));
    let own_buttons = dialog.ok || dialog.cancel;
    let mut win = Window::default().with_size(w, h + if own_buttons { 44 } else { 0 }).with_label(&dialog.title);
    win.make_modal(true);
    let pressed: Rc<RefCell<Option<String>>> = Rc::default();
    let ends = |b: &mut Button, name: &str| {
        let (pressed, mut win, name) = (Rc::clone(&pressed), win.clone(), name.to_string());
        b.set_callback(move |_| {
            *pressed.borrow_mut() = Some(name.clone());
            win.hide();
        });
    };
    let small = |text: &str| text.replace('@', "@@");
    let mut shown: Vec<Shown> = Vec::new();
    // Radio buttons that belong together need a group of their own.
    let mut radios: Option<(std::ops::Range<usize>, fltk::group::Group)> = None;
    for (i, c) in dialog.controls.iter().enumerate() {
        let [x, y, cw, ch] = c.place.map(unit);
        let wide = |least: i32| if cw > 0 { cw } else { least }.min((w - x - 4).max(20));
        if let Some((_, group)) = radios.take_if(|r| !r.0.contains(&i)) {
            group.end();
        }
        shown.push(match &c.kind {
            ControlKind::Text => {
                let mut f = Frame::new(x, y, wide(w - x - 4), ch.max(16), None).with_label(&small(&c.text));
                f.set_label_size(PX);
                f.set_align(Align::Left | Align::Inside | Align::Wrap | Align::Top);
                Shown::Nothing
            }
            ControlKind::Group => {
                let mut f = Frame::new(x, y, wide(100), ch.max(20), None).with_label(&small(&c.text));
                f.set_frame(FrameType::EngravedFrame);
                f.set_align(Align::TopLeft);
                f.set_label_size(PX);
                Shown::Nothing
            }
            ControlKind::Line => {
                let mut f = Frame::new(x, y, wide(w - x - 4), 2, "");
                f.set_frame(FrameType::EngravedFrame);
                Shown::Nothing
            }
            ControlKind::Check => {
                let mut b = fltk::button::CheckButton::new(x, y, wide(120), ch.max(18), None).with_label(&small(&c.text));
                b.set_label_size(PX);
                b.set_value(c.value == "1");
                Shown::Check(b)
            }
            ControlKind::Radio => {
                if radios.is_none() {
                    radios = Some((dialog.radio_group(i), fltk::group::Group::new(0, 0, w, h, "")));
                }
                let mut b = fltk::button::RadioRoundButton::new(x, y, wide(120), ch.max(18), None).with_label(&small(&c.text));
                b.set_label_size(PX);
                b.set_value(c.value == "1");
                Shown::Radio(b)
            }
            ControlKind::Edit { lines: false } | ControlKind::FileName => {
                let file = c.kind == ControlKind::FileName;
                let width = if file { wide(160) - 64 } else { wide(120) };
                let mut f = Input::new(x, y, width.max(40), 22, None);
                f.set_text_size(PX);
                f.set_value(&c.value);
                if c.limit > 0 {
                    f.set_maximum_size(c.limit as i32);
                }
                if file {
                    let mut field = f.clone();
                    push(x + width.max(40) + 4, y, 60, "Find...").set_callback(move |_| {
                        if let Some(path) = crate::file_dialog::choose_file(None) {
                            field.set_value(&path.to_string_lossy());
                        }
                    });
                }
                Shown::Edit(f)
            }
            ControlKind::Edit { lines: true } => {
                let mut f = MultilineInput::new(x, y, wide(120), ch.max(40), None);
                f.set_text_size(PX);
                f.set_value(&c.value);
                f.set_tab_nav(true);
                Shown::Lines(f)
            }
            ControlKind::List => {
                let at = c.items.iter().position(|t| *t == c.value).unwrap_or(0);
                let mut list = rows(x, y, wide(100), ch.max(40), &c.items, at);
                if c.items.is_empty() {
                    list.deselect(1);
                }
                Shown::List(list)
            }
            ControlKind::Choice { only: true } => {
                let mut f = Choice::new(x, y, wide(90), 22, None);
                f.set_text_size(PX);
                for item in &c.items {
                    f.add_choice(&item.replace('/', "\\/"));
                }
                f.set_value(c.items.iter().position(|t| *t == c.value).unwrap_or(0) as i32);
                Shown::Pick(f)
            }
            ControlKind::Choice { only: false } => {
                let mut f = InputChoice::new(x, y, wide(90), 22, None);
                f.input().set_text_size(PX);
                for item in &c.items {
                    f.add(&item.replace('/', "\\/"));
                }
                f.set_value(&c.value);
                Shown::Typed(f)
            }
            ControlKind::Counter { low, high, step } => {
                let mut f = Spinner::new(x, y, wide(60).max(50), 22, None);
                f.set_range(*low as f64, *high as f64);
                f.set_step(*step as f64);
                f.set_value(c.value.trim().parse().unwrap_or(*low as f64));
                Shown::Count(f)
            }
            ControlKind::Push { .. } => {
                let mut b = Button::new(x, y, wide(70), ch.clamp(20, 60), None).with_label(&small(&c.text));
                b.set_label_size(PX);
                ends(&mut b, &c.name);
                Shown::Nothing
            }
        });
    }
    if let Some((_, group)) = radios.take() {
        group.end();
    }
    if own_buttons {
        for (on, x, text, name) in [(dialog.ok, 8, "OK", OK), (dialog.cancel, w - 78, "Cancel", CANCEL)] {
            if on {
                let mut b = Button::new(x, h + 10, 70, 26, None).with_label(text);
                ends(&mut b, name);
            }
        }
    }
    // Return presses the default button.
    let default = dialog.controls.iter().find(|c| c.kind == ControlKind::Push { default: true }).map(|c| c.name.clone());
    if let Some(name) = default.or_else(|| dialog.ok.then(|| OK.to_string())) {
        let (pressed, mut w) = (Rc::clone(&pressed), win.clone());
        win.handle(move |_, event| {
            let enter = matches!(fltk::app::event_key(), fltk::enums::Key::Enter | fltk::enums::Key::KPEnter);
            if event == fltk::enums::Event::Shortcut && enter {
                *pressed.borrow_mut() = Some(name.clone());
                w.hide();
                return true;
            }
            false
        });
    }
    for (c, field) in dialog.controls.iter().zip(&shown) {
        if c.name.eq_ignore_ascii_case(&dialog.first) {
            if let Shown::Edit(f) = field {
                let _ = f.clone().take_focus();
            }
        }
    }
    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        fltk::app::wait();
    }
    for (c, field) in dialog.controls.iter_mut().zip(&shown) {
        let yes = |on: bool| if on { "1" } else { "0" }.to_string();
        c.value = match field {
            Shown::Nothing => continue,
            Shown::Check(b) => yes(b.value()),
            Shown::Radio(b) => yes(b.value()),
            Shown::Edit(f) => f.value(),
            Shown::Lines(f) => f.value(),
            Shown::List(l) => c.items.get((l.value() - 1).max(0) as usize).cloned().unwrap_or_default(),
            Shown::Pick(f) => c.items.get(f.value().max(0) as usize).cloned().unwrap_or_default(),
            Shown::Typed(f) => f.value().unwrap_or_default(),
            Shown::Count(f) => (f.value().round() as i64).to_string(),
        };
    }
    let out = pressed.borrow().clone();
    // Closing the window is Cancel, as in WP.
    Some(out.unwrap_or_else(|| CANCEL.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_macro_name_stands_for_a_file_of_the_macro_folder() {
        let folder = Path::new("/macros");
        assert_eq!(macro_path("letter", folder), Some("/macros/letter.wcm".into()));
        assert_eq!(macro_path(" a.txt ", folder), Some("/macros/a.txt".into()));
        assert_eq!(macro_path("  ", folder), None);
    }
}
