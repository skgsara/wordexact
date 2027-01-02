//! WP 8.1's own Font, Print and Open/Save As dialogs, rebuilt from captures of the live program
//! with FLTK widgets (docs/re/34-wp-dialogs.md). A control that wordexact has no function for
//! is grey and tells why in its QuickTip.

use crate::dialogs::{FontDialogResult, PrintExportDialogResult, PrintWhat};
use crate::part_dialogs::help_button;
use fltk::app;
use fltk::browser::HoldBrowser;
use fltk::button::{Button, CheckButton, RadioRoundButton, ReturnButton};
use fltk::dialog;
use fltk::enums::{Align, CallbackTrigger, Color, Font, FrameType};
use fltk::frame::Frame;
use fltk::group::Group;
use fltk::input::Input;
use fltk::menu::Choice;
use fltk::misc::Spinner;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use wp_core::Attribute;

fn group(x: i32, y: i32, w: i32, h: i32, title: &'static str) -> Group {
    let mut g = Group::new(x, y, w, h, title);
    g.set_frame(FrameType::EngravedFrame);
    g.set_align(Align::TopLeft);
    g.set_label_font(Font::HelveticaBold);
    g
}

fn heading(x: i32, y: i32, w: i32, text: &str) -> Frame {
    let mut f = Frame::new(x, y, w, 16, None).with_label(text);
    f.set_align(Align::Left | Align::Inside);
    f.set_label_font(Font::HelveticaBold);
    f
}

fn grey<W: WidgetExt>(w: &mut W, why: &str) {
    w.set_tooltip(why);
    w.deactivate();
}

/// WP's dialogs are set in a smaller face than FLTK's default: labels of everything in `g`.
const DIALOG_PX: i32 = 11;

fn small_labels<G: GroupExt>(g: &G) {
    for i in 0..g.children() {
        if let Some(mut child) = g.child(i) {
            child.set_label_size(DIALOG_PX);
            if let Some(inner) = child.as_group() {
                small_labels(&inner);
            }
        }
    }
}

fn separator(y: i32, w: i32) {
    let mut sep = Frame::new(0, y, w, 2, "");
    sep.set_frame(FrameType::EngravedFrame);
}

// ---- Font (F9) ----

const STYLES: [&str; 4] = ["Regular", "Bold", "Bold Italic", "Italic"];
const SIZES: [u32; 29] = [
    6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 26, 28, 30, 32, 36, 40, 48, 54, 60, 72,
];
const RELATIVE: [(&str, Option<Attribute>); 6] = [
    ("Fine", Some(Attribute::FinePrint)),
    ("Small", Some(Attribute::SmallPrint)),
    ("Normal", None),
    ("Large", Some(Attribute::Large)),
    ("Very Large", Some(Attribute::VeryLarge)),
    ("Extra Large", Some(Attribute::ExtraLarge)),
];

/// The size a Font Size field shows for `size_50pt`: "12", "9.7".
pub fn size_text(size_50pt: u32) -> String {
    match size_50pt % 50 {
        0 => (size_50pt / 50).to_string(),
        r => format!("{}.{}", size_50pt / 50, format!("{:02}", r * 2).trim_end_matches('0')),
    }
}

/// WP's Font dialog: Font Face and Font Style lists with their Search/Selection fields, Font
/// Size, Appearance, Position, Relative Size, Underline Options, Color Options, the sample
/// line and "Resulting Font".
pub fn show_font_dialog(
    faces: &[String],
    family: &str,
    size_50pt: u32,
    active: &[Attribute],
) -> Option<FontDialogResult> {
    show_font_dialog_with(faces, family, size_50pt, active, None)
}

/// What the Font dialog shows besides font and attributes when it is for the text.
pub struct FontOfText {
    pub hidden: bool,
    /// Underline Options: spaces, tabs.
    pub underlined: [bool; 2],
    /// The document's initial font and its size in 1/50 pt.
    pub initial: (String, u32),
}

/// The Font dialog; `text` is `None` where only a font is chosen.
pub fn show_font_dialog_with(
    faces: &[String],
    family: &str,
    size_50pt: u32,
    active: &[Attribute],
    text: Option<&FontOfText>,
) -> Option<FontDialogResult> {
    let mut win = Window::default().with_size(440, 438).with_label("Font");
    win.make_modal(true);

    heading(8, 4, 120, "Font Face");
    let mut face_list = HoldBrowser::new(8, 22, 180, 112, "");
    face_list.set_text_size(DIALOG_PX);
    for f in faces {
        face_list.add(f);
    }
    heading(8, 136, 120, "Search/Selection");
    let mut face_in = Input::new(8, 154, 180, 22, "");
    face_in.set_text_size(DIALOG_PX);
    face_in.set_value(family);
    if let Some(i) = faces.iter().position(|f| f.eq_ignore_ascii_case(family)) {
        face_list.select(i as i32 + 1);
        face_list.middle_line(i as i32 + 1);
    }

    heading(8, 182, 120, "Font Style");
    let mut style_list = HoldBrowser::new(8, 200, 180, 70, "");
    style_list.set_text_size(DIALOG_PX);
    for s in STYLES {
        style_list.add(s);
    }
    heading(8, 272, 120, "Search/Selection");
    let mut style_in = Input::new(8, 290, 180, 22, "");
    style_in.set_text_size(DIALOG_PX);
    let (bold, italic) = (active.contains(&Attribute::Bold), active.contains(&Attribute::Italic));
    let style0 = match (bold, italic) {
        (true, true) => 2,
        (true, false) => 1,
        (false, true) => 3,
        _ => 0,
    };
    style_list.select(style0 + 1);
    style_in.set_value(STYLES[style0 as usize]);

    heading(196, 4, 60, "Font Size");
    let mut size_in = Input::new(196, 22, 44, 22, "");
    size_in.set_text_size(DIALOG_PX);
    size_in.set_value(&size_text(size_50pt));
    let mut size_list = HoldBrowser::new(196, 46, 44, 266, "");
    size_list.set_text_size(DIALOG_PX);
    for s in SIZES {
        size_list.add(&s.to_string());
    }
    if let Some(i) = SIZES.iter().position(|s| s * 50 == size_50pt) {
        size_list.select(i as i32 + 1);
        size_list.middle_line(i as i32 + 1);
    }

    let appearance = group(248, 18, 184, 124, "Appearance");
    let attrs = [
        ("Bold", Attribute::Bold),
        ("Underline", Attribute::Underline),
        ("Double Underline", Attribute::DoubleUnderline),
        ("Italic", Attribute::Italic),
        ("Outline", Attribute::Outline),
        ("Shadow", Attribute::Shadow),
        ("Small Cap", Attribute::SmallCaps),
        ("Redline", Attribute::Redline),
        ("Strikeout", Attribute::Strikeout),
    ];
    let mut checks = Vec::new();
    for (i, (label, attr)) in attrs.iter().enumerate() {
        let (x, y) = if i < 5 { (252, 22 + 24 * i as i32) } else { (360, 22 + 24 * (i as i32 - 5)) };
        let mut c = CheckButton::new(x, y, if i < 5 { 108 } else { 70 }, 22, None).with_label(label);
        c.set_value(active.contains(attr));
        checks.push((c, *attr));
    }
    let mut hidden = CheckButton::new(360, 118, 70, 22, "Hidden");
    match text {
        Some(t) => hidden.set_value(t.hidden),
        None => grey(&mut hidden, "Text can be hidden with Format > Font only"),
    }
    appearance.end();

    let mut position = Choice::new(322, 148, 86, 22, "Position:");
    position.set_text_size(DIALOG_PX);
    position.set_label_font(Font::HelveticaBold);
    position.add_choice("Normal|Superscript|Subscript");
    position.set_value(if active.contains(&Attribute::Superscript) {
        1
    } else if active.contains(&Attribute::Subscript) {
        2
    } else {
        0
    });
    let mut relative = Choice::new(322, 176, 86, 22, "Relative Size:");
    relative.set_text_size(DIALOG_PX);
    relative.set_label_font(Font::HelveticaBold);
    for (name, _) in RELATIVE {
        relative.add_choice(name);
    }
    let rel0 = RELATIVE.iter().position(|(_, a)| a.is_some_and(|a| active.contains(&a))).unwrap_or(2);
    relative.set_value(rel0 as i32);

    let underline = group(248, 212, 184, 30, "Underline Options");
    let mut spaces = CheckButton::new(254, 216, 80, 22, "Spaces");
    spaces.set_value(true);
    let mut tabs = CheckButton::new(358, 216, 60, 22, "Tabs");
    for (i, c) in [&mut spaces, &mut tabs].into_iter().enumerate() {
        match text {
            Some(t) => c.set_value(t.underlined[i]),
            None => grey(c, "Only for the text, with Format > Font"),
        }
    }
    underline.end();

    let colors = group(248, 256, 184, 62, "Color Options");
    let mut color_btn = Button::new(290, 262, 36, 22, "Color:");
    color_btn.set_align(Align::Left);
    color_btn.set_frame(FrameType::DownBox);
    color_btn.set_color(Color::Black);
    let mut shading = Spinner::new(384, 262, 42, 22, "Shading:");
    shading.set_text_size(DIALOG_PX);
    shading.set_range(1.0, 100.0);
    shading.set_step(1.0);
    shading.set_value(100.0);
    let mut palette = Button::new(254, 290, 56, 22, "Palette...");
    colors.end();
    let color: Rc<Cell<Option<[u8; 3]>>> = Rc::new(Cell::new(None));
    for mut b in [color_btn.clone(), palette.clone()] {
        let color = Rc::clone(&color);
        let mut swatch = color_btn.clone();
        b.set_callback(move |_| {
            let [r, g, b] = color.get().unwrap_or([0; 3]);
            let (r, g, b) = dialog::color_chooser_with_default("Color", dialog::ColorMode::Byte, (r, g, b));
            color.set(Some([r, g, b]));
            swatch.set_color(Color::from_rgb(r, g, b));
            swatch.redraw();
        });
    }
    let _ = &mut palette;

    let mut sample = Frame::new(8, 316, 234, 32, "The Quick Brown Fox Jumps Over");
    sample.set_frame(FrameType::DownBox);
    sample.set_color(Color::White);
    sample.set_align(Align::Left | Align::Inside | Align::Clip);
    let mut font_map = Button::new(248, 324, 64, 22, "Font Map...");
    grey(&mut font_map, "Not available: wordexact chooses printer fonts by itself");
    let mut initial = Button::new(362, 324, 70, 22, "Initial Font...");
    let chosen_initial: Rc<RefCell<Option<(String, f64)>>> = Rc::default();
    match text {
        Some(t) => {
            let (faces, now, chosen) = (faces.to_vec(), t.initial.clone(), chosen_initial.clone());
            initial.set_callback(move |_| {
                let (family, size) = chosen.borrow().as_ref().map_or(now.clone(), |(f, pt)| (f.clone(), (pt * 50.0) as u32));
                if let Some(new) = show_font_dialog(&faces, &family, size, &[]) {
                    *chosen.borrow_mut() = Some((new.family, new.size_pt));
                }
            });
        }
        None => grey(&mut initial, "This is the initial font, or one of a style"),
    }
    let mut resulting = Frame::new(8, 352, 300, 18, "");
    resulting.set_align(Align::Left | Align::Inside);
    let mut install = Button::new(358, 354, 74, 22, "Install Fonts...");
    grey(&mut install, "Not available: fonts are found in the font folders at start");

    // The sample line and "Resulting Font" follow the three fields.
    let update = {
        let (face_in, style_in, size_in) = (face_in.clone(), style_in.clone(), size_in.clone());
        let (mut sample, mut resulting) = (sample.clone(), resulting.clone());
        move || {
            let style = style_in.value();
            let font = match (style.contains("Bold"), style.contains("Italic")) {
                (true, true) => Font::TimesBoldItalic,
                (true, false) => Font::TimesBold,
                (false, true) => Font::TimesItalic,
                _ => Font::Times,
            };
            let pt = size_in.value().trim().parse::<f64>().unwrap_or(12.0).clamp(4.0, 144.0);
            sample.set_label_font(font);
            sample.set_label_size(((pt * 4.0 / 3.0).round() as i32).clamp(8, 28));
            sample.redraw();
            let suffix = if style == "Regular" || style.is_empty() { String::new() } else { format!(" {style}") };
            resulting.set_label(&format!("Resulting Font: {}{suffix} {} pt.", face_in.value(), size_in.value().trim()));
        }
    };
    update.clone()();
    // A click in a list fills its field; typing in a field selects the first entry it starts.
    macro_rules! link {
        ($list:ident, $field:ident, $items:expr) => {{
            let (mut field, mut u) = ($field.clone(), update.clone());
            $list.set_callback(move |l| {
                if let Some(t) = l.selected_text() {
                    field.set_value(&t);
                    u();
                }
            });
            let (mut list, mut u) = ($list.clone(), update.clone());
            let items: Vec<String> = $items;
            $field.set_trigger(CallbackTrigger::Changed);
            $field.set_callback(move |f| {
                let typed = f.value().to_ascii_lowercase();
                if let Some(i) = items.iter().position(|s| !typed.is_empty() && s.to_ascii_lowercase().starts_with(&typed)) {
                    list.select(i as i32 + 1);
                    list.middle_line(i as i32 + 1);
                }
                u();
            });
        }};
    }
    link!(face_list, face_in, faces.to_vec());
    link!(style_list, style_in, STYLES.iter().map(|s| s.to_string()).collect());
    link!(size_list, size_in, SIZES.iter().map(|s| s.to_string()).collect());

    separator(386, 440);
    let ok = ReturnButton::new(8, 400, 56, 28, "OK");
    let cancel = Button::new(200, 402, 52, 26, "Cancel");
    let _help = help_button(384, 402, 48, 26);
    small_labels(&win);
    if !crate::dialogs::run_modal(win, ok, cancel) {
        return None;
    }
    let style = style_in.value();
    let mut out: Vec<Attribute> = checks.iter().filter(|(c, _)| c.value()).map(|(_, a)| *a).collect();
    for (word, attr) in [("Bold", Attribute::Bold), ("Italic", Attribute::Italic)] {
        if style.contains(word) && !out.contains(&attr) {
            out.push(attr);
        }
    }
    match position.value() {
        1 => out.push(Attribute::Superscript),
        2 => out.push(Attribute::Subscript),
        _ => {}
    }
    out.extend(RELATIVE.get(relative.value().max(0) as usize).and_then(|r| r.1));
    // Shading lightens the chosen colour towards white.
    let shade = shading.value().clamp(1.0, 100.0) as u32;
    let color_rgb = match (color.get(), shade) {
        (None, 100) => None,
        (c, _) => Some(c.unwrap_or([0; 3]).map(|v| ((u32::from(v) * shade + 255 * (100 - shade) + 50) / 100) as u8)),
    };
    let family = match face_in.value().trim() {
        "" => family.to_string(),
        typed => faces.iter().find(|f| f.eq_ignore_ascii_case(typed)).cloned().unwrap_or_else(|| typed.to_string()),
    };
    Some(FontDialogResult {
        family,
        size_pt: size_in.value().trim().parse::<f64>().unwrap_or(f64::from(size_50pt) / 50.0).clamp(4.0, 144.0),
        color_rgb,
        attrs: out,
        hidden: hidden.value(),
        underlined: [spaces.value(), tabs.value()],
        initial: chosen_initial.take(),
    })
}

// ---- Print (F5) ----

/// What the Output Options of the Print dialog hold between two visits.
#[derive(Debug, Clone, Default)]
struct OutputOptions {
    booklet: bool,
    reverse: bool,
    collate: bool,
    duplex: i32,
    spool: String,
    summary: bool,
    /// 0 both, 1 odd, 2 even.
    odd_even: i32,
}

/// WP's Multiple Pages dialog, which comes after the OK of the Print dialog.
fn ask_pages(now: &wp_core::PrintRange) -> Option<wp_core::PrintRange> {
    let form = crate::format_forms::Form::new("Multiple Pages", 315, 199);
    form.frame(6, 18, 303, 126, "Print Range");
    let pages = form.text(120, 28, 180, "Page(s):", if now.pages.is_empty() { "all" } else { &now.pages });
    _ = pages.clone().set_position(0);
    _ = pages.clone().set_mark(3);
    let second = form.text(120, 56, 180, "Secondary Page(s):", &now.secondary_pages);
    let chapters = form.text(120, 84, 180, "Chapter(s):", &now.chapters);
    let volumes = form.text(120, 112, 180, "Volume(s):", &now.volumes);
    for f in [&pages, &second, &chapters, &volumes] {
        f.clone().set_tooltip("Numbers and ranges in their order, as 1-3,7 or 5-");
    }
    form.run(152).then(|| wp_core::PrintRange {
        pages: pages.value(),
        secondary_pages: second.value(),
        chapters: chapters.value(),
        volumes: volumes.value(),
    })
}

fn show_output_options(current: &OutputOptions, has_summary: bool) -> Option<OutputOptions> {
    let mut win = Window::default().with_size(330, 272).with_label("Output Options");
    win.make_modal(true);
    let mut summary = CheckButton::new(12, 10, 300, 22, "Print Document Summary");
    summary.set_value(current.summary);
    if !has_summary {
        grey(&mut summary, "This document has no summary (File > Properties > Document Summary)");
    }
    let mut booklet = CheckButton::new(12, 36, 300, 22, "Booklet Printing");
    booklet.set_value(current.booklet);
    booklet.set_tooltip("Two pages beside each other on a sheet, in the order for folding. Divide the pages first: Format > Page > Page Setup > Subdivide Page");
    let mut odd_even = Choice::new(130, 118, 186, 22, "Print Odd/Even Pages:");
    odd_even.set_text_size(DIALOG_PX);
    odd_even.add_choice("Both|Odd|Even");
    odd_even.set_value(current.odd_even);
    let mut reverse = CheckButton::new(12, 62, 300, 22, "Print in Reverse Order (Back to Front)");
    reverse.set_value(current.reverse);
    let mut collate = CheckButton::new(12, 88, 300, 22, "Collate Copies");
    collate.set_value(current.collate);
    let mut duplex = Choice::new(130, 146, 186, 22, "Two-Sided Printing:");
    duplex.set_text_size(DIALOG_PX);
    duplex.add_choice("Off|Long Edge|Short Edge");
    duplex.set_value(current.duplex);
    let mut spool = Input::new(130, 174, 186, 22, "Print to File:");
    spool.set_text_size(DIALOG_PX);
    spool.set_value(&current.spool);
    spool.set_tooltip("A file name sends the print data there instead of to the printer");
    {
        // As in WP: a booklet has an order of its own.
        let others: [fltk::widget::Widget; 3] = unsafe {
            [
                fltk::widget::Widget::from_widget_ptr(summary.as_widget_ptr()),
                fltk::widget::Widget::from_widget_ptr(reverse.as_widget_ptr()),
                fltk::widget::Widget::from_widget_ptr(odd_even.as_widget_ptr()),
            ]
        };
        let follow = move |on: bool| {
            for (i, w) in others.iter().enumerate() {
                let mut w = w.clone();
                if on || (i == 0 && !has_summary) { w.deactivate() } else { w.activate() }
            }
        };
        follow(current.booklet);
        booklet.set_callback(move |b| follow(b.value()));
    }
    separator(216, 330);
    let ok = ReturnButton::new(12, 230, 56, 28, "OK");
    let cancel = Button::new(140, 232, 52, 26, "Cancel");
    let _help = help_button(268, 232, 48, 26);
    small_labels(&win);
    crate::dialogs::run_modal(win, ok, cancel).then(|| OutputOptions {
        booklet: booklet.value(),
        reverse: reverse.value() && !booklet.value(),
        collate: collate.value(),
        duplex: duplex.value(),
        spool: spool.value(),
        summary: summary.value() && !booklet.value(),
        odd_even: if booklet.value() { 0 } else { odd_even.value() },
    })
}

/// "Document on Disk": the file to print. WP asks for pages here too; those of wordexact's dialog
/// are for the open document.
fn ask_document_on_disk() -> Option<PathBuf> {
    let name = crate::file_forms::ask_path("Document on Disk", "Filename:", "")?;
    let path = PathBuf::from(&name);
    if name.is_empty() {
        return None;
    }
    if !path.is_file() {
        crate::dialogs::show_error_dialog(&format!("File not found -- {name}"));
        return None;
    }
    Some(path)
}

/// WP's Print dialog: Current Printer with Select..., Print Selection, Copies, Document
/// Settings, Initialize..., Output Options..., OK, Cancel, Help.
pub fn show_print_dialog(
    current_page: usize,
    has_summary: bool,
    has_selection: bool,
) -> Option<PrintExportDialogResult> {
    let printers = wp_core::list_printers();
    let mut win = Window::default().with_size(335, 339).with_label("Print");
    win.make_modal(true);

    let current = group(8, 20, 319, 34, "Current Printer");
    let chosen: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let mut printer = Frame::new(14, 26, 250, 22, "System Default Printer");
    printer.set_align(Align::Left | Align::Inside | Align::Clip);
    let mut select = Button::new(276, 27, 46, 22, "Select...");
    {
        let chosen = Rc::clone(&chosen);
        let mut label = printer.clone();
        let names: Vec<String> = printers.iter().map(|p| p.name.clone()).collect();
        select.set_callback(move |_| {
            let mut w = Window::default().with_size(300, 250).with_label("Select Printer");
            w.make_modal(true);
            let mut list = HoldBrowser::new(10, 10, 280, 190, "");
            list.set_text_size(DIALOG_PX);
            list.add("System Default Printer");
            for n in &names {
                list.add(n);
            }
            list.select(1);
            let ok = ReturnButton::new(10, 212, 60, 28, "Select");
            let cancel = Button::new(230, 214, 60, 26, "Close");
            if crate::dialogs::run_modal(w, ok, cancel) {
                let i = list.value();
                *chosen.borrow_mut() = usize::try_from(i - 2).ok().and_then(|i| names.get(i).cloned());
                label.set_label(chosen.borrow().as_deref().unwrap_or("System Default Printer"));
            }
        });
    }
    current.end();

    let selection = group(8, 72, 120, 170, "Print Selection");
    let mut radios = Vec::new();
    for (i, label) in ["Full Document", "Current Page", "Multiple Pages", "Document on Disk", "Document Summary", "Selected Text"]
        .iter()
        .enumerate()
    {
        let mut r = RadioRoundButton::new(12, 78 + 27 * i as i32, 114, 22, None).with_label(label);
        r.set_value(i == 0);
        if i == 4 && !has_summary {
            grey(&mut r, "This document has no summary (File > Properties > Document Summary)");
        } else if i == 5 && !has_selection {
            grey(&mut r, "No text is selected");
        }
        radios.push(r);
    }
    selection.end();

    let copies_group = group(136, 72, 191, 66, "Copies");
    let mut copies = Spinner::new(240, 80, 44, 22, "Number of Copies:");
    copies.set_text_size(DIALOG_PX);
    copies.set_range(1.0, 999.0);
    copies.set_step(1.0);
    copies.set_value(1.0);
    let mut generated = Choice::new(232, 108, 92, 22, "Generated By:");
    generated.set_text_size(DIALOG_PX);
    generated.add_choice("WordPerfect|Printer");
    generated.set_value(0);
    generated.set_tooltip("WordPerfect: the pages are sent once per copy (collated). Printer: the printer repeats each page");
    copies_group.end();

    let settings = group(136, 156, 191, 86, "Document Settings");
    let mut quality = Choice::new(232, 162, 88, 22, "Print Quality:");
    quality.set_text_size(DIALOG_PX);
    quality.add_choice("High|Medium|Draft");
    quality.set_value(0);
    if cfg!(windows) {
        grey(&mut quality, "Not available: choose the quality in the settings of the printer");
    } else {
        quality.set_tooltip("High: as the printer is set. Medium and Draft ask the printer for less");
    }
    let mut print_color = Choice::new(232, 188, 88, 22, "Print Color:");
    print_color.set_text_size(DIALOG_PX);
    print_color.add_choice("Full Color|Black");
    print_color.set_value(0);
    if cfg!(windows) {
        grey(&mut print_color, "Not available: choose the colour in the settings of the printer");
    } else {
        print_color.set_tooltip("Black asks a printer with colours for shades of grey");
    }
    let mut no_graphics = CheckButton::new(144, 214, 170, 22, "Do Not Print Graphics");
    no_graphics.set_tooltip("Pictures and charts are left out; their places stay empty");
    settings.end();

    let mut initialize = Button::new(64, 276, 60, 22, "Initialize...");
    grey(&mut initialize, "Not available: no fonts are downloaded to the printer beforehand");
    let mut output = Button::new(186, 276, 88, 22, "Output Options...");
    let range: Rc<RefCell<wp_core::PrintRange>> = Rc::default();
    let options = Rc::new(RefCell::new(OutputOptions { collate: true, ..OutputOptions::default() }));
    {
        let options = Rc::clone(&options);
        output.set_callback(move |_| {
            let now = options.borrow().clone();
            if let Some(next) = show_output_options(&now, has_summary) {
                *options.borrow_mut() = next;
            }
        });
    }
    separator(304, 335);
    let mut ok = ReturnButton::new(8, 310, 52, 26, "OK");
    let mut cancel = Button::new(144, 310, 52, 26, "Cancel");
    let _help = help_button(278, 310, 48, 26);
    small_labels(&win);

    let result: Rc<RefCell<Option<PrintExportDialogResult>>> = Rc::new(RefCell::new(None));
    {
        let result = Rc::clone(&result);
        let mut w = win.clone();
        ok.set_callback(move |_| {
            let o = options.borrow().clone();
            let selection = radios.iter().position(|r| r.value());
            let what = match selection {
                Some(3) => match ask_document_on_disk() {
                    Some(path) => PrintWhat::File(path),
                    None => return,
                },
                Some(4) => PrintWhat::Summary,
                Some(5) => PrintWhat::SelectedText,
                _ => PrintWhat::Document,
            };
            let page_subset = match selection {
                Some(1) => wp_core::PageSubset::Pages(vec![current_page.max(1)]),
                Some(2) => {
                    let Some(asked) = ask_pages(&range.borrow()) else { return };
                    *range.borrow_mut() = asked;
                    wp_core::PageSubset::All
                }
                _ => match o.odd_even {
                    1 => wp_core::PageSubset::OddOnly,
                    2 => wp_core::PageSubset::EvenOnly,
                    _ => wp_core::PageSubset::All,
                },
            };
            let booklet = o.booklet.then_some(if o.duplex == 0 { wp_core::Booklet::FrontsFirst } else { wp_core::Booklet::TwoSided });
            *result.borrow_mut() = Some(PrintExportDialogResult {
                range: (selection == Some(2)).then(|| range.borrow().clone()),
                quality: [wp_core::PrintQuality::High, wp_core::PrintQuality::Medium, wp_core::PrintQuality::Draft][quality.value().clamp(0, 2) as usize],
                black_only: print_color.value() == 1,
                options: wp_core::ExportOptions {
                    font_embed_mode: wp_core::FontEmbedMode::EmbedType1,
                    page_subset,
                    reverse_order: o.reverse,
                    booklet,
                    ..wp_core::ExportOptions::default()
                },
                printer_name: chosen.borrow().clone(),
                copies: (copies.value() as u16).clamp(1, 999),
                collate: o.collate && generated.value() == 0,
                duplex: match o.duplex {
                    1 => wp_core::DuplexMode::LongEdge,
                    2 => wp_core::DuplexMode::ShortEdge,
                    _ => wp_core::DuplexMode::Simplex,
                },
                spool_to_file: Some(o.spool.trim()).filter(|s| !s.is_empty()).map(PathBuf::from),
                what,
                no_graphics: no_graphics.value(),
                with_summary: o.summary,
            });
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }
    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_shown_without_needless_digits() {
        assert_eq!(size_text(600), "12");
        assert_eq!(size_text(485), "9.7");
        assert_eq!(size_text(525), "10.5");
        assert_eq!(size_text(601), "12.02");
    }
}
