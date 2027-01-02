//! Number and Options of footnotes and endnotes, laid out like WP 8.1's
//! (docs/re/37-format-commands.md).

use crate::format_forms::{whole, wpu, Form};
use fltk::button::Button;
use fltk::enums::Color;
use fltk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use wp_core::note_options::{NoteOptions, Separator, SeparatorPlace};
use wp_core::{line_styles, NoteKind, NoteNumbering, PageNumberMethod};

/// What the number dialog asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteNumberChange {
    Increase,
    Decrease,
    Set(u16),
}

fn name(kind: NoteKind) -> &'static str {
    match kind {
        NoteKind::Footnote => "Footnote",
        NoteKind::Endnote => "Endnote",
    }
}

/// WP's Footnote Number and Endnote Number dialogs.
pub fn note_number(kind: NoteKind) -> Option<NoteNumberChange> {
    let form = Form::new(&format!("{} Number", name(kind)), 210, 166);
    form.frame(8, 18, 194, 84, "Existing Number");
    let change = form.radios(&[(14, 24, "Increase"), (14, 48, "Decrease"), (14, 72, "New Number:")], 0);
    let number = form.number(140, 72, 50, "", 1);
    // Typing a number means it.
    let mut field = number.clone();
    let choose = change.clone();
    field.set_trigger(fltk::enums::CallbackTrigger::Changed);
    field.set_callback(move |_| choose.choose(2));
    if !form.run(114) {
        return None;
    }
    Some(match change.chosen() {
        0 => NoteNumberChange::Increase,
        1 => NoteNumberChange::Decrease,
        _ => NoteNumberChange::Set(whole(&number, 1, 0xFFFF, 1) as u16),
    })
}

/// WP's Footnote Separator Line dialog.
fn separator(now: Separator) -> Option<Separator> {
    let form = Form::new("Footnote Separator Line", 290, 300);
    form.frame(8, 18, 274, 150, "Separation");
    let above = form.length(210, 24, 60, "Space Above Line:", now.above_wpu);
    let below = form.length(210, 50, 60, "Space Below Line:", now.below_wpu);
    let places = ["Left", "Full", "Center", "Right", "Set"];
    let place = form.choice(190, 84, 80, "Line Position:", &places, now.place.code().into());
    let position = match now.place {
        SeparatorPlace::At(x) => x.into(),
        _ => 0,
    };
    let at = form.length(210, 110, 60, "at:", position);
    let width = form.length(210, 136, 60, "Length of Line:", now.width_wpu);
    form.frame(8, 188, 274, 40, "Line Types");
    let names: Vec<&str> = std::iter::once("<None>").chain(line_styles::names()).collect();
    let chosen = now.style.and_then(|s| names.iter().position(|n| *n == s)).unwrap_or(0);
    let style = form.choice(90, 196, 180, "Line Style:", &names, chosen);
    form.run(244).then(|| Separator {
        style: names.get(style.value().max(0) as usize).filter(|_| style.value() > 0).copied(),
        place: SeparatorPlace::from_code(place.value().clamp(0, 4) as u8, wpu(&at, 0, 0xFFFF, position) as u16),
        width_wpu: wpu(&width, 0, 0xFFFF, now.width_wpu),
        above_wpu: wpu(&above, 0, 0xFFFF, now.above_wpu),
        below_wpu: wpu(&below, 0, 0xFFFF, now.below_wpu),
    })
}

/// WP's Footnote Options and Endnote Options dialogs. The second part of the answer is set by the
/// buttons of Edit Numbering Style, which also keep the options: `false` for the number in the
/// text, `true` for the one in the note.
pub fn note_options(kind: NoteKind, now: &NoteOptions) -> Option<(NoteOptions, Option<bool>)> {
    const METHODS: [&str; 6] =
        ["Numbers", "Lowercase Letters", "Uppercase Letters", "Lowercase Roman", "Uppercase Roman", "Characters"];
    let foot = kind == NoteKind::Footnote;
    let form = Form::new(&format!("{} Options", name(kind)), 320, 400);
    form.frame(8, 18, 304, 54, "Numbering Method");
    let (chosen, characters) = match now.numbering {
        NoteNumbering::Method(m) => (usize::from(m.to_wpd_code()), String::new()),
        other => (5, other.chars().collect()),
    };
    let method = form.choice(66, 22, 130, "Method:", &METHODS, chosen);
    let chars = form.text(264, 22, 44, "Characters:", &characters);
    let restart = foot.then(|| form.check(14, 48, "Restart Numbering on Each Page", now.restart_each_page));
    form.frame(8, 92, 148, 32, "Edit Numbering Style");
    let in_text = form.end_button(12, 97, 68, "In Text...");
    let in_note = form.end_button(84, 97, 68, "In Note...");
    form.frame(162, 92, 150, 32, "Spacing Between Notes");
    let space = form.length(220, 97, 60, "Space:", now.space_wpu);
    let title = if foot { "Continued Footnotes" } else { "Continued Endnotes" };
    form.frame(8, 144, 304, 54, title);
    let keep = form.length(240, 149, 60, &format!("Amount of {} to Keep Together:", name(kind)), now.keep_together_wpu);
    let message = foot.then(|| form.check(14, 173, "Insert (continued...) Message", now.continued_message));
    let chosen_line = Rc::new(Cell::new(now.separator));
    let place = foot.then(|| {
        form.frame(8, 218, 304, 54, "Position");
        let rows = [(14, 222, "Place Notes Below Text"), (14, 246, "Place Notes at Bottom of Page")];
        let place = form.radios(&rows, usize::from(!now.below_text));
        let shown = place.clone();
        let picture = form.preview(266, 222, 40, 46, move |x, y, w, h| {
            crate::page_forms::sheet(x, y, w, h);
            crate::page_forms::lines(x + 4, y + 5, w - 12, 10, 3, Color::Black);
            let notes = if shown.chosen() == 0 { y + 18 } else { y + h - 16 };
            crate::page_forms::lines(x + 4, notes, (w - 12) / 3, 1, 3, Color::Black);
            crate::page_forms::lines(x + 4, notes + 3, w - 12, 6, 3, Color::Black);
        });
        place.on_any(move |_| picture.clone().redraw());
        let mut line = Button::new(8, 280, 80, 22, "Separator...");
        line.set_label_size(12);
        let cell = chosen_line.clone();
        line.set_callback(move |_| {
            if let Some(new) = separator(cell.get()) {
                cell.set(new);
            }
        });
        place
    });
    let ok = form.run(if foot { 312 } else { 210 });
    let style = (in_text.get() || in_note.get()).then(|| in_note.get());
    if !ok && style.is_none() {
        return None;
    }
    let numbering = match PageNumberMethod::from_wpd_code(method.value().max(0) as u8) {
        Some(m) if method.value() < 5 => m.into(),
        _ => NoteNumbering::characters(chars.value().trim().chars()).unwrap_or(now.numbering),
    };
    let options = NoteOptions {
        numbering,
        space_wpu: wpu(&space, 0, 0xFFFF, now.space_wpu),
        keep_together_wpu: wpu(&keep, 0, 0xFFFF, now.keep_together_wpu),
        restart_each_page: restart.map_or(now.restart_each_page, |c| c.value()),
        continued_message: message.map_or(now.continued_message, |c| c.value()),
        below_text: place.map_or(now.below_text, |p| p.chosen() == 0),
        separator: chosen_line.get(),
    };
    Some((options, style))
}
