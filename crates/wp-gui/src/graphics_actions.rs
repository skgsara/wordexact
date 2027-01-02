//! Commands for shapes, graphics boxes and lines: the Shape and Graphics menus, the commands WP has
//! on the property bar and the QuickMenu of a selected box, and drawing with the mouse
//! (docs/re/38-graphics.md).

use crate::graphics_forms::{self as forms, BoxStyleAnswer, NewContent, StylesAnswer};
use crate::state::AppState;
use fltk::draw;
use fltk::enums::Color;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::draw_object::{LayerMove, ShapeKind};
use wp_core::graphics_styles::{FillLook, StyleSort};
use wp_core::native_graphics::{box_style_name, BoxSpec, LineSpec, LineStyle, CONTENT_EQUATION, CONTENT_IMAGE, CONTENT_TEXT};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphicsAction {
    /// Insert > Shape: wait for the mouse.
    Draw(ShapeKind),
    CustomLine,
    EditLine,
    CustomBox,
    BarCode,
    /// Format > Graphics Styles.
    Styles,
    /// Edit > Edit Graphic Box: select one, after asking which if there are several.
    FindBox,
    Box(BoxCommand),
}

/// What is done to the selected box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxCommand {
    Layer(LayerMove),
    BeforeText(bool),
    Mirror { upside_down: bool },
    Size,
    Position,
    Caption,
    Content,
    BorderFill,
    Style,
    Wrap,
    Image,
    Shape,
    Edit,
    Next,
    Previous,
    Unselect,
    Delete,
}

use BoxCommand as B;

/// The commands of a selected box under the names of WP's Graphics menu, and those of its property
/// bar that open no list. A `/` makes a submenu.
pub const BOX_MENU: [(&str, BoxCommand); 22] = [
    ("Edit...", B::Edit),
    ("Order/To Front", B::Layer(LayerMove::Front)),
    ("Order/To Back", B::Layer(LayerMove::Back)),
    ("Order/Forward one", B::Layer(LayerMove::Forward)),
    ("Order/Back one", B::Layer(LayerMove::Backward)),
    ("Order/In Front of Text", B::BeforeText(true)),
    ("Order/Behind Text", B::BeforeText(false)),
    ("Flip Left\\/Right", B::Mirror { upside_down: false }),
    ("Flip Top\\/Bottom", B::Mirror { upside_down: true }),
    ("Size...", B::Size),
    ("Position...", B::Position),
    ("Caption...", B::Caption),
    ("Content...", B::Content),
    ("Border\\/Fill...", B::BorderFill),
    ("Style...", B::Style),
    ("Wrap...", B::Wrap),
    ("Image Settings...", B::Image),
    ("Shape Look...", B::Shape),
    ("Next Box", B::Next),
    ("Previous Box", B::Previous),
    ("Unselect Box", B::Unselect),
    ("Delete Box", B::Delete),
];

/// Whether a command can do something for this box.
pub fn applies(command: BoxCommand, b: &BoxSpec) -> bool {
    let picture = b.content == CONTENT_IMAGE;
    match command {
        B::Mirror { .. } | B::Image => picture,
        B::Shape => b.shape.is_some(),
        B::Edit => b.shape.is_some() || picture || matches!(b.content, CONTENT_TEXT | CONTENT_EQUATION),
        _ => true,
    }
}

/// A shape being drawn. The places are on the canvas, in pixels.
#[derive(Debug, Clone)]
pub struct Drawing {
    pub kind: ShapeKind,
    /// The corners so far; the last one follows the mouse.
    corners: Vec<[i32; 2]>,
}

impl Drawing {
    /// Draw what there is so far, with the canvas at `(ox, oy)`.
    pub fn paint(&self, ox: i32, oy: i32) {
        draw::set_draw_color(Color::Black);
        let at = |p: &[i32; 2]| (ox + p[0], oy + p[1]);
        let (Some(a), Some(b)) = (self.corners.first(), self.corners.last()) else { return };
        let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
        let (mut w, mut h) = ((a[0] - b[0]).abs(), (a[1] - b[1]).abs());
        match self.kind {
            ShapeKind::Ellipse => draw::draw_arc(ox + x, oy + y, w, h, 0.0, 360.0),
            ShapeKind::Circle => {
                (w, h) = (w.max(h), w.max(h));
                let x = if b[0] < a[0] { a[0] - w } else { a[0] };
                let y = if b[1] < a[1] { a[1] - h } else { a[1] };
                draw::draw_arc(ox + x, oy + y, w, h, 0.0, 360.0);
            }
            ShapeKind::Line | ShapeKind::Polyline | ShapeKind::Polygon => {
                for pair in self.corners.windows(2) {
                    let (p, q) = (at(&pair[0]), at(&pair[1]));
                    draw::draw_line(p.0, p.1, q.0, q.1);
                }
                if self.kind == ShapeKind::Polygon && self.corners.len() > 2 {
                    let (p, q) = (at(a), at(b));
                    draw::draw_line(p.0, p.1, q.0, q.1);
                }
            }
            _ => draw::draw_rect(ox + x, oy + y, w, h),
        }
    }
}

impl AppState {
    /// The mouse was pressed while a shape is to be drawn. `true`: that was the last corner.
    pub fn drawing_press(&mut self, x: i32, y: i32, double: bool) -> bool {
        let Some(d) = &mut self.drawing else { return false };
        if double && d.kind.has_corners() && d.corners.len() > 2 {
            return true;
        }
        if d.corners.is_empty() {
            d.corners.push([x, y]);
        }
        // The corner that follows the mouse from here on.
        d.corners.push([x, y]);
        false
    }

    pub fn drawing_move(&mut self, x: i32, y: i32) -> bool {
        let last = self.drawing.as_mut().and_then(|d| d.corners.last_mut());
        last.map(|last| *last = [x, y]).is_some()
    }

    /// Whether letting the mouse go ends the shape.
    pub fn drawing_ends_on_release(&self) -> bool {
        self.drawing.as_ref().is_some_and(|d| !d.kind.has_corners() && d.corners.len() > 1)
    }

    pub fn cancel_drawing(&mut self) -> bool {
        let drawing = self.drawing.take().is_some();
        if drawing {
            self.set_status_message("");
        }
        drawing
    }

    /// Put the drawn shape on the page where the mouse was pressed first, and select it.
    pub fn finish_drawing(&mut self) -> bool {
        let Some(d) = self.drawing.take() else { return false };
        self.set_status_message("");
        let mut corners = d.corners;
        corners.dedup();
        let view = self.rendered();
        let Some(page) = corners.first().and_then(|c| view.page_rect_for_point(c[0], c[1])) else { return false };
        let far = |c: &[i32; 2]| (c[0] - corners[0][0]).abs().max((c[1] - corners[0][1]).abs()) > 2;
        if !corners.iter().any(far) {
            return false;
        }
        let (scale, dpi) = (view.scale, view.dpi.max(1));
        let places: Vec<[i32; 2]> = corners
            .iter()
            .map(|c| {
                let x = scale.unscale_px_to_wpu(c[0] - page.x, dpi);
                let y = scale.unscale_px_to_wpu(c[1] - page.y, dpi) + page.content_y_offset_wpu;
                [x, y]
            })
            .collect();
        // WP puts the code in front of the paragraph beside the top of the shape.
        let index = page.page_index;
        let top = corners.iter().map(|c| c[1]).min().unwrap_or(corners[0][1]);
        let min = self.document().min_cursor();
        let beside = self.rendered().hit_test_document_only(corners[0][0], top.max(page.y), min);
        let mut start = self.document().paragraph_start_at(beside);
        // Behind the boxes that are there already.
        while self.document().box_at(start).is_some() {
            start += 1;
        }
        let scroll = self.scroll_metrics();
        for at in [start, beside] {
            self.move_quietly(at);
            if self.current_page_index() == index {
                break;
            }
        }
        self.set_scroll_x(scroll.scroll_x);
        self.set_scroll_y(scroll.scroll_y);
        let mut at = None;
        self.box_edit_at(d.kind.name(), |doc| {
            at = doc.insert_shape(d.kind, &places);
            at
        });
        at.is_some()
    }

    /// Change the document; the box whose place the change returns is selected.
    pub(crate) fn box_edit_at(&mut self, message: &str, f: impl FnOnce(&mut wp_core::Document) -> Option<usize>) {
        let scroll = self.scroll_metrics();
        let mut at = None;
        self.apply_m1_edit(message, |doc, sel| {
            *sel = None;
            at = f(doc);
        });
        self.set_scroll_x(scroll.scroll_x);
        self.set_scroll_y(scroll.scroll_y);
        self.select_box(at);
    }

    fn change_selected(&mut self, at: usize, message: &str, new: BoxSpec) {
        self.box_edit_at(message, |doc| {
            doc.change_box(at, |b| *b = new);
            Some(at)
        });
    }

    /// Every box of the document, and what it is.
    fn boxes_of_document(&self) -> Vec<(usize, String)> {
        let doc = self.document();
        let all = wp_core::native_graphics::graphics_codes(doc.tokens().iter());
        let boxes = all.into_iter().filter_map(|i| Some((i, doc.box_at(i)?)));
        boxes
            .enumerate()
            .map(|(n, (at, b))| {
                let what = match (&b.shape, b.content) {
                    (Some(s), _) => s.kind.name().to_string(),
                    (_, CONTENT_TEXT) => {
                        let text = doc.part_text(at).map(|p| p.1).unwrap_or_default();
                        format!("Text: {}", text.chars().take(30).collect::<String>().replace('\n', " "))
                    }
                    (_, CONTENT_IMAGE) => "Image".to_string(),
                    (_, CONTENT_EQUATION) => "Equation".to_string(),
                    _ => "Empty".to_string(),
                };
                (at, format!("{}  {} ({what})", n + 1, box_style_name(b.style).unwrap_or("Box")))
            })
            .collect()
    }
}

/// Carry out a command. Returns whether the window has to be drawn again.
pub fn run(action: GraphicsAction, st: &Rc<RefCell<AppState>>) -> bool {
    match action {
        GraphicsAction::Draw(kind) => {
            let mut st = st.borrow_mut();
            st.select_box(None);
            st.drawing = Some(Drawing { kind, corners: Vec::new() });
            st.set_status_message(if kind.has_corners() {
                format!("{}: click at each corner, twice at the last; Esc stops", kind.name())
            } else {
                format!("{}: drag on the page; Esc stops", kind.name())
            });
        }
        GraphicsAction::CustomLine => {
            let Some(line) = ask_line(st, "Create Graphics Line", &LineSpec::horizontal()) else { return false };
            let mut st = st.borrow_mut();
            st.apply_m1_edit("Graphics Line", |doc, sel| {
                *sel = None;
                doc.insert_graphics_line(&line);
            });
            line_commands("GraphicsLineCreate", &line).into_iter().for_each(|c| st.record_command(c));
        }
        GraphicsAction::EditLine => {
            let found = {
                let st = st.borrow();
                let doc = st.document();
                doc.nearest_graphics_code(true).and_then(|at| Some((at, doc.graphics_line_at(at)?)))
            };
            let Some((at, line)) = found else {
                crate::dialogs::show_error_dialog("There is no graphics line in this document.");
                return false;
            };
            let Some(new) = ask_line(st, "Edit Graphics Line", &line) else { return false };
            if new == line {
                return false;
            }
            st.borrow_mut().apply_m1_edit("Edited Graphics Line", |doc, sel| {
                *sel = None;
                doc.set_graphics_line(at, &new);
            });
        }
        GraphicsAction::CustomBox => {
            let (styles, style) = loop {
                let styles = st.borrow().box_styles();
                match forms::custom_box(&styles) {
                    None => return false,
                    Some(None) => _ = graphics_styles(st, StyleSort::Box),
                    Some(Some(style)) => break (styles, style),
                }
            };
            let content = styles.iter().find(|s| s.0 == style).map_or(0, |s| s.1.content);
            st.borrow_mut().box_edit_at("Custom Box", |doc| doc.insert_box_named(&style));
            // As in WP, text is typed straight away.
            if matches!(content, CONTENT_TEXT | CONTENT_EQUATION) {
                return run(GraphicsAction::Box(B::Edit), st);
            }
        }
        GraphicsAction::Styles => return graphics_styles(st, StyleSort::Box),
        GraphicsAction::BarCode => {
            let Some(digits) = forms::bar_code() else { return false };
            if wp_core::bar_code::zip_digits(&digits).is_none() {
                crate::dialogs::show_error_dialog("A bar code needs a ZIP code of 5, 9 or 11 digits.");
                return false;
            }
            let mut st = st.borrow_mut();
            st.apply_m1_edit("Bar Code", |doc, _| {
                doc.insert_bar_code(&digits);
            });
            st.record_command(format!("BarcodePOSTNET (ZIP: \"{digits}\")"));
        }
        GraphicsAction::FindBox => {
            let boxes = st.borrow().boxes_of_document();
            let near = st.borrow().box_to_edit();
            let nearest = boxes.iter().position(|b| Some(b.0) == near).unwrap_or(0);
            let chosen = match boxes.len() {
                0 => {
                    crate::dialogs::show_error_dialog("There is no graphics box in this document.");
                    return false;
                }
                1 => 0,
                _ => {
                    let names: Vec<String> = boxes.iter().map(|b| b.1.clone()).collect();
                    let Some(chosen) = forms::find_box(&names, nearest) else { return false };
                    chosen
                }
            };
            let Some(&(at, _)) = boxes.get(chosen) else { return false };
            let mut st = st.borrow_mut();
            st.show_box(at);
        }
        GraphicsAction::Box(command) => return box_command(command, st),
    }
    true
}

impl AppState {
    /// Bring the page of a box into view and select the box.
    fn show_box(&mut self, at: usize) {
        self.active_document_mut().set_cursor(at);
        self.re_render();
        self.select_box(Some(at));
    }

    fn step_box(&mut self, at: usize, on: bool) {
        let all: Vec<usize> = self.boxes_of_document().into_iter().map(|b| b.0).collect();
        let Some(here) = all.iter().position(|&b| b == at) else { return };
        let to = if on { here + 1 } else { here.wrapping_sub(1) };
        if let Some(&to) = all.get(to) {
            self.show_box(to);
        }
    }
}

fn box_command(command: BoxCommand, st: &Rc<RefCell<AppState>>) -> bool {
    let found = {
        let st = st.borrow();
        let at = st.box_to_edit();
        at.and_then(|at| Some((at, st.document().box_at(at)?)))
    };
    let Some((at, spec)) = found else {
        crate::dialogs::show_error_dialog("There is no graphics box in this document.");
        return false;
    };
    if !applies(command, &spec) {
        return false;
    }
    let change = |title: &str, new: Option<BoxSpec>| {
        let Some(new) = new.filter(|new| *new != spec) else { return false };
        st.borrow_mut().change_selected(at, title, new);
        true
    };
    match command {
        B::Layer(to) => st.borrow_mut().box_edit_at("Box Order", |doc| {
            doc.move_layer(at, to);
            Some(at)
        }),
        B::BeforeText(before) => {
            let mut new = spec.clone();
            new.set_before_text(before);
            return change("Box Order", Some(new));
        }
        B::Mirror { upside_down } => st.borrow_mut().box_edit_at("Flipped Box", |doc| {
            doc.mirror_box(at, upside_down);
            Some(at)
        }),
        B::Size => return change("Box Size", forms::box_size(&spec)),
        B::Position => return change("Box Position", forms::box_position(&spec)),
        B::Wrap => return change("Text Wrap", forms::box_wrap(&spec)),
        B::Image => return change("Image Settings", forms::image_settings(&spec)),
        B::Shape => {
            let Some(new) = spec.shape.as_ref().and_then(|s| forms::shape_look(s)) else { return false };
            let mut changed = spec.clone();
            changed.change_shape(|s| *s = new);
            return change("Shape", Some(changed));
        }
        B::Caption => {
            let old = st.borrow().document().caption_text(at).unwrap_or_default();
            let Some(new) = forms::box_caption(&spec, &old) else { return false };
            st.borrow_mut().box_edit_at("Box Caption", |doc| {
                if new.text != old {
                    doc.set_box_caption(at, &new.text);
                }
                let (flags, offset) = (new.spec.caption_flags, new.spec.caption_offset);
                let (width, turns) = (new.spec.caption_width, new.spec.caption_turns);
                doc.change_box(at, |b| {
                    (b.caption_flags, b.caption_offset, b.caption_width, b.caption_turns) = (flags, offset, width, turns);
                });
                Some(at)
            });
        }
        B::BorderFill => {
            let now = st.borrow().document().box_looks(at).unwrap_or_default();
            let names = st.borrow().style_names();
            let Some(new) = forms::box_border(&now, &names).filter(|new| *new != now) else { return false };
            st.borrow_mut().box_edit_at("Box Border/Fill", |doc| {
                doc.set_box_looks(at, &new);
                Some(at)
            });
        }
        B::Style => {
            let styles = st.borrow().box_styles();
            let now = st.borrow().document().box_style_of(at);
            let Some(style) = forms::box_style(&styles, now.as_deref()) else { return false };
            st.borrow_mut().box_edit_at("Box Style", |doc| {
                doc.set_box_style_named(at, &style);
                Some(at)
            });
        }
        B::Content => {
            let Some(choice) = forms::box_content(&spec) else { return false };
            let picture = match choice.content {
                NewContent::Image => match read_picture() {
                    Some(bytes) => Some(bytes),
                    None => return false,
                },
                _ => None,
            };
            let mut readable = true;
            st.borrow_mut().box_edit_at("Box Content", |doc| {
                doc.change_box(at, |b| *b = choice.spec.clone());
                match choice.content {
                    NewContent::Same => {}
                    NewContent::Empty => {
                        doc.set_box_picture(at, None);
                    }
                    NewContent::Image => readable = doc.set_box_picture(at, picture.as_deref()),
                    NewContent::Text => {
                        doc.set_box_source(at, &[], false);
                    }
                    NewContent::Equation => {
                        doc.set_box_source(at, &[], true);
                    }
                }
                Some(at)
            });
            if !readable {
                crate::dialogs::show_error_dialog("wordexact cannot read this picture.");
            }
            if choice.edit && choice.content != NewContent::Image {
                return box_command(B::Edit, st) || readable;
            }
        }
        B::Edit => {
            if spec.shape.is_some() {
                return box_command(B::Shape, st);
            }
            if let Some(changed) = crate::chart_editor::change(st, at) {
                return changed;
            }
            match spec.content {
                CONTENT_TEXT => return st.borrow_mut().open_part_view(at, false),
                // A drawing opens in the editor; a bitmap has only its settings.
                CONTENT_IMAGE => {
                    return crate::draw_editor::change(st, at).unwrap_or_else(|| box_command(B::Image, st));
                }
                CONTENT_EQUATION => return crate::equation_editor::change(st, at),
                _ => return box_command(B::Content, st),
            }
        }
        B::Next | B::Previous => st.borrow_mut().step_box(at, command == B::Next),
        B::Unselect => st.borrow_mut().select_box(None),
        B::Delete => st.borrow_mut().delete_selected_box(),
    }
    true
}

impl AppState {
    /// The box styles of the document with what they give a box.
    fn box_styles(&self) -> Vec<(String, BoxSpec)> {
        let doc = self.document();
        let names = doc.graphics_style_names(StyleSort::Box);
        names.into_iter().filter_map(|n| doc.box_style_look(&n).map(|look| (n, look))).collect()
    }

    /// Line styles made in the document.
    fn own_line_styles(&self) -> Vec<(String, LineStyle)> {
        let doc = self.document();
        let mut names = doc.graphics_style_names(StyleSort::Line);
        names.retain(|name| doc.is_own_graphics_style(StyleSort::Line, name));
        names.into_iter().filter_map(|name| doc.line_style_look(&name).map(|look| (name, look))).collect()
    }

    fn style_names(&self) -> forms::StyleNames {
        let doc = self.document();
        forms::StyleNames {
            borders: doc.graphics_style_names(StyleSort::Border),
            fills: doc.graphics_style_names(StyleSort::Fill),
        }
    }
}

/// The Graphics Styles dialog, which comes back after each of its buttons.
fn graphics_styles(st: &Rc<RefCell<AppState>>, first: StyleSort) -> bool {
    let (mut sort, mut chosen, mut changed) = (first, None, false);
    loop {
        let names = |sort| st.borrow().document().graphics_style_names(sort);
        let Some(answer) = forms::graphics_styles(sort, &names, chosen.as_deref()) else { return changed };
        match answer {
            StylesAnswer::Create(which) => {
                sort = which;
                let Some(name) = forms::style_name() else { continue };
                if names(sort).iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                    crate::dialogs::show_error_dialog("There is a style of this name already.");
                    continue;
                }
                changed |= edit_style(st, sort, &name);
                chosen = Some(name);
            }
            StylesAnswer::Edit(which, name) => {
                sort = which;
                changed |= edit_style(st, sort, &name);
                chosen = Some(name);
            }
            StylesAnswer::Option(what, which, name) => {
                sort = which;
                let next = crate::style_forms::graphics_option(st, what, sort, &name);
                chosen = Some(next.unwrap_or(name));
                changed = true;
            }
        }
    }
}

/// Change one style, or make it. Returns whether something changed.
fn edit_style(st: &Rc<RefCell<AppState>>, sort: StyleSort, name: &str) -> bool {
    let save = |change: &dyn Fn(&mut wp_core::Document)| {
        st.borrow_mut().apply_m1_edit("Graphics Style", |doc, _| change(doc));
        true
    };
    match sort {
        StyleSort::Box => {
            let Some(old) = st.borrow().document().box_style_look(name).or_else(|| Some(BoxSpec::default())) else { return false };
            let mut new = old.clone();
            let mut looks = None;
            loop {
                let part = match forms::edit_box_style(name, &new) {
                    BoxStyleAnswer::Save => break,
                    BoxStyleAnswer::Cancel => return false,
                    BoxStyleAnswer::Part(part) => part,
                };
                let changed = match part {
                    B::Caption => forms::box_caption(&new, "").map(|c| c.spec),
                    B::Content => forms::box_content(&new).map(|c| BoxSpec {
                        content: match c.content {
                            NewContent::Same => c.spec.content,
                            NewContent::Empty => 0,
                            NewContent::Text => CONTENT_TEXT,
                            NewContent::Image => CONTENT_IMAGE,
                            NewContent::Equation => CONTENT_EQUATION,
                        },
                        ..c.spec
                    }),
                    B::Position => forms::box_position(&new),
                    B::Size => forms::box_size(&new),
                    B::BorderFill => {
                        let now = looks.clone().unwrap_or_else(|| st.borrow().document().looks_of(&new));
                        let names = st.borrow().style_names();
                        looks = forms::box_border(&now, &names).or(looks);
                        None
                    }
                    _ => forms::box_wrap(&new),
                };
                new = changed.unwrap_or(new);
            }
            save(&|doc| {
                let mut new = new.clone();
                if let Some(looks) = &looks {
                    doc.looks_into(&mut new, looks);
                }
                doc.save_box_style(name, &new);
            })
        }
        StyleSort::Line => {
            let old = st.borrow().document().line_style_look(name).unwrap_or_else(|| LineSpec::horizontal().style);
            let Some(new) = forms::edit_line_style(name, &old) else { return false };
            save(&|doc| {
                doc.save_line_style(name, &new);
            })
        }
        StyleSort::Border => {
            let new = {
                let st = st.borrow();
                let doc = st.document();
                let Some(old) = doc.border_style_look(name).or_else(|| doc.border_style_look("Single")) else { return false };
                forms::edit_border_style(name, &old, &doc.graphics_style_names(StyleSort::Line), &|n| doc.line_style_look(n))
            };
            let Some(new) = new else { return false };
            save(&|doc| {
                doc.save_border_style(name, &new);
            })
        }
        StyleSort::Fill => {
            let plain = FillLook { colors: [[0, 0, 0, 100], [255, 255, 255, 100]], kind: None };
            let old = st.borrow().document().fill_style_look(name).unwrap_or(plain);
            let Some(new) = forms::edit_fill_style(name, &old) else { return false };
            save(&|doc| {
                doc.save_fill_style(name, &new);
            })
        }
    }
}


/// The dialog of a line, with the styles of the document behind its button.
fn ask_line(st: &Rc<RefCell<AppState>>, title: &str, line: &LineSpec) -> Option<LineSpec> {
    loop {
        let own = st.borrow().own_line_styles();
        match forms::graphics_line(title, line, &own)? {
            forms::LineAnswer::Use(line) => return Some(*line),
            forms::LineAnswer::Styles => {
                graphics_styles(st, StyleSort::Line);
            }
        }
    }
}

/// Insert > Graphics > From File: the picture in a box of WP's Image style.
pub fn insert_image(st: &Rc<RefCell<AppState>>) -> bool {
    let Some((path, on_disk)) = crate::file_actions::pick_image(st) else { return false };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => {
            crate::dialogs::show_error_dialog(&format!("{}: {e}", path.display()));
            return false;
        }
    };
    if let Err(e) = wp_core::decode_graphic(&bytes) {
        crate::dialogs::show_error_dialog(&format!("{}: {e}", path.display()));
        return false;
    }
    st.borrow_mut().box_edit_at("Insert Image", |doc| {
        let at = doc.insert_box_named("Image")?;
        if on_disk {
            doc.set_box_picture_on_disk(at, &path.to_string_lossy());
        } else {
            doc.set_box_picture(at, Some(&bytes));
        }
        Some(at)
    });
    let how = if on_disk { "LeaveExternal!" } else { "MakeInternal!" };
    for command in [
        "BoxCreate (BoxType: ImageBox!)".to_string(),
        "BoxContentType (Image!)".into(),
        format!("BoxImageRetrieve (Action: {how}; Filename: \"{}\")", path.display()),
        "BoxEnd (Save!)".into(),
    ] {
        st.borrow_mut().record_command(command);
    }
    true
}

/// Ask for a picture file and read it.
fn read_picture() -> Option<Vec<u8>> {
    let path = crate::dialogs::choose_picture_file()?;
    match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            crate::dialogs::show_error_dialog(&format!("{}: {e}", path.display()));
            None
        }
    }
}

fn inches(wpu: i32) -> String {
    format!("{}i", f64::from(wpu) / 1200.0)
}

/// WP's macro commands that make a line.
fn line_commands(first: &str, l: &LineSpec) -> Vec<String> {
    let side = |flags: u8, names: [&'static str; 5], offset: i16| match flags & 3 {
        0 => format!("{}; {}", names[4], inches(offset.into())),
        2 => "Baseline!".to_string(),
        _ => names[usize::from(flags >> 2 & 3)].to_string(),
    };
    let mut out = vec![format!("{first} ()")];
    if l.vertical {
        out.push("GraphicsLineType (LineType: Vertical!)".into());
    }
    if let Some(name) = l.style_name {
        out.push(format!("GraphicsLineStyle (Style: {})", wp_core::line_styles::macro_name(name)));
    }
    let across = side(l.h_flags, ["Left!", "Right!", "Center!", "FullAlign!", "Set!"], l.h_offset);
    out.push(format!("GraphicsLineHorizontalPosition (Position: {across})"));
    let down = side(l.v_flags, ["Top!", "Bottom!", "Center!", "FullAlign!", "Set!"], l.v_offset);
    out.push(format!("GraphicsLineVerticalPosition (Position: {down})"));
    out.push(format!("GraphicsLineLength (Length: {})", inches(l.length.into())));
    if i32::from(l.thickness) != l.style.thickness() {
        out.push(format!("GraphicsLineThickness (Thickness: {})", inches(l.thickness.into())));
    }
    if !l.style_color {
        let [r, g, b] = l.rgb;
        out.push("GraphicsLineUseColor (State: No!)".into());
        out.push(format!("GraphicsLineColor (ColorName: \"\"; Red: {r}; Green: {g}; Blue: {b}; Shade: 100)"));
    }
    if l.space != [0; 2] {
        out.push(format!("GraphicsLineSpacing ({}; {})", inches(l.space[0].into()), inches(l.space[1].into())));
    }
    out.push("GraphicsLineEnd (State: Save!)".into());
    out
}

/// The bar that takes the place of the property bar while a box is selected, as in WP: the Graphics
/// menu and the commands used most.
#[derive(Clone)]
pub struct GraphicsBar {
    bar: fltk::group::Group,
    menu: fltk::menu::MenuButton,
    buttons: Vec<(fltk::button::Button, BoxCommand)>,
    /// What the menu shows now.
    shown: Rc<RefCell<Option<Vec<BoxCommand>>>>,
}

impl GraphicsBar {
    /// Make the bar inside the property bar, over all of it. It starts hidden.
    pub fn new(x: i32, y: i32, w: i32, h: i32, dispatch: Rc<dyn Fn(crate::canvas::UiAction)>) -> Self {
        use fltk::prelude::*;
        let mut bar = fltk::group::Group::new(x, y, w, h, None);
        bar.set_frame(fltk::enums::FrameType::UpBox);
        bar.set_color(fltk::enums::Color::from_rgb(214, 214, 214));
        let (top, high) = (y + 3, h - 6);
        let mut menu = fltk::menu::MenuButton::new(x + 4, top, 84, high, "Graphics");
        menu.set_label_size(11);
        menu.set_text_size(12);
        menu.visible_focus(false);
        let mut at = x + 94;
        let mut buttons = Vec::new();
        let shown: [(&str, i32, BoxCommand, &str); 11] = [
            ("@<<", 26, B::Previous, "Previous Box"),
            ("@>>", 26, B::Next, "Next Box"),
            ("Border/Fill", 70, B::BorderFill, "Change the border and the fill of the box"),
            ("Look", 42, B::Shape, "Change the line, the fill and the shadow of the shape"),
            ("Caption", 54, B::Caption, "Give the box a caption"),
            ("Image", 44, B::Image, "Turn, scale, move and recolor the image"),
            ("Flip @<->", 52, B::Mirror { upside_down: false }, "Flip left and right"),
            ("Forward", 54, B::Layer(LayerMove::Forward), "Move the box forward one layer"),
            ("Back", 40, B::Layer(LayerMove::Backward), "Move the box back one layer"),
            ("Size", 38, B::Size, "Change the size of the box"),
            ("Wrap", 42, B::Wrap, "Change how text runs around the box"),
        ];
        for (label, wide, command, tip) in shown {
            let mut b = fltk::button::Button::new(at, top, wide, high, None).with_label(label);
            b.set_label_size(11);
            b.set_tooltip(tip);
            b.visible_focus(false);
            let dispatch = dispatch.clone();
            b.set_callback(move |_| dispatch(crate::canvas::UiAction::Graphics(GraphicsAction::Box(command))));
            buttons.push((b, command));
            at += wide + 3;
        }
        menu.set_callback(move |m| {
            let Some(label) = m.choice() else { return };
            let found = BOX_MENU.iter().find(|c| last_part(c.0) == label);
            if let Some(c) = found {
                dispatch(crate::canvas::UiAction::Graphics(GraphicsAction::Box(c.1)));
            }
        });
        bar.end();
        // The buttons below are not to be reached.
        bar.handle(|_, event| event == fltk::enums::Event::Push);
        bar.hide();
        Self { bar, menu, buttons, shown: Rc::default() }
    }

    /// Show the bar if a box is selected, with the commands that apply to it.
    pub fn sync(&mut self, st: &AppState) {
        use fltk::prelude::*;
        let spec = st.selected_box().and_then(|(at, _)| st.document().box_at(at));
        let commands = spec.as_ref().map(|b| BOX_MENU.iter().map(|c| c.1).filter(|c| applies(*c, b)).collect());
        if *self.shown.borrow() == commands {
            return;
        }
        self.menu.clear();
        match &commands {
            Some(commands) => {
                let commands: &Vec<BoxCommand> = commands;
                for c in BOX_MENU.iter().filter(|c| commands.contains(&c.1)) {
                    self.menu.add_choice(c.0);
                }
                for (b, command) in &mut self.buttons {
                    if commands.contains(command) { b.activate() } else { b.deactivate() }
                }
                self.bar.show();
            }
            None => self.bar.hide(),
        }
        if let Some(mut parent) = self.bar.parent() {
            parent.redraw();
        }
        *self.shown.borrow_mut() = commands;
    }
}

/// The name of a command as its menu item shows it.
pub fn last_part(path: &str) -> String {
    let name = path.replace("\\/", "\u{1}");
    name.rsplit('/').next().unwrap_or_default().replace('\u{1}', "/")
}
