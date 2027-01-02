//! Border/Fill of paragraphs and pages, and Drop Cap, laid out like WP 8.1's
//! (docs/re/37-format-commands.md).

use crate::format_forms::{whole, Form};
use fltk::button::Button;
use fltk::dialog;
use fltk::draw;
use fltk::enums::Color;
use fltk::menu::Choice;
use fltk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use wp_core::border_styles::{BorderFill, BorderStyle, FillStyle, BORDER_STYLES, FILL_STYLES};
use wp_core::drop_cap::DropCap;

/// `None` in front of the names of a list.
fn with_none<'a>(names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    std::iter::once("<None>").chain(names).collect()
}

fn border_list(form: &Form, x: i32, y: i32, w: i32, now: Option<&'static BorderStyle>) -> Choice {
    let names = with_none(BORDER_STYLES.iter().map(|s| s.name));
    let chosen = now.and_then(|b| names.iter().position(|n| *n == b.name)).unwrap_or(0);
    form.choice(x, y, w, "Border Style:", &names, chosen)
}

fn fill_list(form: &Form, x: i32, y: i32, w: i32, now: Option<&'static FillStyle>) -> Choice {
    let names = with_none(FILL_STYLES.iter().map(|s| s.name));
    let chosen = now.and_then(|f| names.iter().position(|n| *n == f.name)).unwrap_or(0);
    form.choice(x, y, w, "Fill Style:", &names, chosen)
}

fn picked<T>(list: &Choice, styles: &'static [T]) -> Option<&'static T> {
    usize::try_from(list.value() - 1).ok().and_then(|i| styles.get(i))
}

fn color(rgb: &[u8]) -> Color {
    Color::from_rgb(rgb[0], rgb[1], rgb[2])
}

/// A button that shows a colour and asks for another. Returns the cell with it.
pub(crate) fn swatch(mut button: Button, start: [u8; 4], changed: Rc<Cell<bool>>) -> Rc<Cell<[u8; 4]>> {
    let cell = Rc::new(Cell::new(start));
    button.set_color(color(&start));
    let out = cell.clone();
    button.set_callback(move |b| {
        let [r, g, bl, shade] = cell.get();
        let (r, g, bl) = dialog::color_chooser_with_default("Color", dialog::ColorMode::Byte, (r, g, bl));
        cell.set([r, g, bl, shade]);
        changed.set(true);
        b.set_color(Color::from_rgb(r, g, bl));
        // A picture beside it may show the color.
        if let Some(mut win) = b.window() {
            win.redraw();
        }
    });
    out
}

/// WP's Highlight Color dialog: the colour and its shade in percent.
pub fn highlight_color((rgb, shade): ([u8; 3], u8)) -> Option<([u8; 3], u8)> {
    let form = Form::new("Highlight Color", 230, 110);
    form.frame(8, 18, 214, 42, "Color Options");
    let color = swatch(form.color_button(58, 30, "Color:"), [rgb[0], rgb[1], rgb[2], 100], Rc::default());
    let shade = form.spin(150, 28, 60, "Shading:", shade.into(), (0, 100));
    form.run(68).then(|| {
        let [r, g, b, _] = color.get();
        ([r, g, b], crate::format_forms::whole(&shade, 0, 100, 100) as u8)
    })
}

/// What the Paragraph Border and Page Border dialogs answer.
pub struct BorderChoice {
    pub looks: BorderFill,
    pub only_this: bool,
}

/// WP's Paragraph Border and Page Border dialogs. `what` is `Paragraph` or `Page`. The Off button
/// answers with neither border nor fill.
pub fn border_fill(what: &str, now: &BorderFill) -> Option<BorderChoice> {
    let form = Form::new(&format!("{what} Border"), 377, 263);
    form.frame(8, 18, 240, 72, "Border Options");
    let border = border_list(&form, 106, 28, 134, now.border);
    let border_changed = Rc::new(Cell::new(now.border_color.is_some()));
    let line = swatch(form.color_button(106, 60, "Color:"), now.border_color.unwrap_or([0, 0, 0, 100]), border_changed.clone());
    form.frame(8, 108, 240, 76, "Fill Options");
    let fill = fill_list(&form, 106, 118, 134, now.fill);
    let own = now.fill_colors.or(now.fill.map(FillStyle::colors)).unwrap_or([[0, 0, 0, 100], [255, 255, 255, 100]]);
    let fill_changed = Rc::new(Cell::new(now.fill_colors.is_some()));
    let (front_button, back_button) = (form.color_button(84, 152, "Foreground:"), form.color_button(198, 152, "Background:"));
    let front = swatch(front_button, own[0], fill_changed.clone());
    let back = swatch(back_button, own[1], fill_changed.clone());

    let picture = {
        let (border, fill, line, front, back) = (border.clone(), fill.clone(), line.clone(), front.clone(), back.clone());
        let (line_changed, fill_changed) = (border_changed.clone(), fill_changed.clone());
        let looks: Vec<_> = BORDER_STYLES.iter().map(|s| s.look()).collect();
        let whole_page = what == "Page";
        form.preview(262, 10, 80, 122, move |x, y, w, h| {
            crate::page_forms::sheet(x, y, w, h);
            // Around the page, or around the paragraph in the middle of it.
            let (x, y, w, h) = if whole_page { (x + 7, y + 7, w - 18, h - 18) } else { (x + 9, y + 32, w - 22, h - 68) };
            if let Some(f) = picked(&fill, &FILL_STYLES) {
                let mut rgb = f.average();
                if fill_changed.get() {
                    // As much of each as the style has of black and white.
                    let part = u32::from(rgb[0]);
                    let (f, b) = (front.get(), back.get());
                    rgb = std::array::from_fn(|i| ((u32::from(f[i]) * (255 - part) + u32::from(b[i]) * part) / 255) as u8);
                }
                draw::draw_rect_fill(x, y, w, h, color(&rgb));
            }
            crate::page_forms::lines(x + 6, y + 8, w - 12, h - 14, 4, Color::from_rgb(120, 120, 120));
            if let Some(b) = usize::try_from(border.value() - 1).ok().and_then(|i| looks.get(i)) {
                crate::pictures::border(x, y, w, h, b, line_changed.get().then(|| color(&line.get())));
            }
        })
    };
    for mut list in [border.clone(), fill.clone()] {
        let mut picture = picture.clone();
        list.set_callback(move |_| picture.redraw());
    }
    let only = form.check(8, 190, &format!("Apply border to current {} only", what.to_lowercase()), true);
    let off = form.end_button(342, 12, 32, "Off");
    if !form.run(216) {
        return off.get().then(|| BorderChoice { looks: BorderFill::default(), only_this: false });
    }
    let fill = picked(&fill, &FILL_STYLES);
    // A new style has its own shade; only the colours are kept.
    let shade = |mut c: [u8; 4], n: usize| {
        c[3] = if fill == now.fill { c[3] } else { fill.map_or(100, |f| f.colors()[n][3]) };
        c
    };
    let fill_colors = (fill_changed.get() && fill.is_some()).then(|| [shade(front.get(), 0), shade(back.get(), 1)]);
    let border = picked(&border, &BORDER_STYLES);
    let border_color = (border_changed.get() && border.is_some()).then(|| line.get());
    Some(BorderChoice { looks: BorderFill { border, border_color, fill, fill_colors, spacing: now.spacing }, only_this: only.value() })
}

/// What the Drop Cap dialog answers.
pub struct DropCapChoice {
    pub cap: DropCap,
    /// A face for the letters; empty for that of the text.
    pub font: String,
    pub looks: BorderFill,
}

/// The settings of a drop cap. WP spreads them over the six buttons of a property bar and the
/// small dialogs behind them; here they stand in one dialog, under WP's names. `Some(None)` is the
/// button that takes the drop cap away.
pub fn drop_cap(now: &DropCapChoice, faces: &[String]) -> Option<Option<DropCapChoice>> {
    let form = Form::new("Drop Cap", 430, 420);
    let old = &now.cap;
    form.frame(8, 18, 414, 62, "Style and Size");
    let mut names = vec!["<Custom>".to_string()];
    names.extend(DropCap::STYLES.iter().map(|(size, down, margin)| {
        let place = match margin {
            0 => "In Text",
            50 => "Half In Margin",
            _ => "In Margin",
        };
        let down = if *down > 0 { format!(", text {down} down") } else { String::new() };
        format!("{size} Lines High, {place}{down}")
    }));
    let style = (old.lines, old.text_down, old.margin_percent());
    let chosen = DropCap::STYLES.iter().position(|s| *s == style).map_or(0, |i| i + 1);
    let style = form.choice(70, 24, 250, "Style:", &names, chosen);
    let size = form.number(70, 50, 40, "Size:", old.lines.into());
    form.note(114, 50, 90, 22, "Lines High");
    form.frame(8, 100, 414, 56, "Position");
    let down = form.number(300, 104, 40, "Move Surrounding Text Down (Number of Lines):", old.text_down.into());
    let margin = form.number(300, 129, 40, "Move Drop Cap Into Margin (%):", old.margin_percent().into());
    {
        let (mut size, mut down, mut margin) = (size.clone(), down.clone(), margin.clone());
        style.clone().set_callback(move |c| {
            let Some((s, d, m)) = usize::try_from(c.value() - 1).ok().and_then(|i| DropCap::STYLES.get(i)) else { return };
            size.set_value(&s.to_string());
            down.set_value(&d.to_string());
            margin.set_value(&m.to_string());
        });
    }
    form.frame(8, 176, 414, 56, "Font, Border and Fill");
    let mut all_faces = vec!["<Font of the Text>".to_string()];
    all_faces.extend(faces.iter().cloned());
    let chosen = all_faces.iter().position(|f| *f == now.font).unwrap_or(0);
    let font = form.choice(70, 180, 250, "Font:", &all_faces, chosen);
    let border = border_list(&form, 90, 206, 120, now.looks.border);
    let fill = fill_list(&form, 290, 206, 120, now.looks.fill);
    form.frame(8, 252, 414, 110, "Options");
    let characters = form.number(214, 256, 40, "Number of Characters in Drop Cap:", old.characters.max(1).into());
    let word = form.check(14, 282, "Make First Whole Word as Drop Cap", old.characters == 0);
    let wrap = form.check(14, 306, "Wrap Text Around Drop Cap", !old.no_wrap);
    let descender = form.check(214, 306, "Allow for Descender", old.allow_descender);
    let diacritic = form.check(214, 330, "Allow for Diacritic", old.allow_diacritic);
    let none = form.end_button(330, 24, 84, "No Drop Cap");
    if !form.run(374) {
        return none.get().then_some(None);
    }
    let mut cap = old.clone();
    cap.lines = whole(&size, 1, 99, 3) as u8;
    cap.text_down = whole(&down, 0, 99, 0) as u8;
    let percent = whole(&margin, 0, 100, 0) as u8;
    if percent != old.margin_percent() {
        cap.set_margin_percent(percent);
    }
    cap.characters = if word.value() { 0 } else { whole(&characters, 1, 255, 1) as u8 };
    cap.no_wrap = !wrap.value();
    cap.allow_descender = descender.value();
    cap.allow_diacritic = diacritic.value();
    let font = usize::try_from(font.value()).ok().filter(|i| *i > 0).and_then(|i| all_faces.get(i).cloned());
    let looks =
        BorderFill { border: picked(&border, &BORDER_STYLES), fill: picked(&fill, &FILL_STYLES), ..BorderFill::default() };
    Some(Some(DropCapChoice { cap, font: font.unwrap_or_default(), looks }))
}
