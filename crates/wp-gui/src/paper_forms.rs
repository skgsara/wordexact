//! WP's Paper Size dialog (docs/re/42-menu-gate.md).

use crate::dialogs::{show_error_dialog, wpu_to_inches};
use crate::format_forms::{wpu, Form};
use crate::page_forms::{lines, sheet};
use fltk::draw;
use fltk::enums::{CallbackTrigger, Color};
use fltk::frame::Frame;
use fltk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::paper::Paper;

/// Asks for a definition of the user's own.
fn edit_paper(title: &str, now: &Paper, taken: &[String]) -> Option<Paper> {
    let mut now = now.clone();
    loop {
        let form = Form::new(title, 300, 190);
        let name = form.text(90, 10, 200, "Name:", &now.name);
        form.frame(6, 56, 288, 62, "Paper Size");
        let width = form.spin_length(90, 62, 76, "Width:", now.width_wpu, (1200, 65535));
        let height = form.spin_length(90, 90, 76, "Height:", now.height_wpu, (1200, 65535));
        let envelope = form.check(180, 62, "Envelope", now.envelope);
        if !form.run(128) {
            return None;
        }
        let (w, h) = (wpu(&width, 1200, 65535, now.width_wpu), wpu(&height, 1200, 65535, now.height_wpu));
        now = Paper::new(name.value().trim(), w, h, envelope.value());
        if now.name.is_empty() {
            show_error_dialog("The paper needs a name.");
        } else if taken.contains(&now.name) {
            show_error_dialog("There is a paper of this name already.");
        } else {
            return Some(now);
        }
    }
}

/// WP's Paper Size dialog. `size` and `name` are those of the paper in force, `own` the definitions the
/// user made, which the buttons change. WP's own definitions cannot be changed, as in WP without a printer.
pub fn paper_size(size: (i32, i32), name: Option<&str>, own: &mut Vec<Paper>) -> Option<Paper> {
    let form = Form::new("Paper Size", 312, 440);
    form.note(4, 4, 300, 18, "Current Printer:  the system's printers");
    form.frame(4, 42, 302, 342, "Available Paper Definitions");
    let all = Rc::new(RefCell::new(Vec::<Paper>::new()));
    let mine = Rc::new(RefCell::new(own.clone()));
    let list = form.list::<&str>(10, 46, 176, 136, &[], 0);
    form.note(10, 184, 120, 16, "Search/Selection");
    let mut search = form.text(10, 202, 176, "", "");
    let mut create = form.button(222, 46, 56, "Create...");
    let mut edit = form.button(222, 112, 56, "Edit...");
    let mut delete = form.button(222, 158, 56, "Delete...");
    form.frame(10, 246, 190, 132, "Information");
    for (i, label) in ["Paper Size:", "Paper Type:", "Location:", "Prompt to Load:", "Text Adjustments:"].iter().enumerate() {
        form.note(14, 250 + 22 * i as i32, 96, 18, label);
    }
    let value = |i: i32| {
        let mut f = Frame::new(112, 250 + 22 * i, 86, if i == 4 { 32 } else { 18 }, None);
        f.set_align(fltk::enums::Align::Left | fltk::enums::Align::Inside);
        f.set_label_size(12);
        f
    };
    let values = [value(0), value(1), value(2), value(3), value(4)];
    form.frame(206, 246, 94, 132, "Orientation");
    let chosen = {
        let (all, list) = (Rc::clone(&all), list.clone());
        move || usize::try_from(list.value() - 1).ok().and_then(|i| all.borrow().get(i).cloned())
    };
    let shown = chosen.clone();
    let picture = form.preview(212, 262, 80, 100, move |x, y, w, h| {
        let Some(p) = shown() else { return };
        // The paper as the printer takes it: its long side up, with the lines along the text.
        let (short, long) = (p.width_wpu.min(p.height_wpu), p.width_wpu.max(p.height_wpu));
        let (pw, ph) = ((short * h / long.max(1)).min(w), h);
        let left = x + (w - pw) / 2;
        sheet(left, y, pw, ph);
        if p.is_landscape() {
            draw::set_draw_color(Color::Black);
            for at in (left + 6..left + pw - 10).step_by(3) {
                draw::draw_yxline(at, y + 6, y + ph - 11);
            }
        } else {
            lines(left + 6, y + 6, pw - 16, ph - 16, 3, Color::Black);
        }
    });
    let show: Rc<dyn Fn()> = {
        let (chosen, field, mine) = (chosen.clone(), search.clone(), Rc::clone(&mine));
        let (edit, delete) = (edit.clone(), delete.clone());
        Rc::new(move || {
            let Some(p) = chosen() else { return };
            field.clone().set_value(&p.name);
            let size = format!("{} X {}", wpu_to_inches(p.width_wpu.min(p.height_wpu)), wpu_to_inches(p.width_wpu.max(p.height_wpu)));
            let texts = [
                size.as_str(),
                if p.envelope { "Envelope" } else { "Standard" },
                if p.envelope { "Manual Feed" } else { "Default" },
                "No",
                "Up 0\"\nLeft 0\"",
            ];
            for (f, text) in values.iter().zip(texts) {
                f.clone().set_label(text);
            }
            let mine = mine.borrow().contains(&p);
            for b in [&edit, &delete] {
                if mine { b.clone().activate() } else { b.clone().deactivate() }
            }
            if let Some(mut w) = picture.window() {
                w.redraw();
            }
        })
    };
    let fill = {
        let (all, mine, list, show) = (Rc::clone(&all), Rc::clone(&mine), list.clone(), Rc::clone(&show));
        Rc::new(move |choose: &str| {
            let mut papers = Paper::standard();
            papers.extend(mine.borrow().iter().cloned());
            papers.sort_by(|a, b| a.name.cmp(&b.name));
            let mut list = list.clone();
            list.clear();
            papers.iter().for_each(|p| list.add(&p.name.replace('@', "@@")));
            let at = papers.iter().position(|p| p.name == choose).unwrap_or(0);
            *all.borrow_mut() = papers;
            list.select(at as i32 + 1);
            list.middle_line(at as i32 + 1);
            show();
        })
    };
    let standard = Paper::standard();
    let same = |p: &&Paper| (p.width_wpu, p.height_wpu) == size;
    let now = name.map(str::to_string).filter(|n| standard.iter().chain(own.iter()).any(|p| p.name == *n));
    let now = now.or_else(|| standard.iter().rev().chain(own.iter()).find(same).map(|p| p.name.clone()));
    fill(now.as_deref().unwrap_or("Letter (Portrait)"));
    {
        let show = Rc::clone(&show);
        list.clone().set_callback(move |_| show());
    }
    {
        let (all, mut list) = (Rc::clone(&all), list.clone());
        search.set_trigger(CallbackTrigger::Changed);
        search.set_callback(move |f| {
            let typed = f.value().to_lowercase();
            let at = all.borrow().iter().position(|p| p.name.to_lowercase().starts_with(&typed));
            if let Some(i) = at {
                list.select(i as i32 + 1);
                list.middle_line(i as i32 + 1);
            }
        });
    }
    let names = {
        let all = Rc::clone(&all);
        move |but: Option<&str>| all.borrow().iter().map(|p| p.name.clone()).filter(|n| Some(n.as_str()) != but).collect::<Vec<_>>()
    };
    {
        let (mine, fill, names) = (Rc::clone(&mine), Rc::clone(&fill), names.clone());
        create.set_callback(move |_| {
            if let Some(p) = edit_paper("Create Paper Size", &Paper::new("", size.0, size.1, false), &names(None)) {
                let name = p.name.clone();
                mine.borrow_mut().push(p);
                fill(&name);
            }
        });
    }
    {
        let (mine, fill, chosen) = (Rc::clone(&mine), Rc::clone(&fill), chosen.clone());
        edit.set_callback(move |_| {
            let Some(old) = chosen() else { return };
            if let Some(p) = edit_paper("Edit Paper Size", &old, &names(Some(&old.name))) {
                let name = p.name.clone();
                mine.borrow_mut().iter_mut().filter(|m| **m == old).for_each(|m| *m = p.clone());
                fill(&name);
            }
        });
    }
    {
        let (mine, fill, chosen) = (Rc::clone(&mine), Rc::clone(&fill), chosen.clone());
        delete.set_callback(move |_| {
            let Some(old) = chosen() else { return };
            mine.borrow_mut().retain(|m| *m != old);
            fill("Letter (Portrait)");
        });
    }
    let ok = form.run(390);
    *own = mine.borrow().clone();
    ok.then(chosen).flatten()
}
