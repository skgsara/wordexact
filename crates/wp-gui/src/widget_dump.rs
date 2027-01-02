//! What the windows on the screen hold, for the scripts that check them.
//!
//! With `WORDEXACT_WIDGETS=FILE` in the environment the program writes a list of its windows and
//! their controls to that file several times a second, also while a dialog waits. The scripts read the
//! names and places of the controls there (`scripts/gate_phase14_menus.py`, `scripts/check_dialogs.py`);
//! they still use the mouse and the keyboard for everything they do. Without the variable nothing runs.
//!
//! One line for each window or control, its fields divided by tabs: depth, kind, x, y, width, height, `1` if
//! it can be used, `1` if it takes the keyboard, the width and height its label needs, label, value, entries.

use fltk::app;
use fltk::browser::{CheckBrowser, HoldBrowser};
use fltk::button::{Button, CheckButton, RadioButton, RadioRoundButton, ReturnButton, ToggleButton};
use fltk::input::Input;
use fltk::menu::{Choice, MenuBar, MenuButton};
use fltk::prelude::*;
use std::fmt::Write;
use std::path::PathBuf;

/// Starts writing if the variable asks for it.
pub fn start() {
    if let Some(path) = std::env::var_os("WORDEXACT_WIDGETS").map(PathBuf::from) {
        app::add_timeout3(0.1, move |timer| {
            let mut out = String::new();
            let focus = app::focus().map(|w| w.as_widget_ptr() as usize);
            for w in app::windows().unwrap_or_default() {
                if w.shown() {
                    row(&mut out, 0, "Window", &w, focus, &w.label(), "", "");
                    if let Some(g) = w.as_group() {
                        children(&mut out, 1, &g, focus);
                    }
                }
            }
            let part = path.with_extension("part");
            if std::fs::write(&part, out).is_ok() {
                let _ = std::fs::rename(&part, &path);
            }
            app::repeat_timeout3(0.15, timer);
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn row(out: &mut String, depth: usize, kind: &str, w: &impl WidgetExt, focus: Option<usize>, label: &str, value: &str, entries: &str) {
    let clean = |s: &str| s.replace('\\', "\\\\").replace('\n', "\\n").replace('\t', " ");
    // The size as drawn, with its symbols and its underlined letter.
    // A name above its field has all the room there is.
    let above = w.align().contains(fltk::enums::Align::Top) && !w.align().contains(fltk::enums::Align::Inside);
    let (lw, lh) = if label.is_empty() || above { (0, 0) } else { w.measure_label() };
    let _ = writeln!(
        out,
        "{depth}\t{kind}\t{}\t{}\t{}\t{}\t{}\t{}\t{lw}\t{lh}\t{}\t{}\t{}",
        w.x(),
        w.y(),
        w.w(),
        w.h(),
        u8::from(w.active_r()),
        if focus == Some(w.as_widget_ptr() as usize) { 2 } else { u8::from(w.has_visible_focus()) },
        clean(label),
        clean(value),
        clean(entries),
    );
}

/// The entries of a menu in FLTK's order: `>` stands before a submenu, whose entries follow up to an empty one,
/// and `-` before what is grey.
fn entries<M: MenuExt>(menu: &M) -> String {
    (0..menu.size())
        .map(|i| {
            let Some(item) = menu.at(i) else { return String::new() };
            let Some(label) = item.label().filter(|l| !l.is_empty()) else { return String::new() };
            let mark = if item.is_submenu() { ">" } else if !item.active() { "-" } else { "" };
            format!("{mark}{label}")
        })
        .collect::<Vec<_>>()
        .join("|")
}

fn children(out: &mut String, depth: usize, group: &impl GroupExt, focus: Option<usize>) {
    for i in 0..group.children() {
        let Some(w) = group.child(i) else { continue };
        if !w.visible_r() {
            continue;
        }
        let label = w.label();
        let flag = |on: bool| if on { "1" } else { "0" }.to_string();
        let (kind, value, list) = if let Some(c) = Choice::from_dyn_widget(&w) {
            ("Choice", c.choice().unwrap_or_default(), entries(&c))
        } else if let Some(m) = MenuButton::from_dyn_widget(&w) {
            ("MenuButton", String::new(), entries(&m))
        } else if let Some(m) = MenuBar::from_dyn_widget(&w) {
            ("MenuBar", String::new(), entries(&m))
        } else if let Some(i) = Input::from_dyn_widget(&w) {
            ("Input", i.value(), String::new())
        } else if let Some(b) = CheckBrowser::from_dyn_widget(&w) {
            let n = b.nitems() as i32;
            let on = (1..=n).filter(|&i| b.checked(i)).map(|i| i.to_string()).collect::<Vec<_>>();
            ("List", on.join(" "), (1..=n).filter_map(|i| b.text(i)).collect::<Vec<_>>().join("|"))
        } else if let Some(b) = HoldBrowser::from_dyn_widget(&w) {
            let lines = (1..=b.size()).take(400).filter_map(|n| b.text(n)).collect::<Vec<_>>();
            ("List", b.selected_text().unwrap_or_default(), lines.join("|"))
        } else if let Some(b) = CheckButton::from_dyn_widget(&w) {
            ("Check", flag(b.value()), String::new())
        } else if let Some(b) = RadioRoundButton::from_dyn_widget(&w) {
            ("Radio", flag(b.value()), String::new())
        } else if let Some(b) = RadioButton::from_dyn_widget(&w) {
            ("Radio", flag(b.value()), String::new())
        } else if ReturnButton::from_dyn_widget(&w).is_some() {
            ("Default", String::new(), String::new())
        } else if let Some(b) = ToggleButton::from_dyn_widget(&w) {
            ("Toggle", flag(b.value()), String::new())
        } else if Button::from_dyn_widget(&w).is_some() {
            ("Button", String::new(), String::new())
        } else if w.as_group().is_some() {
            ("Group", String::new(), String::new())
        } else {
            ("Other", String::new(), String::new())
        };
        // A button with a picture is known by its QuickTip.
        let name = if label.is_empty() && list.is_empty() { w.tooltip().unwrap_or_default() } else { label.clone() };
        row(out, depth, kind, &w, focus, &name, &value, &list);
        if let Some(g) = w.as_group().filter(|_| !matches!(kind, "List" | "Choice" | "Input")) {
            children(out, depth + 1, &g, focus);
        }
    }
}
