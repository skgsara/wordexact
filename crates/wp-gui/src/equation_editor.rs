//! WP's Equation Editor: the palettes, the text of the equation, and how it looks.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use fltk::app;
use fltk::browser::HoldBrowser;
use fltk::button::{Button, ReturnButton};
use fltk::enums::{Align, CallbackTrigger, ColorDepth, Event, FrameType, Key, Shortcut};
use fltk::frame::Frame;
use fltk::menu::{Choice, MenuBar, MenuFlag};
use fltk::prelude::*;
use fltk::text::{TextBuffer, TextEditor, WrapMode};
use fltk::window::Window;
use wp_core::equation::{parse_equation, ACCENTS, ARROWS, COMMANDS, FUNCTIONS, GREEK, GREEK_VARIANTS, LARGE, SYMBOLS};
use wp_core::{Document, PageGeometry, Wpu};

use crate::format_forms::Form;
use crate::state::AppState;

/// An equation with the font that differs from that of the document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Equation {
    pub source: String,
    pub face: Option<String>,
    pub size_50pt: Option<u16>,
    /// Red, green, blue and shade.
    pub color: Option<[u8; 4]>,
}

/// What a click in a palette puts in: the word of the language, and the character for those signs that
/// have one of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sign {
    /// Source that shows the sign.
    shown: &'static str,
    keyword: Option<&'static str>,
    character: Option<char>,
}

const PALETTES: [&str; 8] = ["Commands", "Large", "Symbols", "Greek", "Arrows", "Sets", "Other", "Function"];
/// Signs across in a palette, and the size of each.
const ACROSS: i32 = 8;
const CELL: (i32, i32) = (18, 22);
const ROWS: i32 = 8;

/// What a command does, for the line below the palettes.
fn about(command: &str) -> &'static str {
    match command {
        "OVER" => "Fraction: a OVER b",
        "SUP" => "Superscript: a ^ b or a SUP b",
        "SUB" => "Subscript: a _ b or a SUB b",
        "SQRT" => "Square root: SQRT a",
        "NROOT" => "Another root: NROOT 3 {a}",
        "FROM" => "Limit below: SUM FROM a TO b",
        "TO" => "Limit above: SUM FROM a TO b",
        "LEFT" => "Left sign as high as what it holds: LEFT ( a RIGHT )",
        "RIGHT" => "Right sign as high as what it holds: LEFT ( a RIGHT )",
        "STACK" => "Lines one over the other: STACK {a # b}",
        "STACKALIGN" => "Lines that meet at a sign: STACKALIGN {a & = b # c & = d}",
        "MATRIX" => "Rows and columns: MATRIX {a & b # c & d}",
        "FUNC" => "Upright, like a function: FUNC a",
        "UNDERLINE" => "Line below: UNDERLINE {a}",
        "OVERLINE" => "Line above: OVERLINE {a}",
        "{" => "Start of a group",
        "}" => "End of a group",
        "HORZ" => "To the right, in percent of the size: HORZ 50",
        "VERT" => "Up, in percent of the size: VERT 50",
        "~" => "Space",
        "`" => "Thin space",
        "BINOM" => "Binomial: BINOM a b",
        "&" => "Next column",
        "#" => "Next line",
        "MATFORM" => "How columns stand: MATRIX {MATFORM {ALIGNL & ALIGNR} a & b # c & d}",
        "ALIGNL" => "To the left: ALIGNL a",
        "ALIGNR" => "To the right: ALIGNR a",
        "ALIGNC" => "In the middle: ALIGNC a",
        "PHANTOM" => "The room of something without showing it: PHANTOM a",
        "." => "No sign after LEFT or RIGHT: LEFT . a RIGHT )",
        "\\" => "The next sign or word as it is: \\{",
        "BOLD" => "Bold: BOLD a",
        "ITAL" => "Italic: ITAL a",
        "OVERSM" => "Small fraction: a OVERSM b",
        "BINOMSM" => "Small binomial: BINOMSM a b",
        "LINESPACE" => "Height of lines in percent: LINESPACE 150 STACK {a # b}",
        "LONGDIV" => "Long division: LONGDIV 5 25",
        "LONGDIVS" => "Long division, square: LONGDIVS 5 25",
        "SCALESYM" => "Size of a sign in percent: SCALESYM 150 a",
        _ => "",
    }
}

const SET_NAMES: [&str; 13] = [
    "SETMINUS", "SUBSET", "SUPSET", "SQSUBSET", "SQSUPSET", "IN", "NOTIN", "OWNS", "EMPTYSET", "REAL", "IMAG", "MHO",
    "ANGSTROM",
];

/// The signs of a palette; empty for the lists of words.
fn signs(palette: usize) -> Vec<Sign> {
    let known = |set, n| wp_core::wp_charsets::wp_extended_char_to_unicode(set, n);
    let named = |name: &'static str, character| Sign { shown: name, keyword: Some(name), character };
    let symbol = |s: &(&'static str, u8)| named(s.0, known(6, s.1));
    let dots = |name: &str| name.starts_with("DOTS");
    match PALETTES[palette] {
        "Large" => {
            let plain = ["(", ")", "[", "]"].map(|c| named(c, None));
            let lines = SYMBOLS.iter().filter(|s| matches!(s.0, "LINE" | "DLINE")).map(symbol);
            LARGE.iter().map(|l| named(l.0, None)).chain(plain).chain(lines).collect()
        }
        "Symbols" => {
            let here = |s: &&(&str, u8)| !(SET_NAMES.contains(&s.0) || dots(s.0) || matches!(s.0, "LINE" | "DLINE"));
            SYMBOLS.iter().filter(here).map(symbol).collect()
        }
        "Greek" => {
            let small = GREEK.iter().chain(GREEK_VARIANTS).map(|g| named(g.0, known(8, g.1)));
            let capitals = CAPITALS.iter().zip(GREEK).map(|(name, g)| named(name, known(8, g.1 - 1)));
            small.chain(capitals).collect()
        }
        "Arrows" => {
            let arrow = |n: &u8| {
                let character = known(6, *n)?;
                let shown = ARROW_TEXT.with(|t| *t.borrow_mut().entry(*n).or_insert_with(|| character.to_string().leak()));
                Some(Sign { shown, keyword: None, character: Some(character) })
            };
            ARROWS.iter().filter_map(arrow).collect()
        }
        "Sets" => SYMBOLS.iter().filter(|s| SET_NAMES.contains(&s.0)).map(symbol).collect(),
        "Other" => {
            let accents = ACCENTS.iter().map(|a| Sign { shown: a.0, keyword: Some(a.0), character: None });
            accents.chain(SYMBOLS.iter().filter(|s| dots(s.0)).map(symbol)).collect()
        }
        _ => Vec::new(),
    }
}

thread_local! {
    /// The characters of the arrows as text that lasts; each is made once.
    static ARROW_TEXT: RefCell<std::collections::HashMap<u8, &'static str>> = RefCell::default();
}

const CAPITALS: [&str; 24] = [
    "ALPHA", "BETA", "GAMMA", "DELTA", "EPSILON", "ZETA", "ETA", "THETA", "IOTA", "KAPPA", "LAMBDA", "MU", "NU", "XI",
    "OMICRON", "PI", "RHO", "SIGMA", "TAU", "UPSILON", "PHI", "CHI", "PSI", "OMEGA",
];

/// A blank page of `w` by `h` pixels at the resolution of the previews.
fn page(w: i32, h: i32) -> Document {
    let mut doc = Document::new();
    let real = |v: i32| Wpu(v * 1200 / 72);
    let none = Wpu(0);
    doc.set_page_geometry(PageGeometry {
        width: real(w),
        height: real(h),
        margin_left: none,
        margin_right: none,
        margin_top: none,
        margin_bottom: none,
    });
    doc
}

/// Put an equation at a place of the page, in pixels.
fn put(doc: &mut Document, equation: &Equation, x: i32, y: i32) {
    let text = tokens(&equation.source);
    let Some(at) = doc.insert_box_named("Equation") else { return };
    let real = |v: i32| (v * 1200 / 72) as i16;
    doc.change_box(at, |b| {
        (b.general, b.h_flags, b.v_flags) = (0x10, 0, 0);
        (b.h_offset, b.v_offset) = (real(x), real(y));
        (b.width, b.height, b.wrap) = ((1, 0), (1, 0), 6);
    });
    doc.set_box_source(at, &text, true);
    doc.set_equation_font(at, equation.face.as_deref(), equation.size_50pt, equation.color);
}

type Pixels = Rc<RefCell<Vec<u8>>>;

/// A frame that shows a rendered page, and a mark around the cell of a palette.
fn picture(x: i32, y: i32, w: i32, h: i32, marked: Option<Rc<Cell<usize>>>) -> (Frame, Pixels) {
    let pixels: Pixels = Rc::default();
    let mut frame = Frame::new(x, y, w, h, None);
    frame.set_frame(FrameType::DownBox);
    let shown = pixels.clone();
    frame.draw(move |f| {
        let (w, h) = (f.w() - 4, f.h() - 4);
        if shown.borrow().len() == (w * h * 4) as usize {
            let _ = fltk::draw::draw_image(&shown.borrow(), f.x() + 2, f.y() + 2, w, h, ColorDepth::Rgba8);
        }
        if let Some(at) = &marked {
            let (column, row) = (at.get() as i32 % ACROSS, at.get() as i32 / ACROSS);
            fltk::draw::set_draw_color(fltk::enums::Color::Black);
            fltk::draw::draw_rect(f.x() + 2 + column * CELL.0, f.y() + 2 + row * CELL.1, CELL.0, CELL.1);
        }
    });
    (frame, pixels)
}

/// Equation > the font of the equation: face, size and color.
fn font_dialog(now: &Equation, faces: &[String]) -> Option<Equation> {
    let form = Form::new("Equation Font", 330, 130);
    let mut names = vec!["<Document Font>"];
    names.extend(faces.iter().map(String::as_str));
    let at = now.face.as_ref().and_then(|f| names.iter().position(|n| n.eq_ignore_ascii_case(f))).unwrap_or(0);
    let face = form.choice(100, 12, 220, "Font Face:", &names, at);
    let size = form.text(100, 42, 60, "Font Size:", &now.size_50pt.map_or(String::new(), |s| (f64::from(s) / 50.0).to_string()));
    form.note(170, 42, 150, 20, "(empty: document)");
    let touched = Rc::new(Cell::new(now.color.is_some()));
    let color = form.color_button(100, 74, "Color:");
    let color = crate::border_forms::swatch(color, now.color.unwrap_or([0, 0, 0, 100]), touched.clone());
    if !form.run(104) {
        return None;
    }
    let typed = size.value().trim().replace(',', ".").parse::<f64>().ok().filter(|v| (1.0..=720.0).contains(v));
    Some(Equation {
        source: now.source.clone(),
        face: usize::try_from(face.value() - 1).ok().and_then(|i| faces.get(i)).cloned(),
        size_50pt: if size.value().trim().is_empty() { None } else { typed.map(|v| (v * 50.0) as u16).or(now.size_50pt) },
        color: touched.get().then(|| color.get()),
    })
}

/// The editor. `None`: cancelled.
pub fn edit(st: &Rc<RefCell<AppState>>, start: &Equation) -> Option<Equation> {
    let (faces, mut default_face) = (st.borrow().font_faces(), String::new());
    if let Some((face, _)) = st.borrow().document().wpd_prefix().and_then(|p| p.initial_layout_face()) {
        default_face = face.to_string();
    }
    let render = {
        let st = st.clone();
        Rc::new(move |doc: &Document, w: i32, h: i32| {
            crate::dialogs::render_box_preview_rgba(st.borrow().renderer(), doc, w as u32, h as u32)
        })
    };
    const W: i32 = 660;
    const H: i32 = 430;
    const LEFT: i32 = 158;
    let mut win = Window::default().with_size(W, H).with_label("Equation Editor");
    win.make_modal(true);
    let mut bar = MenuBar::new(0, 0, W, 26, None);
    let mut palette = Choice::new(28, 34, 104, 24, None);
    palette.add_choice(&PALETTES.join("|"));
    palette.set_value(0);
    let mut list = HoldBrowser::new(6, 64, LEFT - 12, 196, None);
    let chosen = Rc::new(Cell::new(0usize));
    let (mut grid, grid_pixels) = picture(6, 64, ACROSS * CELL.0 + 4, ROWS * CELL.1 + 4, Some(chosen.clone()));
    grid.hide();
    let mut keyword = Button::new(6, 268, 66, 24, "Keyword");
    let mut symbol = Button::new(LEFT - 72, 268, 66, 24, "Symbol");
    let mut buffer = TextBuffer::default();
    buffer.set_text(&start.source);
    let mut text = TextEditor::new(LEFT, 34, W - LEFT - 6, 124, None);
    text.set_buffer(buffer.clone());
    text.wrap_mode(WrapMode::AtBounds, 0);
    text.set_insert_position(buffer.length());
    let (preview, preview_pixels) = picture(LEFT, 166, W - LEFT - 6, 190, None);
    let mut line = Frame::new(6, 362, W - 12, 22, None);
    line.set_frame(FrameType::ThinDownBox);
    line.set_align(Align::Left | Align::Inside);
    let mut ok = ReturnButton::new(6, H - 36, 70, 28, "OK");
    let mut cancel = Button::new(84, H - 36, 70, 28, "Cancel");
    win.end();

    let font = Rc::new(RefCell::new(start.clone()));
    let redisplay: Rc<dyn Fn()> = {
        let (font, buffer, pixels, render) = (font.clone(), buffer.clone(), preview_pixels, render.clone());
        let (preview, line) = (preview.clone(), line.clone());
        Rc::new(move || {
            let equation = Equation { source: buffer.text(), ..font.borrow().clone() };
            let (w, h) = (preview.w() - 4, preview.h() - 4);
            let mut doc = page(w, h);
            let equation = Equation { face: equation.face.or(Some(default_face.clone()).filter(|f| !f.is_empty())), ..equation };
            put(&mut doc, &equation, 8, 8);
            *pixels.borrow_mut() = render(&doc, w, h);
            preview.clone().redraw();
            let problem = parse_equation(&equation.source).err().map(|e| e.to_string());
            line.clone().set_label(&problem.unwrap_or_default());
        })
    };
    redisplay();
    {
        let redisplay = redisplay.clone();
        text.set_trigger(CallbackTrigger::Changed);
        buffer.add_modify_callback(move |_, added, deleted, _, _| {
            if added > 0 || deleted > 0 {
                redisplay();
            }
        });
    }

    // The palettes.
    let shown: Rc<RefCell<Vec<Sign>>> = Rc::default();
    let select: Rc<dyn Fn()> = {
        let (palette, list, shown, chosen) = (palette.clone(), list.clone(), shown.clone(), chosen.clone());
        let (line, keyword, symbol, grid) = (line.clone(), keyword.clone(), symbol.clone(), grid.clone());
        Rc::new(move || {
            let sign = shown.borrow().get(chosen.get()).copied();
            let words = matches!(palette.value(), 0 | 7);
            let says = if words { list.text(list.value()).unwrap_or_default() } else { String::new() };
            let says = match sign {
                Some(s) => s.keyword.unwrap_or("This sign has no name: Symbol puts it in.").to_string(),
                None if palette.value() == 0 => about(says.split(' ').next().unwrap_or_default()).to_string(),
                None => says,
            };
            line.clone().set_label(&says);
            let set = |b: &Button, on: bool| if on { b.clone().activate() } else { b.clone().deactivate() };
            set(&keyword, words || sign.is_some_and(|s| s.keyword.is_some()));
            set(&symbol, sign.is_some_and(|s| s.character.is_some()));
            grid.clone().redraw();
        })
    };
    let change: Rc<dyn Fn()> = {
        let (palette, list, grid, shown, chosen) =
            (palette.clone(), list.clone(), grid.clone(), shown.clone(), chosen.clone());
        let (select, pixels) = (select.clone(), grid_pixels);
        Rc::new(move || {
            let (mut list, mut grid) = (list.clone(), grid.clone());
            let all = signs(palette.value().max(0) as usize);
            chosen.set(0);
            if all.is_empty() {
                list.clear();
                for word in if palette.value() == 0 { COMMANDS } else { FUNCTIONS } {
                    let text = match *word {
                        "SUP" => "SUP or ^",
                        "SUB" => "SUB or _",
                        word => word,
                    };
                    list.add(text);
                }
                list.select(1);
                grid.hide();
                list.show();
            } else {
                let (w, h) = (grid.w() - 4, grid.h() - 4);
                let mut doc = page(w, h);
                for (i, s) in all.iter().enumerate() {
                    let (x, y) = (i as i32 % ACROSS * CELL.0, i as i32 / ACROSS * CELL.1);
                    // A sign over a letter needs one.
                    let over = palette.value() == 6 && s.character.is_none();
                    let source = if over { format!("a {}", s.shown) } else { s.shown.to_string() };
                    let size_50pt = if palette.value() == 1 { Some(450) } else { Some(600) };
                    let equation = Equation { source, size_50pt, ..Equation::default() };
                    put(&mut doc, &equation, x + 1, y + 2);
                }
                *pixels.borrow_mut() = render(&doc, w, h);
                list.hide();
                grid.show();
            }
            *shown.borrow_mut() = all;
            select();
        })
    };
    change();
    {
        let change = change.clone();
        palette.set_callback(move |_| change());
    }
    let insert: Rc<dyn Fn(bool)> = {
        let (list, shown, chosen, buffer, text) =
            (list.clone(), shown.clone(), chosen.clone(), buffer.clone(), text.clone());
        Rc::new(move |as_character| {
            let sign = shown.borrow().get(chosen.get()).copied();
            let word = match sign {
                Some(s) if as_character => s.character.map(String::from),
                Some(s) => s.keyword.map(|k| format!("{k} ")),
                None => list.text(list.value()).map(|t| format!("{} ", t.split(' ').next().unwrap_or_default())),
            };
            let Some(mut word) = word else { return };
            let at = text.insert_position();
            // Words run together otherwise.
            let before = buffer.text().get(..at.max(0) as usize).is_some_and(|b| b.ends_with(char::is_alphanumeric));
            if before && word.starts_with(char::is_alphanumeric) {
                word.insert(0, ' ');
            }
            let (mut buffer, mut text) = (buffer.clone(), text.clone());
            buffer.insert(at, &word);
            text.set_insert_position(at + word.len() as i32);
            let _ = text.take_focus();
        })
    };
    {
        let (select, insert) = (select.clone(), insert.clone());
        list.set_callback(move |_| {
            select();
            if app::event_clicks() {
                insert(false);
            }
        });
    }
    {
        let (shown, chosen, select, insert) = (shown.clone(), chosen.clone(), select.clone(), insert.clone());
        grid.handle(move |f, ev| {
            if ev != Event::Push {
                return false;
            }
            let (x, y) = (app::event_x() - f.x() - 2, app::event_y() - f.y() - 2);
            let (column, row) = (x.max(0) / CELL.0, y.max(0) / CELL.1);
            let at = (row * ACROSS + column) as usize;
            if column < ACROSS && at < shown.borrow().len() {
                chosen.set(at);
                select();
                if app::event_clicks() {
                    let named = shown.borrow()[at].keyword.is_some();
                    insert(!named);
                }
            }
            true
        });
    }
    {
        let insert = insert.clone();
        keyword.set_callback(move |_| insert(false));
    }
    symbol.set_callback(move |_| insert(true));

    // The menus.
    let done = Rc::new(Cell::new(false));
    let close = {
        let (done, win) = (done.clone(), win.clone());
        move |keep: bool| {
            done.set(keep);
            win.clone().hide();
        }
    };
    let none = Shortcut::None;
    let (ctrl, plain, last) = (Shortcut::Ctrl, MenuFlag::Normal, MenuFlag::MenuDivider);
    {
        let text = text.clone();
        bar.add("&File/&Insert File...\t", none, plain, move |_| {
            let Some(path) = crate::dialogs::choose_text_file(false) else { return };
            match std::fs::read_to_string(&path) {
                Ok(t) => text.insert(&t),
                Err(e) => crate::dialogs::show_error_dialog(&format!("{}: {e}", path.display())),
            }
        });
    }
    {
        let buffer = buffer.clone();
        bar.add("&File/Save &As...\t", Shortcut::from_key(Key::F3), last, move |_| {
            let Some(path) = crate::dialogs::choose_text_file(true) else { return };
            if let Err(e) = std::fs::write(&path, buffer.text()) {
                crate::dialogs::show_error_dialog(&format!("{}: {e}", path.display()));
            }
        });
    }
    let (keep, drop) = (close.clone(), close.clone());
    bar.add("&File/&Cancel\t", none, plain, move |_| drop(false));
    bar.add("&File/C&lose\t", none, plain, move |_| keep(true));
    type Act = fn(&mut TextEditor);
    let edits: [(&str, char, MenuFlag, Act); 6] = [
        ("&Edit/&Undo\t", 'z', plain, |t| t.undo()),
        ("&Edit/&Redo\t", 'y', last, |t| t.redo()),
        ("&Edit/Cu&t\t", 'x', plain, |t| t.cut()),
        ("&Edit/&Copy\t", 'c', plain, |t| t.copy()),
        ("&Edit/&Paste\t", 'v', last, |t| t.paste()),
        ("&Edit/Select &All\t", 'a', plain, |t| {
            if let Some(mut b) = t.buffer() {
                b.select(0, b.length());
            }
        }),
    ];
    for (name, key, flag, act) in edits {
        let mut text = text.clone();
        bar.add(name, ctrl | key, flag, move |_| act(&mut text));
    }
    {
        let redisplay = redisplay.clone();
        bar.add("&View/&Redisplay\t", ctrl | Key::F3, plain, move |_| redisplay());
    }
    {
        let (font, redisplay) = (font.clone(), redisplay.clone());
        bar.add("F&ont/&Equation Font...\t", none, plain, move |_| {
            let now = font.borrow().clone();
            if let Some(new) = font_dialog(&now, &faces) {
                *font.borrow_mut() = new;
                redisplay();
            }
        });
    }
    {
        let text = text.clone();
        bar.add("F&ont/&Symbol...\t", ctrl | 'w', plain, move |_| {
            let text = text.clone();
            crate::dialogs::show_wp_chars_dialog(Rc::new(move |set, n| {
                if let Some(c) = wp_core::wp_charsets::wp_extended_char_to_unicode(set, n) {
                    text.clone().insert(&c.to_string());
                }
            }));
        });
    }
    {
        let close = close.clone();
        ok.set_callback(move |_| close(true));
    }
    cancel.set_callback(move |_| close(false));
    win.show();
    let _ = text.take_focus();
    while win.shown() {
        app::wait();
    }
    let equation = Equation { source: buffer.text(), ..font.borrow().clone() };
    done.get().then_some(equation)
}

/// Insert > Equation: the editor, and a box for what was written.
pub fn insert(st: &Rc<RefCell<AppState>>) -> bool {
    let Some(new) = edit(st, &Equation::default()).filter(|e| !e.source.trim().is_empty()) else { return false };
    let text = tokens(&new.source);
    st.borrow_mut().box_edit_at("Inserted Equation", |doc| {
        let at = doc.insert_box_named("Inline Equation")?;
        doc.set_box_source(at, &text, true);
        doc.set_equation_font(at, new.face.as_deref(), new.size_50pt, new.color);
        Some(at)
    });
    true
}

/// The editor for the equation of a box.
pub fn change(st: &Rc<RefCell<AppState>>, at: usize) -> bool {
    let start = {
        let st = st.borrow();
        let Some(b) = st.document().box_at(at) else { return false };
        Equation {
            source: st.document().part_text(at).map(|p| p.1).unwrap_or_default(),
            face: st.document().equation_face(&b),
            size_50pt: Some(b.equation_size).filter(|s| *s > 0),
            color: b.equation_color,
        }
    };
    let Some(new) = edit(st, &start).filter(|new| *new != start) else { return false };
    st.borrow_mut().box_edit_at("Edited Equation", |doc| {
        if new.source != start.source && !doc.set_part_text(at, &new.source) {
            doc.set_box_source(at, &tokens(&new.source), true);
        }
        if (&new.face, new.size_50pt, new.color) != (&start.face, start.size_50pt, start.color) {
            doc.set_equation_font(at, new.face.as_deref(), new.size_50pt, new.color);
        }
        Some(at)
    });
    true
}

fn tokens(source: &str) -> Vec<wp_core::Token> {
    source.chars().map(|c| if c == '\n' { wp_core::Token::HardReturn } else { wp_core::Token::Char(c) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sign_of_the_palettes_is_one_the_language_knows() {
        let mut count = 0;
        for (i, name) in PALETTES.iter().enumerate() {
            for s in signs(i) {
                let source = if *name == "Other" && s.character.is_none() { format!("a {}", s.shown) } else { s.shown.into() };
                let node = parse_equation(&source);
                assert!(node.is_ok(), "{name} {source}: {node:?}");
                // A word the language does not know would be a variable.
                assert!(!format!("{node:?}").contains("italic: true") || *name == "Other", "{name} {source}");
                assert!(s.keyword.is_some() || s.character.is_some());
                count += 1;
            }
            assert!(signs(i).len() <= (ACROSS * ROWS) as usize);
        }
        assert!(count > 200, "{count}");
        for c in COMMANDS {
            assert!(!about(c).is_empty(), "{c}");
        }
    }
}
