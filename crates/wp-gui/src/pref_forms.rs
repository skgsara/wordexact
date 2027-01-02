//! WP 8.1's Preferences dialogs, laid out after the live program. A setting of WP's that wordexact does not
//! have is left out (docs/re/42-menu-gate.md).

use crate::dialogs::{button_dialog, show_error_dialog};
use crate::format_forms::{whole, Form};
use crate::icons::{apply_icon, IconId};
use fltk::button::Button;
use fltk::enums::Align;
use fltk::group::Group;
use fltk::input::Input;
use fltk::prelude::*;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use wp_core::{
    ColorScheme, DefaultViewPref, DefaultZoomPref, KeyboardProfile, MeasureUnit, Preferences, RedlineMethod, SaveWorkspacePref,
};

/// WP's Preferences: ten buttons, each with a dialog whose OK keeps its settings. Returns them if one was
/// changed. Loading, saving and resetting all of them is an addition of wordexact.
pub fn hub(current: &Preferences, default_save_path: &Path) -> Option<Preferences> {
    type Page = fn(&mut Preferences) -> bool;
    let draft = Rc::new(RefCell::new(current.clone()));
    let form = Form::new("Preferences", 384, 290);
    let items: [(&str, IconId, &str, Page); 10] = [
        ("Display", IconId::PrefDisplay, "View, Reveal Codes and units of measure", display),
        ("Environment", IconId::PrefEnvironment, "Your name, warnings and the workspace", environment),
        ("Files", IconId::PrefFiles, "Directories for documents, backups, macros and styles", files),
        ("Summary", IconId::PrefSummary, "What new document summaries begin with", summary),
        ("Application Bar", IconId::PrefAppBar, "What the bar at the foot of the window shows", application_bar),
        ("Keyboard", IconId::PrefKeyboard, "Which keys give which commands", keyboard),
        ("Font", IconId::PrefFont, "Relative sizes and redline", font),
        ("Convert", IconId::PrefConvert, "Delimiters of delimited text", convert),
        ("Colors", IconId::PrefColors, "Colors of the document and of Reveal Codes", colors),
        ("Print", IconId::PrefPrint, "How PDF and PostScript files are made", print),
    ];
    for (i, (label, icon, tip, page)) in items.into_iter().enumerate() {
        let (col, row) = ((i % 4) as i32, (i / 4) as i32);
        let mut b = Button::new(10 + col * 93, 10 + row * 68, 86, 60, label);
        b.set_label_size(11);
        b.set_align(Align::Inside);
        b.set_tooltip(tip);
        apply_icon(&mut b, icon);
        let draft = Rc::clone(&draft);
        b.set_callback(move |_| {
            let mut next = draft.borrow().clone();
            if page(&mut next) {
                *draft.borrow_mut() = next;
            }
        });
    }
    let mut load = form.button(204, 156, 80, "Load...");
    load.set_tooltip("Take all settings from a file");
    let mut save = form.button(290, 156, 80, "Save As...");
    save.set_tooltip("Write all settings to a file");
    let mut reset = form.button(204, 184, 166, "Reset All");
    reset.set_tooltip("Go back to the settings the program comes with");
    {
        let d = Rc::clone(&draft);
        load.set_callback(move |_| {
            let Some(path) = crate::file_dialog::choose_file(None) else { return };
            let read = std::fs::read_to_string(&path).map_err(|e| e.to_string());
            match read.and_then(|raw| Preferences::from_ini_str(&raw).map_err(|e| e.to_string())) {
                Ok(new) => *d.borrow_mut() = new,
                Err(e) => show_error_dialog(&format!("{}: {e}", path.display())),
            }
        });
    }
    {
        let (d, suggested) = (Rc::clone(&draft), default_save_path.to_path_buf());
        save.set_callback(move |_| {
            let Some(path) = crate::file_dialog::choose_target(Some(&suggested)) else { return };
            if let Err(e) = wp_core::atomic_write(&path, d.borrow().to_ini_string().as_bytes()) {
                show_error_dialog(&format!("{}: {e}", path.display()));
            }
        });
    }
    {
        let d = Rc::clone(&draft);
        reset.set_callback(move |_| {
            if button_dialog("Preferences", "Go back to the settings the program comes with?", ["&Yes", "&No"]) == Some(0) {
                *d.borrow_mut() = Preferences::default();
            }
        });
    }
    form.run_close(218);
    let next = draft.borrow().clone();
    (next != *current).then_some(next)
}

const UNITS: [(&str, MeasureUnit); 5] = [
    ("Inches (\")", MeasureUnit::Inches),
    ("Centimeters (c)", MeasureUnit::Centimeters),
    ("Millimeters (m)", MeasureUnit::Millimeters),
    ("Points (p)", MeasureUnit::Points),
    ("1200ths of an Inch (w)", MeasureUnit::Wpu1200),
];

fn display(p: &mut Preferences) -> bool {
    let form = Form::new("Display Preferences", 420, 380);
    let page = form.radios(
        &[(8, 6, "Document"), (118, 6, "View/Zoom"), (238, 6, "Ruler Bar"), (8, 30, "Show \u{b6}"), (118, 30, "Reveal Codes")],
        0,
    );
    let mut line = fltk::frame::Frame::new(0, 58, 420, 2, "");
    line.set_frame(fltk::enums::FrameType::EngravedFrame);
    let d = &p.display;
    let area = |shown: bool| {
        let mut g = form.group(0, 62, 420, 210);
        if !shown {
            g.hide();
        }
        g
    };
    let document: Group = area(true);
    form.frame(8, 82, 176, 84, "Show");
    let grid = form.check(16, 88, "Table Gridlines", d.show_table_gridlines);
    let blink = form.check(16, 112, "Blinking Cursor", d.blinking_cursor);
    let shadow = form.check(16, 136, "Shadow Cursor", d.shadow_cursor);
    form.frame(192, 82, 220, 118, "Measurement");
    let units = UNITS.map(|u| u.0);
    let unit = |u: MeasureUnit| UNITS.iter().position(|x| x.1 == u).unwrap_or(0);
    form.note(198, 86, 200, 18, "Units of Measure:");
    let measure = form.choice(202, 106, 200, "", &units, unit(d.units_of_measure));
    form.note(198, 136, 210, 18, "Application Bar/Ruler Display:");
    let status = form.choice(202, 156, 200, "", &units, unit(d.status_bar_units));
    document.end();

    let view: Group = area(false);
    form.frame(8, 82, 380, 36, "Default View");
    const VIEWS: [DefaultViewPref; 4] = [DefaultViewPref::Draft, DefaultViewPref::Page, DefaultViewPref::TwoPage, DefaultViewPref::FitPage];
    let views = form.radios(
        &[(12, 88, "Draft"), (92, 88, "Page"), (172, 88, "Two Pages"), (282, 88, "Fit Page")],
        VIEWS.iter().position(|v| *v == d.default_view).unwrap_or(1),
    );
    form.frame(8, 140, 380, 90, "Default Zoom");
    const ZOOMS: [DefaultZoomPref; 6] = [
        DefaultZoomPref::Pct50,
        DefaultZoomPref::Pct75,
        DefaultZoomPref::Pct100,
        DefaultZoomPref::Pct150,
        DefaultZoomPref::Pct200,
        DefaultZoomPref::FullPage,
    ];
    let zooms = form.radios(
        &[(12, 146, "50%"), (12, 172, "75%"), (12, 198, "100%"), (112, 146, "150%"), (112, 172, "200%"), (212, 146, "Full Page")],
        ZOOMS.iter().position(|z| *z == d.default_zoom).unwrap_or(2),
    );
    view.end();

    let ruler: Group = area(false);
    let show_ruler = form.check(8, 68, "Show Ruler Bar on New and Current Document", d.show_ruler);
    ruler.end();
    let symbols: Group = area(false);
    let show_symbols = form.check(8, 68, "Show Symbols on New and Current Document", d.show_symbols);
    symbols.end();
    let codes: Group = area(false);
    let show_codes = form.check(8, 68, "Show Reveal Codes on New and Current Document", d.show_reveal_codes_on_new);
    form.frame(8, 112, 220, 92, "Options");
    let wrap = form.check(14, 118, "Wrap Lines At Window", d.reveal_wrap_lines);
    let bullets = form.check(14, 144, "Show Spaces As Bullets", d.reveal_show_spaces_as_diamonds);
    let size = form.spin(118, 172, 56, "Window Size (%):", d.reveal_codes_ratio_pct.into(), (12, 70));
    codes.end();
    {
        let groups = [document, view, ruler, symbols, codes];
        page.on_any(move |chosen| {
            for (i, g) in groups.iter().enumerate() {
                let mut g = g.clone();
                if i == chosen { g.show() } else { g.hide() }
            }
        });
    }
    if !form.run(278) {
        return false;
    }
    let d = &mut p.display;
    d.show_table_gridlines = grid.is_checked();
    d.blinking_cursor = blink.is_checked();
    d.shadow_cursor = shadow.is_checked();
    d.units_of_measure = UNITS[measure.value().clamp(0, 4) as usize].1;
    d.status_bar_units = UNITS[status.value().clamp(0, 4) as usize].1;
    d.default_view = VIEWS[views.chosen()];
    if ZOOMS.contains(&d.default_zoom) || zooms.chosen() != 2 {
        d.default_zoom = ZOOMS[zooms.chosen()];
    }
    d.show_ruler = show_ruler.is_checked();
    d.show_symbols = show_symbols.is_checked();
    d.show_reveal_codes_on_new = show_codes.is_checked();
    d.reveal_wrap_lines = wrap.is_checked();
    d.reveal_show_spaces_as_diamonds = bullets.is_checked();
    d.reveal_codes_ratio_pct = whole(&size, 12, 70, 25) as u8;
    true
}

fn environment(p: &mut Preferences) -> bool {
    let e = &p.environment;
    let form = Form::new("Environment Preferences", 408, 380);
    form.frame(8, 18, 212, 74, "User Info for Comments/Summary");
    let name = form.text(62, 30, 150, "Name:", &e.user_name);
    let initials = form.text(62, 60, 40, "Initials:", &e.user_initials);
    form.frame(230, 18, 170, 74, "Beep On");
    let error = form.check(236, 26, "Error", e.beep_on_error);
    let find = form.check(236, 52, "Find Failure", e.beep_on_find_failure);
    form.frame(8, 112, 212, 50, "Formatting");
    let confirm = form.check(14, 124, "Confirm Deletion of Codes", e.confirm_code_delete);
    form.frame(230, 112, 170, 50, "Menu");
    let keys = form.check(236, 124, "Display Shortcut Keys", e.display_shortcut_keys);
    form.frame(8, 182, 128, 86, "Save Workspace");
    const SAVE: [SaveWorkspacePref; 3] = [SaveWorkspacePref::Always, SaveWorkspacePref::Never, SaveWorkspacePref::PromptOnExit];
    let save = form.radios(
        &[(12, 188, "Always"), (12, 214, "Never"), (12, 240, "Prompt on Exit")],
        SAVE.iter().position(|s| *s == e.save_workspace).unwrap_or(1),
    );
    form.frame(146, 182, 254, 44, "Save");
    let mark = form.check(152, 192, "Set QuickMark on Save", p.file_menu.quickmark_on_save);
    let links = form.check(146, 236, "Activate hyperlinks on open", p.file_menu.links_active);
    let words = form.check(146, 260, "Select Whole Words Instead of Characters", e.select_whole_words);
    if !form.run(292) {
        return false;
    }
    let e = &mut p.environment;
    e.user_name = name.value().trim().to_string();
    e.user_initials = initials.value().trim().to_string();
    e.beep_on_error = error.is_checked();
    e.beep_on_find_failure = find.is_checked();
    e.confirm_code_delete = confirm.is_checked();
    e.display_shortcut_keys = keys.is_checked();
    e.save_workspace = SAVE[save.chosen()];
    e.select_whole_words = words.is_checked();
    p.file_menu.quickmark_on_save = mark.is_checked();
    p.file_menu.links_active = links.is_checked();
    true
}

/// A field for a directory with WP's button behind it.
fn directory(form: &Form, x: i32, y: i32, w: i32, label: &str, value: &str) -> Input {
    let field = form.text(x, y, w - 32, label, value);
    let mut button = form.file_button(x + w - 28, y);
    let mut target = field.clone();
    button.set_callback(move |_| {
        let now = std::path::PathBuf::from(target.value());
        if let Some(d) = crate::file_dialog::choose_directory(Some(&now)) {
            target.set_value(&d.to_string_lossy());
        }
    });
    field
}

fn files(p: &mut Preferences) -> bool {
    let f = &p.files;
    let form = Form::new("Files Preferences", 466, 380);
    form.frame(8, 18, 450, 150, "Documents/Backup");
    let docs = directory(&form, 126, 26, 324, "Default Directory:", &f.default_dir);
    let extension = form.text(296, 54, 50, "Default Extension on Open and Save:", &f.default_extension);
    let backup = directory(&form, 126, 84, 324, "Backup Directory:", &f.backup_dir);
    let timed = form.check(20, 112, "Timed Document Backup every", f.timed_backup_minutes > 0);
    let minutes = form.spin(224, 112, 54, "", i64::from(if f.timed_backup_minutes == 0 { 10 } else { f.timed_backup_minutes }), (1, 999));
    form.note(284, 112, 80, 22, "minutes");
    let original = form.check(20, 138, "Original Document Backup", f.original_doc_backup);
    form.frame(8, 190, 450, 62, "Macros");
    let macros = directory(&form, 156, 196, 294, "Default Directory:", &f.macros_dir);
    let more = directory(&form, 156, 224, 294, "Supplemental Directory:", &f.supplemental_macros_dir);
    form.frame(8, 272, 450, 62, "Styles and ExpressDocs");
    let styles = directory(&form, 156, 278, 294, "Styles Directory:", &f.styles_dir);
    let templates = directory(&form, 156, 306, 294, "Templates Directory:", &p.file_menu.templates_dir);
    if !form.run(344) {
        return false;
    }
    let f = &mut p.files;
    f.default_dir = docs.value();
    f.default_extension = extension.value().trim().trim_start_matches('.').to_string();
    f.backup_dir = backup.value();
    f.timed_backup_minutes = if timed.is_checked() { whole(&minutes, 1, 999, 10) as u16 } else { 0 };
    f.original_doc_backup = original.is_checked();
    f.macros_dir = macros.value();
    f.supplemental_macros_dir = more.value();
    f.styles_dir = styles.value();
    p.file_menu.templates_dir = templates.value();
    true
}

fn summary(p: &mut Preferences) -> bool {
    let s = &p.summary;
    let form = Form::new("Document Summary Preferences", 250, 240);
    form.frame(8, 18, 200, 100, "Search Options");
    form.note(14, 22, 180, 18, "Default Subject Text:");
    let subject = form.text(16, 40, 180, "", &s.default_subject_text);
    form.note(14, 66, 180, 18, "Default Descriptive Type:");
    let kind = form.text(16, 84, 180, "", &s.default_descriptive_type);
    let names = form.check(8, 126, "Use Descriptive Names", s.use_descriptive_names);
    let create = form.check(8, 150, "Create Summary on Save/Exit", s.create_summary_on_save);
    if !form.run(180) {
        return false;
    }
    let s = &mut p.summary;
    s.default_subject_text = subject.value();
    s.default_descriptive_type = kind.value();
    s.use_descriptive_names = names.is_checked();
    s.create_summary_on_save = create.is_checked();
    true
}

fn application_bar(p: &mut Preferences) -> bool {
    let a = &p.app_bar;
    let form = Form::new("Application Bar Preferences", 264, 200);
    form.frame(8, 20, 248, 112, "Select items to appear on the bar:");
    let position = form.check(16, 26, "Combined Position", a.show_position);
    let font = form.check(16, 52, "Font", a.show_font);
    let status = form.check(16, 78, "General Status", a.show_mode);
    let recording = form.check(16, 104, "Macro Recording", a.show_macro_status);
    if !form.run(142) {
        return false;
    }
    let a = &mut p.app_bar;
    a.show_position = position.is_checked();
    a.show_font = font.is_checked();
    a.show_mode = status.is_checked();
    a.show_macro_status = recording.is_checked();
    true
}

fn keyboard(p: &mut Preferences) -> bool {
    const ALL: [(&str, KeyboardProfile); 3] =
        [("_WP60DOS_", KeyboardProfile::Wp60Dos), ("_WPWin8_", KeyboardProfile::WpWin8), ("_XWP8_", KeyboardProfile::Xwp8)];
    let form = Form::new("Keyboard Preferences", 260, 180);
    form.note(8, 4, 120, 18, "Keyboards:");
    let list = form.list(8, 24, 244, 92, &ALL.map(|k| k.0), ALL.iter().position(|k| k.1 == p.keyboard.profile).unwrap_or(2));
    if !form.run_as(126, Some("Select"), "Cancel") {
        return false;
    }
    p.keyboard.profile = ALL[(list.value() - 1).clamp(0, 2) as usize].1;
    true
}

fn font(p: &mut Preferences) -> bool {
    let f = &p.font;
    let form = Form::new("Font Preferences", 350, 270);
    form.frame(8, 18, 166, 158, "Redline");
    const METHODS: [RedlineMethod; 4] =
        [RedlineMethod::PrinterDependent, RedlineMethod::MarkLeftMargin, RedlineMethod::MarkAlternatingMargins, RedlineMethod::MarkRightMargin];
    let method = form.radios(
        &[(12, 24, "Printer Dependent"), (12, 52, "Mark Left Margin"), (12, 80, "Mark Alternating Margins"), (12, 108, "Mark Right Margin")],
        METHODS.iter().position(|m| *m == f.redline_method).unwrap_or(0),
    );
    let sign = form.text(128, 142, 26, "Redline Character:", &f.redline_char.to_string());
    form.frame(184, 18, 158, 194, "Size Attribute Ratios");
    let r = &f.size_ratios;
    let now = [r.fine_pct, r.small_pct, r.large_pct, r.very_large_pct, r.extra_large_pct, r.super_sub_pct];
    let names = ["Fine:", "Small:", "Large:", "Very Large:", "Extra Large:", "Super/Subscript:"];
    let fields: Vec<_> = names.iter().zip(now).zip(0..).map(|((n, v), i)| form.spin(284, 26 + 31 * i, 50, n, i64::from(v), (10, 400))).collect();
    if !form.run(222) {
        return false;
    }
    let f = &mut p.font;
    f.redline_method = METHODS[method.chosen()];
    f.redline_char = sign.value().chars().next().unwrap_or('|');
    let r = &mut f.size_ratios;
    let pct = [&mut r.fine_pct, &mut r.small_pct, &mut r.large_pct, &mut r.very_large_pct, &mut r.extra_large_pct, &mut r.super_sub_pct];
    for ((to, field), old) in pct.into_iter().zip(&fields).zip(now) {
        *to = whole(field, 10, 400, i64::from(old)) as _;
    }
    true
}

/// A field for a delimiter, and WP's button with the codes that cannot be typed.
fn delimiter(form: &Form, y: i32, label: &str, value: &str) -> Input {
    let field = form.text(96, y, 190, label, value);
    let mut codes = fltk::menu::MenuButton::new(292, y, 62, 22, "Codes");
    codes.set_label_size(12);
    codes.set_text_size(12);
    codes.add_choice("Tab|Line Feed|Carriage Return|Form Feed");
    let mut target = field.clone();
    codes.set_callback(move |c| {
        let code = ["[TAB]", "[LF]", "[CR]", "[FF]"][c.value().clamp(0, 3) as usize];
        _ = target.insert(code);
    });
    field
}

fn convert(p: &mut Preferences) -> bool {
    let c = &p.convert;
    let form = Form::new("Convert Preferences", 366, 230);
    form.frame(8, 18, 350, 64, "Delimiters");
    let field = delimiter(&form, 26, "Field:", &c.field_delimiter);
    let record = delimiter(&form, 54, "Record:", &c.record_delimiter);
    form.frame(8, 102, 350, 64, "Characters");
    let around = delimiter(&form, 110, "Encapsulated:", &c.encapsulated_char);
    let strip = delimiter(&form, 138, "Strip:", &c.strip_chars);
    if !form.run(176) {
        return false;
    }
    let c = &mut p.convert;
    c.field_delimiter = field.value();
    c.record_delimiter = record.value();
    c.encapsulated_char = around.value();
    c.strip_chars = strip.value();
    true
}

fn colors(p: &mut Preferences) -> bool {
    use crate::border_forms::swatch;
    let schemes = [("WP Grey", ColorScheme::WpGrey), ("WP Blue", ColorScheme::WpBlue), ("Classic Paper", ColorScheme::ClassicPaper)];
    let form = Form::new("Color Preferences", 350, 240);
    form.frame(8, 18, 150, 150, "Color Scheme List");
    let list = form.list(14, 26, 138, 134, &schemes.map(|s| s.0), schemes.iter().position(|s| s.1 == p.colors.scheme).unwrap_or(0));
    form.frame(168, 18, 174, 150, "Feature Color Setting:");
    let names = ["Document", "Document Text", "Reveal Codes", "Reveal Codes Text", "Codes", "Guidelines"];
    let of = |c: &wp_core::prefs::ColorsPrefs| [c.doc_bg_rgb, c.doc_fg_rgb, c.reveal_bg_rgb, c.reveal_fg_rgb, c.reveal_chip_rgb, c.margin_guide_rgb];
    let now = of(&p.colors);
    let mut buttons = Vec::new();
    let cells: Vec<_> = (0..6)
        .map(|i| {
            let button = form.color_button(312, 26 + 23 * i as i32, &format!("{}:", names[i]));
            buttons.push(button.clone());
            swatch(button, [now[i][0], now[i][1], now[i][2], 100], Rc::default())
        })
        .collect();
    {
        let cells = cells.clone();
        list.clone().set_callback(move |l| {
            let mut c = wp_core::prefs::ColorsPrefs::default();
            schemes[(l.value() - 1).clamp(0, 2) as usize].1.apply_to(&mut c);
            for ((cell, b), [r, g, bl]) in cells.iter().zip(&mut buttons).zip(of(&c)) {
                cell.set([r, g, bl, 100]);
                b.set_color(fltk::enums::Color::from_rgb(r, g, bl));
                b.redraw();
            }
        });
    }
    if !form.run(178) {
        return false;
    }
    let c = &mut p.colors;
    c.scheme = schemes[(list.value() - 1).clamp(0, 2) as usize].1;
    let to = [&mut c.doc_bg_rgb, &mut c.doc_fg_rgb, &mut c.reveal_bg_rgb, &mut c.reveal_fg_rgb, &mut c.reveal_chip_rgb, &mut c.margin_guide_rgb];
    for (to, cell) in to.into_iter().zip(&cells) {
        let [r, g, b, _] = cell.get();
        *to = [r, g, b];
    }
    true
}

fn print(p: &mut Preferences) -> bool {
    let c = &p.print;
    let form = Form::new("Print Preferences", 290, 150);
    let embed = form.check(8, 10, "Put the fonts into PDF and PostScript files", c.default_embed_fonts);
    let labels = form.check(8, 36, "Put the page numbers into PDF files", c.default_emit_page_labels);
    let reverse = form.check(8, 62, "Print in Reverse Order (Back to Front)", c.default_reverse_order);
    if !form.run(94) {
        return false;
    }
    let c = &mut p.print;
    c.default_embed_fonts = embed.is_checked();
    c.default_emit_page_labels = labels.is_checked();
    c.default_reverse_order = reverse.is_checked();
    true
}
