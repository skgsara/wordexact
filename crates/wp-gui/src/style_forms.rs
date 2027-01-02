//! Format > Styles as in WP 8.1: the list with its Options menu, the properties of a style (the upper half of WP's
//! Styles Editor) and the question before a style is deleted.

use crate::dialogs::StylesDialogResult;
use crate::format_forms::Form;
use crate::state::AppState;
use fltk::browser::HoldBrowser;
use fltk::enums::{Align, Color, FrameType};
use fltk::frame::Frame;
use fltk::menu::MenuButton;
use fltk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::style_contents::EditedStyle;
use wp_core::{Document, StyleEnter, StyleKind, StyleProperties};

/// What the list was left with. Styles are named, because WP's headings are there before the document has them.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    Apply(String),
    None,
    Create,
    Edit(String),
    Properties(String),
    OffCodes(String),
    Copy(String),
    Delete(String),
    Retrieve,
    SaveAs,
}

pub const INITIAL: &str = "InitialStyle";

pub fn kind_name(kind: StyleKind) -> &'static str {
    ["Open", "Character", "Paragraph"][kind as usize - 1]
}

struct Row {
    name: String,
    description: String,
    kind: &'static str,
    own: bool,
}

fn rows(doc: &Document) -> Vec<Row> {
    let mut out = vec![Row { name: "<None>".into(), description: "No Paragraph Style".into(), kind: "Paragraph", own: false }];
    out.extend((1..=5).map(|l| Row { name: format!("Heading {l}"), description: format!("Heading of level {l}"), kind: "Paragraph", own: false }));
    out.push(Row { name: INITIAL.into(), description: "Document Initial Style".into(), kind: "Open", own: false });
    for s in doc.own_styles() {
        if out.iter().any(|r| r.name == s.name) {
            continue;
        }
        let description = doc.style_properties(s.pid).map(|p| p.description).unwrap_or_default();
        out.push(Row { name: s.name, description, kind: kind_name(s.kind), own: true });
    }
    out[7..].sort_by_key(|r| r.name.to_lowercase());
    out
}

/// The list of styles; `chosen` is the style at the cursor.
fn styles(all: Vec<Row>, chosen: Option<&str>) -> Option<Choice> {
    let form = Form::new("Styles", 330, 346);
    form.note(10, 6, 200, 18, "Name");
    let mut list = HoldBrowser::new(10, 24, 196, 178, None);
    list.set_text_size(12);
    list.set_color(Color::White);
    let all = Rc::new(all);
    for r in all.iter() {
        list.add(&r.name);
    }
    let at = chosen.and_then(|c| all.iter().position(|r| r.name == c)).unwrap_or(0);
    list.select(at as i32 + 1);
    list.middle_line(at as i32 + 1);
    let label = |y: i32, text: &str| {
        form.note(10, y, 80, 18, text);
        let mut f = Frame::new(92, y, 220, 18, None);
        f.set_align(Align::Left | Align::Inside);
        f.set_label_size(12);
        f.set_frame(FrameType::FlatBox);
        f
    };
    let shown = [label(214, "Description:"), label(236, "Type:"), label(258, "Location:")];
    let create = form.end_button(216, 24, 104, "Create...");
    let edit = form.end_button(216, 50, 104, "Edit...");
    let properties = form.end_button(216, 76, 104, "Properties...");
    let mut options = MenuButton::new(216, 102, 104, 24, "Options");
    options.set_label_size(12);
    options.set_text_size(12);
    options.add_choice("Off Codes...|Copy...|Delete...|Retrieve...|Save As...");
    let picked: Rc<RefCell<Option<i32>>> = Rc::new(RefCell::new(None));
    {
        let (picked, mut window) = (Rc::clone(&picked), form.window());
        options.set_callback(move |m| {
            *picked.borrow_mut() = Some(m.value());
            window.hide();
        });
    }
    let show = {
        let (all, mut shown, options) = (Rc::clone(&all), shown, options.clone());
        move |row: usize| {
            let r = &all[row];
            shown[0].set_label(&r.description.replace('@', "@@"));
            shown[1].set_label(r.kind);
            shown[2].set_label("Current Document");
            for i in 0..3 {
                if let Some(mut item) = options.at(i) {
                    if r.own { item.activate() } else { item.deactivate() }
                }
            }
            for f in &mut shown {
                f.redraw();
            }
        }
    };
    show.clone()(at);
    let press = form.press_ok();
    list.set_callback({
        let mut show = show;
        move |l| {
            if let Ok(row) = usize::try_from(l.value() - 1) {
                show(row);
            }
            if fltk::app::event_clicks() {
                press();
            }
        }
    });
    let ok = form.run_as(302, Some("Apply"), "Close");
    let row = usize::try_from(list.value() - 1).unwrap_or(0);
    let r = &all[row];
    let name = r.name.clone();
    let picked = *picked.borrow();
    Some(match picked {
        Some(0) => Choice::OffCodes(name),
        Some(1) => Choice::Copy(name),
        Some(2) => Choice::Delete(name),
        Some(3) => Choice::Retrieve,
        Some(4) => Choice::SaveAs,
        _ if create.get() => Choice::Create,
        _ if row == 0 && (ok || edit.get() || properties.get()) => if ok { Choice::None } else { return None },
        _ if edit.get() => Choice::Edit(name),
        _ if properties.get() => Choice::Properties(name),
        _ if ok => Choice::Apply(name),
        _ => return None,
    })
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

/// How a style is deleted: `Some(true)` with its codes in the text, `Some(false)` leaves them as plain codes.
pub fn delete(name: &str) -> Option<bool> {
    let form = Form::new("Delete Styles", 330, 130);
    form.note(12, 8, 306, 18, &format!("Delete the style \"{}\":", name.replace('@', "@@")));
    let how = form.radios(&[(16, 32, "Including Formatting Codes"), (16, 56, "Leave Formatting Codes in Document")], 0);
    form.run(86).then(|| how.chosen() == 0)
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
    crate::dialogs::show_error_dialog("There is a style with this name already, or it has no name.");
    None
}

/// Format > Styles: the list comes back after Copy, Delete and the like, as in WP. `true` if anything was changed.
pub fn run(state: &Rc<RefCell<AppState>>) -> bool {
    let mut changed = false;
    let mut chosen: Option<String> = None;
    loop {
        // The window reads the state while the dialog is open.
        let all = rows(state.borrow().document());
        let Some(choice) = styles(all, chosen.as_deref()) else { return changed };
        // The packet of a style of the list; a heading gets one when it is needed.
        let packet = |name: &str| {
            let level = name.strip_prefix("Heading ").and_then(|l| l.parse::<u8>().ok()).filter(|l| (1..=5).contains(l));
            let known = state.borrow().document().styles().into_iter().find(|s| s.name == name).map(|s| s.pid);
            known.or_else(|| {
                let level = level?;
                let mut pid = None;
                state.borrow_mut().apply_m1_edit("Style", |doc, _| pid = Some(doc.ensure_builtin_heading_style(level)));
                pid
            })
        };
        let edit = |style: EditedStyle| crate::tools_actions::run(crate::tools_actions::ToolsAction::EditStyle(style), state);
        match choice {
            Choice::Apply(name) if name == INITIAL => {
                crate::dialogs::show_error_dialog("InitialStyle is in force for the whole document already.");
                chosen = Some(name);
            }
            Choice::Apply(name) => {
                if let Some(pid) = packet(&name) {
                    state.borrow_mut().apply_style(pid);
                }
                return true;
            }
            Choice::None => {
                state.borrow_mut().apply_m1_edit("Style", |doc, _| _ = doc.clear_paragraph_style());
                return true;
            }
            Choice::Create => {
                let Some(new) = crate::dialogs::create_style() else { continue };
                let StylesDialogResult::CreateAndApply { name, kind, bold, italic, underline, justification } = new;
                state.borrow_mut().create_and_apply_style(&name, kind, bold, italic, underline, justification);
                return true;
            }
            Choice::Edit(name) => {
                let style = if name == INITIAL { Some(EditedStyle::Document) } else { packet(&name).map(EditedStyle::Style) };
                return style.is_some_and(edit) || changed;
            }
            Choice::OffCodes(name) => {
                let style = packet(&name).filter(|pid| state.borrow().document().style_document(EditedStyle::End(*pid)).is_some());
                match style {
                    Some(pid) => return edit(EditedStyle::End(pid)) || changed,
                    None => crate::dialogs::show_error_dialog("An open style is never switched off: it has no codes that end it."),
                }
                chosen = Some(name);
            }
            Choice::Properties(name) => {
                let index = state.borrow().document_session();
                let new = packet(&name).and_then(|pid| change_properties(state, index, pid));
                changed |= new.is_some();
                chosen = new.or(Some(name));
            }
            Choice::Copy(name) => {
                let new = crate::reference_forms::ask_name("Copy Style", "New Name:", &format!("{name} 2"));
                if let (Some(pid), Some(new)) = (packet(&name), new) {
                    let mut made = None;
                    state.borrow_mut().apply_m1_edit("Copied Style", |doc, _| made = doc.duplicate_style(pid, &new));
                    match made {
                        Some(_) => (changed, chosen) = (true, Some(new)),
                        None => crate::dialogs::show_error_dialog("There is a style with this name already."),
                    }
                }
            }
            Choice::Delete(name) => {
                if let (Some(pid), Some(with_codes)) = (packet(&name), delete(&name)) {
                    state.borrow_mut().apply_m1_edit("Deleted Style", |doc, _| _ = doc.delete_style(pid, with_codes));
                    state.borrow_mut().record_command(format!(
                        "StyleDelete ({}; {}; CurrentDoc!)", wp_core::macro_record::quoted(&name), if with_codes { "IncludingCodes!" } else { "LeavingCodes!" }));
                    changed = true;
                }
            }
            Choice::Retrieve => {
                let Some(path) = crate::file_actions::pick(state) else { continue };
                let read = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| Document::from_wpd_bytes(&b).map_err(|e| e.to_string()));
                match read {
                    Ok(from) => {
                        state.borrow_mut().apply_m1_edit("Retrieved Styles", |doc, _| {
                            for s in from.own_styles() {
                                doc.copy_style_from(&from, s.pid);
                            }
                        });
                        changed = true;
                    }
                    Err(e) => crate::dialogs::show_error_dialog(&format!("{}: {e}", path.display())),
                }
            }
            Choice::SaveAs => {
                let all: Vec<u16> = state.borrow().document().own_styles().into_iter().map(|s| s.pid).collect();
                if all.is_empty() {
                    crate::dialogs::show_error_dialog("The document has no styles of its own to save.");
                    continue;
                }
                let Some(path) = crate::file_dialog::choose_target(None) else { continue };
                let bytes = state.borrow().document().style_file(&all).to_wpd_bytes();
                if let Err(e) = crate::file_lock::write_unopened(&path, &bytes) {
                    crate::dialogs::show_error_dialog(&format!("{}: {e}", path.display()));
                }
            }
        }
    }
}
