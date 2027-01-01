//! WP 8.1's own Font, Print and Open/Save As dialogs, rebuilt from captures of the live program
//! with FLTK widgets (docs/re/34-wp-dialogs.md). A control that wordexact has no function for
//! is grey and tells why in its QuickTip.

use crate::dialogs::{FontDialogResult, PrintExportDialogResult};
use crate::part_dialogs::help_button;
use fltk::app;
use fltk::browser::HoldBrowser;
use fltk::button::{Button, CheckButton, RadioRoundButton, ReturnButton};
use fltk::dialog;
use fltk::enums::{Align, CallbackTrigger, Color, Font, FrameType};
use fltk::frame::Frame;
use fltk::group::Group;
use fltk::input::Input;
use fltk::menu::{Choice, MenuBar, MenuFlag};
use fltk::misc::Spinner;
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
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

/// The Font dialog with the Hidden box as given, `None` where hidden text makes no sense.
pub fn show_font_dialog_with(
    faces: &[String],
    family: &str,
    size_50pt: u32,
    active: &[Attribute],
    hidden_now: Option<bool>,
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
    match hidden_now {
        Some(on) => hidden.set_value(on),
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
    for c in [&mut spaces, &mut tabs] {
        grey(c, "Not available: wordexact underlines spaces and not tabs, which is WP's default");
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
    grey(&mut initial, "Not available: use File > Document > Default Font");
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
    })
}

// ---- Print (F5) ----

/// What the Output Options of the Print dialog hold between two visits.
#[derive(Debug, Clone, Default)]
struct OutputOptions {
    reverse: bool,
    collate: bool,
    duplex: i32,
    spool: String,
}

fn show_output_options(current: &OutputOptions) -> Option<OutputOptions> {
    let mut win = Window::default().with_size(330, 190).with_label("Output Options");
    win.make_modal(true);
    let mut reverse = CheckButton::new(12, 10, 300, 22, "Print in Reverse Order (Back to Front)");
    reverse.set_value(current.reverse);
    let mut collate = CheckButton::new(12, 36, 300, 22, "Collate Copies");
    collate.set_value(current.collate);
    let mut duplex = Choice::new(130, 66, 186, 22, "Two-Sided Printing:");
    duplex.set_text_size(DIALOG_PX);
    duplex.add_choice("Off|Long Edge|Short Edge");
    duplex.set_value(current.duplex);
    let mut spool = Input::new(130, 96, 186, 22, "Print to File:");
    spool.set_text_size(DIALOG_PX);
    spool.set_value(&current.spool);
    spool.set_tooltip("A file name sends the print data there instead of to the printer");
    separator(136, 330);
    let ok = ReturnButton::new(12, 150, 56, 28, "OK");
    let cancel = Button::new(140, 152, 52, 26, "Cancel");
    let _help = help_button(268, 152, 48, 26);
    small_labels(&win);
    crate::dialogs::run_modal(win, ok, cancel).then(|| OutputOptions {
        reverse: reverse.value(),
        collate: collate.value(),
        duplex: duplex.value(),
        spool: spool.value(),
    })
}

/// WP's Print dialog: Current Printer with Select..., Print Selection, Copies, Document
/// Settings, Initialize..., Output Options..., OK, Cancel, Help.
pub fn show_print_dialog(current_page: usize, total_pages: usize) -> Option<PrintExportDialogResult> {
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
        if i >= 3 {
            grey(&mut r, "Not available: wordexact prints the open document by pages");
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
    let mut quality = Choice::new(240, 162, 64, 22, "Print Quality:");
    quality.set_text_size(DIALOG_PX);
    quality.add_choice("High|Medium|Draft");
    quality.set_value(0);
    grey(&mut quality, "Not available: wordexact sends PostScript at one quality");
    let mut print_color = Choice::new(240, 188, 64, 22, "Print Color:");
    print_color.set_text_size(DIALOG_PX);
    print_color.add_choice("Black");
    print_color.set_value(0);
    grey(&mut print_color, "Not available, as in WP for a printer without colour");
    let mut no_graphics = CheckButton::new(144, 214, 170, 22, "Do Not Print Graphics");
    grey(&mut no_graphics, "Not available: graphics are always printed");
    settings.end();

    let mut pages = Input::new(70, 250, 58, 22, "Pages:");
    pages.set_text_size(DIALOG_PX);
    pages.set_value(&format!("1-{}", total_pages.max(1)));
    pages.set_tooltip("For Multiple Pages: pages and ranges, as 1-3,7 (WP asks in a dialog after OK)");
    let mut initialize = Button::new(64, 276, 60, 22, "Initialize...");
    grey(&mut initialize, "Not available: no fonts are downloaded to the printer beforehand");
    let mut output = Button::new(186, 276, 88, 22, "Output Options...");
    let options = Rc::new(RefCell::new(OutputOptions { collate: true, ..OutputOptions::default() }));
    {
        let options = Rc::clone(&options);
        output.set_callback(move |_| {
            let now = options.borrow().clone();
            if let Some(next) = show_output_options(&now) {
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
            let page_subset = match radios.iter().position(|r| r.value()) {
                Some(1) => wp_core::PageSubset::Pages(vec![current_page.max(1)]),
                Some(2) => match wp_core::PageSubset::parse(&pages.value()) {
                    Ok(s) => s,
                    Err(e) => return crate::dialogs::show_error_dialog(&e.to_string()),
                },
                _ => wp_core::PageSubset::All,
            };
            let o = options.borrow().clone();
            *result.borrow_mut() = Some(PrintExportDialogResult {
                options: wp_core::ExportOptions {
                    font_embed_mode: wp_core::FontEmbedMode::EmbedType1,
                    page_subset,
                    reverse_order: o.reverse,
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
            });
            w.hide();
        });
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }
    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

// ---- Open (F4) and Save As (F3) ----

/// A directory as WP's file dialog lists it: files on the left, directories on the right.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub files: Vec<String>,
    pub dirs: Vec<String>,
    /// Sum of the sizes of the files.
    pub bytes: u64,
}

/// Read `dir`: names sorted, hidden entries left out unless `hidden`.
pub fn list_dir(dir: &Path, hidden: bool) -> Listing {
    let mut out = Listing::default();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') && !hidden {
            continue;
        }
        match e.metadata() {
            Ok(m) if m.is_dir() => out.dirs.push(name),
            Ok(m) => {
                out.bytes += m.len();
                out.files.push(name);
            }
            Err(_) => {}
        }
    }
    out.files.sort_by_key(|n| n.to_lowercase());
    out.dirs.sort_by_key(|n| n.to_lowercase());
    out
}

/// What a name typed into the Filename field means in `dir`.
pub fn typed_path(dir: &Path, typed: &str) -> PathBuf {
    let typed = typed.trim();
    match typed.strip_prefix("~/").zip(std::env::var_os("HOME")) {
        Some((rest, home)) => PathBuf::from(home).join(rest),
        None => dir.join(typed),
    }
}

/// The formats of the File Format list of Save As, with the extension that selects them.
const SAVE_FORMATS: [(&str, &str); 4] =
    [("WordPerfect 6.x/7/8", "wpd"), ("Rich Text Format (RTF)", "rtf"), ("HTML", "html"), ("ASCII Text", "txt")];

fn show_file_dialog(save: bool, start: &Path, preset: &str) -> Option<PathBuf> {
    let title = if save { "Save As" } else { "Open" };
    let h = if save { 523 } else { 462 };
    let mut win = Window::default().with_size(505, h).with_label(title);
    win.make_modal(true);

    let mut menu = MenuBar::new(0, 0, 505, 26, "");
    menu.set_frame(FrameType::UpBox);
    let hidden = Rc::new(Cell::new(false));
    let refresh: Rc<RefCell<Box<dyn FnMut()>>> = Rc::new(RefCell::new(Box::new(|| {})));
    for item in ["&Files/Copy...", "&Files/Move\\/Rename...", "&Files/Delete...", "&Search/QuickFinder...", "&Search/Name Search"] {
        // Not available: wordexact's dialog chooses a file and does not manage files.
        menu.add(item, fltk::enums::Shortcut::None, MenuFlag::Inactive, |_| {});
    }
    {
        let (hidden, refresh) = (Rc::clone(&hidden), Rc::clone(&refresh));
        menu.add("&Display/Hidden Files", fltk::enums::Shortcut::None, MenuFlag::Toggle, move |_| {
            hidden.set(!hidden.get());
            (refresh.borrow_mut())();
        });
    }

    heading(12, 36, 200, if save { "Filename/Current Selection:" } else { "Current Selection:" });
    let mut name = Input::new(12, 56, 230, 22, "");
    name.set_text_size(DIALOG_PX);
    name.set_value(preset);
    heading(262, 36, 200, "Current Directory:");
    let mut dir_label = Frame::new(262, 56, 232, 22, "");
    dir_label.set_align(Align::Left | Align::Inside | Align::Clip);

    heading(12, 94, 200, "File List (Regular Mode)");
    let mut files = HoldBrowser::new(12, 110, 232, 186, "");
    files.set_text_size(DIALOG_PX);
    heading(262, 94, 200, "Directory List");
    let mut dirs = HoldBrowser::new(262, 110, 232, 186, "");
    dirs.set_text_size(DIALOG_PX);

    heading(12, 314, 200, "Name Search:");
    let mut search = Input::new(12, 332, 232, 24, "");
    search.set_text_size(DIALOG_PX);
    let mut view = Button::new(262, 334, 40, 22, "View...");
    grey(&mut view, "Not available: wordexact has no file viewer");
    let mut finder = Button::new(422, 334, 72, 22, "QuickFinder...");
    grey(&mut finder, "Not available: wordexact has no QuickFinder index");
    let mut counts = Frame::new(12, 368, 232, 36, "");
    counts.set_frame(FrameType::EngravedFrame);
    let mut toggles = Group::new(262, 368, 232, 36, "");
    toggles.set_frame(FrameType::EngravedFrame);
    let mut show_dirs = CheckButton::new(268, 375, 110, 22, "Directory List");
    show_dirs.set_value(true);
    let mut quicklist = CheckButton::new(428, 375, 64, 22, "QuickList");
    grey(&mut quicklist, "Not available: wordexact keeps no QuickList of directories");
    toggles.end();
    {
        let mut dirs = dirs.clone();
        show_dirs.set_callback(move |c| if c.value() { dirs.show() } else { dirs.hide() });
    }

    let mut format = Choice::new(84, 432, 250, 24, "File Format:");
    format.set_text_size(DIALOG_PX);
    let mut with_password = CheckButton::new(366, 433, 126, 22, "Save with Password");
    if save {
        let mut options = Frame::new(12, 422, 482, 44, "Save Options");
        options.set_frame(FrameType::EngravedFrame);
        options.set_align(Align::TopLeft);
        options.set_label_font(Font::HelveticaBold);
        for (label, _) in SAVE_FORMATS {
            format.add_choice(&label.replace('/', "\\/"));
        }
        format.set_value(0);
        grey(&mut with_password, "Use File > Save Password-Protected... to give the document a password");
    } else {
        format.hide();
        with_password.hide();
    }

    separator(h - 56, 505);
    let mut ok = ReturnButton::new(12, h - 40, 56, 28, if save { "OK" } else { "Open" });
    let mut cancel = Button::new(228, h - 38, 52, 26, "Cancel");
    let _help = help_button(446, h - 38, 48, 26);
    small_labels(&win);
    menu.set_text_size(DIALOG_PX);

    let dir = Rc::new(RefCell::new(if start.is_dir() { start.to_path_buf() } else { PathBuf::from("/") }));
    *refresh.borrow_mut() = {
        let (dir, hidden) = (Rc::clone(&dir), Rc::clone(&hidden));
        let (mut files, mut dirs, mut dir_label, mut counts) = (files.clone(), dirs.clone(), dir_label.clone(), counts.clone());
        Box::new(move || {
            let here = dir.borrow().clone();
            let listing = list_dir(&here, hidden.get());
            files.clear();
            listing.files.iter().for_each(|f| files.add(&f.replace('@', "@@")));
            dirs.clear();
            dirs.add(".  Current");
            dirs.add("..  Parent");
            listing.dirs.iter().for_each(|d| dirs.add(&d.replace('@', "@@")));
            let mut shown = here.display().to_string();
            if !shown.ends_with('/') {
                shown.push('/');
            }
            dir_label.set_label(&shown);
            counts.set_label(&format!(
                "Files: {}     Dirs: {}     Usage: {} Bytes",
                listing.files.len(),
                listing.dirs.len() + 2,
                listing.bytes
            ));
        })
    };
    (refresh.borrow_mut())();

    let result: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
    // OK with a directory in the field goes there; with a file name it answers.
    let accept: Rc<RefCell<Box<dyn FnMut()>>> = {
        let (dir, refresh, result) = (Rc::clone(&dir), Rc::clone(&refresh), Rc::clone(&result));
        let (mut name, format, mut w) = (name.clone(), format.clone(), win.clone());
        Rc::new(RefCell::new(Box::new(move || {
            let typed = name.value();
            if typed.trim().is_empty() {
                return;
            }
            let mut path = typed_path(&dir.borrow(), &typed);
            if path.is_dir() {
                *dir.borrow_mut() = path.canonicalize().unwrap_or(path);
                name.set_value("");
                return (refresh.borrow_mut())();
            }
            if save {
                let ext = SAVE_FORMATS[format.value().clamp(0, 3) as usize].1;
                if format.value() > 0 && path.extension().is_none() {
                    path.set_extension(ext);
                }
                if path.exists() {
                    let msg = format!("{} already exists. Replace it?", path.display());
                    if dialog::choice2_default(&msg, "No", "Yes", "") != Some(1) {
                        return;
                    }
                }
            } else if !path.is_file() {
                return crate::dialogs::show_error_dialog(&format!("File not found -- {}", path.display()));
            }
            *result.borrow_mut() = Some(path);
            w.hide();
        })))
    };
    {
        let accept = Rc::clone(&accept);
        ok.set_callback(move |_| (accept.borrow_mut())());
    }
    {
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }
    {
        // A click names the file, a double click takes it.
        let (mut name, accept) = (name.clone(), Rc::clone(&accept));
        files.set_callback(move |l| {
            if let Some(t) = l.selected_text() {
                name.set_value(&t.replace("@@", "@"));
                if app::event_clicks() {
                    (accept.borrow_mut())();
                }
            }
        });
    }
    {
        let (dir, refresh) = (Rc::clone(&dir), Rc::clone(&refresh));
        dirs.set_callback(move |l| {
            if !app::event_clicks() {
                return;
            }
            let here = dir.borrow().clone();
            let next = match l.value() {
                0 | 1 => return,
                2 => here.parent().map(Path::to_path_buf).unwrap_or(here),
                _ => here.join(l.selected_text().unwrap_or_default().replace("@@", "@")),
            };
            *dir.borrow_mut() = next;
            (refresh.borrow_mut())();
        });
    }
    {
        // Name Search: the first file that starts with what is typed.
        let (mut files, mut name) = (files.clone(), name.clone());
        search.set_trigger(CallbackTrigger::Changed);
        search.set_callback(move |s| {
            let typed = s.value().to_lowercase();
            for i in 1..=files.size() {
                let entry = files.text(i).unwrap_or_default().replace("@@", "@");
                if !typed.is_empty() && entry.to_lowercase().starts_with(&typed) {
                    files.select(i);
                    files.middle_line(i);
                    name.set_value(&entry);
                    break;
                }
            }
        });
    }
    let _ = name.take_focus();
    let _ = name.set_position(0);
    let _ = name.set_mark(name.value().len() as i32);
    win.end();
    win.show();
    while win.shown() {
        app::wait();
    }
    let out = result.borrow().clone();
    out
}

/// WP's Open dialog (F4), opened on `dir` (the directory of the document in the window) or on
/// the current directory.
pub fn open_file_dialog(dir: Option<&Path>) -> Option<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    show_file_dialog(false, dir.filter(|d| d.is_dir()).unwrap_or(&cwd), "")
}

/// WP's Save As dialog (F3), opened on the directory and name of `suggested`.
pub fn save_file_dialog(suggested: Option<&Path>) -> Option<PathBuf> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let dir = suggested.and_then(Path::parent).filter(|d| d.is_dir()).map(Path::to_path_buf).unwrap_or(cwd);
    let name = suggested.and_then(Path::file_name).and_then(|n| n.to_str()).unwrap_or("");
    show_file_dialog(true, &dir, name)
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

    #[test]
    fn a_directory_is_listed_as_files_and_directories_without_hidden_entries() {
        let dir = std::env::temp_dir().join(format!("wx_list_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Sub")).unwrap();
        std::fs::write(dir.join("b.wpd"), b"12345").unwrap();
        std::fs::write(dir.join("A.txt"), b"1").unwrap();
        std::fs::write(dir.join(".hidden"), b"1").unwrap();
        let l = list_dir(&dir, false);
        assert_eq!((l.files.clone(), l.dirs.clone(), l.bytes), (vec!["A.txt".to_string(), "b.wpd".to_string()], vec!["Sub".to_string()], 6));
        assert_eq!(list_dir(&dir, true).files.len(), 3);
        assert_eq!(typed_path(&dir, " b.wpd "), dir.join("b.wpd"));
        // A full path stands for itself ("/etc/x" is not one on Windows, where it lacks a drive).
        let full = dir.join("Sub").join("x");
        assert_eq!(typed_path(&dir, full.to_str().unwrap()), full);
        assert_eq!(list_dir(&dir.join("missing"), false), Listing::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
