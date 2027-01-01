//! WP's Play Macro and Record Macro dialogs, and its Command Inserter (docs/re/40-tools-menu.md).

use crate::format_forms::Form;
use crate::reference_forms::{push, rows};
use crate::wp_dialogs;
use fltk::enums::CallbackTrigger;
use fltk::prelude::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The file a macro name stands for: `.wcm` is added, and a name without a folder is looked for in
/// the macro folder.
fn macro_path(name: &str, folder: &Path) -> Option<PathBuf> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let mut path = PathBuf::from(name);
    if path.extension().is_none() {
        path.set_extension("wcm");
    }
    Some(if path.is_absolute() { path } else { folder.join(path) })
}

/// WP's Play Macro: a name, or a file from the file dialog. Also used for the macro to edit.
pub fn choose_macro(title: &str, action: &str, folder: &Path) -> Option<PathBuf> {
    let form = Form::new(title, 340, 110);
    form.note(8, 6, 200, 18, "Macro Name:");
    let mut name = form.text(8, 28, 256, "", "");
    let mut browse = push(270, 28, 60, "Find...");
    {
        let (mut field, folder) = (name.clone(), folder.to_path_buf());
        browse.set_callback(move |_| {
            if let Some(path) = wp_dialogs::open_file_dialog(Some(&folder)) {
                field.set_value(&path.to_string_lossy());
            }
        });
    }
    let _ = name.take_focus();
    form.run_as(62, Some(action), "Cancel").then(|| macro_path(&name.value(), folder)).flatten()
}

/// WP's Record Macro: the name, and whether to open the macro afterwards.
pub fn record_macro(folder: &Path) -> Option<(PathBuf, bool)> {
    let form = Form::new("Record Macro", 340, 130);
    form.note(8, 6, 200, 18, "Macro Name:");
    let mut name = form.text(8, 28, 256, "", "");
    let mut browse = push(270, 28, 60, "Find...");
    {
        let (mut field, folder) = (name.clone(), folder.to_path_buf());
        browse.set_callback(move |_| {
            if let Some(path) = wp_dialogs::open_file_dialog(Some(&folder)) {
                field.set_value(&path.to_string_lossy());
            }
        });
    }
    let edit = form.check(8, 56, "Edit After Recording Macro", false);
    let _ = name.take_focus();
    if !form.run_as(86, Some("Record"), "Cancel") {
        return None;
    }
    let path = macro_path(&name.value(), folder)?;
    if path.exists() {
        let text = format!("{} exists already. Record over it?", path.display());
        if crate::dialogs::button_dialog("Record Macro", &text, ["&Replace", "&Cancel"]) != Some(0) {
            return None;
        }
    }
    Some((path, edit.value()))
}

/// WP's Macro Command Inserter: the commands wordexact carries out, with their parameters.
pub fn command_inserter() -> Option<String> {
    let form = Form::new("Macro Command Inserter", 520, 330);
    form.note(8, 4, 200, 18, "Commands");
    form.note(262, 4, 200, 18, "Parameters");
    let all: Vec<(&str, &str)> = wp_core::macro_commands::COMMANDS.to_vec();
    let names: Vec<String> = all.iter().map(|c| c.0.to_string()).collect();
    let list = rows(8, 24, 246, 160, &names, 0);
    let parameters = rows(262, 24, 250, 160, &[], 0);
    form.note(8, 190, 140, 18, "Search/Selection");
    let mut search = form.text(8, 210, 246, "", "");
    form.note(8, 238, 140, 18, "Command Edit");
    let edit = form.text(8, 258, 504, "", "");
    let show = {
        let (mut parameters, mut edit) = (parameters.clone(), edit.clone());
        let all = all.clone();
        move |at: usize| {
            let Some((name, given)) = all.get(at) else { return };
            parameters.clear();
            let given: Vec<&str> = given.split("; ").filter(|p| !p.is_empty()).collect();
            given.iter().for_each(|p| parameters.add(&format!("@.{p}")));
            let inside: Vec<String> = given.iter().map(|p| format!("{}: ", p.split(" (").next().unwrap_or(p))).collect();
            edit.set_value(&format!("{name} ({})", inside.join("; ").trim_end()));
        }
    };
    let show = Rc::new(RefCell::new(show));
    (*show.borrow_mut())(0);
    list.clone().set_callback({
        let show = Rc::clone(&show);
        move |l| (*show.borrow_mut())((l.value() - 1).max(0) as usize)
    });
    search.set_trigger(CallbackTrigger::Changed);
    search.set_callback({
        let (mut list, show) = (list.clone(), Rc::clone(&show));
        move |s| {
            let typed = s.value().to_lowercase();
            if let Some(at) = names.iter().position(|n| n.to_lowercase().starts_with(&typed)) {
                list.select(at as i32 + 1);
                list.middle_line(at as i32 + 1);
                (*show.borrow_mut())(at);
            }
        }
    });
    let _ = search.take_focus();
    form.run_as(288, Some("Insert"), "Close").then(|| format!("{}\n", edit.value().trim())).filter(|t| t.len() > 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_macro_name_stands_for_a_file_of_the_macro_folder() {
        let folder = Path::new("/macros");
        assert_eq!(macro_path("letter", folder), Some("/macros/letter.wcm".into()));
        assert_eq!(macro_path(" a.txt ", folder), Some("/macros/a.txt".into()));
        assert_eq!(macro_path("  ", folder), None);
    }
}
