//! Hybrid FLTK desktop shell for `wordexact`.
//!
//! Uses `fltk-rs` with the classic Motif-inspired `Base` scheme for menus,
//! window chrome, and status bar, while blitting `wp-render`'s pure-Rust RGBA
//! pixel buffer onto the main document canvas via `fltk::draw::draw_image`.

mod state;

use fltk::app;
use fltk::draw;
use fltk::enums::{Align, ColorDepth, FrameType, Key, Shortcut};
use fltk::frame::Frame;
use fltk::menu::{MenuBar, MenuFlag};
use fltk::prelude::*;
use fltk::window::Window;
use state::AppState;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::{Attribute, Document, Token};
use wp_render::RenderConfig;

const WINDOW_W: i32 = 900;
const WINDOW_H: i32 = 680;
const MENU_H: i32 = 26;
const STATUS_H: i32 = 24;

fn seed_document() -> Document {
    let mut doc = Document::new();
    doc.insert_token(Token::AttrOn(Attribute::Bold));
    doc.insert_str("wordexact");
    doc.insert_token(Token::AttrOff(Attribute::Bold));
    doc.insert_str(" — WordPerfect 8.1 Hybrid UI Scaffold");
    doc.insert_char('\n');
    doc.insert_str("Press Alt+F3 (or View -> Reveal Codes) to toggle the Reveal Codes pane.");
    doc
}

fn main() {
    let app = app::App::default().with_scheme(app::Scheme::Base);

    let canvas_w = WINDOW_W;
    let canvas_h = WINDOW_H - MENU_H - STATUS_H;

    let initial_state = AppState::new(
        seed_document(),
        RenderConfig {
            width_px: canvas_w as u32,
            height_px: canvas_h as u32,
            show_reveal_codes: true,
            ..RenderConfig::default()
        },
    );
    let shared_state = Rc::new(RefCell::new(initial_state));

    let mut wind = Window::default()
        .with_size(WINDOW_W, WINDOW_H)
        .with_label("wordexact — WordPerfect 8.1");
    wind.make_resizable(true);

    let mut menu = MenuBar::new(0, 0, WINDOW_W, MENU_H, "");
    let mut canvas = Frame::new(0, MENU_H, canvas_w, canvas_h, "");
    canvas.set_frame(FrameType::DownBox);

    let mut status_bar = Frame::new(0, WINDOW_H - STATUS_H, WINDOW_W, STATUS_H, "");
    status_bar.set_frame(FrameType::DownBox);
    status_bar.set_align(Align::Left | Align::Inside);
    status_bar.set_label(&shared_state.borrow().status_text());

    // Blit wp-render's RGBA8 pixel buffer directly onto the canvas widget.
    {
        let draw_state = Rc::clone(&shared_state);
        canvas.draw(move |f| {
            let w = f.w().max(1) as u32;
            let h = f.h().max(1) as u32;
            let mut st = draw_state.borrow_mut();
            if st.framebuffer().width() != w || st.framebuffer().height() != h {
                st.resize(w, h);
            }
            let buf = st.framebuffer();
            let _ = draw::draw_image(
                buf.as_bytes(),
                f.x(),
                f.y(),
                buf.width() as i32,
                buf.height() as i32,
                ColorDepth::Rgba8,
            );
        });
    }

    // Classic WordPerfect 8.1 top-level menu bar.
    let noop = |_m: &mut MenuBar| {};
    menu.add("&File/&New", Shortcut::Ctrl | 'n', MenuFlag::Normal, noop);
    menu.add("&File/&Open...", Shortcut::Ctrl | 'o', MenuFlag::Normal, noop);
    menu.add("&File/&Save", Shortcut::Ctrl | 's', MenuFlag::Normal, noop);
    menu.add("&File/&Exit", Shortcut::Ctrl | 'q', MenuFlag::Normal, move |_| {
        app::quit();
    });

    menu.add("&Edit/&Undo", Shortcut::Ctrl | 'z', MenuFlag::Normal, noop);
    menu.add("&Edit/Cu&t", Shortcut::Ctrl | 'x', MenuFlag::Normal, noop);
    menu.add("&Edit/&Copy", Shortcut::Ctrl | 'c', MenuFlag::Normal, noop);
    menu.add("&Edit/&Paste", Shortcut::Ctrl | 'v', MenuFlag::Normal, noop);

    {
        let toggle_state = Rc::clone(&shared_state);
        let mut canvas_handle = canvas.clone();
        let mut status_handle = status_bar.clone();
        menu.add(
            "&View/&Reveal Codes",
            Shortcut::Alt | Shortcut::from_key(Key::F3),
            MenuFlag::Normal,
            move |_| {
                let text = {
                    let mut st = toggle_state.borrow_mut();
                    st.toggle_reveal_codes();
                    st.status_text()
                };
                status_handle.set_label(&text);
                canvas_handle.redraw();
            },
        );
    }

    menu.add("&Insert/&Tab", Shortcut::None, MenuFlag::Normal, noop);
    menu.add("&Format/&Font...", Shortcut::from_key(Key::F9), MenuFlag::Normal, noop);
    menu.add("&Tools/&Spell Check...", Shortcut::None, MenuFlag::Normal, noop);
    menu.add("&Window/&Cascade", Shortcut::None, MenuFlag::Normal, noop);
    menu.add("&Help/&About wordexact...", Shortcut::None, MenuFlag::Normal, noop);

    wind.resizable(&canvas);
    wind.end();
    wind.show();

    app.run().expect("FLTK event loop exited with error");
}
