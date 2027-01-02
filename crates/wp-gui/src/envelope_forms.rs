//! Format > Envelope and Format > Labels, after captures of live WP 8.1 (docs/re/42-menu-gate.md). The lists
//! of addresses are those of the address book.

use crate::address_forms;
use crate::dialogs::{button_dialog, show_error_dialog};
use crate::file_actions::set_prefs;
use crate::format_forms::{menu_text, whole, wpu, Form};
use crate::state::AppState;
use fltk::enums::{Align, CallbackTrigger, Color};
use fltk::frame::Frame;
use fltk::input::MultilineInput;
use fltk::prelude::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wp_core::address_book::{AddressBook, Entry};
use wp_core::paper::Paper;
use wp_core::sheet::LabelForm;
use wp_core::{EnvelopeSize, EnvelopeSpec};

type State = Rc<RefCell<AppState>>;
const PX: i32 = 12;
const NEW: &str = "<New Address>";

/// An entry of the book with these lines: the first is the name.
fn entry_of(text: &str) -> Option<Entry> {
    let mut lines = text.trim().lines().map(str::trim);
    let name = lines.next().filter(|n| !n.is_empty())?.to_string();
    Some(Entry { first_name: name, street: lines.collect::<Vec<_>>().join("\n"), ..Entry::default() })
}

/// One half of the dialog: a field for the address, the list of addresses and its buttons.
struct Side {
    text: MultilineInput,
    font: Rc<RefCell<Option<(String, u32)>>>,
}

fn side(form: &Form, x: i32, title: &str, text: &str, font: Option<(String, u32)>, book: &Path, faces: &[String], usual: (String, u32)) -> Side {
    form.frame(x, 18, 286, 192, title);
    let mut area = MultilineInput::new(x + 8, 26, 270, 84, None);
    area.set_text_size(PX);
    area.set_value(text);
    let mut list = fltk::menu::Choice::new(x + 8, 116, 270, 22, None);
    list.set_text_size(PX);
    let entries: Rc<RefCell<Vec<Entry>>> = Rc::default();
    let fill = {
        let (entries, mut list, book) = (entries.clone(), list.clone(), book.to_path_buf());
        move |chosen: Option<u64>| {
            let all = AddressBook::load(&book).map(|b| b.entries).unwrap_or_default();
            list.clear();
            list.add_choice(&menu_text(NEW));
            all.iter().for_each(|e| _ = list.add_choice(&menu_text(&e.name())));
            list.set_value(chosen.and_then(|id| all.iter().position(|e| e.id == id)).map_or(0, |i| i as i32 + 1));
            *entries.borrow_mut() = all;
        }
    };
    fill.clone()(None);
    let (mut add, mut delete) = (form.button(x + 8, 146, 58, "Add..."), form.button(x + 72, 146, 66, "Delete..."));
    let mut font_button = form.button(x + 220, 146, 58, "Font...");
    let adjust = {
        let (area, list, mut add, mut delete) = (area.clone(), list.clone(), add.clone(), delete.clone());
        move || {
            if list.value() == 0 && !area.value().trim().is_empty() { add.activate() } else { add.deactivate() }
            if list.value() > 0 { delete.activate() } else { delete.deactivate() }
        }
    };
    adjust.clone()();
    {
        let (entries, mut area, mut adjust) = (entries.clone(), area.clone(), adjust.clone());
        list.set_callback(move |l| {
            let chosen = usize::try_from(l.value() - 1).ok().and_then(|i| entries.borrow().get(i).map(Entry::address));
            area.set_value(&chosen.unwrap_or_default());
            adjust();
        });
    }
    {
        let mut adjust = adjust.clone();
        area.set_trigger(CallbackTrigger::Changed);
        area.set_callback(move |_| adjust());
    }
    {
        let (area, book, mut fill, mut adjust) = (area.clone(), book.to_path_buf(), fill.clone(), adjust.clone());
        add.set_callback(move |_| {
            let Some(entry) = entry_of(&area.value()) else { return };
            match AddressBook::update(&book, |b| b.put(entry)) {
                Ok((_, id)) => fill(Some(id)),
                Err(e) => show_error_dialog(&e),
            }
            adjust();
        });
    }
    {
        let (entries, book, list, mut area, mut fill, mut adjust) = (entries, book.to_path_buf(), list.clone(), area.clone(), fill, adjust);
        delete.set_callback(move |_| {
            let Some(entry) = usize::try_from(list.value() - 1).ok().and_then(|i| entries.borrow().get(i).cloned()) else { return };
            if button_dialog("Delete Address", &format!("Delete {} from the address book?", entry.name()), ["&Yes", "&No"]) != Some(0) {
                return;
            }
            if let Err(e) = AddressBook::update(&book, |b| b.remove(&[entry.id])) {
                show_error_dialog(&e);
            }
            fill(None);
            area.set_value("");
            adjust();
        });
    }
    let font = Rc::new(RefCell::new(font));
    {
        let (font, faces) = (font.clone(), faces.to_vec());
        font_button.set_callback(move |_| {
            let (family, size) = font.borrow().clone().unwrap_or_else(|| usual.clone());
            if let Some(new) = crate::wp_dialogs::show_font_dialog(&faces, &family, size, &[]) {
                *font.borrow_mut() = Some((new.family, (new.size_pt * 50.0).round().clamp(50.0, 60_000.0) as u32));
            }
        });
    }
    Side { text: area, font }
}

/// "Envelope Options" (246 x 360): where the addresses stand, and the bar code.
fn options(spec: &mut EnvelopeSpec) {
    let (from, to) = spec.places();
    let form = Form::new("Envelope Options", 290, 340);
    let pair = |y: i32, title: &str, at: (i32, i32)| {
        form.frame(8, y, 274, 62, title);
        (
            form.spin_length(150, y + 8, 70, "Horizontal Position:", at.0, (0, 30_000)),
            form.spin_length(150, y + 34, 70, "Vertical Position:", at.1, (0, 30_000)),
        )
    };
    let back = pair(18, "Return Address Position", from);
    let mail = pair(100, "Mailing Address Position", to);
    form.frame(8, 182, 274, 82, "USPS Bar Code Options");
    let now = if !spec.include_postnet { 0 } else { 1 + usize::from(spec.postnet_below) };
    let bars =
        form.radios(&[(14, 186, "None"), (14, 212, "Include and Position Above Address"), (14, 238, "Include and Position Below Address")], now);
    if form.run(276) {
        let read = |f: &(fltk::input::Input, fltk::input::Input), old: (i32, i32)| (wpu(&f.0, 0, 30_000, old.0), wpu(&f.1, 0, 30_000, old.1));
        spec.return_at = Some(read(&back, from));
        spec.mail_at = Some(read(&mail, to));
        (spec.include_postnet, spec.postnet_below) = (bars.chosen() > 0, bars.chosen() == 2);
    }
}

thread_local! {
    /// The return address and the settings of the last envelope.
    static LAST: RefCell<Option<EnvelopeSpec>> = const { RefCell::new(None) };
}

/// Format > Envelope (614 x 426). OK puts the envelope behind the document, as in WP; Print prints it alone.
pub fn envelope(state: &State) -> bool {
    let book = address_forms::book_path(&state.borrow());
    let (faces, usual) = (state.borrow().font_faces(), {
        let (family, size) = state.borrow().initial_font();
        (family, size)
    });
    let mut spec = LAST.take().unwrap_or_else(|| EnvelopeSpec { include_postnet: false, ..EnvelopeSpec::default() });
    spec.mailing_address = wp_core::detect_mailing_address(state.borrow().document()).unwrap_or_default();
    let mut print_return = true;
    loop {
        let own = state.borrow().preferences().file_menu.paper_sizes.clone();
        let papers: Vec<Paper> = Paper::standard().into_iter().chain(own.lines().filter_map(Paper::from_line)).filter(|p| p.envelope).collect();
        let (w, h) = spec.size.dimensions_wpu();
        let usual_size = papers.iter().position(|p| p.name == "Envelope (COM 10)").unwrap_or(0);
        let chosen = papers.iter().position(|p| (p.width_wpu, p.height_wpu) == (w, h)).unwrap_or(usual_size);
        let form = Form::new("Envelope", 600, 420);
        let back = side(&form, 6, "Return Addresses", &spec.return_address, spec.return_font.clone(), &book, &faces, usual.clone());
        let mail = side(&form, 306, "Mailing Addresses", &spec.mailing_address, spec.mail_font.clone(), &book, &faces, usual.clone());
        let shown = form.check(14, 180, "Print Return Address", print_return);
        form.frame(346, 228, 246, 132, "Envelopes");
        let names: Vec<String> = papers.iter().map(|p| p.name.clone()).collect();
        let size = form.choice(478, 236, 110, "Envelope Definitions:", &names, chosen);
        form.note(352, 264, 40, 18, "Size:");
        let mut dims = Frame::new(478, 264, 110, 18, None);
        dims.set_align(Align::Left | Align::Inside);
        dims.set_label_size(PX);
        let more = form.end_button(352, 332, 70, "Options...");
        let new_size = form.end_button(446, 332, 140, "Create New Definition...");
        let places = spec.places();
        let picture = {
            let (papers, size, back, mail, shown) = (papers.clone(), size.clone(), back.text.clone(), mail.text.clone(), shown.clone());
            form.preview(6, 224, 330, 138, move |x, y, w, h| {
                let Some(p) = usize::try_from(size.value()).ok().and_then(|i| papers.get(i)) else { return };
                let scale = f64::from(w - 6) / f64::from(p.width_wpu);
                let scale = scale.min(f64::from(h - 6) / f64::from(p.height_wpu));
                let px = |v: i32| (f64::from(v) * scale) as i32;
                let (pw, ph) = (px(p.width_wpu), px(p.height_wpu));
                crate::page_forms::sheet(x, y, pw + 4, ph + 4);
                fltk::draw::set_draw_color(Color::Black);
                fltk::draw::set_font(fltk::enums::Font::Helvetica, 7);
                fltk::draw::push_clip(x, y, pw, ph);
                let write = |text: &str, at: (i32, i32)| {
                    for (i, line) in text.lines().take(9).enumerate() {
                        fltk::draw::draw_text(line, x + px(at.0), y + px(at.1) + 7 + 8 * i as i32);
                    }
                };
                if shown.value() {
                    write(&back.value(), places.0);
                }
                write(&mail.value(), places.1);
                fltk::draw::pop_clip();
            })
        };
        let tell = {
            let (papers, mut dims, mut picture) = (papers.clone(), dims.clone(), picture.clone());
            move |i: i32| {
                let text = usize::try_from(i).ok().and_then(|i| papers.get(i)).map(|p| {
                    format!("{} X {}", crate::dialogs::wpu_to_inches(p.height_wpu), crate::dialogs::wpu_to_inches(p.width_wpu))
                });
                dims.set_label(&text.unwrap_or_default());
                picture.redraw();
            }
        };
        tell.clone()(size.value());
        {
            let mut tell = tell.clone();
            size.clone().set_callback(move |c| tell(c.value()));
        }
        {
            let mut picture = picture;
            shown.clone().set_callback(move |_| picture.redraw());
        }
        // Print beside OK, where WP has it.
        let print = form.end_button(190, 379, 56, "Print");
        let ok = form.run_at(368, 372);
        let pages = papers.get(usize::try_from(size.value()).unwrap_or(0));
        if let Some(p) = pages {
            let new = EnvelopeSize::Custom { width_wpu: p.width_wpu, height_wpu: p.height_wpu };
            if (p.width_wpu, p.height_wpu) != spec.size.dimensions_wpu() {
                (spec.return_at, spec.mail_at) = (None, None);
                spec.size = new;
            }
            spec.name.clone_from(&p.name);
        }
        (spec.return_address, spec.mailing_address) = (back.text.value(), mail.text.value());
        (spec.return_font, spec.mail_font) = (back.font.borrow().clone(), mail.font.borrow().clone());
        print_return = shown.value();
        if more.get() {
            options(&mut spec);
            continue;
        }
        if new_size.get() {
            crate::page_actions::choose_paper(state);
            continue;
        }
        if !ok && !print.get() {
            return false;
        }
        let mut out = spec.clone();
        if !print_return {
            out.return_address.clear();
        }
        LAST.set(Some(spec));
        if ok {
            state.borrow_mut().create_envelope(&out, true);
            return true;
        }
        let alone = wp_core::build_envelope_document(&out);
        crate::file_actions::print_alone(state, &alone, "Envelope");
        return false;
    }
}

// ----------------------------------------------------------------------- Labels

/// A label form with where it came from: 0 built in, 1 the user's own, 2 a label file.
#[derive(Clone)]
struct Known {
    form: LabelForm,
    tractor: bool,
    own: bool,
}

fn to_line(k: &Known) -> String {
    let f = &k.form;
    let m = f.margins;
    format!(
        "{};{};{};{};{};{};{};{};{};{};{};{};{};{};{};{}",
        f.name.replace([';', '\n'], " "), f.sheet.0, f.sheet.1, f.cols, f.rows, f.label.0, f.label.1, f.offset.0, f.offset.1, f.between.0,
        f.between.1, m[0], m[1], m[2], m[3], u8::from(k.tractor)
    )
}

fn from_line(line: &str) -> Option<Known> {
    let mut parts = line.split(';');
    let name = parts.next()?.trim().to_string();
    let n: Vec<i32> = parts.map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    let [w, h, cols, rows, lw, lh, x, y, bx, by, a, b, c, d, tractor] = n[..] else { return None };
    let fits = !name.is_empty() && (1..=60_000).contains(&w) && (1..=60_000).contains(&h) && (1..=50).contains(&cols) && (1..=100).contains(&rows);
    let fits = fits && [lw, lh].iter().all(|v| (1..=60_000).contains(v)) && [x, y, bx, by, a, b, c, d].iter().all(|v| (0..=60_000).contains(v));
    fits.then(|| Known {
        form: LabelForm {
            name,
            sheet: (w, h),
            cols: cols as u8,
            rows: rows as u8,
            label: (lw, lh),
            offset: (x, y),
            between: (bx, by),
            margins: [a, b, c, d],
        },
        tractor: tractor == 1,
        own: true,
    })
}

/// "Create Labels" and "Edit Labels".
fn edit_label(title: &str, now: &Known) -> Option<Known> {
    let form = Form::new(title, 420, 330);
    let f = &now.form;
    let name = form.text(130, 8, 280, "Label Description:", &f.name);
    form.frame(8, 52, 198, 58, "Sheet Size");
    let (sw, sh) = (form.length(110, 56, 70, "Width:", f.sheet.0), form.length(110, 82, 70, "Height:", f.sheet.1));
    form.frame(214, 52, 198, 58, "Label Size");
    let (lw, lh) = (form.length(316, 56, 70, "Width:", f.label.0), form.length(316, 82, 70, "Height:", f.label.1));
    form.frame(8, 130, 198, 58, "Labels Per Page");
    let cols = form.spin(110, 134, 56, "Columns:", f.cols.into(), (1, 50));
    let rows = form.spin(110, 160, 56, "Rows:", f.rows.into(), (1, 100));
    form.frame(214, 130, 198, 58, "Top Left Label");
    let (ox, oy) = (form.length(316, 160, 70, "Left Edge:", f.offset.0), form.length(316, 134, 70, "Top Edge:", f.offset.1));
    form.frame(8, 208, 198, 58, "Distance Between Labels");
    let (bx, by) = (form.length(110, 212, 70, "Columns:", f.between.0), form.length(110, 238, 70, "Rows:", f.between.1));
    form.frame(214, 208, 198, 58, "Label Margins");
    let m = [(252, 212, "Left:"), (350, 212, "Right:"), (252, 238, "Top:"), (350, 238, "Bottom:")];
    let margins: Vec<_> = m.iter().zip(f.margins).map(|((x, y, l), v)| form.length(*x, *y, 48, l, v)).collect();
    let tractor = form.check(8, 270, "Tractor-Fed", now.tractor);
    if !form.run(292) {
        return None;
    }
    let get = |i: &fltk::input::Input, old: i32| wpu(i, 0, 60_000, old);
    let form = LabelForm {
        name: name.value().trim().to_string(),
        sheet: (get(&sw, f.sheet.0), get(&sh, f.sheet.1)),
        cols: whole(&cols, 1, 50, 1) as u8,
        rows: whole(&rows, 1, 100, 1) as u8,
        label: (get(&lw, f.label.0), get(&lh, f.label.1)),
        offset: (get(&ox, f.offset.0), get(&oy, f.offset.1)),
        between: (get(&bx, f.between.0), get(&by, f.between.1)),
        margins: std::array::from_fn(|i| get(&margins[i], f.margins[i])),
    };
    let (c, r) = (i32::from(form.cols), i32::from(form.rows));
    let wide = form.offset.0 + c * form.label.0 + (c - 1) * form.between.0;
    let high = form.offset.1 + r * form.label.1 + (r - 1) * form.between.1;
    if form.name.is_empty() || wide > form.sheet.0 || high > form.sheet.1 || form.label.0 < 100 || form.label.1 < 100 {
        show_error_dialog(if form.name.is_empty() { "The label needs a description." } else { "The labels do not fit on the sheet." });
        return None;
    }
    Some(Known { form, tractor: tractor.value(), own: true })
}

/// Format > Labels (461 x 402).
pub fn labels(state: &State) -> bool {
    use wp_core::LabelPreset as P;
    let built_in = [P::Avery5160, P::Avery5161, P::Avery5162, P::Avery5163, P::Avery5164, P::Avery5167, P::Avery5371];
    let mut file: Option<(PathBuf, Vec<LabelForm>)> = None;
    let mut name = state.borrow().document().sheet_at_cursor().0.map(|f| f.name).unwrap_or_default();
    let labeled = !name.is_empty();
    // 0 laser, 1 tractor-fed, 2 both.
    let mut feed = 2usize;
    loop {
        let own: Vec<Known> = state.borrow().preferences().file_menu.labels.lines().filter_map(from_line).collect();
        let mut all: Vec<Known> = match &file {
            Some((_, forms)) => forms.iter().map(|f| Known { form: f.clone(), tractor: false, own: false }).collect(),
            None => built_in.iter().map(|p| Known { form: p.spec().form(), tractor: false, own: false }).collect(),
        };
        all.extend(own.iter().cloned());
        let listed: Vec<Known> = all.iter().filter(|k| feed == 2 || k.tractor == (feed == 1)).cloned().collect();
        let at = listed.iter().position(|k| k.form.name == name).unwrap_or(0);
        let form = Form::new("Labels", 470, 404);
        form.frame(6, 18, 458, 184, "Available Labels");
        let feeds = form.radios(&[(12, 22, "Laser"), (110, 22, "Tractor-Fed"), (230, 22, "Both")], feed);
        let names: Vec<&str> = listed.iter().map(|k| k.form.name.as_str()).collect();
        let list = form.list(12, 46, 370, 104, &names, at);
        form.note(12, 152, 120, 18, "Search/Selection");
        let mut search = form.text(12, 170, 370, "", names.get(at).unwrap_or(&""));
        let create = form.end_button(390, 46, 68, "Create...");
        let (mut edit, mut delete) = (form.button(390, 74, 68, "Edit..."), form.button(390, 102, 68, "Delete..."));
        let act = Rc::new(Cell::new(0));
        for (b, n) in [(&mut edit, 1), (&mut delete, 2)] {
            let (act, mut win) = (act.clone(), form.window());
            b.set_callback(move |_| {
                act.set(n);
                win.hide();
            });
        }
        form.frame(6, 222, 360, 82, "Label Details");
        let mut values = Vec::new();
        for (i, l) in ["Sheet Size:", "Label Size:", "Number of Labels:", "Label Type:"].into_iter().enumerate() {
            let y = 226 + 18 * i as i32;
            form.note(12, y, 110, 18, l);
            let mut f = Frame::new(126, y, 230, 18, None);
            f.set_align(Align::Left | Align::Inside);
            f.set_label_size(PX);
            values.push(f);
        }
        let shown = Rc::new(Cell::new(at));
        let picture = {
            let (shown, listed) = (shown.clone(), listed.clone());
            form.preview(380, 224, 74, 86, move |x, y, w, h| {
                let Some(k) = listed.get(shown.get()) else { return };
                let f = &k.form;
                let scale = (f64::from(w - 6) / f64::from(f.sheet.0)).min(f64::from(h - 6) / f64::from(f.sheet.1));
                let px = |v: i32| (f64::from(v) * scale).round() as i32;
                crate::page_forms::sheet(x, y, px(f.sheet.0) + 4, px(f.sheet.1) + 4);
                for r in 0..i32::from(f.rows) {
                    for c in 0..i32::from(f.cols) {
                        let (lx, ly) = (f.offset.0 + c * (f.label.0 + f.between.0), f.offset.1 + r * (f.label.1 + f.between.1));
                        fltk::draw::draw_rect(x + px(lx), y + px(ly), px(f.label.0).max(2), px(f.label.1).max(2));
                    }
                }
            })
        };
        let show = {
            let (listed, shown, mut edit, mut delete) = (listed.clone(), shown.clone(), edit.clone(), delete.clone());
            let inches = crate::dialogs::wpu_to_inches;
            let mut picture = picture;
            move |i: usize| {
                shown.set(i);
                let k = listed.get(i);
                let texts = k.map(|k| {
                    let f = &k.form;
                    [
                        format!("{} X {}", inches(f.sheet.0), inches(f.sheet.1)),
                        format!("{} X {}", inches(f.label.0), inches(f.label.1)),
                        format!("{} X {}", f.cols, f.rows),
                        (if k.tractor { "Tractor-fed" } else { "Laser fed" }).to_string(),
                    ]
                });
                for (f, t) in values.iter_mut().zip(texts.unwrap_or_default()) {
                    f.set_label(&t);
                }
                if k.is_some_and(|k| k.own) { delete.activate() } else { delete.deactivate() }
                if k.is_some() { edit.activate() } else { edit.deactivate() }
                picture.redraw();
            }
        };
        show.clone()(at);
        {
            let (mut show, mut search, names) = (show.clone(), search.clone(), listed.iter().map(|k| k.form.name.clone()).collect::<Vec<_>>());
            list.clone().set_callback(move |l| {
                let i = usize::try_from(l.value() - 1).unwrap_or(0);
                search.set_value(names.get(i).map_or("", |n| n));
                show(i);
            });
        }
        {
            let (mut show, mut list, names) = (show, list.clone(), listed.iter().map(|k| k.form.name.to_lowercase()).collect::<Vec<_>>());
            search.set_trigger(CallbackTrigger::Changed);
            search.set_callback(move |s| {
                let typed = s.value().to_lowercase();
                if let Some(i) = names.iter().position(|n| n.starts_with(&typed)) {
                    list.select(i as i32 + 1);
                    list.middle_line(i as i32 + 1);
                    show(i);
                }
            });
        }
        let refeed = Rc::new(Cell::new(None));
        {
            let (refeed, win) = (refeed.clone(), form.window());
            feeds.on_any(move |i| {
                refeed.set(Some(i));
                win.clone().hide();
            });
        }
        form.frame(6, 324, 360, 30, "Select Label File");
        let source = file.as_ref().map_or("wordexact's own".to_string(), |f| f.0.file_name().unwrap_or_default().to_string_lossy().into_owned());
        form.note(12, 330, 270, 18, &format!("Label File:  {source}"));
        let change = form.end_button(290, 328, 70, "Change...");
        let fill = form.end_button(376, 328, 84, "Addresses...");
        let off = form.end_button_if(labeled, 170, 373, 54, "Off");
        let ok = form.run_at(362, 290);
        let now = listed.get(usize::try_from(list.value() - 1).unwrap_or(0)).cloned();
        if let Some(k) = &now {
            name.clone_from(&k.form.name);
        }
        let keep = |labels: Vec<Known>| set_prefs(state, |p| p.labels = labels.iter().map(to_line).collect::<Vec<_>>().join("\n"));
        if let Some(i) = refeed.get() {
            feed = i;
        } else if off.get() {
            state.borrow_mut().insert_labels(None);
            return true;
        } else if create.get() || act.get() == 1 {
            let Some(mut start) = now.or_else(|| all.first().cloned()) else { continue };
            let old = (act.get() == 1 && start.own).then(|| start.form.name.clone());
            if old.is_none() {
                start.form.name = if create.get() { String::new() } else { format!("{} (own)", start.form.name) };
            }
            let Some(new) = edit_label(if create.get() { "Create Labels" } else { "Edit Labels" }, &start) else { continue };
            name.clone_from(&new.form.name);
            let mut labels = own;
            labels.retain(|k| Some(&k.form.name) != old.as_ref() && k.form.name != new.form.name);
            labels.push(new);
            keep(labels);
        } else if act.get() == 2 {
            if button_dialog("Delete Labels", &format!("Delete the label {name}?"), ["&Yes", "&No"]) == Some(0) {
                keep(own.into_iter().filter(|k| k.form.name != name).collect());
            }
        } else if change.get() {
            let folder = state.borrow().folder_of_document();
            let Some(path) = crate::file_dialog::choose_file(folder.as_deref()) else { continue };
            match std::fs::read(&path).ok().and_then(|b| wp_core::sheet::read_label_file(&b)).filter(|f| !f.is_empty()) {
                Some(forms) => file = Some((path, forms)),
                None => show_error_dialog("The file holds no labels."),
            }
        } else if fill.get() {
            // A document of its own with an address on each label.
            let Some(k) = now else { continue };
            let path = address_forms::book_path(&state.borrow());
            let Some(entries) = address_forms::address_book(path, "Choose") else { continue };
            let texts: Vec<String> = entries.iter().map(Entry::address).collect();
            state.borrow_mut().create_labels_into_new_tab(&k.form, &texts);
            return true;
        } else if ok {
            let Some(k) = now else { continue };
            state.borrow_mut().insert_labels(Some(&k.form));
            return true;
        } else {
            return false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_of_the_user_comes_back_from_the_preferences() {
        let k = Known { form: wp_core::LabelPreset::Avery5160.spec().form(), tractor: true, own: true };
        let back = from_line(&to_line(&k)).unwrap();
        assert_eq!((back.form, back.tractor), (k.form, true));
        assert!(from_line("name;1;2").is_none());
    }

    #[test]
    fn the_first_line_of_an_address_is_the_name() {
        let e = entry_of("Ann Example\n1 High Street\nTown, ST 12345\n").unwrap();
        assert_eq!((e.name().as_str(), e.address().as_str()), ("Ann Example", "Ann Example\n1 High Street\nTown, ST 12345"));
        assert!(entry_of("  \n").is_none());
    }
}
