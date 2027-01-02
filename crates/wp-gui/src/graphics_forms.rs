//! The dialogs for graphics boxes, lines and shapes, laid out like captures of live WP 8.1
//! (docs/re/38-graphics.md).

use crate::border_forms::swatch;
use crate::format_forms::{whole, wpu, Form};
use fltk::enums::{Color, FrameType};
use fltk::frame::Frame;
use fltk::group::Group;
use fltk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use wp_core::border_styles::{FillStyle, FILL_STYLES};
use wp_core::graphics_styles::{BoxLooks, FillLook, StyleSort};
use wp_core::draw_object::{
    DrawObject, LineEnd, ShadowSide, ShapeFill, ShapeLine, ShapeShadow, DASH_STYLES, LINE_WIDTHS, NEW_FILL, SHADOW_RGB,
    SHADOW_WPU,
};
use wp_core::fill::{FillKind, GradientShape};
use wp_core::line_styles;
use wp_core::native_graphics::{
    Border, BoxSpec, LineSpec, LineStyle, StyleLine, CONTENT_EQUATION, CONTENT_IMAGE, CONTENT_TEXT,
};

const DEGREES: [&str; 4] = ["No Rotation", "90 Degrees", "180 Degrees", "270 Degrees"];

/// Alignment and reference of a position as WP stores them.
const fn place(reference: u8, align: u8) -> u8 {
    reference | align << 2
}

fn position_of<const N: usize>(places: [(u8, &str); N], flags: u8) -> Option<usize> {
    places.iter().position(|p| p.0 == flags & 0x0F)
}

/// WP's Box Size dialog.
pub fn box_size(b: &BoxSpec) -> Option<BoxSpec> {
    let form = Form::new("Box Size", 204, 267);
    let mut out = b.clone();
    let full = [b.h_flags >> 2 & 3 == 3, b.v_flags >> 2 & 3 == 3 && b.general & 7 == 0];
    let mut parts = Vec::new();
    for (i, (title, size)) in [("Width", b.width), ("Height", b.height)].into_iter().enumerate() {
        let y = 18 + 108 * i as i32;
        form.frame(5, y, 194, 86, title);
        let chosen = if full[i] { 1 } else if size.0 != 0 { 2 } else { 0 };
        let rows = [(10, y + 6, "Set:"), (10, y + 32, "Full"), (10, y + 58, "Maintain proportions")];
        let radios = form.radios(&rows, chosen);
        let field = form.length(132, y + 6, 60, "", size.1.into());
        // Typing a size chooses Set.
        let (mut typed, set) = (field.clone(), radios.clone());
        typed.set_trigger(fltk::enums::CallbackTrigger::Changed);
        typed.set_callback(move |_| set.choose(0));
        parts.push((radios, field));
    }
    if !form.run(224) {
        return None;
    }
    let [(wide, w), (high, h)] = &parts[..] else { return None };
    for (i, (radios, field, size)) in [(wide, w, &mut out.width), (high, h, &mut out.height)].into_iter().enumerate() {
        let flags = if i == 0 { &mut out.h_flags } else { &mut out.v_flags };
        match radios.chosen() {
            1 => *flags = *flags & !0x0F | place((*flags & 3).max(1), 3),
            kind => {
                if full[i] {
                    *flags &= !0x0C;
                }
                *size = (u8::from(kind == 2), wpu(field, 60, 24_000, size.1.into()) as u16);
            }
        }
    }
    Some(out)
}

const ACROSS: [(u8, &str); 4] = [
    (place(0, 0), "Left Edge of Page"),
    (place(1, 0), "Left Margin"),
    (place(1, 1), "Right Margin"),
    (place(1, 2), "Center of Paragraph"),
];
const COLUMNS: [(u8, &str); 3] =
    [(place(2, 0), "Left Edge of Column"), (place(2, 1), "Right Edge of Column"), (place(2, 2), "Center of Column")];
const DOWN: [(u8, &str); 4] = [
    (place(0, 0), "Top of Page"),
    (place(1, 0), "Top Margin"),
    (place(1, 1), "Bottom Margin"),
    (place(1, 2), "Center of Margins"),
];

/// WP's Box Position dialog. What is asked depends on the anchor.
pub fn box_position(b: &BoxSpec) -> Option<BoxSpec> {
    let form = Form::new("Box Position", 330, 374);
    form.frame(5, 18, 320, 90, "Box Placement");
    let anchor = usize::from(b.general & 7).min(2);
    let rows = [
        (10, 24, "Put Box on Current Page (Page Anchor)"),
        (10, 50, "Put Box in Current Paragraph (Paragraph Anchor)"),
        (10, 76, "Treat Box as Character (Character Anchor)"),
    ];
    let anchors = form.radios(&rows, anchor);
    form.frame(5, 124, 320, 170, "Position Box");
    let names = |p: &[(u8, &'static str)]| p.iter().map(|p| p.1).collect::<Vec<_>>();

    // One group for each anchor; only that of the chosen one is shown.
    let in_column = b.h_flags & 3 == 2;
    let (x, y) = (i32::from(b.h_offset), i32::from(b.v_offset));
    let horizontal = position_of(ACROSS, b.h_flags).unwrap_or(1);
    let on_page = Group::new(8, 126, 314, 164, None);
    let across = form.radios(&[(10, 132, "Place"), (10, 162, "Across Columns")], usize::from(in_column));
    let page_x = form.length(70, 132, 54, "", x);
    let page_from = form.choice(160, 132, 160, "from", &names(&ACROSS), horizontal);
    let first = form.number(132, 162, 30, "", i64::from(b.columns[0].max(1)));
    let last = form.number(214, 162, 30, "through", i64::from(b.columns[1].max(b.columns[0]).max(1)));
    let column_x = form.length(70, 192, 54, "Place", x);
    let column_from = form.choice(160, 192, 160, "from", &names(&COLUMNS), position_of(COLUMNS, b.h_flags).unwrap_or(0));
    form.note(10, 222, 60, 20, "Vertical");
    let page_y = form.length(70, 246, 54, "Place", y);
    let page_down = form.choice(160, 246, 160, "from", &names(&DOWN), position_of(DOWN, b.v_flags).unwrap_or(1));
    on_page.end();
    let in_paragraph = Group::new(8, 126, 314, 164, None);
    form.note(10, 130, 80, 20, "Horizontal");
    let par_x = form.length(70, 156, 54, "Place", x);
    let par_from = form.choice(160, 156, 160, "from", &names(&ACROSS), horizontal);
    form.note(10, 206, 60, 20, "Vertical");
    let par_y = form.length(70, 232, 54, "Place", y);
    form.note(130, 232, 140, 22, "from top of paragraph");
    in_paragraph.end();
    let in_line = Group::new(8, 126, 314, 164, None);
    let rows = [(10, 136, "Top"), (10, 174, "Centered"), (10, 212, "Bottom"), (10, 250, "Content Baseline")];
    let line = form.radios(&rows, [0, 2, 1, 3][usize::from(b.v_flags >> 2 & 3)]);
    in_line.end();
    let taller = form.check(8, 300, "Box Changes Text Line Height", b.v_flags & 0x20 == 0);
    let groups = [on_page, in_paragraph, in_line];
    let show = {
        let (groups, mut taller) = (groups.clone(), taller.clone());
        move |which: usize| {
            for (i, g) in groups.iter().enumerate() {
                let mut g = g.clone();
                if i == which { g.show() } else { g.hide() }
            }
            if which == 2 { taller.show() } else { taller.hide() }
        }
    };
    show.clone()(anchor);
    anchors.on_choose(show);
    if !form.run(331) {
        return None;
    }
    let mut out = b.clone();
    let pick = |list: &fltk::menu::Choice, places: &[(u8, &str)], old: u8| {
        usize::try_from(list.value()).ok().and_then(|i| places.get(i)).map_or(old, |p| p.0 | old & 0xF0)
    };
    let offset = |field: &fltk::input::Input, old: i32| wpu(field, -24_000, 24_000, old) as i16;
    // A box of full width keeps it while its place is not touched.
    let keep = |new: u8, chosen: i32, was: usize, old: u8| {
        if chosen == was as i32 && position_of(ACROSS, old).is_none() { old } else { new }
    };
    let chosen = anchors.chosen();
    out.set_anchor(chosen as u8);
    match chosen {
        0 => {
            if across.chosen() == 1 {
                out.h_flags = pick(&column_from, &COLUMNS, b.h_flags);
                out.h_offset = offset(&column_x, x);
                let first = whole(&first, 1, 24, 1) as u8;
                out.columns = [first, whole(&last, i64::from(first), 24, i64::from(first)) as u8];
            } else {
                let new = pick(&page_from, &ACROSS, b.h_flags);
                out.h_flags = if in_column { new } else { keep(new, page_from.value(), horizontal, b.h_flags) };
                out.h_offset = offset(&page_x, x);
            }
            let new = pick(&page_down, &DOWN, b.v_flags & 0xDF);
            if anchor != 0 || position_of(DOWN, b.v_flags).is_some() || page_down.value() != 1 {
                out.v_flags = new;
            }
            out.v_offset = offset(&page_y, y);
        }
        1 => {
            out.h_flags = keep(pick(&par_from, &ACROSS, b.h_flags), par_from.value(), horizontal, b.h_flags);
            out.h_offset = offset(&par_x, x);
            out.v_offset = offset(&par_y, y);
        }
        _ => {
            out.v_flags = place(1, [0, 2, 1, 3][line.chosen()]) | if taller.value() { 0 } else { 0x20 };
        }
    }
    Some(out)
}

/// What the Box Caption dialog answers: the box and the text of its caption.
pub struct CaptionChoice {
    pub spec: BoxSpec,
    pub text: String,
}

/// WP's Box Caption dialog. The caption is typed here, in place of WP's Edit button.
pub fn box_caption(b: &BoxSpec, text: &str) -> Option<CaptionChoice> {
    let form = Form::new("Box Caption", 400, 330);
    form.frame(5, 18, 230, 130, "Caption Position");
    let side = form.choice(90, 24, 130, "Side of Box:", &["Left", "Right", "Top", "Bottom"], usize::from(b.caption_flags & 3));
    let borders = ["Outside Border", "Inside Border", "On Border"];
    let border = form.choice(90, 50, 130, "Border:", &borders, usize::from(b.caption_flags >> 2 & 3).min(2));
    let align = usize::from(b.caption_flags >> 4 & 3).min(2);
    let position = form.choice(90, 76, 130, "Position:", &["Left or Top", "Right or Bottom", "Centered"], align);
    let in_percent = b.caption_flags & 0x40 != 0;
    let percent_now = if in_percent { i64::from(b.caption_offset) * 100 / 0x8000 } else { 0 };
    let kind = form.radios(&[(10, 102, "Absolute Offset:"), (10, 124, "Percent Offset:")], usize::from(in_percent));
    let length_now = if in_percent { 0 } else { b.caption_offset.into() };
    let length = form.length(150, 102, 70, "", length_now);
    let percent = form.number(150, 124, 70, "", percent_now);
    form.frame(245, 18, 150, 130, "Rotate Caption");
    let turns = [(250, 24, DEGREES[0]), (250, 54, DEGREES[1]), (250, 84, DEGREES[2]), (250, 114, DEGREES[3])];
    let turn = form.radios(&turns, usize::from(b.caption_turns & 3));
    form.frame(5, 168, 390, 56, "Caption Width");
    let kind_now = b.caption_width.0 & 3;
    let fixed = kind_now == 0;
    let share = (i64::from(b.caption_width.1) * 100 + 0x7FFF) / 0xFFFF;
    let chosen = [1, 2, 0][usize::from(kind_now.min(2))];
    let width = form.radios(&[(10, 176, "Auto Width"), (120, 176, "Fixed:"), (250, 176, "Percent:")], chosen);
    let width_length = form.length(184, 176, 56, "", if fixed { b.caption_width.1.into() } else { 0 });
    let width_percent = form.number(326, 176, 50, "", if chosen == 2 { share } else { 100 });
    let caption = form.text(90, 240, 300, "Caption:", text);
    if !form.run(276) {
        return None;
    }
    let mut out = b.clone();
    let pick = |v: i32, max: u8| v.clamp(0, i32::from(max)) as u8;
    let relative = kind.chosen() == 1;
    out.caption_flags = pick(side.value(), 3)
        | pick(border.value(), 2) << 2
        | pick(position.value(), 2) << 4
        | u8::from(relative) << 6
        | b.caption_flags & 0x80;
    out.caption_offset = if relative {
        let v = whole(&percent, -100, 100, percent_now);
        if v == percent_now && in_percent { b.caption_offset } else { (v * 0x8000 / 100).min(0x7FFF) as i16 }
    } else {
        wpu(&length, -24_000, 24_000, length_now) as i16
    };
    out.caption_turns = turn.chosen() as u8;
    out.caption_width = match width.chosen() {
        1 => (0, wpu(&width_length, 120, 24_000, b.caption_width.1.into()) as u16),
        2 if chosen == 2 && whole(&width_percent, 1, 100, share) == share => b.caption_width,
        2 => (1, (whole(&width_percent, 1, 100, 100) * 0xFFFF / 100) as u16),
        _ => (2, 0xFFFF),
    };
    Some(CaptionChoice { spec: out, text: caption.value() })
}

/// What is to become of the content of a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewContent {
    Same,
    Empty,
    Text,
    Image,
    Equation,
}

pub struct ContentChoice {
    pub spec: BoxSpec,
    pub content: NewContent,
    /// Go on to edit the content.
    pub edit: bool,
}

/// WP's Box Content dialog.
pub fn box_content(b: &BoxSpec) -> Option<ContentChoice> {
    let form = Form::new("Box Content", 300, 290);
    let kinds = [(0, "Empty"), (CONTENT_TEXT, "Text"), (CONTENT_IMAGE, "Image"), (CONTENT_EQUATION, "Equation")];
    let now = kinds.iter().position(|k| k.0 == b.content).unwrap_or(1);
    let kind = form.choice(80, 12, 110, "Content:", &kinds.map(|k| k.1), now);
    let edit = form.end_button(220, 12, 70, "Edit...");
    form.frame(6, 58, 288, 62, "Content Position");
    let across = ["Left", "Right", "Centered"];
    let down = ["Top", "Bottom", "Centered"];
    let h = form.choice(160, 64, 110, "Horizontal Position:", &across, usize::from(b.content_align & 3).min(2));
    let v = form.choice(160, 90, 110, "Vertical Position:", &down, usize::from(b.content_align >> 2 & 3).min(2));
    form.frame(6, 140, 288, 58, "Rotate Contents Counterclockwise");
    let rows = [(10, 144, DEGREES[0]), (10, 170, DEGREES[1]), (140, 144, DEGREES[2]), (140, 170, DEGREES[3])];
    let turn = form.radios(&rows, usize::from(b.text_turns & 3));
    let ratio = form.check(6, 206, "Preserve Image Width/Height Ratio", b.content_align & 0x10 == 0);
    if !form.run(238) && !edit.get() {
        return None;
    }
    let mut out = b.clone();
    let pick = |v: i32| v.clamp(0, 2) as u8;
    out.content_align = b.content_align & !0x1F | pick(h.value()) | pick(v.value()) << 2 | u8::from(!ratio.value()) << 4;
    if b.content == CONTENT_TEXT {
        out.text_turns = turn.chosen() as u8;
    }
    let content = match kinds.get(kind.value().max(0) as usize).map(|k| k.0) {
        Some(k) if k == b.content => NewContent::Same,
        Some(0) => NewContent::Empty,
        Some(CONTENT_TEXT) => NewContent::Text,
        Some(CONTENT_IMAGE) => NewContent::Image,
        Some(_) => NewContent::Equation,
        None => NewContent::Same,
    };
    Some(ContentChoice { spec: out, content, edit: edit.get() })
}

/// The names of the border, line or fill styles a dialog offers: `<None>` first.
fn style_choice(form: &Form, at: (i32, i32, i32), label: &str, names: &[String], now: Option<&str>) -> fltk::menu::Choice {
    let mut all = vec!["<None>"];
    all.extend(names.iter().map(String::as_str));
    let listed = now.map(|n| all.iter().position(|a| *a == n));
    // A look that was made for this box alone comes last.
    if listed == Some(None) {
        all.push("<Own Style>");
    }
    let chosen = listed.map_or(0, |at| at.unwrap_or(all.len() - 1));
    form.choice(at.0, at.1, at.2, label, &all, chosen)
}

fn chosen_style(list: &fltk::menu::Choice, names: &[String], now: Option<&str>) -> Option<String> {
    let at = usize::try_from(list.value() - 1).ok()?;
    names.get(at).cloned().or_else(|| now.map(str::to_string))
}

/// What the dialogs need to know of the styles of the document.
pub struct StyleNames {
    pub borders: Vec<String>,
    pub fills: Vec<String>,
}

/// WP's Box Border/Fill dialog. The Off button answers with neither border nor fill.
pub fn box_border(now: &BoxLooks, names: &StyleNames) -> Option<BoxLooks> {
    let form = Form::new("Box Border/Fill", 377, 235);
    form.frame(8, 18, 240, 64, "Border Options");
    let border = style_choice(&form, (106, 34, 134), "Border Style:", &names.borders, now.border.as_deref());
    form.frame(8, 104, 240, 76, "Fill Options");
    let fill = style_choice(&form, (106, 114, 134), "Fill Style:", &names.fills, now.fill.as_deref());
    let listed = |name: Option<&str>| name.and_then(FillStyle::by_name).map(FillStyle::colors);
    let plain = [[0, 0, 0, 100], [255, 255, 255, 100]];
    let own = now.fill_colors.or(listed(now.fill.as_deref())).unwrap_or(plain);
    let changed = Rc::new(Cell::new(now.fill_colors.is_some()));
    let (front, back) = (form.color_button(84, 148, "Foreground:"), form.color_button(198, 148, "Background:"));
    let front = swatch(front, own[0], changed.clone());
    let back = swatch(back, own[1], changed.clone());
    let mut page = Frame::new(262, 10, 80, 122, "");
    page.set_frame(FrameType::BorderBox);
    page.set_color(Color::White);
    let off = form.end_button(342, 12, 32, "Off");
    if !form.run(190) {
        return off.get().then(BoxLooks::default);
    }
    let fill = chosen_style(&fill, &names.fills, now.fill.as_deref());
    let shade = |mut c: [u8; 4], n: usize| {
        c[3] = if fill == now.fill { c[3] } else { listed(fill.as_deref()).map_or(100, |f| f[n][3]) };
        c
    };
    let fill_colors = (changed.get() && fill.is_some()).then(|| [shade(front.get(), 0), shade(back.get(), 1)]);
    Some(BoxLooks { border: chosen_style(&border, &names.borders, now.border.as_deref()), fill, fill_colors })
}

/// WP's Wrap Text dialog.
pub fn box_wrap(b: &BoxSpec) -> Option<BoxSpec> {
    let form = Form::new("Wrap Text", 300, 214);
    form.frame(5, 18, 140, 136, "Wrapping Type");
    let side = b.wrap & 0x0F;
    let in_front = b.layer.0 != wp_core::draw_object::LAYER_BEHIND && b.layer.0 != 0;
    let now = match (side, b.wrap & 0x10 != 0) {
        (6, _) if in_front => 4,
        (6, _) => 3,
        (3 | 4, _) => 2,
        (_, contour) => usize::from(contour),
    };
    let rows = [(10, 24, "Square"), (10, 50, "Contour"), (10, 76, "Neither Side"), (10, 102, "Behind Text"), (10, 128, "In Front of Text")];
    let kind = form.radios(&rows, now);
    form.frame(155, 18, 140, 112, "Wrap Text Around");
    let rows = [(160, 24, "Largest Side"), (160, 50, "Left Side"), (160, 76, "Right Side"), (160, 102, "Both Sides")];
    let at = [0, 1, 2, 5].iter().position(|s| *s == side).unwrap_or(0);
    let sides = form.radios(&rows, at);
    if !form.run(166) {
        return None;
    }
    let mut out = b.clone();
    let on = [0u8, 1, 2, 5][sides.chosen()];
    match kind.chosen() {
        0 => out.wrap = on,
        1 => out.wrap = 0x10 | on,
        2 if now == 2 => {}
        2 => out.wrap = 3,
        n if n == now => {}
        n => out.set_before_text(n == 4),
    }
    Some(out)
}

/// What a box style says: placement, content, height, both positions and width.
fn box_details(b: &BoxSpec) -> [String; 6] {
    let anchor = ["Page", "Paragraph", "Character"][usize::from(b.general & 7).min(2)];
    let content = match b.content {
        CONTENT_TEXT => "Text",
        CONTENT_IMAGE => "Image",
        CONTENT_EQUATION => "Equation",
        _ => "Empty",
    };
    let size = |(kind, v): (u8, u16)| if kind != 0 { "Auto".to_string() } else { crate::dialogs::wpu_to_inches(v.into()) };
    let place = |flags: u8, names: [&str; 4], offset: i16| match flags & 3 {
        0 => crate::dialogs::wpu_to_inches(offset.into()),
        n => format!("{}{}", names[usize::from(flags >> 2 & 3)], if n == 2 { " (Column)" } else { " (Margin)" }),
    };
    let horizontal = match b.general & 7 {
        2 => "With the Text".into(),
        _ => place(b.h_flags, ["Left", "Right", "Center", "Full"], b.h_offset),
    };
    let vertical = match b.general & 7 {
        0 => place(b.v_flags, ["Top", "Bottom", "Center", "Full"], b.v_offset),
        1 => crate::dialogs::wpu_to_inches(b.v_offset.into()),
        _ => "On the Line".into(),
    };
    [anchor.into(), content.into(), size(b.height), horizontal, vertical, size(b.width)]
}

/// Insert > Graphics > Custom Box. `Some(None)` is the Styles... button.
pub fn custom_box(styles: &[(String, BoxSpec)]) -> Option<Option<String>> {
    let form = Form::new("Custom Box", 400, 320);
    let names: Vec<&str> = styles.iter().map(|s| &*s.0).collect();
    form.note(6, 6, 120, 18, "Style Name:");
    let list = form.list(6, 26, 120, 166, &names, 0);
    let more = form.end_button(326, 26, 68, "Styles...");
    let labels = ["Box Placement:", "Content Type:", "Height:", "Horiz Position:", "Vert Position:", "Width:"];
    let about: Vec<[String; 6]> = styles.iter().map(|s| box_details(&s.1)).collect();
    let mut values = Vec::new();
    for (i, name) in labels.into_iter().enumerate() {
        let (x, y) = (if i < 3 { 6 } else { 190 }, 208 + 18 * (i as i32 % 3));
        let mut f = Frame::new(x, y, 96, 18, name);
        f.set_align(fltk::enums::Align::Right | fltk::enums::Align::Inside);
        f.set_label_size(12);
        let mut value = Frame::new(x + 100, y, if i < 3 { 80 } else { 110 }, 18, None);
        value.set_align(fltk::enums::Align::Left | fltk::enums::Align::Inside);
        value.set_label_size(12);
        values.push(value);
    }
    let specs: Vec<BoxSpec> = styles.iter().map(|s| s.1.clone()).collect();
    let shown = Rc::new(Cell::new(0usize));
    let mut picture = {
        let shown = shown.clone();
        form.preview(140, 26, 120, 166, move |x, y, w, h| {
            crate::page_forms::sheet(x, y, w, h);
            crate::page_forms::lines(x + 10, y + 12, w - 24, h - 28, 5, Color::from_rgb(170, 170, 170));
            let Some(b) = specs.get(shown.get()) else { return };
            let (bw, bh) = ((i32::from(b.width.1) / 100).clamp(14, w - 24), if b.height.0 != 0 { 30 } else { (i32::from(b.height.1) / 100).clamp(8, h - 28) });
            let bx = x + 10 + [0, w - 24 - bw, (w - 24 - bw) / 2, 0][usize::from(b.h_flags >> 2 & 3)];
            let (bw, bx) = if b.h_flags >> 2 & 3 == 3 { (w - 24, x + 10) } else { (bw, bx) };
            fltk::draw::draw_rect_fill(bx, y + 14, bw, bh, Color::White);
            match &b.border {
                Some(border) if border.has_lines() => crate::pictures::border(bx, y + 14, bw, bh, border, None),
                _ => {
                    fltk::draw::set_draw_color(Color::from_rgb(120, 120, 120));
                    fltk::draw::draw_rect(bx, y + 14, bw, bh);
                }
            }
        })
    };
    let mut show = move |i: usize| {
        shown.set(i);
        for (f, text) in values.iter_mut().zip(about.get(i).into_iter().flatten()) {
            f.set_label(text);
        }
        picture.redraw();
    };
    show(0);
    list.clone().set_callback(move |l| show(usize::try_from(l.value() - 1).unwrap_or(0)));
    if !form.run(272) {
        return more.get().then_some(None);
    }
    usize::try_from(list.value() - 1).ok().and_then(|i| names.get(i)).map(|n| Some(n.to_string()))
}

/// Another style for a box.
pub fn box_style(styles: &[(String, BoxSpec)], now: Option<&str>) -> Option<String> {
    let chosen = styles.iter().position(|s| Some(&*s.0) == now).unwrap_or(0);
    let form = Form::new("Box Styles", 234, 310);
    let names: Vec<&str> = styles.iter().map(|s| &*s.0).collect();
    form.note(6, 6, 120, 18, "Styles:");
    let list = form.list(6, 26, 222, 166, &names, chosen);
    form.run(206).then(|| usize::try_from(list.value() - 1).ok().and_then(|i| names.get(i)).map(|n| n.to_string())).flatten().filter(|s| Some(&**s) != now)
}

/// What the Graphics Styles dialog is left for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StylesAnswer {
    Create(StyleSort),
    Edit(StyleSort, String),
    /// An entry of the Options button.
    Option(usize, StyleSort, String),
}

/// WP's Graphics Styles dialog: a list of each kind of style. `names` lists the styles of a kind. The
/// dialog ends with each button, and is shown again by the caller.
pub fn graphics_styles(sort: StyleSort, names: &dyn Fn(StyleSort) -> Vec<String>, chosen: Option<&str>) -> Option<StylesAnswer> {
    let form = Form::new("Graphics Styles", 240, 348);
    form.frame(5, 18, 158, 56, "Style Type");
    let rows = [(8, 22, "Box"), (86, 22, "Line"), (8, 48, "Border"), (86, 48, "Fill")];
    let index = |sort| StyleSort::ALL.iter().position(|s| *s == sort).unwrap_or(0);
    let sorts = form.radios(&rows, index(sort));
    form.note(6, 78, 120, 18, "Styles:");
    let all: Vec<Vec<String>> = StyleSort::ALL.iter().map(|s| names(*s)).collect();
    let shown = &all[index(sort)];
    let at = chosen.and_then(|c| shown.iter().position(|n| n == c)).unwrap_or(0);
    let list = form.list(6, 98, 158, 166, shown, at);
    {
        let (mut list, all) = (list.clone(), all.clone());
        sorts.on_choose(move |i| {
            list.clear();
            all[i].iter().for_each(|n| list.add(n));
            list.select(1);
        });
    }
    let create = form.end_button(170, 22, 62, "Create...");
    let edit = form.end_button(170, 51, 62, "Edit...");
    let more = crate::style_forms::graphics_options(&form, 170, 80, 64);
    form.note(6, 268, 226, 18, "Viewing: Graphics Styles in Current Document");
    form.run_close(300);
    let i = sorts.chosen();
    let (sort, name) = (StyleSort::ALL[i], usize::try_from(list.value() - 1).ok().and_then(|n| all[i].get(n)).cloned());
    match name {
        _ if create.get() => Some(StylesAnswer::Create(sort)),
        Some(name) if edit.get() => Some(StylesAnswer::Edit(sort, name)),
        name if more.get().is_some() => Some(StylesAnswer::Option(more.get().unwrap_or(0), sort, name.unwrap_or_default())),
        _ => None,
    }
}

/// Ask for the name of a new style.
pub fn style_name() -> Option<String> {
    let form = Form::new("Create Graphics Style", 260, 90);
    let name = form.text(90, 12, 150, "Style Name:", "");
    form.run(46).then(|| name.value().trim().to_string()).filter(|n| !n.is_empty())
}

/// What the dialog of a box style is left for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxStyleAnswer {
    Save,
    Cancel,
    Part(crate::graphics_actions::BoxCommand),
}

/// WP's Edit Box Style dialog with its buttons for each part.
pub fn edit_box_style(name: &str, b: &BoxSpec) -> BoxStyleAnswer {
    use crate::graphics_actions::BoxCommand as C;
    let form = Form::new("Edit Box Style", 350, 290);
    form.note(8, 8, 200, 20, &format!("Style Name: {name}"));
    let [anchor, content, height, across, down, width] = box_details(b);
    let about = format!(
        "Box Placement: {anchor}\nContent Type: {content}\nHoriz Position: {across}\nVert Position: {down}\nWidth: {width}\nHeight: {height}"
    );
    form.note(8, 40, 200, 110, &about);
    let parts = [
        ("Caption...", C::Caption), ("Content...", C::Content), ("Position...", C::Position), ("Size...", C::Size),
        ("Border/Fill...", C::BorderFill), ("Text Wrap...", C::Wrap),
    ];
    let pressed: Vec<_> =
        parts.iter().enumerate().map(|(i, p)| (form.end_button(240, 8 + 25 * i as i32, 100, p.0), p.1)).collect();
    if form.run(170) {
        return BoxStyleAnswer::Save;
    }
    let part = pressed.iter().find(|p| p.0.get());
    part.map_or(BoxStyleAnswer::Cancel, |p| BoxStyleAnswer::Part(p.1))
}

/// The lines of a line style: width, space to the next, color and pattern. Rows without a width are left
/// out.
pub fn edit_line_style(name: &str, style: &LineStyle) -> Option<LineStyle> {
    let form = Form::new("Edit Line Style", 420, 260);
    form.note(8, 6, 300, 18, &format!("Style Name: {name}"));
    let rows: Vec<_> = (0..6usize)
        .map(|i| {
            let y = 40 + 26 * i as i32;
            let line = style.lines.get(i).copied();
            let start = line.unwrap_or(StyleLine { width: 0, gap: 16, rgb: [0; 3], dash: 0 });
            let width = form.length(60, y, 56, &format!("Line {}:", i + 1), start.width.into());
            let gap = form.length(180, y, 56, "Space:", start.gap.into());
            let color = swatch(
                form.color_button(290, y + 2, "Color:"),
                [start.rgb[0], start.rgb[1], start.rgb[2], 100],
                Rc::new(Cell::new(false)),
            );
            let dash = form.choice(322, y, 90, "", &["Solid", "Dashed", "Dotted"], match start.dash { 0 => 0, 4 => 1, _ => 2 });
            (width, gap, color, dash, start)
        })
        .collect();
    if !form.run(206) {
        return None;
    }
    let lines: Vec<StyleLine> = rows
        .iter()
        .filter_map(|(width, gap, color, dash, old)| {
            let c = color.get();
            let pattern = match dash.value() {
                0 => 0,
                1 if old.dash == 4 => old.dash,
                1 => 4,
                _ if !matches!(old.dash, 0 | 4) => old.dash,
                _ => 5,
            };
            let width = wpu(width, 0, 6000, old.width.into()) as u16;
            (width > 0).then(|| StyleLine { width, gap: wpu(gap, 0, 6000, old.gap.into()) as u16, rgb: [c[0], c[1], c[2]], dash: pattern })
        })
        .collect();
    // A style can have more lines than the dialog shows.
    let lines: Vec<StyleLine> = lines.into_iter().chain(style.lines.iter().skip(6).copied()).collect();
    (!lines.is_empty()).then_some(LineStyle { lines })
}

/// The parts of a border style. `look` gives the lines of a line style by its name.
pub fn edit_border_style(
    name: &str,
    b: &Border,
    lines: &[String],
    look: &dyn Fn(&str) -> Option<LineStyle>,
) -> Option<Border> {
    let form = Form::new("Edit Border Style", 430, 370);
    form.note(8, 6, 300, 18, &format!("Style Name: {name}"));
    let looks: Vec<(Option<LineStyle>, &String)> = lines.iter().map(|n| (look(n), n)).collect();
    // A line that is not in the list has a name that no style has.
    let named = |edge: &Option<LineStyle>| {
        edge.as_ref().map(|_| looks.iter().find(|l| l.0 == *edge).map_or("\n", |l| l.1.as_str()))
    };
    form.frame(6, 42, 200, 128, "Lines");
    let sides = ["Left:", "Right:", "Top:", "Bottom:"];
    let edges: Vec<_> = (0..4usize)
        .map(|i| style_choice(&form, (62, 48 + 28 * i as i32, 136), sides[i], lines, named(&b.edges[i])))
        .collect();
    form.frame(214, 42, 208, 128, "Spacing");
    let own = form.check(220, 46, "Set the Spacing", b.exact_spacing);
    form.note(284, 68, 60, 18, "Inside");
    form.note(354, 68, 60, 18, "Outside");
    let spaces: Vec<_> = (0..4usize)
        .map(|i| {
            let y = 86 + 20 * i as i32;
            let inside = form.length(284, y, 56, sides[i], b.inside[i].into());
            (inside, form.length(354, y, 56, "", b.outside[i].into()))
        })
        .collect();
    form.frame(6, 190, 200, 36, "Corners");
    let radius = form.length(120, 196, 60, "Corner Radius:", b.radius.into());
    form.frame(6, 246, 416, 60, "Drop Shadow");
    let places = ["<None>", "Upper Left", "Lower Left", "Lower Right", "Upper Right"];
    let corner = form.choice(62, 252, 120, "Place:", &places, usize::from(b.shadow.0).min(4));
    let depth = form.length(250, 252, 60, "Width:", if b.shadow.0 == 0 { 120 } else { b.shadow.1.into() });
    let rgb = if b.shadow.0 == 0 { [0; 3] } else { b.shadow.2 };
    let shade = swatch(form.color_button(380, 254, "Color:"), [rgb[0], rgb[1], rgb[2], 100], Rc::new(Cell::new(false)));
    if !form.run(318) {
        return None;
    }
    let mut out = b.clone();
    for (i, list) in edges.iter().enumerate() {
        let name = chosen_style(list, lines, named(&b.edges[i]));
        // Lines that are not in the list stay while nothing else is chosen.
        if name.as_deref() != named(&b.edges[i]) {
            out.edges[i] = name.and_then(|n| look(&n));
        }
    }
    out.exact_spacing = own.value();
    for (i, (inside, outside)) in spaces.iter().enumerate() {
        out.inside[i] = wpu(inside, 0, 12_000, b.inside[i].into()) as u16;
        out.outside[i] = wpu(outside, 0, 12_000, b.outside[i].into()) as u16;
    }
    out.radius = wpu(&radius, 0, 6000, b.radius.into()) as u16;
    let c = shade.get();
    out.shadow = (corner.value().clamp(0, 4) as u8, wpu(&depth, 1, 1200, b.shadow.1.into()) as u16, [c[0], c[1], c[2]]);
    if out.shadow.0 == 0 {
        out.shadow = b.shadow;
        out.shadow.0 = 0;
    }
    Some(out)
}

/// The colors and the pattern or gradient of a fill style.
pub fn edit_fill_style(name: &str, f: &FillLook) -> Option<FillLook> {
    let form = Form::new("Edit Fill Style", 330, 230);
    form.note(8, 6, 300, 18, &format!("Style Name: {name}"));
    let kinds = fill_names();
    let at = kinds.iter().skip(1).position(|k| k.1 == f.kind).map_or(1, |i| i + 1);
    let names: Vec<&str> = kinds.iter().skip(1).map(|k| &*k.0).collect();
    let kind = form.choice(100, 34, 190, "Kind of Fill:", &names, at - 1);
    let (angle, center) = match f.kind {
        Some(FillKind::Gradient { degrees, center, .. }) => (degrees.into(), center),
        _ => (0, (0x8000, 0x8000)),
    };
    let percent = |v: u16| (u32::from(v) * 100 / 65_535).into();
    form.frame(6, 78, 318, 36, "Gradient");
    let degrees = form.number(70, 84, 40, "Angle:", angle);
    let x = form.number(180, 84, 40, "Across (%):", percent(center.0));
    let y = form.number(280, 84, 40, "Down (%):", percent(center.1));
    {
        let (mut degrees, mut x, mut y, kinds) = (degrees.clone(), x.clone(), y.clone(), kinds.clone());
        kind.clone().set_callback(move |c| {
            let chosen = usize::try_from(c.value() + 1).ok().and_then(|i| kinds.get(i));
            if let Some((_, Some(FillKind::Gradient { degrees: d, center, .. }))) = chosen {
                degrees.set_value(&d.to_string());
                x.set_value(&(u32::from(center.0) * 100 / 65_535).to_string());
                y.set_value(&(u32::from(center.1) * 100 / 65_535).to_string());
            }
        });
    }
    form.frame(6, 134, 318, 36, "Colors");
    let touched = Rc::new(Cell::new(false));
    let front = swatch(form.color_button(84, 142, "Foreground:"), f.colors[0], touched.clone());
    let shade = form.number(150, 140, 36, "Shade:", f.colors[0][3].into());
    let back = swatch(form.color_button(280, 142, "Background:"), f.colors[1], touched);
    if !form.run(182) {
        return None;
    }
    let mut out = *f;
    let (mut a, b) = (front.get(), back.get());
    a[3] = whole(&shade, 0, 100, f.colors[0][3].into()) as u8;
    out.colors = [a, b];
    out.kind = kinds.get((kind.value() + 1).max(0) as usize).and_then(|k| k.1);
    if let Some(FillKind::Gradient { degrees: d, center, .. }) = &mut out.kind {
        *d = whole(&degrees, 0, 359, (*d).into()) as i16;
        for (field, v) in [(&x, &mut center.0), (&y, &mut center.1)] {
            let now = i64::from(u32::from(*v) * 100 / 65_535);
            let new = whole(field, 0, 100, now);
            if new != now {
                *v = (new * 65_535 / 100) as u16;
            }
        }
    }
    Some(out)
}

/// WP's Image Settings, all kinds of changes in one dialog.
pub fn image_settings(b: &BoxSpec) -> Option<BoxSpec> {
    let form = Form::new("Image Settings", 420, 330);
    const ONE: i64 = 65_536;
    let percent = |v: i32| i64::from(v) * 100 / ONE;
    form.frame(6, 18, 200, 62, "Move Image (%)");
    let right = form.number(130, 24, 60, "Horizontal:", percent(b.shift.0));
    let up = form.number(130, 50, 60, "Vertical:", percent(b.shift.1));
    form.frame(214, 18, 200, 62, "Scale Image (%)");
    let wide = form.number(340, 24, 60, "Scale X:", percent(b.scale.0));
    let high = form.number(340, 50, 60, "Scale Y:", percent(b.scale.1));
    form.frame(6, 98, 200, 36, "Rotate Image");
    let degrees = form.number(130, 104, 60, "Degrees:", i64::from(b.turn) / ONE);
    form.frame(214, 98, 200, 36, "Mirror Image");
    let has = |bit: u8| b.image_flags & bit != 0;
    let mirror_x = form.check(220, 104, "Flip X", has(0x80));
    let mirror_y = form.check(310, 104, "Flip Y", has(0x40));
    form.frame(6, 152, 200, 88, "Color Attributes");
    let light = form.number(130, 158, 60, "Brightness (%):", percent(b.brightness));
    let contrast = form.number(130, 184, 60, "Contrast (%):", percent(b.contrast));
    let invert = form.check(12, 212, "Invert Colors", has(4));
    form.frame(214, 152, 200, 62, "B & W Attributes");
    let black = form.check(220, 158, "Black and White", has(8));
    let threshold = form.number(340, 184, 60, "Threshold (1-255):", b.threshold.into());
    let fill = form.choice(290, 222, 120, "Fill:", &["Normal", "Transparent", "White"], usize::from(b.image_flags & 3).min(2));
    let background = form.check(6, 250, "Show Background", has(0x10));
    let reset = form.end_button(330, 252, 80, "Reset All");
    if !form.run(282) {
        return reset.get().then(|| {
            let plain = BoxSpec::default();
            let mut out = b.clone();
            (out.image_flags, out.scale, out.shift, out.turn) = (plain.image_flags, plain.scale, plain.shift, 0);
            (out.brightness, out.contrast, out.threshold) = (0, 0, plain.threshold);
            out
        });
    }
    let part = |field: &fltk::input::IntInput, low: i64, high: i64, old: i32| {
        let now = percent(old);
        let v = whole(field, low, high, now);
        if v == now { old } else { (v * ONE / 100) as i32 }
    };
    let mut out = b.clone();
    out.shift = (part(&right, -500, 500, b.shift.0), part(&up, -500, 500, b.shift.1));
    out.scale = (part(&wide, 1, 999, b.scale.0), part(&high, 1, 999, b.scale.1));
    let old = i64::from(b.turn) / ONE;
    let v = whole(&degrees, -359, 359, old);
    if v != old {
        out.turn = (v.rem_euclid(360) * ONE) as i32;
    }
    (out.brightness, out.contrast) = (part(&light, -100, 100, b.brightness), part(&contrast, -100, 100, b.contrast));
    out.threshold = whole(&threshold, 1, 255, b.threshold.into()) as u8;
    let bit = |on: bool, bit: u8| if on { bit } else { 0 };
    out.image_flags = fill.value().clamp(0, 2) as u8
        | bit(mirror_x.value(), 0x80)
        | bit(mirror_y.value(), 0x40)
        | bit(invert.value(), 4)
        | bit(black.value(), 8)
        | bit(background.value(), 0x10)
        | b.image_flags & 0x20;
    Some(out)
}

/// The colors, line, fill, ends and shadow of a shape, which WP offers on the property bar of a
/// selected shape.
pub fn shape_look(s: &DrawObject) -> Option<DrawObject> {
    let form = Form::new("Shape", 420, 330);
    form.frame(6, 18, 408, 62, "Line");
    let line = s.line.unwrap_or(ShapeLine { width: LINE_WIDTHS[0], dash: 0, rgb: [0; 3] });
    let mut styles = vec!["<None>".to_string(), "Solid".to_string()];
    styles.extend((1..DASH_STYLES).map(|n| {
        let lengths = wp_core::draw_object::dash_pattern(n.into());
        let pieces: String = lengths.chunks(2).map(|p| if p[0] > 30 { if p[0] > 120 { "\u{2014} " } else { "\u{2013} " } } else { "\u{b7} " }).collect();
        format!("Style {n}  {}", pieces.trim_end())
    }));
    let style = form.choice(60, 24, 140, "Style:", &styles, s.line.map_or(0, |l| usize::from(l.dash) + 1));
    let widths: Vec<String> = LINE_WIDTHS.iter().map(|w| format!("{}\"", f64::from(*w) / 1200.0)).collect();
    let at = LINE_WIDTHS.iter().position(|w| *w >= line.width).unwrap_or(LINE_WIDTHS.len() - 1);
    let width = form.choice(60, 50, 140, "Width:", &widths, at);
    let opaque = |rgb: [u8; 3]| [rgb[0], rgb[1], rgb[2], 100];
    let touched = Rc::new(Cell::new(false));
    let line_rgb = swatch(form.color_button(300, 26, "Color:"), opaque(line.rgb), touched.clone());
    let end_names = ["Flat", "Round", "Square", "Arrow"];
    let end_at = |e: LineEnd| LineEnd::ALL.iter().position(|x| *x == e).unwrap_or(0);
    form.frame(6, 98, 408, 62, if s.kind.is_open() { "Ends" } else { "Fill" });
    let (mut ends, mut fills) = (None, None);
    let fill_now = s.fill.unwrap_or(ShapeFill { fg: NEW_FILL, bg: [255; 3], kind: None });
    let fill_names = fill_names();
    if s.kind.is_open() {
        let start = form.choice(60, 104, 110, "Start:", &end_names, end_at(s.ends[0]));
        let end = form.choice(240, 104, 110, "End:", &end_names, end_at(s.ends[1]));
        ends = Some((start, end));
    } else {
        let all: Vec<&str> = fill_names.iter().map(|f| &*f.0).collect();
        let at = match s.fill {
            None => 0,
            Some(f) => fill_names.iter().skip(1).position(|n| n.1 == f.kind).map_or(1, |i| i + 1),
        };
        let kind = form.choice(60, 104, 190, "Fill:", &all, at);
        let front = swatch(form.color_button(100, 132, "Foreground:"), opaque(fill_now.fg), touched.clone());
        let back = swatch(form.color_button(232, 132, "Background:"), opaque(fill_now.bg), touched.clone());
        fills = Some((kind, at, front, back));
    }
    form.frame(6, 178, 408, 62, "Shadow");
    let shadow_at = s.shadow.and_then(|x| ShadowSide::ALL.iter().position(|y| *y == x.side)).map_or(0, |i| i + 1);
    let sides = ["<None>", "Upper Left", "Lower Left", "Lower Right", "Upper Right"];
    let shadow = form.choice(60, 184, 140, "Shadow:", &sides, shadow_at);
    let shadow_rgb = swatch(form.color_button(300, 186, "Color:"), opaque(s.shadow.map_or(SHADOW_RGB, |x| x.rgb)), touched);
    if !form.run(256) {
        return None;
    }
    let three = |c: [u8; 4]| [c[0], c[1], c[2]];
    let mut out = s.clone();
    out.line = usize::try_from(style.value() - 1).ok().map(|dash| ShapeLine {
        width: if width.value() as usize == at && s.line.is_some() { line.width } else { LINE_WIDTHS[width.value().clamp(0, 9) as usize] },
        dash: dash as u8,
        rgb: three(line_rgb.get()),
    });
    if let Some((start, end)) = ends {
        out.ends = [start, end].map(|c| LineEnd::ALL[c.value().clamp(0, 3) as usize]);
    }
    if let Some((kind, at, front, back)) = fills {
        out.fill = match kind.value() {
            0 => None,
            n => Some(ShapeFill {
                fg: three(front.get()),
                bg: three(back.get()),
                // A fill that is not in the list stays while another is not chosen.
                kind: if n as usize == at && s.fill.is_some() { fill_now.kind } else { fill_names[n as usize].1 },
            }),
        };
    }
    out.shadow = usize::try_from(shadow.value() - 1).ok().and_then(|i| ShadowSide::ALL.get(i)).map(|&side| ShapeShadow {
        side,
        dx: s.shadow.map_or(SHADOW_WPU, |x| x.dx),
        dy: s.shadow.map_or(SHADOW_WPU, |x| x.dy),
        rgb: three(shadow_rgb.get()),
    });
    Some(out)
}

/// The fills of WP's pop-up for shapes: none, one color, 30 patterns and 32 gradients.
fn fill_names() -> Vec<(String, Option<FillKind>)> {
    let mut out = vec![("<None>".to_string(), None), ("One Color".to_string(), None)];
    let named = FILL_STYLES.iter().filter_map(|f| Some((f.name, f.pattern_number()?)));
    let named: std::collections::BTreeMap<u8, &str> = named.map(|(name, n)| (n, name)).collect();
    out.extend((1..=30).map(|n| {
        let name = named.get(&n).map_or_else(|| format!("Pattern {n}"), |s| s.to_string());
        (name, Some(FillKind::Pattern(n)))
    }));
    const Q: [u16; 5] = [0, 0x3FF7, 0x7FFE, 0xBFE5, 0xFFFF];
    let linear = [(0, [(2, 4), (2, 2), (2, 3), (2, 1)]), (90, [(4, 2), (2, 2), (3, 2), (1, 2)]),
        (45, [(4, 4), (2, 2), (3, 3), (1, 1)]), (315, [(0, 2), (2, 2), (1, 3), (3, 1)])];
    for (degrees, centers) in linear {
        for (i, (x, y)) in centers.into_iter().enumerate() {
            let kind = FillKind::Gradient { shape: GradientShape::Linear, steps: 0, degrees, center: (Q[x], Q[y]) };
            out.push((format!("Linear {degrees}\u{b0} {}", i + 1), Some(kind)));
        }
    }
    let round = [(1, 1), (2, 2), (3, 1), (2, 3), (1, 3), (2, 1), (3, 3), (3, 2)];
    for (shape, name) in [(GradientShape::Rectangular, "Rectangular"), (GradientShape::Radial, "Circular")] {
        for (i, (x, y)) in round.into_iter().enumerate() {
            let kind = FillKind::Gradient { shape, steps: 0, degrees: 0, center: (Q[x], Q[y]) };
            out.push((format!("{name} {}", i + 1), Some(kind)));
        }
    }
    out
}

/// What the line dialog is left with.
pub enum LineAnswer {
    Use(Box<LineSpec>),
    /// The Line Styles... button: the styles of the document first, then this dialog again.
    Styles,
}

/// WP's Create and Edit Graphics Line dialog. `own` are the line styles made in the document.
pub fn graphics_line(title: &str, l: &LineSpec, own: &[(String, LineStyle)]) -> Option<LineAnswer> {
    let form = Form::new(title, 600, 400);
    let listed: Vec<&str> = std::iter::once("<Own Style>").chain(line_styles::names()).collect();
    let first_own = listed.len();
    let names: Vec<&str> = listed.iter().copied().chain(own.iter().map(|s| s.0.as_str())).collect();
    let at = match l.style_name {
        Some(n) => names.iter().position(|x| *x == n).unwrap_or(0),
        None => own.iter().position(|s| s.1 == l.style).map_or(0, |i| first_own + i),
    };
    let style = form.choice(90, 10, 150, "Line Style:", &names, at);
    let styles = form.end_button(508, 10, 86, "Line Styles...");
    form.frame(6, 58, 180, 32, "Line Type");
    let kind = form.radios(&[(10, 62, "Horizontal"), (96, 62, "Vertical")], usize::from(l.vertical));
    form.frame(6, 112, 234, 160, "Position/Length");
    let across = ["Set", "Left", "Right", "Centered", "Full", "Column Aligned"];
    let down = ["Set", "Top", "Bottom", "Centered", "Full", "Baseline"];
    let index = |flags: u8| match flags & 3 {
        0 => 0,
        2 => 5,
        _ => 1 + usize::from(flags >> 2 & 3),
    };
    let h = form.choice(90, 120, 110, "Horizontal:", &across, index(l.h_flags));
    let x = form.spin_length(168, 146, 70, "at:", l.h_offset.into(), (-24_000, 24_000));
    let v = form.choice(90, 176, 110, "Vertical:", &down, index(l.v_flags));
    let y = form.spin_length(168, 202, 70, "at:", l.v_offset.into(), (-24_000, 24_000));
    let length = form.spin_length(168, 240, 70, "Length:", l.length.into(), (1, 60_000));
    form.frame(6, 292, 234, 54, "Spacing");
    let above = form.spin_length(168, 296, 70, "Above Line:", l.space[0].into(), (0, 12_000));
    let below = form.spin_length(168, 321, 70, "Below Line:", l.space[1].into(), (0, 12_000));
    form.frame(252, 184, 246, 70, "Change Color");
    let chosen_color = Rc::new(Cell::new(false));
    let color = swatch(
        form.color_button(330, 192, "Line Color:"),
        [l.rgb[0], l.rgb[1], l.rgb[2], 100],
        chosen_color.clone(),
    );
    let own_color = form.check(260, 220, "Use Line Style Color", l.style_color);
    form.frame(252, 276, 246, 70, "Change Thickness");
    let thickness = form.spin_length(330, 284, 76, "Thickness:", l.thickness.into(), (1, 2400));
    let same = i32::from(l.thickness) == l.style.thickness();
    let own_thickness = form.check(260, 314, "Use Line Style Thickness", same);
    // The line by itself, and where it stands on the page.
    let look = {
        let (style, own, old) = (style.clone(), own.to_vec(), l.style.clone());
        let plain = wp_core::Document::new();
        let listed: Vec<Option<LineStyle>> = names.iter().map(|n| plain.line_style_look(n)).collect();
        move || -> LineStyle {
            let i = style.value().max(0) as usize;
            let chosen = match i.checked_sub(first_own) {
                Some(n) => own.get(n).map(|s| s.1.clone()),
                None => listed.get(i).cloned().flatten(),
            };
            chosen.unwrap_or_else(|| old.clone())
        }
    };
    let line_color = {
        let (own_color, chosen_color, color) = (own_color.clone(), chosen_color.clone(), color.clone());
        move || (!own_color.value() || chosen_color.get()).then(|| { let c = color.get(); Color::from_rgb(c[0], c[1], c[2]) })
    };
    let one = {
        let (look, line_color, kind) = (look.clone(), line_color.clone(), kind.clone());
        form.preview(252, 8, 180, 26, move |x, y, w, h| {
            crate::page_forms::sheet(x, y, w, h);
            if kind.chosen() == 1 {
                crate::pictures::line(x + w / 2, y + 3, h - 10, true, &look(), line_color());
            } else {
                let thick = look().thickness() / 16;
                crate::pictures::line(x + 30, y + ((h - 4 - thick) / 2).max(1), w - 64, false, &look(), line_color());
            }
        })
    };
    let page = {
        let (kind, h, v, x_field, y_field, length) = (kind.clone(), h.clone(), v.clone(), x.clone(), y.clone(), length.clone());
        form.preview(326, 42, 92, 120, move |x, y, w, hh| {
            crate::page_forms::sheet(x, y, w, hh);
            // A letter page with margins of an inch: 8 pixels for 1200 WPU.
            let px = |wpu: i32| wpu * 10 / 1200;
            let (left, top, wide, high) = (x + 10, y + 10, w - 24, hh - 24);
            crate::page_forms::lines(left, top, wide, high, 3, Color::from_rgb(150, 150, 150));
            let vertical = kind.chosen() == 1;
            let long = px(wpu(&length, 1, 60_000, 7800)).max(2);
            let (a, d) = (h.value(), v.value());
            let long = if (vertical && d == 4) || (!vertical && a == 4) { if vertical { high } else { wide } } else { long.min(if vertical { high } else { wide }) };
            let thick = (look().thickness() / 48).clamp(1, 10);
            let (lw, lh) = if vertical { (thick, long) } else { (long, thick) };
            let lx = match a {
                0 => x + px(wpu(&x_field, -24_000, 24_000, 0)),
                2 => left + wide - lw,
                3 => left + (wide - lw) / 2,
                _ => left,
            };
            let ly = match d {
                0 => y + px(wpu(&y_field, -24_000, 24_000, 0)),
                2 => top + high - lh,
                3 => top + (high - lh) / 2,
                5 => top + high / 4,
                _ => top,
            };
            fltk::draw::set_draw_color(line_color().unwrap_or(Color::Black));
            fltk::draw::draw_rectf(lx.clamp(x, x + w - 6), ly.clamp(y, y + hh - 6), lw, lh);
        })
    };
    let again = move || {
        one.clone().redraw();
        page.clone().redraw();
    };
    for mut list in [style.clone(), h.clone(), v.clone()] {
        let again = again.clone();
        list.set_callback(move |_| again());
    }
    for mut field in [x.clone(), y.clone(), length.clone()] {
        let again = again.clone();
        field.set_trigger(fltk::enums::CallbackTrigger::Changed);
        field.set_callback(move |_| again());
    }
    {
        let again = again.clone();
        let also = again.clone();
        kind.on_any(move |_| also());
        own_color.clone().set_callback(move |_| again());
    }
    {
        let mut own = own_thickness.clone();
        let mut field = thickness.clone();
        field.set_trigger(fltk::enums::CallbackTrigger::Changed);
        field.set_callback(move |_| own.set_value(false));
    }
    if !form.run(356) {
        return styles.get().then_some(LineAnswer::Styles);
    }
    let mut out = l.clone();
    let vertical = kind.chosen() == 1;
    if vertical != l.vertical {
        out = if vertical { LineSpec::vertical() } else { LineSpec::horizontal() };
    }
    let flags = |list: &fltk::menu::Choice, old: u8| match list.value() {
        v if v as usize == index(old) => old,
        0 => 0,
        5 => 2,
        n => 1 | ((n - 1).clamp(0, 3) as u8) << 2,
    };
    if vertical == l.vertical || h.value() as usize != index(l.h_flags) {
        out.h_flags = flags(&h, l.h_flags);
    }
    if vertical == l.vertical || v.value() as usize != index(l.v_flags) {
        out.v_flags = flags(&v, l.v_flags);
    }
    out.h_offset = wpu(&x, -24_000, 24_000, l.h_offset.into()) as i16;
    out.v_offset = wpu(&y, -24_000, 24_000, l.v_offset.into()) as i16;
    if vertical == l.vertical || length.value() != crate::dialogs::wpu_to_inches(l.length.into()) {
        out.length = wpu(&length, 1, 60_000, l.length.into()) as u16;
    }
    out.space = [wpu(&above, 0, 12_000, l.space[0].into()) as u16, wpu(&below, 0, 12_000, l.space[1].into()) as u16];
    (out.style, out.style_name) = (l.style.clone(), l.style_name);
    if let Some(name) = names.get(style.value().max(0) as usize).filter(|_| style.value() as usize != at && style.value() > 0) {
        match (style.value() as usize).checked_sub(first_own) {
            Some(i) => out.set_own_style(own[i].1.clone()),
            None => _ = out.set_style(name),
        }
    }
    if !own_thickness.value() {
        out.thickness = wpu(&thickness, 1, 2400, l.thickness.into()) as u16;
    } else {
        out.thickness = out.style.thickness().clamp(0, 0xFFFF) as u16;
    }
    // Choosing a color puts that of the style out of use.
    out.style_color = own_color.value() && !chosen_color.get();
    if !out.style_color {
        let c = color.get();
        out.rgb = [c[0], c[1], c[2]];
    }
    Some(LineAnswer::Use(Box::new(out)))
}

/// Insert > Other > Bar Code: the digits, or `None`.
pub fn bar_code() -> Option<String> {
    let form = Form::new("POSTNET Bar Code", 210, 140);
    form.note(8, 6, 194, 52, "Enter an 11-digit Delivery Point Bar Code, a 5-digit ZIP code, or a 9-digit (ZIP + 4)");
    form.note(8, 60, 194, 18, "Bar Code Digits:");
    let digits = form.text(8, 80, 120, "", "");
    form.run(112).then(|| digits.value())
}

/// Which box to edit, as WP asks when none is selected: the number of a box in the document, and
/// what each of them is.
pub fn find_box(boxes: &[String], nearest: usize) -> Option<usize> {
    let form = Form::new("Edit Graphics Box", 300, 250);
    form.note(8, 6, 280, 18, "Document Box Number:");
    let list = form.list(8, 26, 284, 170, boxes, nearest);
    form.run(206).then(|| usize::try_from(list.value() - 1).ok()).flatten()
}
