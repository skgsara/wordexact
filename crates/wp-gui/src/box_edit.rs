//! Selecting, moving, resizing and editing graphics boxes, and editing the text of headers,
//! footers, watermarks and notes.

use crate::dialogs::{border_choice, choice_to_border_style, parse_rgb_hex, run_modal};
use crate::state::AppState;
use fltk::button::{Button, ReturnButton};
use fltk::draw;
use fltk::enums::{Align, Color, Cursor};
use fltk::frame::Frame;
use fltk::input::{FloatInput, Input, MultilineInput};
use fltk::menu::Choice;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::native_graphics::BoxSpec;
use wp_core::part_text::PartKind;
use wp_core::{BoxAnchor, NoteKind, Wpu};
use wp_render::{CanvasHit, DirtyRect};

const HANDLE_PX: i32 = 7;
/// Smallest side of a box after resizing with the mouse.
const MIN_SIDE_WPU: i32 = 60;

/// The sides of a box that follow the mouse. Without any, the whole box is moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Grip {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

impl Grip {
    pub fn cursor(self) -> Cursor {
        match (self.left, self.right, self.top, self.bottom) {
            (true, _, true, _) | (_, true, _, true) => Cursor::NWSE,
            (true, _, _, true) | (_, true, true, _) => Cursor::NESW,
            (true, ..) | (_, true, ..) => Cursor::WE,
            (_, _, true, _) | (.., true) => Cursor::NS,
            _ => Cursor::Move,
        }
    }

    fn moves(self) -> bool {
        self == Self::default()
    }

    /// `r` after dragging by `(dx, dy)`.
    pub fn drag(self, r: DirtyRect, dx: i32, dy: i32) -> DirtyRect {
        let side = |at: i32, len: i32, low: bool, high: bool, d: i32| match (low, high) {
            (true, _) => (at + d.min(len - 1), (len - d).max(1)),
            (_, true) => (at, (len + d).max(1)),
            _ if self.moves() => (at + d, len),
            _ => (at, len),
        };
        let (x, w) = side(r.x, r.w, self.left, self.right, dx);
        let (y, h) = side(r.y, r.h, self.top, self.bottom, dy);
        DirtyRect { x, y, w, h }
    }
}

fn handles(r: DirtyRect) -> [(i32, i32, Grip); 8] {
    let xs = [r.x - HANDLE_PX, r.x + (r.w - HANDLE_PX) / 2, r.x + r.w];
    let ys = [r.y - HANDLE_PX, r.y + (r.h - HANDLE_PX) / 2, r.y + r.h];
    let places = [(0, 0), (1, 0), (2, 0), (0, 1), (2, 1), (0, 2), (1, 2), (2, 2)];
    places.map(|(i, j)| (xs[i], ys[j], Grip { left: i == 0, right: i == 2, top: j == 0, bottom: j == 2 }))
}

/// Draw the handles of a selected box, with the canvas at `(ox, oy)`.
pub fn draw_handles(r: DirtyRect, ox: i32, oy: i32) {
    draw::set_draw_color(Color::Black);
    for (x, y, _) in handles(r) {
        draw::draw_rectf(ox + x, oy + y, HANDLE_PX, HANDLE_PX);
    }
}

pub fn draw_outline(r: DirtyRect, ox: i32, oy: i32) {
    draw::set_draw_color(Color::Black);
    draw::set_line_style(draw::LineStyle::Dash, 1);
    draw::draw_rect(ox + r.x, oy + r.y, r.w, r.h);
    draw::set_line_style(draw::LineStyle::Solid, 0);
}

fn contains(r: DirtyRect, x: i32, y: i32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

impl AppState {
    /// The box with handles and its place on the canvas. An edit elsewhere ends the selection.
    pub fn selected_box(&self) -> Option<(usize, DirtyRect)> {
        let (id, revision, at) = self.selected_box?;
        let doc = self.document();
        if (doc.doc_id(), doc.revision()) != (id, revision) {
            return None;
        }
        self.rendered().boxes_px().into_iter().rfind(|b| b.0 == at)
    }

    pub fn select_box(&mut self, at: Option<usize>) {
        let doc = self.document();
        self.selected_box = at.map(|at| (doc.doc_id(), doc.revision(), at));
    }

    /// The box at a place on the canvas. Boxes that text runs through do not count unless
    /// `through`, so that the text over them can be clicked.
    pub fn box_at_px(&self, x: i32, y: i32, through: bool) -> Option<usize> {
        if !matches!(self.hit_test(x, y), CanvasHit::Document { .. }) {
            return None;
        }
        let hit = |b: &(usize, DirtyRect)| {
            let spec = self.document().box_at(b.0);
            contains(b.1, x, y) && spec.is_some_and(|s| through || s.wrap & 0x0F != 6)
        };
        self.rendered().boxes_px().into_iter().rfind(hit).map(|b| b.0)
    }

    /// What the mouse would do to the selected box at this place.
    pub fn grip_at_px(&self, x: i32, y: i32) -> Option<Grip> {
        let (_, r) = self.selected_box()?;
        if !matches!(self.hit_test(x, y), CanvasHit::Document { .. }) {
            return None;
        }
        let on = |(hx, hy, _): &(i32, i32, Grip)| contains(DirtyRect { x: *hx, y: *hy, w: HANDLE_PX, h: HANDLE_PX }, x, y);
        let handle = handles(r).into_iter().find(on).map(|h| h.2);
        handle.or(contains(r, x, y).then(Grip::default))
    }

    /// Move or resize the selected box by a distance on the canvas; `(x, y)` is where the mouse is.
    pub fn drag_selected_box(&mut self, grip: Grip, dx_px: i32, dy_px: i32, x: i32, y: i32) {
        let Some((at, _)) = self.selected_box() else { return };
        let Some(spec) = self.document().box_at(at) else { return };
        let view = self.rendered();
        let pages = &view.document_layout.pages;
        let find = |p: &wp_core::PageLayout| {
            let b = p.graphics_boxes.iter().rfind(|b| b.token_index == at)?;
            Some((b.y_wpu, b.width_wpu, b.height_wpu))
        };
        let Some((page, (top, width, height))) = pages.iter().find_map(|p| Some((p, find(p)?))) else { return };
        let wpu = |px: i32| view.scale.unscale_px_to_wpu(px, view.dpi.max(1));
        let (dx, dy) = (wpu(dx_px), wpu(dy_px));

        if grip.moves() && spec.anchor() == BoxAnchor::Character {
            // It is part of the text: put it in another place there.
            let CanvasHit::Document { token_index } = self.hit_test(x, y) else { return };
            self.box_edit("Moved box", |doc| doc.move_code(at, token_index));
            return;
        }
        let mut to = at;
        let mut new_offset = i32::from(spec.v_offset) + dy;
        if grip.moves() && spec.anchor() == BoxAnchor::Paragraph && new_offset < 0 {
            // Above its paragraph a box belongs to one before that.
            let target = top + dy;
            let line = page.lines.iter().filter(|l| l.start_token <= at && l.y_top_wpu <= target).last();
            let start = line.or(page.lines.first()).map(|l| self.document().line_token_bounds(l.start_token).0);
            let start = start.filter(|&s| s < at).unwrap_or(at);
            let first = page.lines.iter().find(|l| l.end_token > start || l.start_token >= start);
            new_offset = 0;
            if let Some(l) = first.filter(|_| start < at) {
                new_offset = (target - l.y_top_wpu).max(0);
                to = start;
            }
        }
        let change = |b: &mut BoxSpec| {
            // Set by WP when a box is moved or resized with the mouse: it may overlap others.
            b.general |= 0x10;
            let clamp = |v: i32| v.clamp(-32_768, 32_767) as i16;
            if grip.moves() {
                if b.h_flags >> 2 & 3 != 3 {
                    b.h_offset = clamp(i32::from(b.h_offset) + dx);
                }
                b.v_offset = clamp(new_offset);
                return;
            }
            let side = |low: bool, high: bool, old: i32, d: i32, flags: u8, offset: &mut i16, size: &mut (u8, u16)| {
                let new = match (low, high) {
                    (true, _) => old - d,
                    (_, true) => old + d,
                    _ => return,
                };
                let new = new.clamp(MIN_SIDE_WPU, 0xFFFF);
                *size = (0, new as u16);
                // The offset is that of the side or the middle by which the box is aligned.
                let grown = new - old;
                let moved = match (flags >> 2 & 3, low) {
                    (0, true) => -grown,
                    (1, false) => grown,
                    (2, true) => -grown / 2,
                    (2, false) => grown / 2,
                    _ => 0,
                };
                *offset = clamp(i32::from(*offset) + moved);
            };
            side(grip.left, grip.right, width, dx, b.h_flags, &mut b.h_offset, &mut b.width);
            // The height of a box in the text line grows up from the baseline.
            let v_flags = if b.anchor() == BoxAnchor::Character { 0x0C } else { b.v_flags };
            side(grip.top, grip.bottom, height, dy, v_flags, &mut b.v_offset, &mut b.height);
        };
        self.box_edit(if grip.moves() { "Moved box" } else { "Resized box" }, |doc| {
            doc.change_box(at, change);
            if to < at { doc.move_code(at, to) } else { at }
        });
    }

    /// Change the document around a box, which stays selected, without scrolling to the cursor.
    fn box_edit(&mut self, message: &str, f: impl FnOnce(&mut wp_core::Document) -> usize) {
        let scroll = self.scroll_metrics();
        let mut at = 0;
        self.apply_m1_edit(message, |doc, sel| {
            *sel = None;
            at = f(doc);
        });
        self.set_scroll_x(scroll.scroll_x);
        self.set_scroll_y(scroll.scroll_y);
        self.select_box(Some(at));
    }

    pub fn delete_selected_box(&mut self) {
        let Some((at, _)) = self.selected_box() else { return };
        self.selected_box = None;
        self.apply_m1_edit("Deleted box", |doc, sel| {
            *sel = None;
            doc.remove_code(at);
        });
    }

    /// The selected box, or else the one whose code is nearest to the cursor.
    pub fn box_to_edit(&self) -> Option<usize> {
        let doc = self.document();
        let near = || {
            let all = wp_core::native_graphics::graphics_codes(doc.tokens().iter());
            let boxes = all.into_iter().filter(|&i| doc.box_at(i).is_some());
            boxes.min_by_key(|i| i.abs_diff(doc.cursor()))
        };
        self.selected_box().map(|b| b.0).or_else(near)
    }

    pub fn apply_box_settings(&mut self, at: usize, new: BoxSettings) {
        self.box_edit("Changed box", |doc| {
            if let Some(text) = &new.text {
                doc.set_part_text(at, text);
            }
            if doc.caption_text(at).unwrap_or_default() != new.caption {
                doc.set_box_caption(at, &new.caption);
            }
            doc.change_box(at, |b| *b = BoxSpec { caption_pid: b.caption_pid, text_pid: b.text_pid, ..new.spec });
            at
        });
    }

    /// The code whose text the Edit button of a dialog changes: the header, footer or watermark in
    /// force at the cursor, or the note at or after it.
    pub fn part_to_edit(&self, part: EditPart) -> Option<usize> {
        let doc = self.document();
        match part {
            EditPart::Header(subgroup) => doc.header_code_near(doc.cursor(), subgroup),
            EditPart::Note(kind) => {
                let notes = doc.list_notes(Some(kind));
                let next = notes.iter().find(|n| n.0 >= doc.cursor());
                next.or(notes.last()).map(|n| n.0)
            }
        }
    }

    pub fn set_part_text(&mut self, at: usize, text: &str) {
        self.apply_m1_edit("Changed text", |doc, sel| {
            *sel = None;
            doc.set_part_text(at, text);
        });
    }
}

/// What the Edit button of the header, watermark and note dialogs asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditPart {
    /// Subgroup of the `0xD6` code: header A and B, footer A and B, watermark A and B.
    Header(u8),
    Note(NoteKind),
}

/// Ask for the new text of the part at `at` and set it. Returns `false` if nothing changed.
pub fn edit_part(st: &Rc<RefCell<AppState>>, part: EditPart) -> bool {
    let found = {
        let st = st.borrow();
        st.part_to_edit(part).and_then(|at| Some((at, st.document().part_text(at)?)))
    };
    let Some((at, (kind, text))) = found else {
        crate::dialogs::show_error_dialog("The document has none of these at the cursor. Use OK to create one.");
        return false;
    };
    let name = match kind {
        PartKind::Header => "Header",
        PartKind::Footer => "Footer",
        PartKind::Watermark => "Watermark",
        PartKind::Endnote => "Endnote",
        _ => "Footnote",
    };
    let Some(new) = show_text_dialog(&format!("Edit {name}"), &text) else { return false };
    if new == text {
        return false;
    }
    st.borrow_mut().set_part_text(at, &new);
    true
}

fn show_text_dialog(title: &str, text: &str) -> Option<String> {
    let mut win = Window::default().with_size(440, 230).with_label(title);
    win.make_modal(true);
    let mut hint = Frame::new(14, 8, 412, 20, "Codes and formatting between unchanged text are kept.");
    hint.set_align(Align::Left | Align::Inside);
    let mut input = MultilineInput::new(14, 32, 412, 146, "");
    input.set_value(text);
    let ok = ReturnButton::new(262, 190, 78, 28, "OK");
    let cancel = Button::new(348, 190, 78, 28, "Cancel");
    let _ = input.take_focus();
    run_modal(win, ok, cancel).then(|| input.value())
}

/// What the Edit Box dialog returns.
#[derive(Debug, Clone)]
pub struct BoxSettings {
    pub spec: BoxSpec,
    pub text: Option<String>,
    pub caption: String,
}

const WRAPS: [u8; 7] = [5, 1, 2, 0, 3, 6, 0x15];

/// Settings of an existing box. Those the user leaves alone stay exactly as they are.
pub fn show_edit_box_dialog(spec: &BoxSpec, text: Option<&str>, caption: &str) -> Option<BoxSettings> {
    let inches = |v: i32| format!("{:.3}", Wpu(v).to_inches());
    let mut win = Window::default().with_size(440, 372).with_label("Edit Box");
    win.make_modal(true);

    let mut body = MultilineInput::new(90, 14, 336, 90, "Text:");
    match text {
        Some(t) => body.set_value(t),
        None => body.deactivate(),
    }
    let size = |x, y, label, (kind, v): (u8, u16)| {
        let mut f = FloatInput::new(x, y, 90, 24, label);
        f.set_value(&if kind == 0 { inches(i32::from(v)) } else { "0".to_string() });
        f.set_tooltip("Inches; 0 for the size of the content");
        f
    };
    let w_in = size(90, 114, "Width (in):", spec.width);
    let h_in = size(336, 114, "Height (in):", spec.height);

    let character = spec.anchor() == BoxAnchor::Character;
    let choice = |x, y, w, label, items: &str, value: i32| {
        let mut c = Choice::new(x, y, w, 24, label);
        c.add_choice(items);
        c.set_value(value);
        c
    };
    let mut h_ch = choice(90, 148, 110, "Horizontal:", "Left|Right|Center|Full", i32::from(spec.h_flags >> 2 & 3));
    let mut h_off = FloatInput::new(336, 148, 90, 24, "Offset (in):");
    h_off.set_value(&inches(i32::from(spec.h_offset)));
    let v_items = if character { "Top|Bottom|Center|Baseline" } else { "Top|Bottom|Center|Full" };
    let mut v_ch = choice(90, 182, 110, "Vertical:", v_items, i32::from(spec.v_flags >> 2 & 3));
    let mut v_off = FloatInput::new(336, 182, 90, 24, "Offset (in):");
    v_off.set_value(&inches(i32::from(spec.v_offset)));
    if character {
        h_ch.deactivate();
        h_off.deactivate();
    }
    if spec.anchor() == BoxAnchor::Paragraph {
        v_ch.deactivate();
    }

    let wrap = WRAPS.iter().position(|&w| w == spec.wrap).map_or(-1, |i| i as i32);
    let wraps = "Square Both|Square Left|Square Right|Square Largest|Neither Side|Through Text|Contour Both";
    let wrap_ch = choice(90, 216, 160, "Wrap:", wraps, wrap);
    let border_ch = choice(90, 250, 160, "Border:", "(Unchanged)|None|Single|Double|Thick|Dashed|Dotted", 0);
    let mut fill_in = Input::new(336, 250, 90, 24, "Fill RGB:");
    let fill = spec.fill.map_or(String::new(), |[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"));
    fill_in.set_value(&fill);
    let mut cap_in = Input::new(90, 286, 336, 24, "Caption:");
    cap_in.set_value(caption);

    let ok = ReturnButton::new(258, 330, 80, 28, "OK");
    let cancel = Button::new(346, 330, 80, 28, "Cancel");
    let before: Vec<String> = [&w_in, &h_in, &h_off, &v_off].iter().map(|f| f.value()).collect();
    if !run_modal(win, ok, cancel) {
        return None;
    }

    let mut new = spec.clone();
    let changed = |f: &FloatInput, i: usize| {
        let v = f.value();
        (v != before[i]).then(|| v.trim().parse::<f64>().ok().map(|n| Wpu::from_inches(n).0)).flatten()
    };
    for (size, field, i) in [(&mut new.width, &w_in, 0), (&mut new.height, &h_in, 1)] {
        if let Some(v) = changed(field, i) {
            *size = if v > 0 { (0, v.clamp(MIN_SIDE_WPU, 0xFFFF) as u16) } else { (1, size.1) };
        }
    }
    let align = |flags: &mut u8, c: &Choice| {
        if c.value() != i32::from(*flags >> 2 & 3) {
            // From the margins, as an absolute place has no sides.
            *flags = *flags & !0x0F | (c.value().clamp(0, 3) as u8) << 2 | (*flags & 3).max(1);
        }
    };
    align(&mut new.h_flags, &h_ch);
    align(&mut new.v_flags, &v_ch);
    for (offset, field, i) in [(&mut new.h_offset, &h_off, 2), (&mut new.v_offset, &v_off, 3)] {
        if let Some(v) = changed(field, i) {
            *offset = v.clamp(-32_768, 32_767) as i16;
        }
    }
    if let Some(&w) = usize::try_from(wrap_ch.value()).ok().and_then(|i| WRAPS.get(i)) {
        new.wrap = w;
    }
    if border_ch.value() > 0 {
        new.set_border(border_choice(choice_to_border_style(border_ch.value() - 1)));
    }
    if fill_in.value() != fill {
        new.fill = parse_rgb_hex(&fill_in.value());
        if new.fill != spec.fill {
            new.fill_pattern = None;
        }
    }
    Some(BoxSettings { spec: new, text: text.map(|_| body.value()), caption: cap_in.value() })
}

/// Edit the box at `at`, or the selected or nearest one.
pub fn edit_box(st: &Rc<RefCell<AppState>>, at: Option<usize>) -> bool {
    let at = at.or_else(|| st.borrow().box_to_edit());
    let found = at.and_then(|at| {
        let st = st.borrow();
        let doc = st.document();
        Some((at, doc.box_at(at)?, doc.part_text(at).map(|p| p.1), doc.caption_text(at).unwrap_or_default()))
    });
    let Some((at, spec, text, caption)) = found else {
        crate::dialogs::show_error_dialog("There is no graphics box in this document.");
        return false;
    };
    let Some(new) = show_edit_box_dialog(&spec, text.as_deref(), &caption) else { return false };
    st.borrow_mut().apply_box_settings(at, new);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use wp_core::{Document, GraphicsBoxDef, Token};

    fn is_box(t: &Token) -> bool {
        matches!(t, Token::RawVariable(v) if v.group == 0xDF && v.subgroup < 3)
    }

    fn state(def: GraphicsBoxDef) -> (AppState, usize) {
        let mut doc = Document::new();
        doc.insert_str(&"alpha beta gamma ".repeat(30));
        doc.insert_token(Token::HardReturn);
        doc.insert_text_box(&wp_core::text_with_numbers("Body"), def, None);
        let at = doc.cursor() - 1;
        doc.insert_str(&"alpha beta gamma ".repeat(30));
        let config = wp_render::RenderConfig { width_px: 900, height_px: 700, ..Default::default() };
        let mut st = AppState::new(doc, config);
        st.select_box(Some(at));
        (st, at)
    }

    fn def() -> GraphicsBoxDef {
        GraphicsBoxDef { width_wpu: 2400, height_wpu: 1200, ..GraphicsBoxDef::default() }
    }

    #[test]
    fn dragging_moves_and_resizes_the_selected_box() {
        let (mut st, at) = state(def());
        let (_, r) = st.selected_box().unwrap();
        assert_eq!(st.box_at_px(r.x + 5, r.y + 5, false), Some(at));
        assert_eq!(st.grip_at_px(r.x + 5, r.y + 5), Some(Grip::default()));
        let corner = Grip { right: true, bottom: true, ..Grip::default() };
        assert_eq!(st.grip_at_px(r.x + r.w + 2, r.y + r.h + 2), Some(corner));

        st.drag_selected_box(Grip::default(), 100, 40, 0, 0);
        let (_, moved) = st.selected_box().unwrap();
        assert_eq!((moved.x, moved.y, moved.w, moved.h), (r.x + 100, r.y + 40, r.w, r.h));
        st.drag_selected_box(corner, 30, 20, 0, 0);
        let (_, big) = st.selected_box().unwrap();
        assert_eq!((big.x, big.y, big.w, big.h), (moved.x, moved.y, r.w + 30, r.h + 20));
        let left_top = Grip { left: true, top: true, ..Grip::default() };
        st.drag_selected_box(left_top, -10, -10, 0, 0);
        let (_, big) = st.selected_box().unwrap();
        assert_eq!((big.x, big.y, big.w, big.h), (moved.x - 10, moved.y - 10, r.w + 40, r.h + 30));
        st.undo();
        st.undo();
        st.undo();
        assert_eq!(st.selected_box(), None);
        assert_eq!(st.rendered().boxes_px(), [(at, r)]);
    }

    #[test]
    fn a_box_dragged_above_its_paragraph_goes_to_the_one_before() {
        let (mut st, at) = state(def());
        let (_, r) = st.selected_box().unwrap();
        st.drag_selected_box(Grip::default(), 0, -40, 0, 0);
        let (to, moved) = st.selected_box().unwrap();
        assert!(to < at, "{to}");
        assert_eq!((moved.x, moved.y), (r.x, r.y - 40));
        st.delete_selected_box();
        assert!(!st.document().tokens().iter().any(|t| is_box(&t)));
    }
}
