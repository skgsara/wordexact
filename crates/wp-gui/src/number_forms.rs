//! WP's Page Numbering dialog with its Options and Value dialogs (docs/re/42-menu-gate.md).

use crate::format_forms::{whole, Form};
use crate::page_forms::sheet;
use crate::wp_dialogs;
use fltk::draw;
use fltk::enums::{Align, CallbackTrigger, Color, Font};
use fltk::menu::MenuButton;
use fltk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::{InlineNumberKind, PageNumberMethod, PageNumberPosition, PartNumber, PartNumberOp, RawVariableFunction, Token};

const POSITIONS: [(&str, PageNumberPosition); 9] = [
    ("No Page Numbering", PageNumberPosition::None),
    ("Top Left", PageNumberPosition::TopLeft),
    ("Top Center", PageNumberPosition::TopCenter),
    ("Top Right", PageNumberPosition::TopRight),
    ("Alternating Top", PageNumberPosition::AlternatingTop),
    ("Bottom Left", PageNumberPosition::BottomLeft),
    ("Bottom Center", PageNumberPosition::BottomCenter),
    ("Bottom Right", PageNumberPosition::BottomRight),
    ("Alternating Bottom", PageNumberPosition::AlternatingBottom),
];
const METHODS: [&str; 5] = ["Numbers", "Lowercase Letter", "Uppercase Letter", "Lowercase Roman", "Uppercase Roman"];
/// Page, secondary page, chapter and volume: the order of `methods` and of WP's Value dialog.
const PARTS: [Option<PartNumber>; 4] = [None, Some(PartNumber::SecondaryPage), Some(PartNumber::Chapter), Some(PartNumber::Volume)];
/// How the text of the number names them, and the number of pages.
const MARKS: [&str; 5] = ["[Pg #]", "[SPg #]", "[Chp #]", "[Vol #]", "[Tot Pages #]"];

/// What the dialog is set to.
#[derive(Debug, Clone, PartialEq)]
pub struct PageNumbering {
    pub position: PageNumberPosition,
    pub format: String,
    /// Page, secondary page, chapter, volume, number of pages.
    pub methods: [PageNumberMethod; 5],
    /// The font of the number: face and size in points.
    pub font: Option<(String, f64)>,
    /// *Insert Format and Accompanying Text at Insertion Point*.
    pub insert_format: bool,
    /// Codes of the Value dialog, for the cursor.
    pub values: Vec<Token>,
}

/// The number on a page as `format` writes it.
fn sample(p: &PageNumbering, page: u32) -> String {
    let mut text = p.format.clone();
    for (i, mark) in MARKS.iter().enumerate() {
        text = text.replace(mark, &p.methods[i].format_number(if i == 0 { page } else { 1 }));
    }
    text
}

/// Two pages that face each other, with the number in its place.
fn facing_pages(p: &PageNumbering, x: i32, y: i32, w: i32, h: i32) {
    let page = (w - 14) / 2;
    for (i, left) in [(0, x), (1, x + page + 14)] {
        sheet(left, y, page, h);
        use PageNumberPosition as P;
        let (top, side) = match (p.position, i) {
            (P::None, _) => continue,
            (P::TopLeft, _) | (P::AlternatingTop, 0) => (true, 0),
            (P::TopCenter, _) => (true, 1),
            (P::TopRight, _) | (P::AlternatingTop, _) => (true, 2),
            (P::BottomLeft, _) | (P::AlternatingBottom, 0) => (false, 0),
            (P::BottomCenter, _) => (false, 1),
            (P::BottomRight, _) | (P::AlternatingBottom, _) => (false, 2),
        };
        let align = [Align::Left, Align::Center, Align::Right][side] | Align::Inside | Align::Clip;
        draw::set_draw_color(Color::Black);
        draw::set_font(Font::Helvetica, 11);
        let row = if top { y + 12 } else { y + h - 30 };
        draw::draw_text2(&sample(p, 2 + i).replace('@', "@@"), left + 10, row, page - 24, 14, align);
    }
}

/// WP's Page Numbering dialog.
pub fn page_numbering(now: &PageNumbering, faces: &[String], body: (&str, u32)) -> Option<PageNumbering> {
    let form = Form::new("Page Numbering", 376, 322);
    let state = Rc::new(RefCell::new(now.clone()));
    form.frame(4, 18, 308, 250, "Placement");
    let names: Vec<&str> = POSITIONS.iter().map(|p| p.0).collect();
    let chosen = POSITIONS.iter().position(|p| p.1 == now.position).unwrap_or(0);
    let mut position = form.choice(116, 26, 140, "Position:", &names, chosen);
    form.caption(100, 56, 130, "Sample Facing Pages");
    let picture = {
        let state = Rc::clone(&state);
        form.preview(10, 76, 296, 184, move |x, y, w, h| facing_pages(&state.borrow(), x, y, w, h))
    };
    {
        let (state, mut picture) = (Rc::clone(&state), picture.clone());
        position.set_callback(move |c| {
            state.borrow_mut().position = POSITIONS[c.value().clamp(0, 8) as usize].1;
            picture.redraw();
        });
    }
    let mut font = form.button(318, 6, 52, "Font...");
    let mut options = form.button(318, 32, 52, "Options...");
    let mut value = form.button(318, 58, 52, "Value...");
    {
        let (state, faces, body) = (Rc::clone(&state), faces.to_vec(), (body.0.to_string(), body.1));
        font.set_callback(move |_| {
            let (face, size) = state.borrow().font.clone().map_or(body.clone(), |f| (f.0, (f.1 * 50.0) as u32));
            if let Some(new) = wp_dialogs::show_font_dialog(&faces, &face, size, &[]) {
                state.borrow_mut().font = Some((new.family, new.size_pt));
            }
        });
    }
    {
        let (state, mut picture) = (Rc::clone(&state), picture);
        options.set_callback(move |_| {
            let now = state.borrow().clone();
            if let Some(new) = number_options(&now) {
                *state.borrow_mut() = new;
                picture.redraw();
            }
        });
    }
    {
        let state = Rc::clone(&state);
        value.set_callback(move |_| {
            if let Some(codes) = number_values() {
                state.borrow_mut().values = codes;
            }
        });
    }
    form.run(274).then(|| state.borrow().clone())
}

/// WP's Page Numbering Options dialog.
fn number_options(now: &PageNumbering) -> Option<PageNumbering> {
    let form = Form::new("Page Numbering Options", 390, 450);
    let state = Rc::new(RefCell::new(now.clone()));
    form.frame(4, 18, 380, 144, "Number Type");
    form.note(10, 22, 220, 16, "Format and Accompanying Text:");
    let mut text = form.text(12, 40, 216, "", &now.format);
    let mut insert = MenuButton::new(232, 40, 76, 22, "Insert");
    insert.set_label_size(12);
    insert.set_text_size(12);
    insert.add_choice("Page Number|Secondary Number|Chapter Number|Volume Number|Total Pages");
    let places = [(70, 72, "Page:"), (70, 102, "Secondary:"), (258, 72, "Chapter:"), (258, 102, "Volume:"), (258, 132, "Total Pages:")];
    form.caption(130, 166, 130, "Sample Facing Pages");
    let picture = {
        let state = Rc::clone(&state);
        form.preview(50, 186, 296, 184, move |x, y, w, h| facing_pages(&state.borrow(), x, y, w, h))
    };
    let show = {
        let (state, picture, text) = (Rc::clone(&state), picture.clone(), text.clone());
        move || {
            state.borrow_mut().format = text.value();
            picture.clone().redraw();
        }
    };
    for (i, (x, y, label)) in places.into_iter().enumerate() {
        let mut c = form.choice(x, y, 118, label, &METHODS, usize::from(now.methods[i].to_wpd_code()));
        let (state, show) = (Rc::clone(&state), show.clone());
        c.set_callback(move |c| {
            state.borrow_mut().methods[i] = PageNumberMethod::from_wpd_code(c.value().max(0) as u8).unwrap_or_default();
            show();
        });
    }
    {
        let (mut text, show) = (text.clone(), show.clone());
        insert.set_callback(move |m| {
            let Some(mark) = usize::try_from(m.value()).ok().and_then(|i| MARKS.get(i)) else { return };
            let _ = text.insert(mark);
            show();
        });
    }
    text.set_trigger(CallbackTrigger::Changed);
    text.set_callback(move |_| show());
    let at_cursor = form.check(8, 374, "Insert Format and Accompanying Text at Insertion Point", now.insert_format);
    form.run(402).then(|| {
        let mut out = state.borrow().clone();
        out.insert_format = at_cursor.value();
        out
    })
}

/// WP's Page Numbering Values dialog. Returns the codes that make the changes.
fn number_values() -> Option<Vec<Token>> {
    let form = Form::new("Page Numbering Values", 420, 290);
    let names = ["Page", "Secondary", "Chapter", "Volume"];
    let mut rows = Vec::new();
    for (i, name) in names.into_iter().enumerate() {
        let (x, y) = (4 + 208 * (i as i32 % 2), 18 + 116 * (i as i32 / 2));
        form.frame(x, y, 204, 92, &format!("{name} Settings"));
        let value = form.spin(x + 146, y + 8, 52, &format!("New {name} Number:"), 1, (i64::from(i == 0), 65535));
        form.note(x + 6, y + 32, 138, 30, &format!("Increment/Decrement\nExisting {name} Number:"));
        let change = form.spin(x + 146, y + 36, 52, "", 0, (-100, 100));
        let shown = form.check(x + 6, y + 66, "Insert and Display at Insertion Point", false);
        rows.push((value, change, shown));
    }
    form.run(246).then(|| {
        let mut codes: Vec<RawVariableFunction> = Vec::new();
        let mut shown = Vec::new();
        for (part, (value, change, show)) in PARTS.into_iter().zip(&rows) {
            let n = whole(value, 0, 65535, 1);
            // 1 is what stands there at first: WP writes no code for it.
            if n != 1 {
                codes.push(RawVariableFunction::part_number_code(part, PartNumberOp::Set(n as u16)));
            }
            let by = whole(change, -100, 100, 0);
            let step = if by > 0 { PartNumberOp::Increase } else { PartNumberOp::Decrease };
            codes.extend((0..by.abs()).map(|_| RawVariableFunction::part_number_code(part, step)));
            if show.value() {
                shown.extend(part.map_or(InlineNumberKind::PageNumber, InlineNumberKind::Part).tokens());
            }
        }
        codes.into_iter().map(Token::RawVariable).chain(shown).collect()
    })
}
