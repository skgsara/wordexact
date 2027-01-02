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
use wp_core::drawing::Area;
use wp_core::{Document, VectorScene, VectorShape};

use crate::format_forms::Form;
use crate::state::AppState;

/// The page of WP Draw: 11 by 8.5 inches.
const PAGE: (i32, i32) = (13_200, 10_200);
/// Room for the page on the screen, in pixels.
const VIEW: (i32, i32) = (594, 470);
/// Corners of a polygon closer than this end it.
const CLOSE_PX: i32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Text,
    Curve,
    ClosedCurve,
    Freehand,
    Line,
    Arrow,
    Polygon,
    Rectangle,
    Rounded,
    Ellipse,
    Arc,
    Circle,
}

const TOOLS: [(Tool, &str); 13] = [
    (Tool::Select, "Select"),
    (Tool::Text, "Text"),
    (Tool::Curve, "Curve"),
    (Tool::ClosedCurve, "Closed Curve"),
    (Tool::Freehand, "Freehand"),
    (Tool::Line, "Line"),
    (Tool::Arrow, "Arrow"),
    (Tool::Polygon, "Polygon"),
    (Tool::Rectangle, "Rectangle"),
    (Tool::Rounded, "Rounded Rectangle"),
    (Tool::Ellipse, "Ellipse"),
    (Tool::Arc, "Elliptical Arc"),
    (Tool::Circle, "Circle"),
];

impl Tool {
    /// Drawn by clicking point after point; a double click ends it.
    fn by_points(self) -> bool {
        matches!(self, Self::Curve | Self::ClosedCurve | Self::Line | Self::Polygon)
    }
}

/// Widths of lines in the list, in points. WP Draw starts with the thinnest line there is.
const WIDTHS: [i32; 7] = [0, 1, 2, 3, 5, 8, 12];

/// Line and fill of new shapes.
#[derive(Debug, Clone, Copy)]
struct Look {
    line: Option<[u8; 3]>,
    fill: Option<[u8; 3]>,
    width: i32,
    dash: u8,
}

/// The shape that a tool draws from one point to another.
fn drawn(tool: Tool, [x0, y0]: [i32; 2], [x1, y1]: [i32; 2], look: Look) -> Option<VectorShape> {
    let (x, y, w, h) = (x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs());
    if w.max(h) < 40 {
        return None;
    }
    let (fill_rgb, stroke_rgb, stroke_wpu, dash) = (look.fill, look.line, look.width, look.dash);
    Some(match tool {
        Tool::Line | Tool::Arrow => VectorShape::Line {
            x0, y0, x1, y1, stroke_wpu,
            stroke_rgb: look.line.unwrap_or_default(),
            arrow_end: tool == Tool::Arrow,
            dash,
        },
        Tool::Rectangle | Tool::Rounded => {
            let radius_wpu = if tool == Tool::Rounded { w.min(h) / 6 } else { 0 };
            VectorShape::Rect { x, y, w: w.max(1), h: h.max(1), radius_wpu, fill_rgb, stroke_rgb, stroke_wpu, dash }
        }
        Tool::Ellipse => VectorShape::Ellipse {
            cx: x + w / 2, cy: y + h / 2, rx: (w / 2).max(1), ry: (h / 2).max(1), fill_rgb, stroke_rgb, stroke_wpu, dash,
        },
        // A quarter of an ellipse that leaves the first point level and reaches the last one upright, as in WP.
        Tool::Arc => {
            let (left, up) = (x1 < x0, y1 < y0);
            let start_deg10 = match (left, up) {
                (false, true) => 2700,
                (true, true) => 1800,
                (true, false) => 900,
                (false, false) => 0,
            };
            VectorShape::Arc {
                cx: x0, cy: y1, rx: w.max(1), ry: h.max(1), start_deg10, end_deg10: start_deg10 + 900, pie: false, fill_rgb: None,
                stroke_rgb, stroke_wpu, dash,
            }
        }
        // From its middle.
        Tool::Circle => {
            let r = (f64::from(w).hypot(f64::from(h)) as i32).max(1);
            VectorShape::Ellipse { cx: x0, cy: y0, rx: r, ry: r, fill_rgb, stroke_rgb, stroke_wpu, dash }
        }
        Tool::Select | Tool::Text | Tool::Polygon | Tool::Curve | Tool::ClosedCurve | Tool::Freehand => return None,
    })
}

/// The shape of a tool that is drawn by points.
fn through(tool: Tool, points: Vec<[i32; 2]>, look: Look) -> Option<VectorShape> {
    let (fill_rgb, stroke_rgb, stroke_wpu, dash) = (look.fill, look.line, look.width, look.dash);
    let line = look.line.unwrap_or_default();
    match (tool, points.len()) {
        (Tool::Curve | Tool::ClosedCurve, 2..) => {
            let closed = tool == Tool::ClosedCurve && points.len() > 2;
            VectorShape::curve_through(&points, closed, fill_rgb, Some(line), stroke_wpu, dash)
        }
        (Tool::Polygon, 3..) => Some(VectorShape::Polygon { points, fill_rgb, stroke_rgb, stroke_wpu, dash }),
        (Tool::Line, 2) => {
            let ([x0, y0], [x1, y1]) = (points[0], points[1]);
            Some(VectorShape::Line { x0, y0, x1, y1, stroke_rgb: line, stroke_wpu, arrow_end: false, dash })
        }
        (Tool::Line | Tool::Freehand, 2..) => Some(VectorShape::Polyline { points, stroke_rgb: line, stroke_wpu, dash }),
        _ => None,
    }
}

/// What the mouse is doing.
#[derive(Debug, Clone, Copy)]
enum Drag {
    New([i32; 2]),
    Move([i32; 2]),
    /// The corner opposite the one held.
    Size([i32; 2]),
    /// Turning, from this place of the mouse.
    Turn([i32; 2]),
    /// An area whose shapes are to be chosen.
    Choose([i32; 2]),
}

struct Editor {
    scene: VectorScene,
    /// The chosen shapes, in their order.
    chosen: Vec<usize>,
    /// The corners of the chosen shapes turn them.
    turning: bool,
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
    fn change(&mut self, f: impl FnOnce(&mut Vec<VectorShape>, &mut Vec<usize>)) {
        let old = self.scene.shapes.clone();
        f(&mut self.scene.shapes, &mut self.chosen);
        if old != self.scene.shapes {
            self.undo.push(old);
            self.redo.clear();
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
        }
        let count = self.scene.shapes.len();
        self.chosen.retain(|i| *i < count);
        self.chosen.sort_unstable();
    }

    fn step(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(shapes) = from.pop() {
            to.push(std::mem::replace(&mut self.scene.shapes, shapes));
            self.chosen.clear();
        }
    }

    /// Put a new shape on top and choose it.
    fn add(&mut self, shape: Option<VectorShape>) {
        let Some(shape) = shape else { return };
        self.change(|s, chosen| {
            s.push(shape);
            *chosen = vec![s.len() - 1];
        });
    }

    /// The area of the chosen shapes together.
    fn chosen_area(&self) -> Option<Area> {
        let areas = self.chosen.iter().filter_map(|i| self.scene.shapes.get(*i)).map(VectorShape::area);
        areas.reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
    }

    /// The topmost shape at a place, allowing for `near`.
    fn hit(&self, at: [i32; 2], near: i32) -> Option<usize> {
        self.scene.shapes.iter().rposition(|s| hits(s, at, near))
    }

    /// The area that the chosen shapes have, and the one they get if the mouse is let go now.
    fn moved(&self) -> Option<(Area, Area)> {
        let from = self.chosen_area()?;
        let [x, y] = self.at;
        let to = match self.drag? {
            Drag::Move([x0, y0]) => [from[0] + x - x0, from[1] + y - y0, from[2] + x - x0, from[3] + y - y0],
            Drag::Size([ox, oy]) => [x.min(ox), y.min(oy), x.max(ox).max(x.min(ox) + 20), y.max(oy).max(y.min(oy) + 20)],
            Drag::New(_) | Drag::Turn(_) | Drag::Choose(_) => return None,
        };
        Some((from, to))
    }

    /// The middle and the angle by which the mouse turns the chosen shapes, in tenths of a degree.
    fn turn(&self) -> Option<([i32; 2], i32)> {
        let Some(Drag::Turn(from)) = self.drag else { return None };
        let a = self.chosen_area()?;
        let middle = [(a[0] + a[2]) / 2, (a[1] + a[3]) / 2];
        let angle = |p: [i32; 2]| f64::from(middle[1] - p[1]).atan2(f64::from(p[0] - middle[0])).to_degrees() * 10.0;
        Some((middle, ((angle(self.at) - angle(from)).round() as i32).rem_euclid(3600)))
    }
}

/// Whether a shape is hit: an open line on its way, others within their area.
fn hits(shape: &VectorShape, [x, y]: [i32; 2], near: i32) -> bool {
    let a = shape.area();
    let inside = x >= a[0] - near && x <= a[2] + near && y >= a[1] - near && y <= a[3] + near;
    let open = match shape {
        VectorShape::Line { .. } | VectorShape::Polyline { .. } | VectorShape::Arc { pie: false, .. } | VectorShape::Curve { closed: false, .. } => true,
        VectorShape::Group { shapes } => return inside && shapes.iter().any(|s| hits(s, [x, y], near)),
        _ => false,
    };
    inside && (!open || shape.outline().windows(2).any(|l| {
        let (dx, dy) = (f64::from(l[1][0] - l[0][0]), f64::from(l[1][1] - l[0][1]));
        let (px, py) = (f64::from(x - l[0][0]), f64::from(y - l[0][1]));
        let t = ((px * dx + py * dy) / (dx * dx + dy * dy).max(1.0)).clamp(0.0, 1.0);
        (px - t * dx).hypot(py - t * dy) <= f64::from(near)
    }))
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
    let mut width = Choice::new(50, swatch_y + 56, 70, 22, "Width:");
    width.set_label_size(12);
    width.add_choice(&WIDTHS.map(|p| if p == 0 { "Thin".to_string() } else { format!("{p} pt") }).join("|"));
    width.set_value(0);
    let mut dash = Choice::new(50, swatch_y + 84, 70, 22, "Style:");
    dash.set_label_size(12);
    dash.set_tooltip("The pattern of the line, with the numbers of WordPerfect");
    let names: Vec<String> = (0..wp_core::draw_object::DASH_STYLES).map(|n| if n == 0 { "Solid".into() } else { format!("Dash {n}") }).collect();
    dash.add_choice(&names.join("|"));
    dash.set_value(0);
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
        chosen: Vec::new(),
        turning: false,
        tool: Tool::Select,
        // What WP Draw starts with.
        look: Look { line: Some([0; 3]), fill: Some([0, 0, 255]), width: 1, dash: 0 },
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
            if let (Some(Drag::New(from) | Drag::Choose(from)), to) = (ed.drag, ed.at) {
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
            if let Some(last) = ed.corners.last().filter(|_| ed.tool != Tool::Freehand) {
                let ((ax, ay), (bx, by)) = (p(*last), p(ed.at));
                fltk::draw::draw_line(ax, ay, bx, by);
            }
            if let Some((middle, angle)) = ed.turn() {
                for shape in ed.chosen.iter().filter_map(|i| ed.scene.shapes.get(*i)) {
                    let points = shape.turned(middle, angle).outline();
                    for l in points.windows(2) {
                        let ((ax, ay), (bx, by)) = (p(l[0]), p(l[1]));
                        fltk::draw::draw_line(ax, ay, bx, by);
                    }
                }
            } else if let Some(a) = ed.moved().map(|m| m.1).or_else(|| ed.chosen_area()) {
                let ((ax, ay), (bx, by)) = (p([a[0], a[1]]), p([a[2], a[3]]));
                fltk::draw::draw_rect(ax, ay, (bx - ax).max(1), (by - ay).max(1));
                for (x, y) in [(ax, ay), (bx, ay), (ax, by), (bx, by)] {
                    if ed.turning {
                        fltk::draw::draw_pie(x - 4, y - 4, 9, 9, 0.0, 360.0);
                    } else {
                        fltk::draw::draw_rectf(x - 3, y - 3, 7, 7);
                    }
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
                            // A corner of the chosen shapes, or else a shape.
                            let held = e.chosen_area().and_then(|a| {
                                let corners = [[a[0], a[1]], [a[2], a[1]], [a[0], a[3]], [a[2], a[3]]];
                                let by = |c: &[i32; 2]| (c[0] - at[0]).abs() <= near && (c[1] - at[1]).abs() <= near;
                                corners.iter().position(by).map(|n| corners[3 - n])
                            });
                            let hit = e.hit(at, near);
                            e.drag = match (held, hit) {
                                (Some(_), _) if e.turning => Some(Drag::Turn(at)),
                                (Some(opposite), _) => Some(Drag::Size(opposite)),
                                // Ctrl adds a shape to the chosen ones, or takes it away.
                                (None, Some(i)) if app::is_event_ctrl() => {
                                    if let Some(n) = e.chosen.iter().position(|c| *c == i) {
                                        e.chosen.remove(n);
                                    } else {
                                        e.chosen.push(i);
                                    }
                                    None
                                }
                                (None, Some(i)) => {
                                    if !e.chosen.contains(&i) {
                                        (e.chosen, e.turning) = (vec![i], false);
                                    }
                                    Some(Drag::Move(at))
                                }
                                (None, None) => {
                                    e.chosen.clear();
                                    e.turning = false;
                                    Some(Drag::Choose(at))
                                }
                            };
                            if app::event_clicks() {
                                e.drag = None;
                                let text = e.chosen.first().copied().and_then(|i| match &e.scene.shapes[i] {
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
                                e.add(Some(VectorShape::Text { x: at[0], y: at[1], text, size_50pt, rgb, bold: false }));
                                drop(e);
                                redraw();
                            }
                        }
                        tool if tool.by_points() => {
                            let close = |c: Option<&[i32; 2]>| {
                                c.is_some_and(|c| {
                                    (c[0] - at[0]).abs() <= real(CLOSE_PX) && (c[1] - at[1]).abs() <= real(CLOSE_PX)
                                })
                            };
                            e.chosen.clear();
                            // Twice at the last corner, or at the first one of an area, ends it.
                            let round = matches!(tool, Tool::Polygon | Tool::ClosedCurve) && close(e.corners.first());
                            if round || close(e.corners.last()) {
                                let (points, look) = (std::mem::take(&mut e.corners), e.look);
                                e.add(through(tool, points, look));
                                drop(e);
                                redraw();
                            } else {
                                e.corners.push(at);
                            }
                        }
                        Tool::Freehand => {
                            e.chosen.clear();
                            e.corners = vec![at];
                        }
                        _ => {
                            e.chosen.clear();
                            e.drag = Some(Drag::New(at));
                        }
                    }
                    f.redraw();
                    true
                }
                Event::Drag | Event::Move => {
                    let mut e = ed.borrow_mut();
                    e.at = at;
                    if ev == Event::Drag && e.tool == Tool::Freehand && e.corners.last().is_some_and(|c| *c != at) {
                        e.corners.push(at);
                    }
                    if e.drag.is_some() || !e.corners.is_empty() {
                        f.redraw();
                    }
                    true
                }
                Event::Released => {
                    let mut e = ed.borrow_mut();
                    e.at = at;
                    if let Some((from, to)) = e.moved().filter(|m| m.0 != m.1) {
                        e.change(|s, chosen| chosen.iter().for_each(|i| s[*i].fit(from, to)));
                    } else if let Some((middle, angle)) = e.turn().filter(|t| t.1 != 0) {
                        e.change(|s, chosen| chosen.iter().for_each(|i| s[*i] = s[*i].turned(middle, angle)));
                    } else if let Some(Drag::Choose([x, y])) = e.drag {
                        let a = [x.min(at[0]), y.min(at[1]), x.max(at[0]), y.max(at[1])];
                        let within = |s: &VectorShape| {
                            let b = s.area();
                            b[0] >= a[0] && b[1] >= a[1] && b[2] <= a[2] && b[3] <= a[3]
                        };
                        e.chosen = e.scene.shapes.iter().enumerate().filter(|(_, s)| within(s)).map(|(i, _)| i).collect();
                    } else if let Some(Drag::New(from)) = e.drag {
                        let shape = drawn(e.tool, from, at, e.look);
                        e.add(shape);
                    } else if e.tool == Tool::Freehand {
                        let (points, look) = (std::mem::take(&mut e.corners), e.look);
                        e.add(through(Tool::Freehand, points, look));
                    } else if let (true, [from]) = (e.tool.by_points(), &e.corners[..]) {
                        // A line that was drawn by pulling the mouse is done.
                        let far = (from[0] - at[0]).abs().max((from[1] - at[1]).abs()) > real(CLOSE_PX);
                        if e.tool == Tool::Line && far {
                            let (points, look) = (vec![*from, at], e.look);
                            e.corners.clear();
                            e.add(through(Tool::Line, points, look));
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
            (e.tool, e.drag, e.turning) = (tool, None, false);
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
            e.change(|s, chosen| chosen.iter().for_each(|i| s[*i].set_look(look.line, look.fill, look.width, look.dash)));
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
            set_look(Look { width: (points * 1200 / 72).max(1), ..look });
        });
    }
    {
        let (ed, set_look) = (ed.clone(), set_look.clone());
        dash.set_callback(move |c| {
            let look = ed.borrow().look;
            set_look(Look { dash: u8::try_from(c.value()).unwrap_or(0), ..look });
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
        let Some(area) = e.chosen_area() else { return };
        e.change(|s, chosen| chosen.iter().for_each(|i| s[*i].flip(area, across)));
    };
    /// Take the chosen shapes out, in their order.
    fn take(s: &mut Vec<VectorShape>, chosen: &[usize]) -> Vec<VectorShape> {
        let mut out: Vec<VectorShape> = chosen.iter().rev().map(|i| s.remove(*i)).collect();
        out.reverse();
        out
    }
    let acts: [(&str, Shortcut, MenuFlag, Act); 11] = [
        ("&File/C&lear\t", none, last, |e| e.change(|s, _| s.clear())),
        ("&Edit/&Undo\t", ctrl | 'z', plain, |e| e.step(true)),
        ("&Edit/&Redo\t", ctrl | 'y', last, |e| e.step(false)),
        ("&Edit/&Delete\t", Shortcut::from_key(Key::Delete), last, |e| {
            e.change(|s, chosen| {
                take(s, chosen);
                chosen.clear();
            });
        }),
        ("&Edit/R&otate\t", none, plain, |e| {
            // The corners turn the chosen shapes until something else is chosen.
            e.turning = !e.turning && !e.chosen.is_empty();
        }),
        ("&Edit/Dupl&icate\t", ctrl | 'd', last, |e| {
            e.change(|s, chosen| {
                let mut copies: Vec<VectorShape> = chosen.iter().map(|i| s[*i].clone()).collect();
                copies.iter_mut().for_each(|c| {
                    let from = c.area();
                    c.fit(from, from.map(|v| v + 300));
                });
                *chosen = (s.len()..s.len() + copies.len()).collect();
                s.append(&mut copies);
            });
        }),
        ("&Edit/&Select All\t", ctrl | 'a', plain, |e| {
            e.chosen = (0..e.scene.shapes.len()).collect();
            e.turning = false;
        }),
        ("&Arrange/&Front\t", none, plain, |e| {
            e.change(|s, chosen| {
                let mut shapes = take(s, chosen);
                *chosen = (s.len()..s.len() + shapes.len()).collect();
                s.append(&mut shapes);
            });
        }),
        ("&Arrange/&Back\t", none, last, |e| {
            e.change(|s, chosen| {
                let shapes = take(s, chosen);
                *chosen = (0..shapes.len()).collect();
                s.splice(0..0, shapes);
            });
        }),
        ("&Arrange/&Group\t", none, plain, |e| {
            if e.chosen.len() > 1 {
                e.change(|s, chosen| {
                    let at = chosen[chosen.len() - 1] + 1 - chosen.len();
                    let shapes = take(s, chosen);
                    s.insert(at, VectorShape::Group { shapes });
                    *chosen = vec![at];
                });
            }
        }),
        ("&Arrange/&Ungroup\t", none, last, |e| {
            e.change(|s, chosen| {
                let mut free = Vec::new();
                for i in std::mem::take(chosen).into_iter().rev() {
                    if let VectorShape::Group { shapes } = &s[i] {
                        let shapes = shapes.clone();
                        let more = shapes.len() - 1;
                        free.iter_mut().for_each(|n| *n += more);
                        free.extend(i..=i + more);
                        s.splice(i..=i, shapes);
                    }
                }
                *chosen = free;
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
    fn a_tool_draws_within_the_way_of_the_mouse() {
        let look = Look { line: Some([0; 3]), fill: None, width: 17, dash: 0 };
        for (tool, _) in TOOLS.iter().filter(|t| !t.0.by_points() && !matches!(t.0, Tool::Select | Tool::Text | Tool::Freehand | Tool::Circle)) {
            let mut shape = drawn(*tool, [1000, 2000], [3000, 2600], look).unwrap();
            let from = shape.area();
            assert_eq!(from, [1000, 2000, 3000, 2600], "{tool:?}");
            shape.fit(from, [0, 0, 4000, 300]);
            assert_eq!(shape.area(), [0, 0, 4000, 300], "{tool:?}");
        }
        assert!(drawn(Tool::Arrow, [5, 5], [6, 6], look).is_none());
        let circle = drawn(Tool::Circle, [1000, 1000], [1300, 1400], look).unwrap();
        assert_eq!(circle.area(), [500, 500, 1500, 1500]);
    }

    /// An arc runs from the first point of the mouse to the last, whichever way.
    #[test]
    fn arcs_join_both_points() {
        let look = Look { line: Some([0; 3]), fill: None, width: 17, dash: 0 };
        for to in [[1600, 600], [400, 600], [400, 1400], [1600, 1400]] {
            let points = drawn(Tool::Arc, [1000, 1000], to, look).unwrap().outline();
            let ends = [points[0], points[points.len() - 1]];
            for p in [[1000, 1000], to] {
                assert!(ends.iter().any(|e| (e[0] - p[0]).abs() <= 2 && (e[1] - p[1]).abs() <= 2), "{to:?} {ends:?}");
            }
        }
    }

    #[test]
    fn open_lines_are_hit_on_their_way_only() {
        let look = Look { line: Some([0; 3]), fill: None, width: 17, dash: 0 };
        let bent = through(Tool::Line, vec![[0, 0], [1000, 0], [1000, 1000]], look).unwrap();
        assert!(hits(&bent, [500, 20], 50) && hits(&bent, [980, 700], 50) && !hits(&bent, [500, 500], 50));
        let group = VectorShape::Group { shapes: vec![bent] };
        assert!(hits(&group, [500, 20], 50) && !hits(&group, [500, 500], 50));
    }
}
