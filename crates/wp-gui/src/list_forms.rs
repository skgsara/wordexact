//! Edit > Undo/Redo History and Insert > Symbol, after captures of live WP 8.1 (docs/re/42-menu-gate.md).

use crate::file_actions;
use crate::format_forms::{whole, Form};
use crate::state::AppState;
use fltk::app;
use fltk::button::{Button, ReturnButton};
use fltk::draw;
use fltk::enums::{Align, Color, Event, Font, FrameType, Key};
use fltk::frame::Frame;
use fltk::input::Input;
use fltk::menu::Choice;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wp_core::{wp_charset_info, wp_extended_char_to_unicode, WP_CHARSET_COUNT};

type State = Rc<RefCell<AppState>>;

/// Edit > Undo/Redo History. `after` shows the document after each step; the dialog stays.
pub fn undo_history(state: &State, after: &dyn Fn()) {
    loop {
        let form = Form::new("Undo/Redo History", 320, 230);
        form.note(8, 4, 60, 18, "Undo:");
        form.note(126, 4, 60, 18, "Redo:");
        let (undo_list, redo_list, undo, redo) = {
            let st = state.borrow();
            let (undo, redo) = st.undo_history();
            let can = (!undo.is_empty(), !redo.is_empty());
            let lists = (form.list(8, 24, 112, 148, &undo, 0), form.list(126, 24, 112, 148, &redo, 0));
            (lists.0, lists.1, form.end_button_if(can.0, 246, 24, 66, "Undo"), form.end_button_if(can.1, 246, 50, 66, "Redo"))
        };
        let options = form.end_button(246, 76, 66, "Options...");
        form.run_close(184);
        if undo.get() || redo.get() {
            let list = if redo.get() { redo_list } else { undo_list };
            state.borrow_mut().undo_many(list.value().max(1) as usize, redo.get());
            after();
        } else if options.get() {
            let form = Form::new("Undo/Redo Options", 250, 90);
            let now = state.borrow().preferences().file_menu.undo_items;
            let field = form.spin(180, 14, 62, "Number of Undo/Redo Items:", now.into(), (1, 9999));
            if form.run(48) {
                let n = whole(&field, 1, 9999, now.into()) as u32;
                file_actions::set_prefs(state, move |p| p.undo_items = n);
                state.borrow_mut().limit_undo();
            }
        } else {
            return;
        }
    }
}

/// The font the symbols are shown in. Without Pango a label is drawn from one font only, and
/// most interface fonts lack many of WP's characters; DejaVu Sans has nearly all of them and is
/// on every Debian and Ubuntu. Where it is missing the system picks another.
fn symbol_font() -> Font {
    if cfg!(all(target_os = "linux", feature = "no-pango")) {
        // One of the sixteen faces FLTK names, not used elsewhere in the program.
        Font::set_font(Font::Zapfdingbats, " DejaVu Sans");
        Font::Zapfdingbats
    } else {
        Font::Helvetica
    }
}

thread_local! {
    /// Set and number the dialog was left with.
    static LAST: Cell<(u8, u8)> = const { Cell::new((4, 34)) };
}

const CELL: i32 = 17;

/// WP's Symbols (266 x 402): the sets, the number, and a sheet of 16 by 16. Insert puts the symbol into the
/// text and stays; OK inserts and closes. A double click or Return on the sheet inserts too.
pub fn symbols(insert: Rc<dyn Fn(u8, u8)>) {
    let mut win = Window::default().with_size(292, 424).with_label("Symbols");
    win.make_modal(true);
    let heading = |x: i32, w: i32, h: i32, text: &str| {
        let mut f = Frame::new(x, 18, w, h, None).with_label(text);
        f.set_frame(FrameType::EngravedFrame);
        f.set_align(Align::TopLeft);
        f.set_label_font(Font::HelveticaBold);
        f.set_label_size(12);
    };
    heading(8, 190, 34, "Set");
    heading(206, 78, 34, "Number");
    let mut set = Choice::new(14, 24, 178, 22, None);
    set.set_text_size(12);
    for id in 0..WP_CHARSET_COUNT as u8 {
        set.add_choice(&wp_charset_info(id).map_or_else(|| id.to_string(), |i| i.name.replace('/', "\\/")));
    }
    let mut number = Input::new(212, 24, 66, 22, None);
    number.set_text_size(12);
    let mut title = Frame::new(8, 56, 120, 18, "Symbols:");
    title.set_align(Align::Left | Align::Inside);
    title.set_label_font(Font::HelveticaBold);
    title.set_label_size(12);
    let mut big = Frame::new(140, 54, 144, 20, None);
    big.set_align(Align::Right | Align::Inside);
    big.set_label_font(symbol_font());
    big.set_label_size(14);

    let now = Rc::new(Cell::new(LAST.get()));
    let mut sheet = fltk::button::Button::new(10, 76, 16 * CELL + 1, 16 * CELL + 1, None);
    sheet.set_tooltip("Symbols");
    sheet.visible_focus(false);
    {
        let now = now.clone();
        let font = symbol_font();
        sheet.draw(move |w| {
            let (x, y) = (w.x(), w.y());
            draw::draw_rect_fill(x, y, w.w(), w.h(), Color::White);
            let (set, chosen) = now.get();
            draw::set_font(font, 12);
            for code in 0..=255u8 {
                let (cx, cy) = (x + i32::from(code % 16) * CELL, y + i32::from(code / 16) * CELL);
                let on = code == chosen;
                if on {
                    draw::draw_rect_fill(cx, cy, CELL, CELL, Color::from_rgb(0, 0, 128));
                }
                let shown = wp_extended_char_to_unicode(set, code).filter(|c| !c.is_control() && *c != ' ');
                if let Some(c) = shown {
                    draw::set_draw_color(if on { Color::White } else { Color::Black });
                    draw::draw_text2(c.encode_utf8(&mut [0; 4]), cx, cy, CELL + 1, CELL + 1, Align::Center);
                }
            }
            draw::set_draw_color(Color::from_rgb(150, 150, 150));
            for i in 0..=16 {
                draw::draw_xyline(x, y + i * CELL, x + 16 * CELL);
                draw::draw_yxline(x + i * CELL, y, y + 16 * CELL);
            }
            if app::focus().is_some_and(|f| f.as_widget_ptr() == w.as_widget_ptr()) {
                draw::set_draw_color(Color::Black);
                draw::draw_rect(x, y, w.w(), w.h());
            }
        });
    }
    let show = {
        let (now, mut set, mut number, mut big, mut sheet) = (now.clone(), set.clone(), number.clone(), big.clone(), sheet.clone());
        move |to: (u8, u8), from_field: bool| {
            now.set(to);
            set.set_value(to.0.into());
            if !from_field {
                number.set_value(&format!("{},{}", to.0, to.1));
            }
            big.set_label(&wp_extended_char_to_unicode(to.0, to.1).filter(|c| !c.is_control()).map_or(String::new(), |c| format!("{c}   U+{:04X}", c as u32)));
            sheet.redraw();
        }
    };
    show.clone()(now.get(), false);
    {
        let mut show = show.clone();
        set.set_callback(move |c| {
            let set = c.value().clamp(0, WP_CHARSET_COUNT as i32 - 1) as u8;
            let first = (0..=255).find(|&n| wp_extended_char_to_unicode(set, n).is_some()).unwrap_or(0);
            show((set, first), false);
        });
    }
    {
        // WP takes the number, or a letter itself.
        let mut show = show.clone();
        number.set_trigger(fltk::enums::CallbackTrigger::Changed);
        number.set_callback(move |n| {
            let text = n.value();
            let pair = text.split_once(',').and_then(|(a, b)| Some((a.trim().parse::<u8>().ok()?, b.trim().parse::<u8>().ok()?)));
            if let Some(pair) = pair.filter(|p| usize::from(p.0) < WP_CHARSET_COUNT) {
                show(pair, true);
            }
        });
    }
    let put = {
        let now = now.clone();
        move || {
            let (set, n) = now.get();
            if wp_extended_char_to_unicode(set, n).is_some() {
                LAST.set((set, n));
                insert(set, n);
            }
        }
    };
    {
        let (now, mut show, put) = (now.clone(), show, put.clone());
        sheet.handle(move |w, ev| match ev {
            Event::Push => {
                let _ = w.take_focus();
                let (col, row) = ((app::event_x() - w.x()) / CELL, (app::event_y() - w.y()) / CELL);
                if (0..16).contains(&col) && (0..16).contains(&row) {
                    show((now.get().0, (row * 16 + col) as u8), false);
                    if app::event_clicks() {
                        put();
                    }
                }
                true
            }
            Event::Focus | Event::Unfocus => {
                w.redraw();
                true
            }
            Event::KeyDown => {
                let (set, n) = now.get();
                let step: i32 = match app::event_key() {
                    Key::Left => -1,
                    Key::Right => 1,
                    Key::Up => -16,
                    Key::Down => 16,
                    _ => return false,
                };
                show((set, (i32::from(n) + step).clamp(0, 255) as u8), false);
                true
            }
            _ => false,
        });
    }
    let mut sep = Frame::new(0, 372, 292, 2, None);
    sep.set_frame(FrameType::EngravedFrame);
    let mut ok = Button::new(8, 386, 54, 26, "OK");
    let mut add = ReturnButton::new(74, 386, 72, 26, "Insert");
    let mut close = Button::new(160, 386, 54, 26, "Close");
    let _help = crate::part_dialogs::help_button(230, 386, 54, 26);
    {
        let (put, mut win) = (put.clone(), win.clone());
        ok.set_callback(move |_| {
            put();
            win.hide();
        });
    }
    add.set_callback(move |_| put());
    {
        let mut win = win.clone();
        close.set_callback(move |_| win.hide());
    }
    win.end();
    let _ = number.take_focus();
    let _ = number.set_mark(0);
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    LAST.set(now.get());
}
