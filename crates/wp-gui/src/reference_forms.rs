//! The dialogs behind the bars of Tools > Reference, and those of Define Outline and of File >
//! Document for master documents, laid out like captures of live WP 8.1
//! (docs/re/40-tools-menu.md). The sample texts are ours.

use crate::format_forms::Form;
use fltk::browser::{BrowserScrollbar, CheckBrowser, HoldBrowser};
use fltk::button::Button;
use fltk::app;
use fltk::enums::{Align, CallbackTrigger, Color, Event, Font, FrameType, Key};
use fltk::frame::Frame;
use fltk::input::Input;
use fltk::menu::{Choice, MenuButton};
use fltk::misc::Spinner;
use fltk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wp_core::codes::TocPageFormat;
use wp_core::generate::GenerateOptions;
use wp_core::outline::{OutlinePreset, OutlineStylePacket};
use wp_core::reference_tools::{page_format_from_names, page_format_with_names, StoredDefinition};
use wp_core::refs::{DefinitionOptions, RefDefinition};

const PX: i32 = 12;

/// Where page numbers stand, in the order of WP's codes.
const POSITIONS: [&str; 5] = ["No Numbering", "Text #", "Text (#)", "Text              #", "Text............#"];

/// The styles WP offers for lists and tables it writes.
pub const SYSTEM_STYLES: [&str; 9] = [
    "Index1", "Index2", "List", "TableOfAuth", "TableOfCont1", "TableOfCont2", "TableOfCont3", "TableOfCont4", "TableOfCont5",
];

const BOX_NAMES: [&str; 6] = ["[None]", "Equation Box", "Figure Box", "Table Box", "Text Box", "User Box"];
/// Counters of the boxes in the order of [`BOX_NAMES`].
const BOX_COUNTERS: [Option<u8>; 6] = [None, Some(0x85), Some(0x81), Some(0x82), Some(0x83), Some(0x84)];

/// A list in which one row is chosen.
pub(crate) fn rows(x: i32, y: i32, w: i32, h: i32, items: &[String], chosen: usize) -> HoldBrowser {
    let mut list = HoldBrowser::new(x, y, w, h, None);
    list.set_text_size(PX);
    list.set_has_scrollbar(BrowserScrollbar::VerticalAlways);
    for item in items {
        // Without format codes: a name may start with any character.
        list.add(&format!("@.{item}"));
    }
    if !items.is_empty() {
        list.select(chosen.min(items.len() - 1) as i32 + 1);
    }
    list
}

pub(crate) fn push(x: i32, y: i32, w: i32, label: &str) -> Button {
    let mut b = Button::new(x, y, w, 22, None).with_label(label);
    b.set_label_size(PX);
    b
}

fn sample(x: i32, y: i32, w: i32, h: i32) -> Frame {
    let mut f = Frame::new(x, y, w, h, None);
    f.set_frame(FrameType::DownBox);
    f.set_color(Color::White);
    f.set_label_font(Font::Courier);
    f.set_label_size(11);
    f.set_align(Align::Left | Align::Inside | Align::Top | Align::Clip);
    f
}

/// One line of a sample: `text` and the page number as `position` puts it.
fn sample_line(text: &str, page: &str, position: usize, width: usize) -> String {
    let fill = |c: &str| c.repeat(width.saturating_sub(text.chars().count() + page.chars().count()).max(1));
    match position {
        0 => text.to_string(),
        1 => format!("{text} {page}"),
        2 => format!("{text} ({page})"),
        3 => format!("{text}{}{page}", fill(" ")),
        _ => format!("{text}{}{page}", fill(".")),
    }
}

/// WP's List Style, Index Styles, Table of Contents Styles: which style each of `levels` has.
fn choose_styles(title: &str, levels: &[String], now: &[String], known: &[String]) -> Option<Vec<String>> {
    let form = Form::new(title, 230, 270);
    let mut y = 8;
    let which = (levels.len() > 1).then(|| {
        form.note(8, 4, 200, 18, "Change Style for:");
        let places: Vec<(i32, i32, &str)> = levels.iter().enumerate().map(|(i, l)| (8 + i as i32 * if levels.len() > 2 { 42 } else { 100 }, 24, &l[..])).collect();
        y = 52;
        form.radios(&places, 0)
    });
    form.note(8, y, 200, 18, "Select Style:");
    let names: Vec<String> = known.to_vec();
    let at = |name: &str| names.iter().position(|n| n.eq_ignore_ascii_case(name)).unwrap_or(0);
    let list = rows(8, y + 20, 214, 140, &names, at(&now[0]));
    let chosen = Rc::new(RefCell::new(now.to_vec()));
    let level = Rc::new(Cell::new(0usize));
    {
        let (chosen, level, names) = (Rc::clone(&chosen), Rc::clone(&level), names.clone());
        list.clone().set_callback(move |l| {
            if let Some(name) = names.get((l.value() - 1).max(0) as usize) {
                chosen.borrow_mut()[level.get()] = name.clone();
            }
        });
    }
    if let Some(which) = &which {
        for i in 0..levels.len() {
            let (chosen, level, names, mut list) = (Rc::clone(&chosen), Rc::clone(&level), names.clone(), list.clone());
            which.on_choice(i, move || {
                level.set(i);
                let name = chosen.borrow()[i].clone();
                let row = names.iter().position(|n| n.eq_ignore_ascii_case(&name)).unwrap_or(0) as i32 + 1;
                list.select(row);
                list.middle_line(row);
            });
        }
    }
    let ok = form.run(y + 168);
    let picked = chosen.borrow().clone();
    ok.then_some(picked)
}

/// WP's Page Number Format dialog: that of the document, or one of its own.
fn choose_page_format(now: Option<&str>) -> Option<Option<String>> {
    let form = Form::new("Page Number Format", 260, 140);
    let kind = form.radios(
        &[(8, 6, "Document Page Number Format"), (8, 32, "User-Defined Page Number Format")],
        usize::from(now.is_some()),
    );
    let mut text = form.text(8, 60, 160, "", &now.map_or("[Pg #]".to_string(), page_format_with_names));
    let mut insert = MenuButton::new(176, 60, 74, 22, "Insert");
    insert.set_label_size(PX);
    insert.set_text_size(PX);
    let names = [("Page Number", "[Pg #]"), ("Secondary Number", "[SPg #]"), ("Chapter Number", "[Chp #]"), ("Volume Number", "[Vol #]"), ("Total Pages", "[Tot Pages #]")];
    for (name, _) in names {
        insert.add_choice(name);
    }
    {
        let mut text = text.clone();
        insert.set_callback(move |m| {
            if let Some((_, code)) = names.get(m.value().max(0) as usize) {
                let _ = text.insert(code);
                let _ = text.take_focus();
            }
        });
    }
    let enable = |own: bool, mut a: Input, mut b: MenuButton| {
        if own { (a.activate(), b.activate()) } else { (a.deactivate(), b.deactivate()) };
    };
    enable(now.is_some(), text.clone(), insert.clone());
    for i in 0..2 {
        let (a, b) = (text.clone(), insert.clone());
        kind.on_choice(i, move || enable(i == 1, a.clone(), b.clone()));
    }
    let _ = text.take_focus();
    form.run(94).then(|| (kind.chosen() == 1).then(|| page_format_from_names(&text.value())).filter(|f| !f.trim().is_empty()))
}

fn position_choice(x: i32, y: i32, now: TocPageFormat) -> Choice {
    let mut c = Choice::new(x, y, 130, 22, None);
    for p in POSITIONS {
        c.add_choice(p);
    }
    c.set_value(now.to_u8().into());
    c.set_text_size(PX);
    c
}

fn position_of(c: &Choice) -> TocPageFormat {
    TocPageFormat::from_u8(c.value().clamp(0, 4) as u8).unwrap_or_default()
}

/// Names of the styles in force: those of `options`, or WP's own.
fn style_names(options: &DefinitionOptions, standard: &[&str]) -> Vec<String> {
    standard
        .iter()
        .enumerate()
        .map(|(i, s)| options.styles.get(i).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| s.to_string()))
        .collect()
}

/// The buttons Styles... and Page Numbering... of a definition, and what they have chosen.
struct Chosen {
    styles: Rc<RefCell<Vec<String>>>,
    format: Rc<RefCell<Option<String>>>,
}

fn style_buttons(
    x: [i32; 2],
    y: i32,
    title: &'static str,
    levels: Vec<String>,
    styles: Vec<String>,
    format: Option<String>,
    known: &[String],
    show: impl Fn(&[String]) + 'static,
) -> Chosen {
    let chosen = Chosen { styles: Rc::new(RefCell::new(styles)), format: Rc::new(RefCell::new(format)) };
    show(&chosen.styles.borrow());
    let mut all: Vec<String> = SYSTEM_STYLES.iter().map(|s| s.to_string()).collect();
    all.extend(known.iter().filter(|k| !SYSTEM_STYLES.contains(&&k[..])).cloned());
    let mut b = push(x[0], y, 76, "Styles...");
    let styles = Rc::clone(&chosen.styles);
    b.set_callback(move |_| {
        let now = styles.borrow().clone();
        if let Some(new) = choose_styles(title, &levels, &now, &all) {
            show(&new);
            *styles.borrow_mut() = new;
        }
    });
    let mut b = push(x[1], y, 120, "Page Numbering...");
    let format = Rc::clone(&chosen.format);
    b.set_callback(move |_| {
        let now = format.borrow().clone();
        if let Some(new) = choose_page_format(now.as_deref()) {
            *format.borrow_mut() = new;
        }
    });
    chosen
}

/// WP's Create List, Edit List, Create Table of Authorities and Edit Table of Authorities.
pub fn edit_definition(now: &StoredDefinition, new: bool, known: &[String]) -> Option<StoredDefinition> {
    let toa = matches!(now.definition, RefDefinition::Toa(_));
    let what = if toa { "Table of Authorities" } else { "List" };
    let form = Form::new(&format!("{} {what}", if new { "Create" } else { "Edit" }), 330, 380);
    let label = if toa { "Section Name:" } else { "List Name:" };
    let mut name = form.text(100, 8, 222, label, now.name());
    form.frame(6, 52, 318, 48, "Numbering Format");
    form.note(16, 54, 60, 18, "Style:");
    form.note(180, 54, 100, 18, "Position:");
    let mut style_label = Frame::new(16, 74, 150, 20, None);
    style_label.set_label_size(PX);
    style_label.set_align(Align::Left | Align::Inside | Align::Clip);
    let (format, underline, combine) = match &now.definition {
        RefDefinition::List(d) => (d.format, false, false),
        RefDefinition::Toa(d) => (d.format, d.underlining_allowed, d.combine),
        _ => return None,
    };
    let position = position_choice(184, 74, format);
    let standard = if toa { "TableOfAuth" } else { "List" };
    let title = if toa { "Table of Authorities Style" } else { "List Style" };
    let chosen = style_buttons([40, 160], 108, title, vec![what.to_string()], style_names(&now.options, &[standard]), now.options.page_format.clone(), known, move |s| {
        style_label.clone().set_label(&s[0]);
    });
    let mut picture = sample(8, 138, 314, 78);
    let draw = move |p: usize, f: &mut Frame| {
        let rows = match toa {
            true => [("Anders v. Berg, 12 X.2d 34", "3"), ("City v. Lake, 56 X.3d 78", "11")],
            false => [("Sales by month", "5"), ("Costs by region", "12")],
        };
        let lines: Vec<String> = rows.iter().map(|(t, n)| sample_line(t, n, p, 42)).collect();
        f.set_label(&format!("\n {what}\n\n {}", lines.join("\n ")));
    };
    draw(position.value().max(0) as usize, &mut picture);
    position.clone().set_callback(move |c| draw(c.value().max(0) as usize, &mut picture));
    let (mut captions, mut checks) = (None, None);
    let end = if toa {
        checks = Some([form.check(8, 224, "Underlining Allowed", underline), form.check(8, 248, "Use Dash to Show Consecutive Pages", combine)]);
        280
    } else {
        let at = BOX_COUNTERS.iter().position(|c| *c == now.options.captions).unwrap_or(0);
        captions = Some(form.choice(190, 226, 132, "Auto Reference Box Captions:", &BOX_NAMES, at));
        258
    };
    let _ = name.take_focus();
    if !form.run(end) {
        return None;
    }
    let mut out = now.clone();
    let text = name.value().trim().to_string();
    if text.is_empty() {
        return None;
    }
    match &mut out.definition {
        RefDefinition::List(d) => (d.name, d.format) = (text, position_of(&position)),
        RefDefinition::Toa(d) => {
            (d.section, d.format) = (text, position_of(&position));
            if let Some([u, c]) = &checks {
                (d.underlining_allowed, d.combine) = (u.value(), c.value());
            }
        }
        _ => {}
    }
    out.options.styles = chosen.styles.borrow().clone();
    out.options.page_format = chosen.format.borrow().clone();
    out.options.captions = captions.and_then(|c| BOX_COUNTERS[c.value().clamp(0, 5) as usize]);
    Some(out)
}

/// What a list dialog with Create, Edit, Delete and Retrieve was left with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListAnswer {
    Insert(usize),
    Create,
    Edit(usize),
    Delete(usize),
    Retrieve,
    Close,
}

/// WP's Define List and Define Table of Authorities.
pub fn define_named(toa: bool, all: &[StoredDefinition], chosen: usize) -> ListAnswer {
    let title = if toa { "Define Table of Authorities" } else { "Define List" };
    let form = Form::new(title, 500, 240);
    let heads = if toa { ["Section Name", "ToA Style"] } else { ["List Name", "List Style"] };
    form.note(10, 6, 150, 18, heads[0]);
    form.note(170, 6, 100, 18, heads[1]);
    form.note(270, 6, 120, 18, "Numbering Format");
    let items: Vec<String> = all
        .iter()
        .map(|d| {
            let (format, style) = match &d.definition {
                RefDefinition::List(l) => (l.format, "List"),
                RefDefinition::Toa(t) => (t.format, "TableOfAuth"),
                _ => (TocPageFormat::None, ""),
            };
            let style = d.options.styles.first().filter(|s| !s.is_empty()).cloned().unwrap_or(style.into());
            format!("{}\t{style}\t{}", d.name().replace('\t', " "), POSITIONS[usize::from(format.to_u8())])
        })
        .collect();
    let mut list = rows(8, 26, 390, 140, &[], 0);
    list.set_column_char('\t');
    list.set_column_widths(&[160, 100, 130]);
    for item in &items {
        list.add(item);
    }
    if !items.is_empty() {
        list.select(chosen.min(items.len() - 1) as i32 + 1);
    }
    let create = form.end_button(410, 26, 80, "Create...");
    let edit = form.end_button_if(!all.is_empty(), 410, 62, 80, "Edit...");
    let delete = form.end_button_if(!all.is_empty(), 410, 98, 80, "Delete");
    let retrieve = form.end_button(410, 134, 80, "Retrieve...");
    let insert = form.run_as(178, if all.is_empty() { None } else { Some("Insert") }, "Close");
    let at = (list.value() - 1).max(0) as usize;
    match () {
        _ if create.get() => ListAnswer::Create,
        _ if retrieve.get() => ListAnswer::Retrieve,
        _ if all.is_empty() => ListAnswer::Close,
        _ if edit.get() => ListAnswer::Edit(at),
        _ if delete.get() => ListAnswer::Delete(at),
        _ if insert => ListAnswer::Insert(at),
        _ => ListAnswer::Close,
    }
}

/// WP's Define Index.
pub fn define_index(known: &[String]) -> Option<(RefDefinition, DefinitionOptions)> {
    let form = Form::new("Define Index", 330, 400);
    form.frame(6, 18, 318, 92, "Numbering Format");
    form.note(90, 20, 60, 18, "Style");
    form.note(184, 20, 80, 18, "Position");
    form.note(12, 38, 76, 18, "Heading:");
    form.note(12, 58, 76, 18, "Subheading:");
    let label = |y: i32| {
        let mut f = Frame::new(90, y, 94, 18, None);
        f.set_label_size(PX);
        f.set_align(Align::Left | Align::Inside | Align::Clip);
        f
    };
    let labels = [label(38), label(58)];
    let position = position_choice(186, 44, TocPageFormat::FlushRightDotLeader);
    let dash = form.check(12, 84, "Use Dash to Show Consecutive Pages", true);
    let chosen = style_buttons([40, 160], 118, "Index Styles", vec!["Heading".into(), "Subheading".into()], vec!["Index1".into(), "Index2".into()], None, known, move |s| {
        labels[0].clone().set_label(&s[0]);
        labels[1].clone().set_label(&s[1]);
    });
    let mut picture = sample(8, 148, 314, 92);
    let draw = |p: usize, dash: bool, f: &mut Frame| {
        let pages = if dash { "4-6" } else { "4, 5, 6" };
        let rows = [("Apples", pages), ("  early", "5"), ("  storing", "6"), ("Pears", "9")];
        let lines: Vec<String> = rows.iter().map(|(t, n)| sample_line(t, n, p, 42)).collect();
        f.set_label(&format!("\n {}", lines.join("\n ")));
    };
    draw(4, true, &mut picture);
    {
        let (mut f, d) = (picture.clone(), dash.clone());
        position.clone().set_callback(move |c| draw(c.value().max(0) as usize, d.value(), &mut f));
        let p = position.clone();
        dash.clone().set_callback(move |d| draw(p.value().max(0) as usize, d.value(), &mut picture));
    }
    form.note(8, 246, 200, 18, "Concordance File:");
    let concordance = form.text(8, 266, 250, "", "");
    let mut browse = push(264, 266, 58, "Find...");
    {
        let mut field = concordance.clone();
        browse.set_callback(move |_| {
            if let Some(path) = crate::file_dialog::choose_file(None) {
                field.set_value(&path.to_string_lossy());
            }
        });
    }
    form.run(300).then(|| {
        let options = DefinitionOptions {
            styles: chosen.styles.borrow().clone(),
            page_format: chosen.format.borrow().clone(),
            concordance: concordance.value().trim().to_string(),
            captions: None,
        };
        (RefDefinition::Index { format: position_of(&position), combine: dash.value() }, options)
    })
}

/// WP's Define Table of Contents.
pub fn define_contents(known: &[String]) -> Option<(RefDefinition, DefinitionOptions)> {
    let form = Form::new("Define Table of Contents", 560, 290);
    let mut levels = Spinner::new(130, 8, 46, 22, None).with_label("Number of Levels:");
    levels.set_label_size(PX);
    levels.set_text_size(PX);
    levels.set_range(1.0, 5.0);
    levels.set_step(1.0);
    levels.set_value(1.0);
    form.frame(6, 50, 280, 156, "Numbering Format");
    form.note(12, 52, 40, 18, "Level");
    form.note(56, 52, 60, 18, "Style");
    form.note(150, 52, 60, 18, "Position");
    let mut labels = Vec::new();
    let mut positions = Vec::new();
    for i in 0..5 {
        let y = 72 + 26 * i;
        form.note(18, y, 20, 20, &format!("{}", i + 1));
        let mut f = Frame::new(56, y, 94, 20, None);
        f.set_label_size(PX);
        f.set_align(Align::Left | Align::Inside | Align::Clip);
        labels.push(f);
        positions.push(position_choice(150, y, TocPageFormat::FlushRightDotLeader));
    }
    let standard: Vec<String> = (1..=5).map(|i| format!("TableOfCont{i}")).collect();
    let numbers: Vec<String> = (1..=5).map(|i| i.to_string()).collect();
    let chosen = style_buttons([20, 120], 214, "Table of Contents Styles", numbers, standard, None, known, {
        let labels = labels.clone();
        move |s| labels.iter().zip(s).for_each(|(l, s)| l.clone().set_label(s))
    });
    let picture = sample(294, 18, 258, 188);
    let wrap = form.check(294, 214, "Display Last Level in Wrapped Format", false);
    let draw = {
        let (levels, positions, labels, mut picture, wrap) = (levels.clone(), positions.clone(), labels.clone(), picture, wrap.clone());
        move || {
            let n = levels.value() as usize;
            let rows = ["Fruit", "Apples", "Early apples", "Keeping them", "In the cellar"];
            let lines: Vec<String> = (0..n)
                .map(|i| {
                    let text = format!("{}{}", "  ".repeat(i), rows[i]);
                    sample_line(&text, &format!("{}", i * 2 + 3), positions[i].value().max(0) as usize, 34)
                })
                .collect();
            picture.set_label(&format!("\n {}", lines.join("\n ")));
            for (i, (p, l)) in positions.iter().zip(&labels).enumerate() {
                let (mut p, mut l) = (p.clone(), l.clone());
                if i < n { (p.activate(), l.activate()) } else { (p.deactivate(), l.deactivate()) };
            }
            let mut wrap = wrap.clone();
            if n > 1 { wrap.activate() } else { wrap.deactivate() };
        }
    };
    let draw = Rc::new(RefCell::new(draw));
    (*draw.borrow_mut())();
    levels.set_callback({
        let draw = Rc::clone(&draw);
        move |_| (*draw.borrow_mut())()
    });
    for p in &positions {
        let draw = Rc::clone(&draw);
        p.clone().set_callback(move |_| (*draw.borrow_mut())());
    }
    form.run(246).then(|| {
        let n = (levels.value() as u8).clamp(1, 5);
        let def = wp_core::DefToc {
            num_levels: n,
            formats: std::array::from_fn(|i| position_of(&positions[i])),
            wrap_last_level: n > 1 && wrap.value(),
        };
        let mut styles = chosen.styles.borrow().clone();
        styles.truncate(n.into());
        (RefDefinition::Toc(def), DefinitionOptions { styles, page_format: chosen.format.borrow().clone(), ..Default::default() })
    })
}

/// WP's Create Full Form: section and short form.
pub fn create_full_form(sections: &[String], short: &str) -> Option<(String, String)> {
    let form = Form::new("Create Full Form", 300, 120);
    let mut section = fltk::misc::InputChoice::new(104, 8, 186, 22, None).with_label("Section Name:");
    section.set_label_size(PX);
    section.input().set_text_size(PX);
    for s in sections {
        section.add(&s.replace('/', "\\/"));
    }
    if let Some(first) = sections.first() {
        section.set_value(first);
    }
    let short = form.text(104, 38, 186, "Short Form:", short);
    let _ = section.input().take_focus();
    loop_until(form.run(70), || {
        let (a, b) = (section.value().unwrap_or_default().trim().to_string(), short.value().trim().to_string());
        (!a.is_empty() && !b.is_empty()).then_some((a, b))
    })
}

fn loop_until<T>(ok: bool, value: impl FnOnce() -> Option<T>) -> Option<T> {
    ok.then(value).flatten()
}

/// WP's Edit Full Form and Counter dialogs: one row of a list.
pub fn choose_row(title: &str, heads: &[(&str, i32)], items: &[Vec<String>]) -> Option<usize> {
    let form = Form::new(title, 400, 230);
    let mut x = 10;
    for (head, w) in heads {
        form.note(x, 6, *w, 18, head);
        x += w;
    }
    let mut list = rows(8, 26, 384, 130, &[], 0);
    list.set_column_char('\t');
    list.set_column_widths(&heads.iter().map(|h| h.1).collect::<Vec<_>>());
    for item in items {
        list.add(&item.iter().map(|c| c.replace('\t', " ")).collect::<Vec<_>>().join("\t"));
    }
    list.select(1);
    let value = (form.run(168)).then(|| (list.value() - 1).max(0) as usize);
    value.filter(|i| *i < items.len())
}

/// WP's Generate dialog with its options. WP begins each time with subdocuments saved and no links.
pub fn generate() -> Option<GenerateOptions> {
    let mut how = GenerateOptions { save_subdocuments: true, links: false };
    loop {
        let form = Form::new("Generate", 340, 126);
        form.note(10, 4, 320, 40, "Write all tables of contents, indexes, lists, tables of authorities, cross-references and endnote places now?");
        let options = form.end_button(130, 48, 80, "Options...");
        if form.run(82) {
            return Some(how);
        }
        if !options.get() {
            return None;
        }
        let form = Form::new("Generate Options", 250, 110);
        let save = form.check(12, 10, "Save Subdocuments", how.save_subdocuments);
        let links = form.check(12, 36, "Build Hypertext Links", how.links);
        if form.run(66) {
            how = GenerateOptions { save_subdocuments: save.value(), links: links.value() };
        }
    }
}

/// WP's Include Subdocument: the name of a file.
pub fn include_subdocument() -> Option<String> {
    let form = Form::new("Include Subdocument", 320, 110);
    form.note(8, 6, 200, 18, "Subdocument Name:");
    let mut name = form.text(8, 28, 236, "", "");
    let mut browse = form.file_button(250, 28);
    {
        let mut field = name.clone();
        browse.set_callback(move |_| {
            if let Some(path) = crate::file_dialog::choose_file(None) {
                field.set_value(&path.to_string_lossy());
            }
        });
    }
    let _ = name.take_focus();
    form.run(62).then(|| name.value().trim().to_string()).filter(|n| !n.is_empty())
}

/// FLTK's list with check marks takes no keys: the arrows move a frame here and the space bar sets the mark.
pub(crate) fn use_keys(list: &mut CheckBrowser) {
    let at = Rc::new(Cell::new(1i32));
    let row = |l: &CheckBrowser| l.text_size() + 2;
    {
        let at = Rc::clone(&at);
        list.draw(move |l| {
            if l.has_focus() && l.nitems() > 0 {
                let y = l.y() + 2 + (at.get() - 1) * row(l) - l.position();
                fltk::draw::push_clip(l.x() + 2, l.y() + 2, l.w() - 4, l.h() - 4);
                fltk::draw::draw_rect_with_color(l.x() + 3, y, l.w() - 6, row(l), fltk::enums::Color::Selection);
                fltk::draw::pop_clip();
            }
        });
    }
    list.handle(move |l, event| match event {
        Event::Focus | Event::Unfocus => {
            l.redraw();
            true
        }
        Event::KeyDown if l.nitems() > 0 => {
            let most = l.nitems() as i32;
            let now = at.get().clamp(1, most);
            let key = app::event_key();
            if key == Key::from_char(' ') {
                // One mark alone cannot be taken away: all go, and the others come back.
                let marked: Vec<i32> = (1..=most).filter(|&i| l.checked(i) != (i == now)).collect();
                l.check_none();
                marked.into_iter().for_each(|i| l.set_checked(i));
                l.do_callback();
            } else {
                let to = match key {
                    Key::Up => now - 1,
                    Key::Down => now + 1,
                    Key::Home => 1,
                    Key::End => most,
                    _ => return false,
                };
                at.set(to.clamp(1, most));
                let (top, room) = ((at.get() - 1) * row(l), l.h() - 4);
                if top < l.position() {
                    l.set_position(top);
                } else if top + row(l) > l.position() + room {
                    l.set_position(top + row(l) - room);
                }
            }
            l.redraw();
            true
        }
        _ => false,
    });
}

fn checked(list: &CheckBrowser, n: usize) -> Vec<bool> {
    (1..=n as i32).map(|i| list.checked(i)).collect()
}

fn mark_all(list: &CheckBrowser, rows: std::iter::StepBy<std::ops::RangeInclusive<i32>>, on: bool) {
    let mut list = list.clone();
    for i in rows {
        // Setting a mark turns it over.
        if list.checked(i) != on {
            list.set_checked(i);
        }
    }
}

/// WP's Expand Master Document: which subdocuments to expand.
pub fn expand_master(names: &[String]) -> Option<Vec<bool>> {
    let form = Form::new("Expand Master Document", 400, 260);
    form.note(8, 4, 200, 18, "Subdocuments:");
    let mut list = CheckBrowser::new(8, 24, 290, 170, None);
    use_keys(&mut list);
    list.set_text_size(PX);
    for name in names {
        list.add(name, true);
    }
    let n = names.len() as i32;
    for (y, label, on) in [(34, "Mark All", true), (70, "Clear All", false)] {
        let mut b = push(308, y, 84, label);
        let list = list.clone();
        b.set_callback(move |_| mark_all(&list, (1..=n).step_by(1), on));
    }
    form.run(206).then(|| checked(&list, names.len()))
}

/// WP's Condense/Save Subdocuments: for each, whether to condense it and whether to save it.
pub fn condense_master(names: &[String]) -> Option<Vec<(bool, bool)>> {
    let form = Form::new("Condense/Save Subdocuments", 520, 280);
    form.note(8, 4, 200, 18, "Subdocuments:");
    let mut list = CheckBrowser::new(8, 24, 390, 190, None);
    use_keys(&mut list);
    list.set_text_size(PX);
    for name in names {
        list.add(&format!("Condense  {name}"), true);
        list.add(&format!("Save  {name}"), true);
    }
    let n = 2 * names.len() as i32;
    for (y, label, first, on) in
        [(30, "Condense All", 1, true), (66, "Clear Condense", 1, false), (102, "Save All", 2, true), (138, "Clear Save", 2, false)]
    {
        let mut b = push(408, y, 104, label);
        let list = list.clone();
        b.set_callback(move |_| mark_all(&list, (first..=n).step_by(2), on));
    }
    form.run(226).then(|| checked(&list, 2 * names.len()).chunks(2).map(|c| (c[0], c[1])).collect())
}

// ---- Define Outline ----

/// What the Outline Define dialog was left with. Numbers are places in the list given to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutlineAnswer {
    Use { at: usize, restart: bool },
    Create,
    Edit(usize),
    Copy(usize),
    Delete(usize),
    Retrieve,
    SaveAs,
    Setup,
    Reset(usize),
    Close,
}

/// WP's Outline Define. `places`: where each definition is kept.
pub fn define_outline(all: &[OutlineStylePacket], places: &[&'static str], chosen: usize, restart: bool) -> OutlineAnswer {
    let form = Form::new("Outline Define", 300, 330);
    form.note(8, 4, 60, 18, "Name");
    let names: Vec<String> = all.iter().map(|d| d.name.clone()).collect();
    let list = rows(8, 24, 196, 140, &names, chosen);
    form.note(8, 168, 120, 18, "Search/Selection");
    let mut search = form.text(8, 188, 196, "", names.get(chosen).map_or("", |n| n));
    let line = |y: i32| {
        let mut f = Frame::new(8, y, 284, 18, None);
        f.set_label_size(PX);
        f.set_align(Align::Left | Align::Inside | Align::Clip);
        f
    };
    let (mut about, mut place) = (line(216), line(236));
    let mut show = {
        let (all, places) = (all.to_vec(), places.to_vec());
        move |at: usize, f: &mut Frame| {
            let Some(d) = all.get(at) else { return };
            let text = if d.description.is_empty() { d.templates[..4].join("  ") } else { d.description.clone() };
            f.set_label(&format!("Description:  {text}").replace('@', "@@"));
            place.set_label(&format!("Location:  {}", places[at]).replace('@', "@@"));
        }
    };
    show(chosen, &mut about);
    {
        let (mut search, mut about, mut show, names) = (search.clone(), about.clone(), show.clone(), names.clone());
        list.clone().set_callback(move |l| {
            let at = (l.value() - 1).max(0) as usize;
            search.set_value(names.get(at).map_or("", |n| n));
            show(at, &mut about);
        });
    }
    {
        let (mut list, names) = (list.clone(), names.clone());
        search.set_trigger(CallbackTrigger::Changed);
        search.set_callback(move |s| {
            let typed = s.value().to_lowercase();
            if let Some(at) = names.iter().position(|n| n.to_lowercase().starts_with(&typed)) {
                list.select(at as i32 + 1);
                show(at, &mut about);
            }
        });
    }
    let start = form.check(8, 262, "Start New Outline", restart);
    let create = form.end_button(212, 24, 80, "Create...");
    let edit = form.end_button(212, 50, 80, "Edit...");
    let mut options = MenuButton::new(212, 76, 80, 22, "Options");
    options.set_label_size(PX);
    options.set_text_size(PX);
    for name in ["Setup...", "Copy...", "Delete...", "Reset...", "Retrieve...", "Save As..."] {
        options.add_choice(name);
    }
    let picked = Rc::new(Cell::new(None));
    {
        let (picked, mut win) = (Rc::clone(&picked), form.window());
        options.set_callback(move |m| {
            picked.set(Some(m.value()));
            win.hide();
        });
    }
    let ok = form.run(290);
    let at = (list.value() - 1).max(0) as usize;
    match (picked.get(), ok) {
        (Some(0), _) => OutlineAnswer::Setup,
        (Some(1), _) => OutlineAnswer::Copy(at),
        (Some(2), _) => OutlineAnswer::Delete(at),
        (Some(3), _) => OutlineAnswer::Reset(at),
        (Some(4), _) => OutlineAnswer::Retrieve,
        (Some(5), _) => OutlineAnswer::SaveAs,
        _ if create.get() => OutlineAnswer::Create,
        _ if edit.get() => OutlineAnswer::Edit(at),
        (_, true) => OutlineAnswer::Use { at, restart: start.value() },
        _ => OutlineAnswer::Close,
    }
}

/// Number signs for the button beside Custom Number.
const SIGNS: [(&str, &str); 10] = [
    ("1  Numbers", "1"),
    ("A  Uppercase Letter", "A"),
    ("a  Lowercase Letter", "a"),
    ("I  Uppercase Roman", "I"),
    ("i  Lowercase Roman", "i"),
    ("0  Leading Zero Digits", "0"),
    ("Bullet", "\u{2022}"),
    ("Hollow Bullet", "\u{25E6}"),
    ("Square Bullet", "\u{25AA}"),
    ("Small Bullet", "\u{B7}"),
];

/// WP's Edit Outline Definition. Styles other than WP's own for the levels are kept, not chosen.
///
/// `styles`: names and packets of the paragraph styles a level can have in place of WP's own (packet 0 stands for a
/// style that is still to be made). The second part of the answer has the place in `styles` for each level.
pub fn edit_outline(now: &OutlineStylePacket, new: bool, styles: &[(String, u16)]) -> Option<(OutlineStylePacket, [Option<usize>; 8])> {
    let form = Form::new("Edit Outline Definition", 320, 476);
    let mut name = form.text(90, 8, 222, "Name:", if new { "" } else { &now.name });
    let description = form.text(90, 36, 222, "Description:", &now.description);
    if !new && now.is_system() {
        name.deactivate();
    }
    form.frame(6, 82, 308, 318, "Outline Definition");
    form.note(14, 86, 100, 18, "Levels:");
    let levels = Rc::new(RefCell::new(now.templates.clone()));
    let show = |all: &[String; 8]| -> Vec<String> { all.iter().enumerate().map(|(i, l)| format!("{}{l}", "  ".repeat(i))).collect() };
    let list = rows(14, 106, 150, 134, &show(&levels.borrow()), 0);
    form.note(176, 86, 130, 18, "Custom Number:");
    let mut custom = form.text(176, 106, 84, "", &now.templates[0]);
    let mut signs = MenuButton::new(264, 106, 44, 22, "");
    signs.set_text_size(PX);
    signs.set_tooltip("Put in a number or bullet");
    for (name, _) in SIGNS {
        signs.add_choice(name);
    }
    form.note(176, 136, 130, 18, "Quick Numbers:");
    let quick_names = ["Paragraph", "Outline", "Legal", "Bullets", "User defined"];
    let quick_kinds = [OutlinePreset::Paragraph, OutlinePreset::Outline, OutlinePreset::Legal2, OutlinePreset::Bullets];
    let preset = |k: OutlinePreset| OutlineStylePacket::of_wp(k).templates;
    let found = quick_kinds.iter().position(|k| preset(*k) == now.templates).unwrap_or(4);
    let quick = form.choice(176, 156, 132, "", &quick_names, found);
    let chosen: Rc<RefCell<[Option<usize>; 8]>> =
        Rc::new(RefCell::new(now.styles.map(|pid| styles.iter().position(|s| pid != 0 && s.1 == pid))));
    form.note(14, 246, 150, 18, "Associated Style:");
    let own = if now.is_headings() { "Heading" } else if now.is_legal() { "Legal" } else { "Level" };
    let style_names = {
        let names: Vec<String> = styles.iter().map(|s| s.0.clone()).collect();
        move |level: usize| -> Vec<String> { std::iter::once(format!("{own} {}", level + 1)).chain(names.iter().cloned()).collect() }
    };
    let style_list = rows(14, 266, 294, 92, &style_names(0), chosen.borrow()[0].map_or(0, |i| i + 1));
    style_list.clone().set_callback({
        let (chosen, list) = (Rc::clone(&chosen), list.clone());
        move |s| chosen.borrow_mut()[(list.value() - 1).clamp(0, 7) as usize] = usize::try_from(s.value() - 2).ok()
    });
    form.note(14, 368, 60, 22, "Options:");
    let options = form.choice(76, 368, 170, "", &["Numbers and Styles", "Numbers Only"], usize::from(!now.uses_level_styles()));
    let redraw = {
        let (levels, mut list) = (Rc::clone(&levels), list.clone());
        move || {
            let at = list.value().max(1);
            for (i, text) in show(&levels.borrow()).iter().enumerate() {
                list.set_text(i as i32 + 1, &format!("@.{text}"));
            }
            list.select(at);
        }
    };
    {
        let (levels, mut custom) = (Rc::clone(&levels), custom.clone());
        let (chosen, mut style_list) = (Rc::clone(&chosen), style_list.clone());
        list.clone().set_callback(move |l| {
            let level = (l.value() - 1).clamp(0, 7) as usize;
            custom.set_value(&levels.borrow()[level]);
            style_list.set_text(1, &format!("@.{}", style_names(level)[0]));
            let row = chosen.borrow()[level].map_or(1, |i| i as i32 + 2);
            style_list.select(row);
            style_list.middle_line(row);
        });
    }
    custom.set_trigger(CallbackTrigger::Changed);
    custom.set_callback({
        let (levels, list, mut quick, mut redraw) = (Rc::clone(&levels), list.clone(), quick.clone(), redraw.clone());
        move |c| {
            levels.borrow_mut()[(list.value() - 1).clamp(0, 7) as usize] = c.value();
            quick.set_value(4);
            redraw();
        }
    });
    signs.set_callback({
        let mut custom = custom.clone();
        move |m| {
            if let Some((_, sign)) = SIGNS.get(m.value().max(0) as usize) {
                let _ = custom.insert(sign);
                custom.do_callback();
                let _ = custom.take_focus();
            }
        }
    });
    quick.clone().set_callback({
        let (levels, list, mut custom, mut redraw) = (Rc::clone(&levels), list.clone(), custom.clone(), redraw);
        move |q| {
            if let Some(kind) = quick_kinds.get(q.value().max(0) as usize) {
                *levels.borrow_mut() = preset(*kind);
                custom.set_value(&levels.borrow()[(list.value() - 1).clamp(0, 7) as usize]);
                redraw();
            }
        }
    });
    let _ = if name.active() { name.take_focus() } else { custom.take_focus() };
    if !form.run(412) || name.value().trim().is_empty() {
        return None;
    }
    let def = OutlineStylePacket::custom(&name.value(), &description.value(), &levels.borrow(), options.value() == 0);
    let chosen = *chosen.borrow();
    Some((def, chosen))
}

/// WP's Setup of outline definitions: what is listed (document, personal library, WP's own) and where new ones go.
/// WP has a shared library of a network too.
pub fn outline_setup(shown: [bool; 3], personal: bool) -> Option<([bool; 3], bool)> {
    let form = Form::new("Outline Define Setup", 330, 150);
    form.frame(6, 16, 158, 86, "Display");
    form.frame(170, 16, 154, 86, "Default");
    let checks = [(22, "Current Document"), (46, "Personal Library"), (70, "System Styles")];
    let checks = std::array::from_fn::<_, 3, _>(|i| form.check(12, checks[i].0, checks[i].1, shown[i]));
    let place = form.radios(&[(176, 22, "Current Document"), (176, 46, "Personal")], usize::from(personal));
    form.run(108).then(|| (std::array::from_fn(|i| checks[i].value()), place.chosen() == 1))
}

/// A name for a copy, or another single line of text.
pub fn ask_name(title: &str, label: &str, now: &str) -> Option<String> {
    let form = Form::new(title, 320, 90);
    form.note(8, 6, 300, 18, label);
    let mut name = form.text(8, 26, 304, "", now);
    let _ = name.take_focus();
    form.run(58).then(|| name.value().trim().to_string()).filter(|n| !n.is_empty())
}
