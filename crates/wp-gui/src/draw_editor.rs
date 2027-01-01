//! WP Draw: the drawing of a picture box, edited with the mouse.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use fltk::app;
use fltk::button::{Button, ReturnButton, ToggleButton};
use fltk::enums::{Color, ColorDepth, Event, FrameType, Key, Shortcut};
use fltk::frame::Frame;
use fltk::menu::{Choice, MenuBar, MenuFlag};
use fltk::prelude::*;
use fltk::window::Window;
use wp_core::native_graphics::Border;
use wp_core::{Document, VectorScene, VectorShape};

use crate::format_forms::Form;
use crate::state::AppState;

/// The page of WP Draw: 11 by 8.5 inches.
const PAGE: (i32, i32) = (13_200, 10_200);
/// Room for the page on the screen, in pixels.
const VIEW: (i32, i32) = (594, 460);
/// Corners of a polygon closer than this end it.
const CLOSE_PX: i32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Text,
    Line,
    Arrow,
    Polygon,
    Rectangle,
    Rounded,
    Ellipse,
    Circle,
}

const TOOLS: [(Tool, &str); 9] = [
    (Tool::Select, "Select"),
    (Tool::Text, "Text"),
    (Tool::Line, "Line"),
    (Tool::Arrow, "Arrow"),
    (Tool::Polygon, "Polygon"),
    (Tool::Rectangle, "Rectangle"),
    (Tool::Rounded, "Rounded Rectangle"),
    (Tool::Ellipse, "Ellipse"),
    (Tool::Circle, "Circle"),
];
/// Widths of lines in the list, in points.
const WIDTHS: [i32; 6] = [1, 2, 3, 5, 8, 12];

/// Line and fill of new shapes.
#[derive(Debug, Clone, Copy)]
struct Look {
    line: Option<[u8; 3]>,
    fill: Option<[u8; 3]>,
    width: i32,
}

/// Left, top, right and bottom.
type Area = [i32; 4];

fn area_of(shape: &VectorShape) -> Area {
    match shape {
        VectorShape::Line { x0, y0, x1, y1, .. } => [*x0.min(x1), *y0.min(y1), *x0.max(x1), *y0.max(y1)],
        VectorShape::Rect { x, y, w, h, .. } => [*x, *y, x + w, y + h],
        VectorShape::Ellipse { cx, cy, rx, ry, .. } => [cx - rx, cy - ry, cx + rx, cy + ry],
        VectorShape::Polygon { points, .. } => points.iter().fold([i32::MAX, i32::MAX, i32::MIN, i32::MIN], |a, p| {
            [a[0].min(p[0]), a[1].min(p[1]), a[2].max(p[0]), a[3].max(p[1])]
        }),
        VectorShape::Text { x, y, text, size_50pt, .. } => {
            let em = (size_50pt / 3) as i32;
            let width = (text.chars().count() as i64 * i64::from(em) * 55 / 100).min(1_000_000) as i32;
            [*x, y - em * 7 / 10, x + width, y + em * 2 / 10]
        }
    }
}

/// Carry every point of a shape from one area to another. Text only moves, and grows with the height.
fn fit(shape: &mut VectorShape, from: Area, to: Area) {
    let along = |v: i32, i: usize| {
        let (old, new) = (i64::from((from[i + 2] - from[i]).max(1)), i64::from(to[i + 2] - to[i]));
        (i64::from(to[i]) + i64::from(v - from[i]) * new / old) as i32
    };
    match shape {
        VectorShape::Line { x0, y0, x1, y1, .. } => {
            (*x0, *y0, *x1, *y1) = (along(*x0, 0), along(*y0, 1), along(*x1, 0), along(*y1, 1));
        }
        VectorShape::Rect { x, y, w, h, .. } => {
            let (a, b) = ([along(*x, 0), along(*y, 1)], [along(*x + *w, 0), along(*y + *h, 1)]);
            (*x, *y) = (a[0].min(b[0]), a[1].min(b[1]));
            (*w, *h) = ((b[0] - a[0]).abs().max(1), (b[1] - a[1]).abs().max(1));
        }
        VectorShape::Ellipse { cx, cy, rx, ry, .. } => {
            let (a, b) = ([along(*cx - *rx, 0), along(*cy - *ry, 1)], [along(*cx + *rx, 0), along(*cy + *ry, 1)]);
            (*cx, *cy) = ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2);
            (*rx, *ry) = (((b[0] - a[0]) / 2).abs().max(1), ((b[1] - a[1]) / 2).abs().max(1));
        }
        VectorShape::Polygon { points, .. } => {
            points.iter_mut().for_each(|p| *p = [along(p[0], 0), along(p[1], 1)]);
        }
        VectorShape::Text { x, y, size_50pt, .. } => {
            let (x_new, y_new) = (along(*x, 0), along(*y, 1));
            let (old, new) = (i64::from((from[3] - from[1]).max(1)), i64::from((to[3] - to[1]).abs()));
            *size_50pt = (i64::from(*size_50pt) * new / old).clamp(100, 36_000) as u32;
            (*x, *y) = (x_new, y_new);
        }
    }
}

/// The shape that a tool draws from one point to another.
fn drawn(tool: Tool, [x0, y0]: [i32; 2], [x1, y1]: [i32; 2], look: Look) -> Option<VectorShape> {
    let (x, y, w, h) = (x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs());
    if w.max(h) < 40 {
        return None;
    }
    let (fill_rgb, stroke_rgb, stroke_wpu) = (look.fill, look.line, look.width);
    Some(match tool {
        Tool::Line | Tool::Arrow => VectorShape::Line {
            x0, y0, x1, y1, stroke_wpu,
            stroke_rgb: look.line.unwrap_or_default(),
            arrow_end: tool == Tool::Arrow,
            dashed: false,
        },
        Tool::Rectangle | Tool::Rounded => {
            let radius_wpu = if tool == Tool::Rounded { w.min(h) / 6 } else { 0 };
            VectorShape::Rect { x, y, w: w.max(1), h: h.max(1), radius_wpu, fill_rgb, stroke_rgb, stroke_wpu }
        }
        Tool::Ellipse => VectorShape::Ellipse {
            cx: x + w / 2, cy: y + h / 2, rx: (w / 2).max(1), ry: (h / 2).max(1), fill_rgb, stroke_rgb, stroke_wpu,
        },
        // From its middle.
        Tool::Circle => {
            let r = (f64::from(w).hypot(f64::from(h)) as i32).max(1);
            VectorShape::Ellipse { cx: x0, cy: y0, rx: r, ry: r, fill_rgb, stroke_rgb, stroke_wpu }
        }
        Tool::Select | Tool::Text | Tool::Polygon => return None,
    })
}

/// What the mouse is doing.
#[derive(Debug, Clone, Copy)]
enum Drag {
    New([i32; 2]),
    Move([i32; 2]),
    /// The corner opposite the one held.
    Size([i32; 2]),
}

struct Editor {
    scene: VectorScene,
    chosen: Option<usize>,
    tool: Tool,
    look: Look,
    drag: Option<Drag>,
    /// Where the mouse is.
    at: [i32; 2],
    corners: Vec<[i32; 2]>,
    undo: Vec<Vec<VectorShape>>,
    redo: Vec<Vec<VectorShape>>,
    pixels: Vec<u8>,
}

impl Editor {
    fn change(&mut self, f: impl FnOnce(&mut Vec<VectorShape>, &mut Option<usize>)) {
        let old = self.scene.shapes.clone();
        f(&mut self.scene.shapes, &mut self.chosen);
        if old != self.scene.shapes {
            self.undo.push(old);
            self.redo.clear();
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
        }
        self.chosen = self.chosen.filter(|i| *i < self.scene.shapes.len());
    }

    fn step(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(shapes) = from.pop() {
            to.push(std::mem::replace(&mut self.scene.shapes, shapes));
            self.chosen = None;
        }
    }

    /// The topmost shape at a place, allowing for `near`.
    fn hit(&self, [x, y]: [i32; 2], near: i32) -> Option<usize> {
        self.scene.shapes.iter().rposition(|s| {
            let a = area_of(s);
            let inside = x >= a[0] - near && x <= a[2] + near && y >= a[1] - near && y <= a[3] + near;
            match s {
                VectorShape::Line { x0, y0, x1, y1, .. } if inside => {
                    let (dx, dy) = (i64::from(x1 - x0), i64::from(y1 - y0));
                    let cross = dx * i64::from(y - y0) - dy * i64::from(x - x0);
                    cross.abs() <= i64::from(near) * ((dx * dx + dy * dy) as u64).isqrt() as i64
                }
                _ => inside,
            }
        })
    }

    /// The area that the chosen shape has, or gets if the mouse is let go now.
    fn moved(&self) -> Option<(usize, Area, Area)> {
        let i = self.chosen?;
        let from = area_of(&self.scene.shapes[i]);
        let [x, y] = self.at;
        let to = match self.drag? {
            Drag::Move([x0, y0]) => [from[0] + x - x0, from[1] + y - y0, from[2] + x - x0, from[3] + y - y0],
            Drag::Size([ox, oy]) => [x.min(ox), y.min(oy), x.max(ox).max(x.min(ox) + 20), y.max(oy).max(y.min(oy) + 20)],
            Drag::New(_) => return None,
        };
        Some((i, from, to))
    }
}

/// Ask for the text of a label.
fn ask_text(now: &str, size: u32) -> Option<(String, u32)> {
    let form = Form::new("Text", 360, 100);
    let text = form.text(60, 12, 280, "Text:", now);
    let points = form.number(60, 42, 50, "Size:", i64::from(size / 50));
    let ok = form.run(76);
    let size = points.value().trim().parse::<u32>().ok().filter(|p| (2..=500).contains(p)).map_or(size, |p| p * 50);
    ok.then(|| (text.value(), size)).filter(|t| !t.0.trim().is_empty())
}

/// The editor. `None`: cancelled.
fn edit(st: &Rc<RefCell<AppState>>, start: VectorScene) -> Option<VectorScene> {
    const LEFT: i32 = 128;
    let (w, h) = (LEFT + VIEW.0 + 12, VIEW.1 + 78);
    let mut win = Window::default().with_size(w, h).with_label("WP Draw");
    win.make_modal(true);
    let mut bar = MenuBar::new(0, 0, w, 26, None);
    let mut buttons: Vec<ToggleButton> = Vec::new();
    for (i, (_, name)) in TOOLS.iter().enumerate() {
        let mut b = ToggleButton::new(6, 34 + 25 * i as i32, LEFT - 14, 24, *name);
        b.set_label_size(12);
        b.set_value(i == 0);
        buttons.push(b);
    }
    let swatch_y = 34 + 25 * TOOLS.len() as i32 + 12;
    let label = |y: i32, text: &str| {
        let mut f = Frame::new(6, y, 40, 22, None);
        f.set_label(text);
        f.set_label_size(12);
    };
    label(swatch_y, "Line:");
    let mut line = Button::new(50, swatch_y, 30, 22, None);
    let mut no_line = Button::new(84, swatch_y, 36, 22, "Off");
    label(swatch_y + 28, "Fill:");
    let mut fill = Button::new(50, swatch_y + 28, 30, 22, None);
    let mut no_fill = Button::new(84, swatch_y + 28, 36, 22, "Off");
    label(swatch_y + 56, "Width:");
    let mut width = Choice::new(50, swatch_y + 56, 70, 22, None);
    width.add_choice(&WIDTHS.map(|p| format!("{p} pt")).join("|"));
    width.set_value(0);
    let (sw, sh) = (start.width_wpu.max(1), start.height_wpu.max(1));
    // WPU for each pixel, in thousandths.
    let scale = (i64::from(sw) * 1000 / i64::from(VIEW.0)).max(i64::from(sh) * 1000 / i64::from(VIEW.1)).max(1);
    let px = move |v: i32| (i64::from(v) * 1000 / scale) as i32;
    let real = move |v: i32| (i64::from(v) * scale / 1000) as i32;
    let mut canvas = Frame::new(LEFT, 34, px(sw).max(20) + 4, px(sh).max(20) + 4, None);
    canvas.set_frame(FrameType::DownBox);
    let mut ok = ReturnButton::new(6, h - 36, 70, 28, "OK");
    let mut cancel = Button::new(84, h - 36, 70, 28, "Cancel");
    win.end();

    let ed = Rc::new(RefCell::new(Editor {
        scene: start,
        chosen: None,
        tool: Tool::Select,
        look: Look { line: Some([0; 3]), fill: Some([255, 255, 255]), width: 17 },
        drag: None,
        at: [0, 0],
        corners: Vec::new(),
        undo: Vec::new(),
        redo: Vec::new(),
        pixels: Vec::new(),
    }));
    let show_look: Rc<dyn Fn()> = {
        let (ed, line, fill) = (ed.clone(), line.clone(), fill.clone());
        Rc::new(move || {
            let look = ed.borrow().look;
            for (b, rgb) in [(&line, look.line), (&fill, look.fill)] {
                let mut b = b.clone();
                let rgb = rgb.map_or(Color::from_rgb(192, 192, 192), |c| Color::from_rgb(c[0], c[1], c[2]));
                b.set_color(rgb);
                b.set_label(if rgb == Color::from_rgb(192, 192, 192) { "x" } else { "" });
                b.redraw();
            }
        })
    };
    show_look();
    let redraw: Rc<dyn Fn()> = {
        let (ed, st, canvas) = (ed.clone(), st.clone(), canvas.clone());
        Rc::new(move || {
            let (w, h) = (canvas.w() - 4, canvas.h() - 4);
            let mut doc = Document::new();
            let none = wp_core::Wpu(0);
            let page = |px: i32| wp_core::Wpu(px * 1200 / 72);
            doc.set_page_geometry(wp_core::PageGeometry {
                width: page(w),
                height: page(h),
                margin_left: none,
                margin_right: none,
                margin_top: none,
                margin_bottom: none,
            });
            if let Some(at) = doc.insert_box_named("Image") {
                doc.set_box_picture(at, Some(&ed.borrow().scene.to_wpg2_bytes()));
                doc.change_box(at, |b| {
                    // In the paragraph: a box on a page keeps to what a printer reaches.
                    (b.general, b.h_flags, b.v_flags, b.wrap) = (0x11, 1, 1, 6);
                    (b.h_offset, b.v_offset) = (0, 0);
                    (b.width, b.height) = ((0, page(w).0 as u16), (0, page(h).0 as u16));
                    // No border, and no room for one.
                    b.border = Some(Border { exact_spacing: true, ..Border::default() });
                });
            }
            ed.borrow_mut().pixels = crate::dialogs::render_box_preview_rgba(st.borrow().renderer(), &doc, w as u32, h as u32);
            canvas.clone().redraw();
        })
    };
    redraw();
    {
        let ed = ed.clone();
        canvas.draw(move |f| {
            let ed = ed.borrow();
            let (x0, y0, w, h) = (f.x() + 2, f.y() + 2, f.w() - 4, f.h() - 4);
            if ed.pixels.len() == (w * h * 4) as usize {
                let _ = fltk::draw::draw_image(&ed.pixels, x0, y0, w, h, ColorDepth::Rgba8);
            }
            fltk::draw::push_clip(x0, y0, w, h);
            fltk::draw::set_draw_color(Color::Black);
            let p = |q: [i32; 2]| (x0 + px(q[0]), y0 + px(q[1]));
            if let (Some(Drag::New(from)), to) = (ed.drag, ed.at) {
                let ((ax, ay), (bx, by)) = (p(from), p(to));
                match ed.tool {
                    Tool::Line | Tool::Arrow => fltk::draw::draw_line(ax, ay, bx, by),
                    _ => fltk::draw::draw_rect(ax.min(bx), ay.min(by), (bx - ax).abs(), (by - ay).abs()),
                }
            }
            for l in ed.corners.windows(2) {
                let ((ax, ay), (bx, by)) = (p(l[0]), p(l[1]));
                fltk::draw::draw_line(ax, ay, bx, by);
            }
            if let Some(last) = ed.corners.last() {
                let ((ax, ay), (bx, by)) = (p(*last), p(ed.at));
                fltk::draw::draw_line(ax, ay, bx, by);
            }
            if let Some(i) = ed.chosen {
                let a = ed.moved().map_or_else(|| area_of(&ed.scene.shapes[i]), |m| m.2);
                let ((ax, ay), (bx, by)) = (p([a[0], a[1]]), p([a[2], a[3]]));
                fltk::draw::draw_rect(ax, ay, (bx - ax).max(1), (by - ay).max(1));
                for (x, y) in [(ax, ay), (bx, ay), (ax, by), (bx, by)] {
                    fltk::draw::draw_rectf(x - 3, y - 3, 7, 7);
                }
            }
            fltk::draw::pop_clip();
        });
    }
    {
        let (ed, redraw) = (ed.clone(), redraw.clone());
        canvas.handle(move |f, ev| {
            let at = [real(app::event_x() - f.x() - 2), real(app::event_y() - f.y() - 2)];
            let near = real(5);
            match ev {
                Event::Push => {
                    let _ = f.take_focus();
                    let mut e = ed.borrow_mut();
                    e.at = at;
                    match e.tool {
                        Tool::Select => {
                            // A corner of the chosen shape, or else a shape.
                            let held = e.chosen.and_then(|i| {
                                let a = area_of(&e.scene.shapes[i]);
                                let corners = [[a[0], a[1]], [a[2], a[1]], [a[0], a[3]], [a[2], a[3]]];
                                let by = |c: &[i32; 2]| (c[0] - at[0]).abs() <= near && (c[1] - at[1]).abs() <= near;
                                corners.iter().position(by).map(|n| corners[3 - n])
                            });
                            e.drag = match held {
                                Some(opposite) => Some(Drag::Size(opposite)),
                                None => {
                                    e.chosen = e.hit(at, near);
                                    e.chosen.map(|_| Drag::Move(at))
                                }
                            };
                            if app::event_clicks() {
                                e.drag = None;
                                let text = e.chosen.and_then(|i| match &e.scene.shapes[i] {
                                    VectorShape::Text { text, size_50pt, .. } => Some((i, text.clone(), *size_50pt)),
                                    _ => None,
                                });
                                drop(e);
                                if let Some((i, old, size)) = text {
                                    if let Some((new, new_size)) = ask_text(&old, size) {
                                        ed.borrow_mut().change(|s, _| {
                                            if let VectorShape::Text { text, size_50pt, .. } = &mut s[i] {
                                                (*text, *size_50pt) = (new, new_size);
                                            }
                                        });
                                        redraw();
                                    }
                                }
                            }
                        }
                        Tool::Text => {
                            drop(e);
                            if let Some((text, size_50pt)) = ask_text("", 1200) {
                                let mut e = ed.borrow_mut();
                                let rgb = e.look.line.unwrap_or_default();
                                e.change(|s, chosen| {
                                    s.push(VectorShape::Text { x: at[0], y: at[1], text, size_50pt, rgb, bold: false });
                                    *chosen = Some(s.len() - 1);
                                });
                                drop(e);
                                redraw();
                            }
                        }
                        Tool::Polygon => {
                            let close = |c: Option<&[i32; 2]>| {
                                c.is_some_and(|c| {
                                    (c[0] - at[0]).abs() <= real(CLOSE_PX) && (c[1] - at[1]).abs() <= real(CLOSE_PX)
                                })
                            };
                            // Twice at the last corner, or at the first one, ends it.
                            if close(e.corners.first()) || close(e.corners.last()) {
                                let points = std::mem::take(&mut e.corners);
                                let look = e.look;
                                if points.len() > 2 {
                                    e.change(|s, chosen| {
                                        s.push(VectorShape::Polygon {
                                            points,
                                            fill_rgb: look.fill,
                                            stroke_rgb: look.line,
                                            stroke_wpu: look.width,
                                        });
                                        *chosen = Some(s.len() - 1);
                                    });
                                }
                                drop(e);
                                redraw();
                            } else {
                                e.corners.push(at);
                            }
                        }
                        _ => {
                            e.chosen = None;
                            e.drag = Some(Drag::New(at));
                        }
                    }
                    f.redraw();
                    true
                }
                Event::Drag | Event::Move => {
                    let mut e = ed.borrow_mut();
                    e.at = at;
                    if e.drag.is_some() || !e.corners.is_empty() {
                        f.redraw();
                    }
                    true
                }
                Event::Released => {
                    let mut e = ed.borrow_mut();
                    e.at = at;
                    if let Some((i, from, to)) = e.moved().filter(|m| m.1 != m.2) {
                        e.change(|s, _| fit(&mut s[i], from, to));
                    } else if let Some(Drag::New(from)) = e.drag {
                        if let Some(shape) = drawn(e.tool, from, at, e.look) {
                            e.change(|s, chosen| {
                                s.push(shape);
                                *chosen = Some(s.len() - 1);
                            });
                        }
                    }
                    e.drag = None;
                    drop(e);
                    redraw();
                    true
                }
                Event::Enter | Event::Focus | Event::Unfocus => true,
                _ => false,
            }
        });
    }
    let choose: Rc<dyn Fn(Tool)> = {
        let (ed, buttons, canvas) = (ed.clone(), buttons.clone(), canvas.clone());
        Rc::new(move |tool| {
            let mut e = ed.borrow_mut();
            (e.tool, e.drag) = (tool, None);
            e.corners.clear();
            buttons.iter().zip(TOOLS).for_each(|(b, t)| b.clone().set_value(t.0 == tool));
            canvas.clone().redraw();
        })
    };
    for (b, (tool, _)) in buttons.iter_mut().zip(TOOLS) {
        let choose = choose.clone();
        b.set_callback(move |_| choose(tool));
    }
    // The look of new shapes, and of the chosen one.
    let set_look: Rc<dyn Fn(Look)> = {
        let (ed, redraw, show_look) = (ed.clone(), redraw.clone(), show_look.clone());
        Rc::new(move |look| {
            let mut e = ed.borrow_mut();
            e.look = look;
            if let Some(i) = e.chosen {
                e.change(|s, _| match &mut s[i] {
                    VectorShape::Line { stroke_rgb, stroke_wpu, .. } => {
                        (*stroke_rgb, *stroke_wpu) = (look.line.unwrap_or(*stroke_rgb), look.width);
                    }
                    VectorShape::Text { rgb, .. } => *rgb = look.line.unwrap_or(*rgb),
                    VectorShape::Rect { fill_rgb, stroke_rgb, stroke_wpu, .. }
                    | VectorShape::Ellipse { fill_rgb, stroke_rgb, stroke_wpu, .. }
                    | VectorShape::Polygon { fill_rgb, stroke_rgb, stroke_wpu, .. } => {
                        (*fill_rgb, *stroke_rgb, *stroke_wpu) = (look.fill, look.line, look.width);
                    }
                });
            }
            drop(e);
            show_look();
            redraw();
        })
    };
    for (button, is_line) in [(&mut line, true), (&mut fill, false)] {
        let (ed, set_look) = (ed.clone(), set_look.clone());
        button.set_callback(move |_| {
            let mut look = ed.borrow().look;
            let now = if is_line { look.line } else { look.fill }.unwrap_or([255; 3]);
            let chosen = fltk::dialog::color_chooser_with_default("Color", fltk::dialog::ColorMode::Byte, (now[0], now[1], now[2]));
            let rgb = Some([chosen.0, chosen.1, chosen.2]);
            *(if is_line { &mut look.line } else { &mut look.fill }) = rgb;
            set_look(look);
        });
    }
    for (button, is_line) in [(&mut no_line, true), (&mut no_fill, false)] {
        let (ed, set_look) = (ed.clone(), set_look.clone());
        button.set_callback(move |_| {
            let mut look = ed.borrow().look;
            *(if is_line { &mut look.line } else { &mut look.fill }) = None;
            set_look(look);
        });
    }
    {
        let (ed, set_look) = (ed.clone(), set_look.clone());
        width.set_callback(move |c| {
            let points = usize::try_from(c.value()).ok().and_then(|i| WIDTHS.get(i)).copied().unwrap_or(1);
            let look = ed.borrow().look;
            set_look(Look { width: points * 1200 / 72, ..look });
        });
    }

    let done = Rc::new(Cell::new(false));
    let close = {
        let (done, win) = (done.clone(), win.clone());
        move |keep: bool| {
            done.set(keep);
            win.clone().hide();
        }
    };
    let (none, ctrl) = (Shortcut::None, Shortcut::Ctrl);
    let (plain, last) = (MenuFlag::Normal, MenuFlag::MenuDivider);
    type Act = fn(&mut Editor);
    let flip = |e: &mut Editor, across: bool| {
        e.change(|s, chosen| {
            let Some(i) = *chosen else { return };
            let a = area_of(&s[i]);
            let turn = |v: i32, n: usize| a[n] + a[n + 2] - v;
            match &mut s[i] {
                VectorShape::Line { x0, y0, x1, y1, .. } => {
                    if across {
                        (*x0, *x1) = (turn(*x0, 0), turn(*x1, 0));
                    } else {
                        (*y0, *y1) = (turn(*y0, 1), turn(*y1, 1));
                    }
                }
                VectorShape::Polygon { points, .. } => points.iter_mut().for_each(|p| {
                    let n = usize::from(!across);
                    p[n] = turn(p[n], n);
                }),
                // The same both ways round.
                VectorShape::Rect { .. } | VectorShape::Ellipse { .. } | VectorShape::Text { .. } => {}
            }
        });
    };
    let acts: [(&str, Shortcut, MenuFlag, Act); 7] = [
        ("&File/C&lear\t", none, last, |e| e.change(|s, _| s.clear())),
        ("&Edit/&Undo\t", ctrl | 'z', plain, |e| e.step(true)),
        ("&Edit/&Redo\t", ctrl | 'y', last, |e| e.step(false)),
        ("&Edit/&Delete\t", Shortcut::from_key(Key::Delete), plain, |e| {
            e.change(|s, chosen| {
                if let Some(i) = chosen.take() {
                    s.remove(i);
                }
            });
        }),
        ("&Edit/Dupl&icate\t", ctrl | 'd', plain, |e| {
            e.change(|s, chosen| {
                let Some(i) = *chosen else { return };
                let (mut copy, from) = (s[i].clone(), area_of(&s[i]));
                fit(&mut copy, from, from.map(|v| v + 300));
                s.push(copy);
                *chosen = Some(s.len() - 1);
            });
        }),
        ("&Arrange/&Front\t", none, plain, |e| {
            e.change(|s, chosen| {
                if let Some(i) = *chosen {
                    let shape = s.remove(i);
                    s.push(shape);
                    *chosen = Some(s.len() - 1);
                }
            });
        }),
        ("&Arrange/&Back\t", none, last, |e| {
            e.change(|s, chosen| {
                if let Some(i) = *chosen {
                    let shape = s.remove(i);
                    s.insert(0, shape);
                    *chosen = Some(0);
                }
            });
        }),
    ];
    for (name, key, flag, act) in acts {
        let (ed, redraw) = (ed.clone(), redraw.clone());
        bar.add(name, key, flag, move |_| {
            act(&mut ed.borrow_mut());
            redraw();
        });
    }
    for (name, across) in [("&Arrange/Flip &Left\\/Right\t", true), ("&Arrange/Flip &Top\\/Bottom\t", false)] {
        let (ed, redraw) = (ed.clone(), redraw.clone());
        bar.add(name, none, plain, move |_| {
            flip(&mut ed.borrow_mut(), across);
            redraw();
        });
    }
    for (tool, name) in TOOLS {
        let choose = choose.clone();
        bar.add(&format!("&Draw/{name}\t"), none, plain, move |_| choose(tool));
    }
    let (keep, drop_all) = (close.clone(), close.clone());
    bar.add("&File/&Cancel\t", none, plain, move |_| drop_all(false));
    bar.add("&File/&Exit and Return\t", none, plain, move |_| keep(true));
    {
        let close = close.clone();
        ok.set_callback(move |_| close(true));
    }
    cancel.set_callback(move |_| close(false));
    win.show();
    while win.shown() {
        app::wait();
    }
    let scene = ed.borrow().scene.clone();
    done.get().then_some(scene)
}

/// Insert > Graphics > Draw Picture: the editor, and a box of WP's Image style with the drawing.
pub fn insert(st: &Rc<RefCell<AppState>>) -> bool {
    let start = VectorScene { width_wpu: PAGE.0, height_wpu: PAGE.1, bg_rgb: None, shapes: Vec::new() };
    let Some(scene) = edit(st, start).filter(|s| !s.shapes.is_empty()) else { return false };
    st.borrow_mut().box_edit_at("Inserted Drawing", |doc| {
        let at = doc.insert_box_named("Image")?;
        doc.set_box_picture(at, Some(&scene.to_wpg2_bytes()));
        Some(at)
    });
    true
}

/// Change the drawing in the box at `at`. `None`: there is none that can be changed.
pub fn change(st: &Rc<RefCell<AppState>>, at: usize) -> Option<bool> {
    let start = st.borrow().document().box_drawing(at)?;
    let Some(new) = edit(st, start.clone()).filter(|new| *new != start) else { return Some(false) };
    st.borrow_mut().box_edit_at("Edited Drawing", |doc| {
        doc.set_box_picture(at, Some(&new.to_wpg2_bytes()));
        Some(at)
    });
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_are_carried_to_another_area() {
        let look = Look { line: Some([0; 3]), fill: None, width: 17 };
        for (tool, _) in TOOLS.iter().filter(|t| !matches!(t.0, Tool::Select | Tool::Text | Tool::Polygon | Tool::Circle)) {
            let mut shape = drawn(*tool, [1000, 2000], [3000, 2600], look).unwrap();
            let from = area_of(&shape);
            assert_eq!(from, [1000, 2000, 3000, 2600], "{tool:?}");
            fit(&mut shape, from, [0, 0, 4000, 300]);
            assert_eq!(area_of(&shape), [0, 0, 4000, 300], "{tool:?}");
        }
        assert!(drawn(Tool::Line, [5, 5], [6, 6], look).is_none());
        let circle = drawn(Tool::Circle, [1000, 1000], [1300, 1400], look).unwrap();
        assert_eq!(area_of(&circle), [500, 500, 1500, 1500]);
    }
}
