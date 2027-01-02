//! Tools > Define Outline (`docs/re/40-tools-menu.md`): definitions of the document, of the personal library (a document
//! beside the settings) and WP's own.

use crate::dialogs;
use crate::reference_forms::{self as forms, OutlineAnswer};
use crate::state::AppState;
use crate::tools_actions::{open_other, quoted};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use wp_core::outline::{OutlinePreset, OutlineStylePacket};
use wp_core::{Document, StyleKind};

const PRESETS: [OutlinePreset; 7] = [
    OutlinePreset::Bullets, OutlinePreset::Headings, OutlinePreset::Legal2, OutlinePreset::Legal, OutlinePreset::Numbers,
    OutlinePreset::Outline, OutlinePreset::Paragraph,
];

#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// In the document, by its packet.
    Document(u16),
    Personal(u16),
    System,
}

impl Place {
    fn label(self) -> &'static str {
        match self {
            Self::Document(_) => "Current Document",
            Self::Personal(_) => "Personal Library",
            Self::System => "wordexact",
        }
    }
}

fn library_path(state: &AppState) -> PathBuf {
    state.prefs_path.clone().unwrap_or_else(AppState::default_prefs_path).with_file_name("outlines.wpd")
}

fn library(state: &Rc<RefCell<AppState>>) -> Document {
    let read = std::fs::read(library_path(&state.borrow())).ok();
    read.and_then(|b| Document::from_wpd_bytes(&b).ok()).unwrap_or_default()
}

fn save_library(state: &Rc<RefCell<AppState>>, doc: &Document) {
    let path = library_path(&state.borrow());
    let folder = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    if let Err(e) = folder.and_then(|()| wp_core::atomic_write(&path, &doc.to_wpd_bytes())) {
        dialogs::show_error_dialog(&format!("{}: {e}", path.display()));
    }
}

fn listed(state: &Rc<RefCell<AppState>>) -> Vec<(Place, OutlineStylePacket)> {
    let [document, personal, system] = state.borrow().preferences().file_menu.outlines_shown;
    let mut all: Vec<(Place, OutlineStylePacket)> = Vec::new();
    if document {
        all.extend(state.borrow().document().outline_definitions().into_iter().map(|(pid, d)| (Place::Document(pid), d)));
    }
    if personal {
        for (pid, d) in library(state).outline_definitions() {
            if !all.iter().any(|(_, known)| known.name.eq_ignore_ascii_case(&d.name)) {
                all.push((Place::Personal(pid), d));
            }
        }
    }
    for preset in PRESETS.into_iter().filter(|_| system) {
        if !all.iter().any(|(_, d)| d.name.eq_ignore_ascii_case(preset.display_name())) {
            all.push((Place::System, OutlineStylePacket::of_wp(preset)));
        }
    }
    all.sort_by_key(|(_, d)| d.name.to_lowercase());
    all
}

/// Paragraph styles a level can have: the headings, and those of the document.
fn level_styles(doc: &Document) -> Vec<(String, u16)> {
    let all = doc.styles();
    let heading = |l: u8| {
        let name = format!("Heading {l}");
        let pid = all.iter().find(|s| s.name == name).map_or(0, |s| s.pid);
        (name, pid)
    };
    let mut out: Vec<(String, u16)> = (1..=5).map(heading).collect();
    let mut own: Vec<_> = doc.own_styles().into_iter().filter(|s| s.kind == StyleKind::Paragraph).map(|s| (s.name, s.pid)).collect();
    own.retain(|(name, _)| !out.iter().any(|(known, _)| known == name));
    own.sort();
    out.extend(own);
    out
}

/// Ask for the settings of `now`; the styles that were chosen are made if need be.
fn edited(doc: &Document, now: &OutlineStylePacket, new: bool) -> Option<(OutlineStylePacket, Vec<Option<String>>)> {
    let styles = level_styles(doc);
    let (def, chosen) = forms::edit_outline(now, new, &styles)?;
    Some((def, chosen.iter().map(|c| c.map(|i| styles[i].0.clone())).collect()))
}

/// Put `def` in place of `old` with the styles named `styles`.
fn store(doc: &mut Document, mut def: OutlineStylePacket, styles: &[Option<String>], old: Option<u16>) -> u16 {
    for (level, name) in styles.iter().enumerate() {
        let Some(name) = name else { continue };
        let known = doc.styles().into_iter().find(|s| s.name == *name).map(|s| s.pid);
        let heading = || Some(doc.ensure_builtin_heading_style(name.strip_prefix("Heading ")?.parse().ok()?));
        def.styles[level] = known.or_else(heading).unwrap_or(0);
    }
    doc.store_outline_definition(&def, old)
}

/// The dialog. `true` if the document was changed.
pub fn run(state: &Rc<RefCell<AppState>>) -> bool {
    let mut chosen_name = "Paragraph".to_string();
    let mut changed = false;
    loop {
        let all = listed(state);
        let shown: Vec<OutlineStylePacket> = all.iter().map(|(_, d)| d.clone()).collect();
        let places: Vec<&'static str> = all.iter().map(|(p, _)| p.label()).collect();
        let chosen = shown.iter().position(|d| d.name.eq_ignore_ascii_case(&chosen_name)).unwrap_or(0);
        let in_library = state.borrow().preferences().file_menu.outlines_personal;
        let taken = |name: &str| shown.iter().any(|d| d.name.eq_ignore_ascii_case(name.trim()));
        let refuse = |name: &str| dialogs::show_error_dialog(&format!("There is a definition with the name \"{name}\" already."));
        // Keep a definition where new ones go, or where the old one was.
        let keep = |def: &OutlineStylePacket, styles: &[Option<String>], personal: bool, old: Option<u16>| {
            if personal {
                let mut doc = library(state);
                store(&mut doc, def.clone(), styles, old);
                save_library(state, &doc);
            } else {
                state.borrow_mut().apply_m1_edit("Outline definition", |doc, _| _ = store(doc, def.clone(), styles, old));
            }
        };
        match forms::define_outline(&shown, &places, chosen, true) {
            OutlineAnswer::Close => return changed,
            OutlineAnswer::Use { at, restart } => {
                let Some((place, def)) = all.into_iter().nth(at) else { return changed };
                let name = def.name.clone();
                let mut styles = Vec::new();
                if let Place::Personal(_) = place {
                    // Styles of the library come along by name.
                    let from = library(state);
                    styles = def.styles.iter().map(|pid| from.styles().into_iter().find(|s| s.pid == *pid)).collect();
                }
                let from = styles.iter().any(Option::is_some).then(|| library(state));
                state.borrow_mut().apply_m1_edit("Define Outline", |doc, _| {
                    let pid = match place {
                        Place::Document(pid) => pid,
                        _ => {
                            let mut def = def.clone();
                            if let (Place::Personal(_), Some(from)) = (place, &from) {
                                for (level, style) in styles.iter().enumerate() {
                                    let Some(style) = style else { continue };
                                    let known = doc.styles().into_iter().find(|s| s.name == style.name).map(|s| s.pid);
                                    def.styles[level] = known.or_else(|| doc.copy_style_from(from, style.pid)).unwrap_or(0);
                                }
                            }
                            doc.store_outline_definition(&def, None)
                        }
                    };
                    doc.begin_outline(pid, restart);
                });
                state.borrow_mut().record_command(format!("OutlineStyleSelect (Style: {})", quoted(&name)));
                return true;
            }
            OutlineAnswer::Create => {
                let start = OutlineStylePacket::custom("", "", &OutlineStylePacket::from_preset(OutlinePreset::Paragraph, "").templates, true);
                let doc = if in_library { library(state) } else { state.borrow().document().clone() };
                let Some((def, styles)) = edited(&doc, &start, true) else { continue };
                if taken(&def.name) {
                    refuse(&def.name);
                    continue;
                }
                keep(&def, &styles, in_library, None);
                chosen_name = def.name;
                changed |= !in_library;
            }
            OutlineAnswer::Edit(at) => {
                let Some((place, now)) = all.get(at) else { continue };
                chosen_name = now.name.clone();
                let doc = if let Place::Personal(_) = place { library(state) } else { state.borrow().document().clone() };
                let Some((mut def, styles)) = edited(&doc, now, false) else { continue };
                if !def.name.eq_ignore_ascii_case(&now.name) && taken(&def.name) {
                    refuse(&def.name);
                    continue;
                }
                if now.is_system() {
                    // A changed definition of WP's own keeps its kind.
                    let styled = if now.uses_level_styles() { now.flags } else { 0x23 };
                    (def.name, def.flags) = (now.name.clone(), if def.uses_level_styles() { styled } else { 0x27 });
                }
                let old = match place {
                    Place::Document(pid) | Place::Personal(pid) => Some(*pid),
                    Place::System => None,
                };
                let personal = matches!(place, Place::Personal(_)) || *place == Place::System && in_library;
                keep(&def, &styles, personal, old);
                chosen_name = def.name;
                changed |= !personal;
            }
            OutlineAnswer::Copy(at) => {
                let Some((place, now)) = all.get(at) else { continue };
                let Some(name) = forms::ask_name("Copy Outline Definition", "Name of the copy:", "") else { continue };
                if taken(&name) {
                    refuse(&name);
                    continue;
                }
                let mut def = OutlineStylePacket::custom(&name, &now.description, &now.templates, now.uses_level_styles());
                if matches!(place, Place::Personal(_)) == in_library {
                    def.styles = now.styles;
                }
                keep(&def, &[], in_library, None);
                chosen_name = name;
                changed |= !in_library;
            }
            OutlineAnswer::Delete(at) => match all.get(at) {
                Some((Place::Document(pid), now)) if !now.is_system() => {
                    state.borrow_mut().apply_m1_edit("Deleted a definition", |doc, _| doc.delete_outline_definition(*pid));
                    state.borrow_mut().record_command(format!("OutlineStyleDelete (Style: {}; Library: CurrentDoc!)", quoted(&now.name)));
                    changed = true;
                }
                Some((Place::Personal(pid), now)) if !now.is_system() => {
                    let mut doc = library(state);
                    doc.delete_outline_definition(*pid);
                    save_library(state, &doc);
                }
                _ => dialogs::show_error_dialog("The definitions that wordexact has by itself stay. Reset takes changes of them back."),
            },
            OutlineAnswer::Reset(at) => {
                let Some((place, now)) = all.get(at) else { continue };
                chosen_name = now.name.clone();
                let Some(preset) = PRESETS.into_iter().find(|p| now.is_system() && p.display_name().eq_ignore_ascii_case(&now.name)) else {
                    dialogs::show_error_dialog("Only the definitions that wordexact has by itself have a default state.");
                    continue;
                };
                if dialogs::button_dialog("Outline Define", "Reset outline definition to default state?", ["&No", "&Yes"]) != Some(1) {
                    continue;
                }
                match place {
                    Place::Document(pid) => keep(&OutlineStylePacket::of_wp(preset), &[], false, Some(*pid)),
                    Place::Personal(pid) => keep(&OutlineStylePacket::of_wp(preset), &[], true, Some(*pid)),
                    Place::System => continue,
                }
                changed |= matches!(place, Place::Document(_));
            }
            OutlineAnswer::Setup => {
                let now = state.borrow().preferences().file_menu.outlines_shown;
                let Some((shown, personal)) = forms::outline_setup(now, in_library) else { continue };
                crate::file_actions::set_prefs(state, |p| (p.outlines_shown, p.outlines_personal) = (shown, personal));
            }
            OutlineAnswer::Retrieve => {
                let Some(from) = open_other(state) else { continue };
                let mut names = Vec::new();
                if in_library {
                    let mut doc = library(state);
                    names = doc.retrieve_outline_definitions(&from);
                    save_library(state, &doc);
                } else {
                    state.borrow_mut().apply_m1_edit("Retrieved definitions", |doc, _| names = doc.retrieve_outline_definitions(&from));
                    changed = true;
                }
                match names.first() {
                    Some(name) => chosen_name = name.clone(),
                    None => dialogs::show_error_dialog("That document has no outline definitions of its own."),
                }
            }
            OutlineAnswer::SaveAs => {
                let folder = state.borrow().folder_of_document();
                let Some(path) = crate::file_dialog::choose_target(folder.map(|f| f.join("outlines.wpd")).as_deref()) else { continue };
                let mut out = Document::new();
                out.retrieve_outline_definitions(state.borrow().document());
                if let Err(e) = crate::file_lock::write_unopened(&path, &out.to_wpd_bytes()) {
                    dialogs::show_error_dialog(&e);
                }
            }
        }
    }
}
