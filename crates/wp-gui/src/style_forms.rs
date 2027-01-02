//! Format > Styles with its QuickStyle and Options, the Options of Format > Graphics Styles, and
//! Insert > Other > Counter, after captures of live WP 8.1 (docs/re/42-menu-gate.md).

use crate::dialogs::{button_dialog, show_error_dialog};
use crate::file_dialog;
use crate::format_forms::{whole, Form};
use crate::state::AppState;
use crate::tools_actions::{self, ToolsAction};
use fltk::enums::CallbackTrigger;
use fltk::menu::MenuButton;
use fltk::prelude::*;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use wp_core::graphics_styles::StyleSort;
use wp_core::outline::CounterAction;
use wp_core::style_contents::EditedStyle;
use wp_core::wpd::{CounterPacketDef, StyleKind};
use wp_core::{Document, PageNumberMethod, StyleEnter, StyleProperties};

type State = Rc<RefCell<AppState>>;

const PX: i32 = 12;

/// Where a style of the list is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    None,
    /// WP's heading, whether the document has it or not.
    Heading(u8),
    Initial,
    Document(u16),
    /// In the personal library only.
    Library(u16),
}

#[derive(Debug, Clone)]
struct Row {
    name: String,
    about: String,
    kind: StyleKind,
    place: Place,
}

impl Row {
    fn kind_name(&self) -> &'static str {
        match self.kind {
            _ if self.place == Place::Initial => "Document (open)",
            StyleKind::Open => "Document (open)",
            StyleKind::Character => "Character",
            StyleKind::Paragraph => "Paragraph",
        }
    }
}

/// The file of the personal library, beside the settings.
fn library_path(state: &State) -> PathBuf {
    let settings = state.borrow().prefs_path.clone().unwrap_or_else(AppState::default_prefs_path);
    settings.with_file_name("styles.wpd")
}

fn library(state: &State) -> Document {
    std::fs::read(library_path(state)).ok().and_then(|b| Document::from_wpd_bytes(&b).ok()).unwrap_or_default()
}

fn rows(doc: &Document, library: Option<&Document>) -> Vec<Row> {
    let mut out = vec![Row { name: "<None>".into(), about: "No Paragraph Style".into(), kind: StyleKind::Paragraph, place: Place::None }];
    for n in 1..=5 {
        out.push(Row { name: format!("Heading {n}"), about: format!("Heading {n}"), kind: StyleKind::Paragraph, place: Place::Heading(n) });
    }
    out.push(Row { name: "InitialStyle".into(), about: "Document Initial Style".into(), kind: StyleKind::Open, place: Place::Initial });
    for (from, own) in [(Some(doc), true), (library, false)] {
        for s in from.into_iter().flat_map(Document::listed_styles) {
            if out.iter().any(|r| r.name.eq_ignore_ascii_case(&s.name)) {
                continue;
            }
            let about = from.map_or(String::new(), |d| d.style_description(s.pid));
            out.push(Row { name: s.name, about, kind: s.kind, place: if own { Place::Document(s.pid) } else { Place::Library(s.pid) } });
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Apply,
    Close,
    Quick,
    Create,
    Edit,
    Setup,
    Copy,
    Delete,
    Reset,
    Retrieve,
    SaveAs,
}

/// An Options button whose entries end the dialog. Grey entries cannot be chosen.
fn options(form: &Form, x: i32, y: i32, w: i32, names: &[(&str, bool)]) -> Rc<Cell<Option<usize>>> {
    let mut menu = MenuButton::new(x, y, w, 22, "Options");
    menu.set_label_size(PX);
    menu.set_text_size(PX);
    let picked = Rc::new(Cell::new(None));
    for (i, (name, active)) in names.iter().enumerate() {
        let (picked, mut win) = (picked.clone(), form.window());
        let flags = if *active { fltk::menu::MenuFlag::Normal } else { fltk::menu::MenuFlag::Inactive };
        menu.add(name, fltk::enums::Shortcut::None, flags, move |_| {
            picked.set(Some(i));
            win.hide();
        });
    }
    picked
}

/// WP's Style List (243 x 346).
fn style_list(rows: &[Row], chosen: usize) -> (Choice, usize) {
    let form = Form::new("Style List", 262, 352);
    form.note(6, 4, 60, 18, "Name");
    let names: Vec<&str> = rows.iter().map(|r| &*r.name).collect();
    let list = form.list(6, 22, 168, 166, &names, chosen);
    list.clone().middle_line(chosen as i32 + 1);
    form.note(6, 190, 120, 18, "Search/Selection");
    let mut search = form.text(6, 208, 168, "", rows.get(chosen).map_or("", |r| &r.name));
    for (y, label) in [(236, "Description:"), (256, "Type:"), (276, "Location:")] {
        form.note(6, y, 74, 18, label);
    }
    let value = |y: i32| {
        let mut f = fltk::frame::Frame::new(82, y, 174, 18, None);
        f.set_label_size(PX);
        f.set_align(fltk::enums::Align::Left | fltk::enums::Align::Inside | fltk::enums::Align::Clip);
        f
    };
    let (mut about, mut kind, mut place) = (value(236), value(256), value(276));
    let quick = form.end_button(180, 22, 76, "QuickStyle...");
    let create = form.end_button(180, 48, 76, "Create...");
    let mut edit = form.button(180, 74, 76, "Edit...");
    let edited = Rc::new(Cell::new(false));
    {
        let (edited, mut win) = (edited.clone(), form.window());
        edit.set_callback(move |_| {
            edited.set(true);
            win.hide();
        });
    }
    let more =
        options(&form, 180, 100, 76, &[("Setup...", true), ("Copy...", true), ("Delete...", true), ("Reset...", true), ("Retrieve...", true), ("Save As...", true)]);
    let show = {
        let rows = rows.to_vec();
        move |at: usize| {
            let Some(r) = rows.get(at) else { return };
            about.set_label(&r.about.replace('@', "@@"));
            kind.set_label(r.kind_name());
            place.set_label(if matches!(r.place, Place::Library(_)) { "Personal Library" } else { "Current Document" });
            if r.place == Place::None {
                edit.deactivate();
            } else {
                edit.activate();
            }
        }
    };
    show.clone()(chosen);
    {
        let (mut show, mut search, names) = (show.clone(), search.clone(), rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>());
        let ok = form.ok_button();
        list.clone().set_callback(move |l| {
            let at = (l.value() - 1).max(0) as usize;
            search.set_value(names.get(at).map_or("", |n| n));
            show(at);
            if fltk::app::event_clicks() {
                if let Some(mut ok) = ok.borrow().clone() {
                    ok.do_callback();
                }
            }
        });
    }
    {
        let (mut show, mut list, names) = (show, list.clone(), rows.iter().map(|r| r.name.to_lowercase()).collect::<Vec<_>>());
        search.set_trigger(CallbackTrigger::Changed);
        search.set_callback(move |s| {
            let typed = s.value().to_lowercase();
            if let Some(at) = names.iter().position(|n| n.starts_with(&typed)) {
                list.select(at as i32 + 1);
                list.middle_line(at as i32 + 1);
                show(at);
            }
        });
    }
    let ok = form.run_as(302, Some("Apply"), "Close");
    let at = usize::try_from(list.value() - 1).unwrap_or(0);
    let choice = match more.get() {
        Some(i) => [Choice::Setup, Choice::Copy, Choice::Delete, Choice::Reset, Choice::Retrieve, Choice::SaveAs][i.min(5)],
        None if quick.get() => Choice::Quick,
        None if create.get() => Choice::Create,
        None if edited.get() => Choice::Edit,
        None if ok => Choice::Apply,
        None => Choice::Close,
    };
    (choice, at)
}

/// WP's QuickStyle: name, description and type of a style with the formatting at the cursor.
fn ask_quick_style(title: &str, note: &str) -> Option<(String, String, StyleKind)> {
    let form = Form::new(title, 300, 196);
    form.note(8, 6, 284, 32, note);
    let mut name = form.text(84, 44, 208, "Style Name:", "");
    let _ = name.take_focus();
    let about = form.text(84, 72, 208, "Description:", "");
    form.frame(8, 114, 284, 32, "Style Type");
    let kinds: &[(i32, i32, &str)] = &[(14, 118, "Paragraph"), (110, 118, "Character"), (206, 118, "Document")];
    let kind = form.radios(if note.is_empty() { kinds } else { &kinds[..2] }, 0);
    form.run(152)
        .then(|| (name.value().trim().to_string(), about.value(), [StyleKind::Paragraph, StyleKind::Character, StyleKind::Open][kind.chosen().min(2)]))
        .filter(|a| !a.0.is_empty())
}

/// A name for a copy, and whether it goes to the library.
fn ask_copy(title: &str, name: &str, library: bool) -> Option<(String, bool)> {
    let form = Form::new(title, 250, 160);
    form.frame(8, 18, 234, 54, "Copy To");
    let to = form.radios(&[(14, 22, "Current Document"), (14, 46, "Personal Library")], usize::from(library));
    let mut field = form.text(84, 82, 158, "Style Name:", name);
    let _ = field.take_focus();
    form.run(114).then(|| (field.value().trim().to_string(), to.chosen() == 1)).filter(|a| !a.0.is_empty())
}

fn keep_library(state: &State, doc: &Document) {
    let path = library_path(state);
    // A library that cannot be read was shown as an empty one: writing it would lose what is in it.
    let lost = path.exists() && !std::fs::read(&path).is_ok_and(|b| Document::from_wpd_bytes(&b).is_ok());
    let result = if lost {
        Err(format!("{}: this library cannot be read, so it was not changed.", path.display()))
    } else {
        crate::file_lock::write_unopened(&path, &doc.to_wpd_bytes())
    };
    if let Err(e) = result {
        show_error_dialog(&e);
    }
}

fn open_styles(state: &State) -> Option<Document> {
    let folder = state.borrow().folder_of_document();
    let path = file_dialog::choose_file(folder.as_deref())?;
    let read = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| wp_core::import_document(&b, None, Some(&path), None).map_err(|e| e.to_string()));
    match read {
        Ok((doc, _)) => Some(doc),
        Err(e) => {
            show_error_dialog(&format!("{}: {e}", path.display()));
            None
        }
    }
}

/// Write the styles of the document to a file of their own.
fn save_styles(state: &State, out: &Document) {
    let folder = state.borrow().folder_of_document();
    let Some(path) = file_dialog::choose_target(folder.map(|f| f.join("styles.wpd")).as_deref()) else { return };
    if let Err(e) = crate::file_lock::write_unopened(&path, &out.to_wpd_bytes()) {
        show_error_dialog(&e);
    }
}

/// Format > Styles. Returns whether something changed.
pub fn styles(state: &State) -> bool {
    let mut chosen = String::new();
    let mut changed = false;
    loop {
        let with_library = state.borrow().preferences().file_menu.style_library;
        let own_library = library(state);
        let rows = rows(state.borrow().document(), with_library.then_some(&own_library));
        let at = rows.iter().position(|r| r.name == chosen).unwrap_or(0);
        let (choice, at) = style_list(&rows, at);
        let Some(row) = rows.get(at).cloned() else { return changed };
        chosen.clone_from(&row.name);
        // Styles of the library and headings come into the document when they are used.
        let own = |state: &State| -> Option<u16> {
            match row.place {
                Place::Document(pid) => Some(pid),
                Place::Heading(level) => {
                    let mut pid = None;
                    state.borrow_mut().apply_m1_edit("Style", |doc, _| pid = Some(doc.ensure_builtin_heading_style(level)));
                    pid
                }
                Place::Library(pid) => {
                    let one = own_library.styles_alone(Some(pid));
                    state.borrow_mut().apply_m1_edit("Style", |doc, _| _ = doc.take_styles(&one, false));
                    state.borrow().document().listed_styles().into_iter().find(|s| s.name == row.name).map(|s| s.pid)
                }
                _ => None,
            }
        };
        let taken = |name: &str| {
            let known = rows.iter().any(|r| r.name.eq_ignore_ascii_case(name));
            if known {
                show_error_dialog("There is a style of this name already.");
            }
            known
        };
        match choice {
            Choice::Close => return changed,
            Choice::Apply => {
                match row.place {
                    Place::None => state.borrow_mut().take_paragraph_style(),
                    Place::Heading(level) => state.borrow_mut().apply_builtin_heading(level),
                    Place::Initial => {}
                    _ => {
                        if let Some(pid) = own(state) {
                            state.borrow_mut().apply_style(pid);
                        }
                    }
                }
                return true;
            }
            Choice::Quick => {
                let note = "Create a style based on the formatting in effect at the insertion point.";
                let Some((name, about, kind)) = ask_quick_style("QuickStyle", note) else { continue };
                if taken(&name) {
                    continue;
                }
                let (font, size, ..) = state.borrow().font_and_layout_at_cursor();
                let mut pid = None;
                state.borrow_mut().apply_m1_edit("QuickStyle", |doc, _| pid = doc.quick_style(&name, &about, kind, &font, size));
                if let Some(pid) = pid {
                    state.borrow_mut().apply_style(pid);
                }
                let word = if kind == StyleKind::Character { "CharacterStyle!" } else { "ParagraphStyle!" };
                state.borrow_mut().record_command(format!("StyleCreate (Name: \"{}\"; Type: {word}; CreateFlag: CreateFromCurrent!)", name.replace('"', "\"\"")));
                chosen = name;
                changed = true;
            }
            Choice::Create => {
                let Some((name, about, kind)) = ask_quick_style("Create Style", "") else { continue };
                if taken(&name) {
                    continue;
                }
                let mut pid = 0;
                state.borrow_mut().apply_m1_edit("Create Style", |doc, _| {
                    pid = doc.create_style(&name, kind, &[], &[]);
                    doc.set_style_names(pid, &name, &about);
                });
                // Its contents are written in the Styles Editor.
                tools_actions::run(ToolsAction::EditStyle(EditedStyle::Style(pid)), state);
                return true;
            }
            Choice::Edit => {
                let style = match row.place {
                    Place::Initial => EditedStyle::Document,
                    _ => match own(state) {
                        Some(pid) => EditedStyle::Style(pid),
                        None => continue,
                    },
                };
                tools_actions::run(ToolsAction::EditStyle(style), state);
                return true;
            }
            Choice::Setup => {
                let form = Form::new("Style Setup", 250, 120);
                form.frame(8, 18, 234, 54, "Display");
                let mut document = form.check(14, 22, "Current Document", true);
                document.deactivate();
                let shown = form.check(14, 46, "Personal Library", with_library);
                if form.run(82) {
                    let on = shown.value();
                    crate::file_actions::set_prefs(state, move |p| p.style_library = on);
                }
            }
            Choice::Copy => {
                if matches!(row.place, Place::None | Place::Initial) {
                    show_error_dialog("This style cannot be copied.");
                    continue;
                }
                let Some((name, to_library)) = ask_copy("Styles Copy", &row.name, !matches!(row.place, Place::Library(_))) else { continue };
                let same = name.eq_ignore_ascii_case(&row.name);
                if to_library {
                    let Some(pid) = own(state) else { continue };
                    let mut alone = state.borrow().document().styles_alone(Some(pid));
                    if let Some(s) = alone.listed_styles().first().filter(|_| !same) {
                        let about = alone.style_description(s.pid);
                        alone.set_style_names(s.pid, &name, &about);
                    }
                    let mut all = library(state);
                    all.take_styles(&alone, true);
                    keep_library(state, &all);
                } else if same || taken(&name) {
                    if same && !matches!(row.place, Place::Library(_)) {
                        show_error_dialog("There is a style of this name already.");
                    } else if same {
                        own(state);
                        changed = true;
                    }
                } else if let Some(pid) = own(state) {
                    state.borrow_mut().apply_m1_edit("Copied a style", |doc, _| _ = doc.duplicate_style(pid, &name));
                    chosen = name;
                    changed = true;
                }
            }
            Choice::Delete => match row.place {
                Place::Library(pid) => {
                    if button_dialog("Delete Style", &format!("Delete {} from the personal library?", row.name), ["&Yes", "&No"]) == Some(0) {
                        let mut all = library(state);
                        all.delete_style(pid, true);
                        keep_library(state, &all);
                    }
                }
                Place::Document(pid) => {
                    let form = Form::new("Delete Style(s)", 210, 126);
                    form.frame(8, 18, 194, 54, "Options");
                    let how = form.radios(&[(14, 22, "Include Codes"), (14, 46, "Leave Codes")], 0);
                    if form.run(82) {
                        let leave = how.chosen() == 1;
                        state.borrow_mut().apply_m1_edit("Deleted a style", |doc, sel| {
                            *sel = None;
                            doc.delete_style(pid, !leave);
                        });
                        state.borrow_mut().record_command(format!(
                            "StyleDelete ({}; {}; CurrentDoc!)", wp_core::macro_record::quoted(&row.name), if leave { "LeavingCodes!" } else { "IncludingCodes!" }));
                        changed = true;
                    }
                }
                _ => show_error_dialog("WordPerfect's own styles stay."),
            },
            Choice::Reset => match row.place {
                Place::Heading(_) => {
                    if let Some(pid) = own(state) {
                        state.borrow_mut().apply_m1_edit("Reset a style", |doc, _| _ = doc.reset_style(pid));
                        changed = true;
                    }
                }
                _ => show_error_dialog("Only WordPerfect's own headings have a first look to go back to."),
            },
            Choice::Retrieve => {
                let Some(from) = open_styles(state) else { continue };
                let here = state.borrow().document().listed_styles();
                let known = from.listed_styles().iter().any(|s| here.iter().any(|h| h.name.eq_ignore_ascii_case(&s.name)));
                let replace = known && button_dialog("Retrieve Styles", "Replace the styles that have the same name?", ["&Yes", "&No"]) == Some(0);
                let mut count = 0;
                state.borrow_mut().apply_m1_edit("Retrieved styles", |doc, _| count = doc.take_styles(&from, replace));
                changed |= count > 0;
                if count == 0 {
                    show_error_dialog("No styles came from that document.");
                }
            }
            Choice::SaveAs => {
                let alone = state.borrow().document().styles_alone(None);
                save_styles(state, &alone);
            }
        }
    }
}

/// Name, description, type and Enter key. `others`: names and packets of the styles the Enter key can go on with.
pub fn properties(title: &str, now: &StyleProperties, own: bool, others: &[(String, u16)]) -> Option<StyleProperties> {
    let form = Form::new(title, 400, 214);
    let mut name = form.text(104, 12, 284, "Style Name:", &now.name);
    let description = form.text(104, 42, 284, "Description:", &now.description);
    let mut kind = form.choice(104, 72, 160, "Type:", &["Document (open)", "Character (paired)", "Paragraph (paired)"], now.kind as usize - 1);
    if !own {
        name.deactivate();
        kind.deactivate();
    }
    let chains = form.check(12, 106, "Enter Key will Chain to:", now.enter != StyleEnter::HardReturn);
    let mut names = vec!["<None>".to_string(), "<Same Style>".to_string()];
    names.extend(others.iter().map(|o| o.0.clone()));
    let at = match now.enter {
        StyleEnter::Off => 0,
        StyleEnter::HardReturn | StyleEnter::Again => 1,
        StyleEnter::Other(pid) => others.iter().position(|o| o.1 == pid).map_or(1, |i| i + 2),
    };
    let to = form.choice(190, 106, 198, "", &names, at);
    form.note(12, 136, 376, 32, "Without a chain the Enter key ends the line and, in a paragraph style, the style.");
    if !form.run(170) {
        return None;
    }
    let enter = match (chains.value(), to.value()) {
        (false, _) => StyleEnter::HardReturn,
        (true, 0) => StyleEnter::Off,
        (true, 1) => StyleEnter::Again,
        (true, i) => others.get(i as usize - 2).map_or(StyleEnter::Again, |o| StyleEnter::Other(o.1)),
    };
    let kind = [StyleKind::Open, StyleKind::Character, StyleKind::Paragraph][kind.value().clamp(0, 2) as usize];
    Some(StyleProperties { name: name.value(), description: description.value(), kind, enter })
}

/// Ask for the properties of a style and change them. `None` if nothing was changed, otherwise its name now.
pub fn change_properties(state: &Rc<RefCell<AppState>>, doc_index: usize, pid: u16) -> Option<String> {
    let (now, own, others) = {
        let st = state.borrow();
        let doc = st.document_at(doc_index)?;
        let all = doc.styles();
        let now = doc.style_properties(pid)?;
        let own = all.iter().any(|s| s.pid == pid && s.system_id.is_none());
        // WP's own styles other than the headings are for notes, lists and the like.
        let fits = |s: &wp_core::StyleDefinition| s.pid != pid && s.kind == now.kind && s.system_id.is_none_or(|i| (0xC4..=0xC8).contains(&i));
        let others: Vec<(String, u16)> = all.into_iter().filter(fits).map(|s| (s.name, s.pid)).collect();
        (now, own, others)
    };
    let new = properties("Styles Editor", &now, own, &others).filter(|new| *new != now)?;
    if state.borrow_mut().set_style_properties_of(doc_index, pid, &new) {
        return Some(new.name.trim().to_string());
    }
    show_error_dialog("There is a style with this name already, or it has no name.");
    None
}

// ------------------------------------------------- Options of Format > Graphics Styles

pub const GRAPHICS_OPTIONS: [(&str, bool); 6] =
    [("Copy...", true), ("Delete...", true), ("Reset...", true), ("Rename...", true), ("Retrieve...", true), ("Save As...", true)];

/// The Options button of the Graphics Styles dialog.
pub fn graphics_options(form: &Form, x: i32, y: i32, w: i32) -> Rc<Cell<Option<usize>>> {
    options(form, x, y, w, &GRAPHICS_OPTIONS)
}

/// Carry out entry `what` of [`GRAPHICS_OPTIONS`] for the style `name`. Returns the name to show next.
pub fn graphics_option(state: &State, what: usize, sort: StyleSort, name: &str) -> Option<String> {
    let own = state.borrow().document().is_own_graphics_style(sort, name);
    let new_name = |title: &str| -> Option<String> {
        let form = Form::new(title, 260, 90);
        let field = form.text(90, 12, 150, "Style Name:", name);
        let new = form.run(46).then(|| field.value().trim().to_string()).filter(|n| !n.is_empty() && *n != name)?;
        let known = state.borrow().document().graphics_style_names(sort).iter().any(|n| n.eq_ignore_ascii_case(&new));
        if known {
            show_error_dialog("There is a style of this name already.");
        }
        (!known).then_some(new)
    };
    match what {
        0 => {
            let new = new_name("Copy Graphics Style")?;
            state.borrow_mut().apply_m1_edit("Copied a graphics style", |doc, _| _ = doc.copy_graphics_style(sort, name, &new));
            Some(new)
        }
        1 | 2 => {
            if (what == 1) != own {
                show_error_dialog(if own { "Only WordPerfect's own styles have a first look to go back to." } else { "WordPerfect's own styles stay." });
                return None;
            }
            let mut done = false;
            state.borrow_mut().apply_m1_edit("Graphics Style", |doc, _| done = doc.delete_graphics_style(sort, name));
            if !done && own {
                show_error_dialog("The document uses this style.");
            }
            None
        }
        3 => {
            if !own {
                show_error_dialog("WordPerfect's own styles keep their names.");
                return None;
            }
            let new = new_name("Rename Graphics Style")?;
            state.borrow_mut().apply_m1_edit("Renamed a graphics style", |doc, _| _ = doc.rename_graphics_style(sort, name, &new));
            Some(new)
        }
        4 => {
            let from = open_styles(state)?;
            let mut count = 0;
            state.borrow_mut().apply_m1_edit("Retrieved graphics styles", |doc, _| count = doc.take_graphics_styles(&from));
            if count == 0 {
                show_error_dialog("That document has no graphics styles of its own.");
            }
            None
        }
        _ => {
            let mut out = Document::new();
            out.take_graphics_styles(state.borrow().document());
            save_styles(state, &out);
            None
        }
    }
}

// ------------------------------------------------------------- Insert > Other > Counter

const METHODS: [&str; 5] = ["Numbers", "Lowercase Letters", "Uppercase Letters", "Lowercase Roman", "Uppercase Roman"];

fn method_of(i: i32) -> PageNumberMethod {
    PageNumberMethod::from_wpd_code(i.clamp(0, 4) as u8).unwrap_or_default()
}

/// WP's Create Counter and Edit Counter: name, levels and how each is counted.
fn counter_definition(title: &str, now: Option<&CounterPacketDef>) -> Option<CounterPacketDef> {
    let form = Form::new(title, 290, 262);
    let mut name = form.text(130, 8, 152, "Counter Name:", now.map_or("", |d| &d.name));
    if now.is_some() {
        name.deactivate();
    } else {
        let _ = name.take_focus();
    }
    let method = |i: usize| now.map_or(0, |d| usize::from(d.methods[i].to_wpd_code()));
    let mut single = form.choice(130, 34, 152, "Single Level Method:", &METHODS, method(0));
    let mut levels = form.spin(130, 60, 50, "Levels:", now.map_or(1, |d| d.levels.into()), (1, 5));
    form.frame(8, 100, 274, 126, "Multi-Level Definitions");
    let lists: Vec<_> = (0..5).map(|i| form.choice(130, 104 + 24 * i as i32, 148, &format!("Level {}", i + 1), &METHODS, method(i))).collect();
    let adjust = {
        let (levels, single, lists) = (levels.clone(), single.clone(), lists.clone());
        move || {
            let n = whole(&levels, 1, 5, 1) as usize;
            let mut single = single.clone();
            if n == 1 { single.activate() } else { single.deactivate() }
            for (i, l) in lists.iter().enumerate() {
                let mut l = l.clone();
                if n > 1 && i < n { l.activate() } else { l.deactivate() }
            }
        }
    };
    adjust();
    levels.set_trigger(CallbackTrigger::Changed);
    levels.set_callback(move |_| adjust());
    {
        let mut first = lists[0].clone();
        single.set_callback(move |c| _ = first.set_value(c.value()));
    }
    if !form.run(234) {
        return None;
    }
    let n = whole(&levels, 1, 5, 1) as u8;
    Some(CounterPacketDef {
        name: name.value().trim().to_string(),
        levels: n,
        methods: std::array::from_fn(|i| if n == 1 { method_of(single.value()) } else { method_of(lists[i].value()) }),
        initial_values: now.map_or([1; 5], |d| d.initial_values),
    })
    .filter(|d| !d.name.is_empty())
}

/// WP's counters for the captions of boxes, by the names of its list.
const SYSTEM: [(&str, u8); 5] = [("Equation Box", 5), ("Figure Box", 1), ("Table Box", 2), ("Text Box", 3), ("User Box", 4)];

/// Insert > Other > Counter (320 x 382). The dialog stays until Close, as in WP.
pub fn counters(state: &State) -> bool {
    let (mut chosen, mut changed) = (0usize, false);
    loop {
        // Name to show, name of the counter, level, value there.
        let mut rows: Vec<(String, String, u8, String)> = Vec::new();
        {
            let st = state.borrow();
            let doc = st.document();
            for (shown, n) in SYSTEM {
                let name = format!("System Counter {n}");
                rows.push((format!(".{shown}"), name.clone(), 1, doc.counter_value_at_cursor(&name, 1)));
            }
            for name in doc.counter_names().into_iter().filter(|n| !n.starts_with("System Counter")) {
                let levels = doc.wpd_prefix().and_then(|p| p.counter_by_name(&name)).map_or(1, |c| c.1.levels);
                for level in 1..=levels {
                    let shown = if level == 1 { name.clone() } else { format!("   Level {level}") };
                    rows.push((shown, name.clone(), level, doc.counter_value_at_cursor(&name, level)));
                }
            }
        }
        let form = Form::new("Counter Numbering", 340, 380);
        form.frame(6, 18, 328, 314, "Options");
        form.note(14, 22, 80, 18, "Counter");
        form.note(160, 22, 40, 18, "Value");
        form.caption(206, 22, 122, "Definition");
        let shown: Vec<String> = rows.iter().map(|r| format!("{}\t{}", r.0, r.3)).collect();
        let mut list = form.list(12, 42, 188, 266, &shown, chosen.min(rows.len() - 1));
        list.set_column_widths(&[146]);
        list.set_column_char('\t');
        form.note(12, 310, 180, 18, ". Indicates System Counter");
        let create = form.end_button(206, 42, 122, "Create...");
        let system = |i: usize| rows.get(i).is_some_and(|r| r.0.starts_with('.'));
        let edit = form.end_button(206, 68, 122, "Edit...");
        let delete = form.end_button(206, 94, 122, "Delete...");
        form.caption(206, 120, 122, "Value");
        let names = ["Value...", "Increase", "Decrease", "Display in Document", "Increase and Display", "Decrease and Display"];
        let acts: Vec<_> = names.iter().enumerate().map(|(i, n)| form.end_button(206, 142 + 26 * i as i32, 122, n)).collect();
        form.run_close(340);
        let at = usize::try_from(list.value() - 1).unwrap_or(0);
        chosen = at;
        let Some((shown, name, level, value)) = rows.get(at).cloned() else { return changed };
        if create.get() {
            let Some(def) = counter_definition("Create Counter", None) else { continue };
            if rows.iter().any(|r| r.1.eq_ignore_ascii_case(&def.name) || r.0[1..].eq_ignore_ascii_case(&def.name)) {
                show_error_dialog("There is a counter of this name already.");
                continue;
            }
            state.borrow_mut().apply_m1_edit("Created a counter", |doc, _| _ = doc.store_counter(None, &def));
            chosen = rows.len();
            changed = true;
        } else if edit.get() {
            let old = state.borrow().document().wpd_prefix().and_then(|p| p.counter_by_name(&name)).map(|c| c.1);
            let old = old.unwrap_or(CounterPacketDef { name: name.clone(), levels: 1, methods: Default::default(), initial_values: [1; 5] });
            let Some(def) = counter_definition("Edit Counter", Some(&old)) else { continue };
            state.borrow_mut().apply_m1_edit("Edited a counter", |doc, _| _ = doc.store_counter(Some(&def.name), &def));
            changed = true;
        } else if delete.get() {
            if system(at) {
                show_error_dialog("The system's counters stay.");
            } else if button_dialog("Delete Counter", &format!("Delete the counter {name}? The numbers in the text stay."), ["&Yes", "&No"]) == Some(0) {
                state.borrow_mut().apply_m1_edit("Deleted a counter", |doc, sel| {
                    *sel = None;
                    if let Some((pid, _)) = doc.wpd_prefix().and_then(|p| p.counter_by_name(&name)) {
                        doc.delete_counter(pid);
                    }
                });
                changed = true;
            }
        } else if let Some(i) = acts.iter().position(|a| a.get()) {
            let action = match i {
                0 => {
                    let form = Form::new("Counter Value", 250, 120);
                    form.note(8, 6, 234, 18, &format!("Counter Name:  {}", shown.trim()));
                    let now = value.parse().unwrap_or(1);
                    let field = form.spin(100, 34, 60, "Value:", now, (0, 32_767));
                    if !form.run(72) {
                        continue;
                    }
                    CounterAction::Set { value: whole(&field, 0, 32_767, now) as u32 }
                }
                1 => CounterAction::Increase,
                2 | 5 => CounterAction::Decrease,
                3 => CounterAction::Display,
                _ => CounterAction::IncreaseAndDisplay,
            };
            state.borrow_mut().insert_counter_op(&name, level, action);
            if i == 5 {
                state.borrow_mut().insert_counter_op(&name, level, CounterAction::Display);
            }
            changed = true;
        } else {
            return changed;
        }
    }
}
