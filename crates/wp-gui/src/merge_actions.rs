//! The commands of Tools > Merge and of the bars of form and data files (docs/re/40-tools-menu.md).

use crate::dialogs;
use crate::merge_forms::{self as forms, BOOK, FieldAnswer, MergeSettings, MergeStep, OtherFile, PerformAnswer, CURRENT, NEW, NO_DATA, PRINTER};
use crate::state::AppState;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wp_core::merge_codes::{cmd, merge_command_by_name, MergeDisplay, MergeFileKind};
use wp_core::merge_engine::{FolderMergeHost, MergeHost, MergeMacro};
use wp_core::{Document, MergeDataSource, MergeOptions};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeAction {
    /// The Merge dialog.
    Start,
    EndField,
    EndRecord,
    InsertField,
    Date,
    Codes,
    Keyboard,
    Perform,
    QuickEntry,
    /// Go to Form or Go to Data.
    OtherFile,
    Sort,
    Display(MergeDisplay),
    RemoveBar,
}

type State = Rc<RefCell<AppState>>;

/// What a merge asks the person: text for `KEYBOARD` and `GETSTRING`, and once each whether macros
/// of the form may be played and whether to print. Files come from the folder of the form.
struct DialogHost<'a> {
    files: FolderMergeHost,
    state: &'a State,
    macros: Option<bool>,
    print: Option<bool>,
    /// The text of a PROMPT, shown with the next question.
    prompt: String,
    problem: Option<String>,
}

fn agree(title: &str, text: &str, yes: &str) -> bool {
    dialogs::button_dialog(title, text, [yes, "&No"]) == Some(0)
}

fn may_print(asked: &mut Option<bool>) -> bool {
    *asked.get_or_insert_with(|| agree("Merge", "This form sends what it makes to the printer. Print?", "&Print"))
}

impl MergeHost for DialogHost<'_> {
    fn read_document(&mut self, name: &str) -> Option<Document> {
        self.files.read_document(name)
    }

    fn keyboard(&mut self, prompt: &str) -> Option<String> {
        self.get_string(prompt, "")
    }

    fn get_string(&mut self, prompt: &str, _title: &str) -> Option<String> {
        let prompt = match (prompt.trim(), self.prompt.trim()) {
            ("", "") => "Enter text for the merge:",
            ("", earlier) => earlier,
            (own, _) => own,
        };
        fltk::dialog::input_default(&prompt.replace('@', "@@"), "")
    }

    fn message(&mut self, command: u8, text: &str) -> bool {
        // BEEP; PROMPT and STATUSPROMPT.
        match command {
            0x00 => fltk::dialog::beep(fltk::dialog::BeepType::Default),
            0x7A | 0x7C => self.prompt = text.to_string(),
            _ => return false,
        }
        true
    }

    fn play_macro(&mut self, what: &MergeMacro, doc: &mut Document) -> Result<(), String> {
        let allowed = *self.macros.get_or_insert_with(|| {
            // The Enter that started the merge must not answer this: No comes first.
            let text = "This form plays macros. A macro can change documents and write files. Play them?";
            dialogs::button_dialog("Macros in the Form", text, ["&No", "&Play"]) == Some(1)
        });
        if !allowed {
            return Err("is not run: macros were not allowed".into());
        }
        // What the macro prints needs the same answer as PRINT in the form.
        let (state, asked) = (self.state, &mut self.print);
        let mut printer = |doc: &Document, options: &wp_core::PrintJobOptions| {
            if !may_print(asked) {
                return Ok(false);
            }
            let mut job = crate::file_actions::print_options("Merge".into(), doc.duplex());
            (job.copies, job.printer_name) = (options.copies, options.printer_name.clone());
            job.export_options.page_subset = options.export_options.page_subset.clone();
            state.borrow().print_document(doc, &job).map(|_| true)
        };
        wp_core::merge_engine::play_merge_macro(&self.files.0, what, doc, Some(&mut printer))
    }

    fn print(&mut self, doc: &Document) -> bool {
        let allowed = may_print(&mut self.print);
        allowed
            && match self.state.borrow().print_document(doc, &wp_core::PrintJobOptions::default()) {
                Ok(_) => true,
                Err(e) => {
                    self.problem = Some(e);
                    false
                }
            }
    }
}

/// The file `name` of a merge: as it is, or beside the document.
fn find(name: &str, folder: Option<&Path>) -> PathBuf {
    let path = PathBuf::from(name);
    match folder {
        Some(folder) if !path.is_absolute() => folder.join(path),
        _ => path,
    }
}

fn import(path: &Path) -> Result<Document, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    wp_core::import_document(&bytes, None, Some(path), None).map(|d| d.0).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_data(state: &State, name: &str) -> Result<MergeDataSource, String> {
    let st = state.borrow();
    match name {
        // One record without fields: the form is written once.
        NO_DATA | "" => Ok(MergeDataSource { records: vec![Default::default()], ..Default::default() }),
        BOOK => {
            let book = wp_core::address_book::AddressBook::load(&crate::address_forms::book_path(&st))?;
            Ok(wp_core::address_book::merge_data(&book.search("", None)))
        }
        CURRENT => st.document().merge_data().ok_or_else(|| "The document in the window holds no records.".to_string()),
        _ => {
            let path = find(name, st.folder_of_document().as_deref());
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(MergeDataSource::from_file_bytes(&bytes, Some(&path), &st.preferences().convert))
        }
    }
}

fn perform(state: &State) -> bool {
    let mut now = state.borrow().merge_settings();
    {
        // The files that belong to the document in the window.
        let st = state.borrow();
        match st.document().merge_file_kind() {
            Some(MergeFileKind::Form) => {
                now.form = CURRENT.into();
                now.data = st.document().associated_merge_file().unwrap_or(now.data);
                if now.data == CURRENT {
                    now.data = NO_DATA.into();
                }
            }
            Some(_) => {
                now.data = CURRENT.into();
                if now.form == CURRENT {
                    now.form = st.document().associated_merge_file().unwrap_or_default();
                }
            }
            None => {}
        }
    }
    loop {
        let folder = state.borrow().folder_of_document();
        let answer = forms::perform(&mut now, folder.as_deref());
        let data = || match read_data(state, &now.data) {
            Ok(data) if !data.field_names.is_empty() || data.records.iter().any(|r| !r.fields.is_empty()) => Some(data),
            Ok(_) => {
                dialogs::show_error_dialog("Choose a data file with records first.");
                None
            }
            Err(e) => {
                dialogs::show_error_dialog(&e);
                None
            }
        };
        match answer {
            PerformAnswer::Close => {
                state.borrow_mut().keep_merge_settings(now);
                return true;
            }
            PerformAnswer::Reset => now = MergeSettings { form: now.form, data: now.data, ..MergeSettings::default() },
            PerformAnswer::Options => forms::options(&mut now),
            PerformAnswer::Select => {
                if let Some(data) = data() {
                    forms::select_records(&mut now.selection, &data);
                }
            }
            PerformAnswer::Envelopes => {
                if let Some(data) = data() {
                    now.envelope = forms::envelope(now.envelope.as_ref(), &data.field_names);
                }
            }
            PerformAnswer::Merge => {
                state.borrow_mut().keep_merge_settings(now.clone());
                match merge(state, &now) {
                    Ok(()) => return true,
                    Err(e) => dialogs::show_error_dialog(&e),
                }
            }
        }
    }
}

/// Do the merge that `now` describes.
fn merge(state: &State, now: &MergeSettings) -> Result<(), String> {
    let folder = state.borrow().folder_of_document();
    let (form, form_folder) = if now.form == CURRENT {
        (state.borrow().document().clone(), folder.clone())
    } else if now.form.is_empty() {
        return Err("Choose a form file first.".into());
    } else {
        let path = find(&now.form, folder.as_deref());
        (import(&path)?, path.parent().map(Path::to_path_buf))
    };
    let data = read_data(state, &now.data)?;
    let options = MergeOptions {
        separate_pages: now.separate_pages,
        remove_blank_lines_from_empty_fields: now.remove_blank_lines,
        copies_per_record: now.copies,
        selection: Some(now.selection.clone()),
        ..MergeOptions::default()
    };
    let selected = wp_core::merge::selected_records(&data, &options).map_err(|e| e.to_string())?;
    if selected.is_empty() {
        return Err("No record meets the conditions.".into());
    }
    let mut host = DialogHost {
        // Without a folder nothing beside the form can be read.
        files: FolderMergeHost(form_folder.or(folder.clone()).unwrap_or_default()),
        state, macros: None, print: None, prompt: String::new(), problem: None,
    };
    let (mut merged, report) =
        wp_core::execute_mail_merge_with_host(&form, &data, &options, &mut host).map_err(|e| e.to_string())?;
    let problem = host.problem.take();
    if let Some(spec) = &now.envelope {
        wp_core::merge_engine::append_envelopes(&mut merged, &data, &selected, spec);
    }
    let quoted = |t: &str| format!("\"{}\"", t.replace('"', "\"\""));
    let form_word = if now.form == CURRENT { "CurrentDoc!".to_string() } else { format!("FormFile!; {}", quoted(&now.form)) };
    match &now.output[..] {
        NEW => {
            state.borrow_mut().open_merged_document(merged, &report);
        }
        CURRENT => drop(state.borrow_mut().insert_document(&merged, "Merge")),
        PRINTER => {
            state.borrow().print_document(&merged, &wp_core::PrintJobOptions::default())?;
            state.borrow_mut().set_status_message(format!("Printed {} record(s)", report.records_merged));
        }
        file => {
            let path = find(file, folder.as_deref());
            if path.exists() && !agree("Merge", &format!("{} exists already. Write over it?", path.display()), "&Replace") {
                return Err("Nothing was written.".into());
            }
            crate::file_lock::write_unopened(&path, &merged.to_wpd_bytes_laid_out())?;
            state.borrow_mut().set_status_message(format!("Merged {} record(s) into {}", report.records_merged, path.display()));
        }
    }
    if now.form != CURRENT && now.data != CURRENT && now.output == NEW {
        state.borrow_mut().record_command(format!("MergeRun ({form_word}; DataFile!; {}; ToNewDoc!)", quoted(&now.data)));
    }
    let notes: Vec<String> = report.warnings.into_iter().chain(problem).collect();
    if !notes.is_empty() {
        dialogs::show_error_dialog(&notes.join("\n"));
    }
    Ok(())
}

/// Create Data File: names, then the records.
fn create_data(state: &State, table: bool) -> bool {
    if state.borrow().document().merge_data().is_some() {
        return quick_entry(state);
    }
    let empty = state.borrow().document().plain_text().trim().is_empty();
    let here = empty || match forms::use_this_window() {
        Some(here) => here,
        None => return false,
    };
    let Some(names) = forms::field_names("Create Data File", &[]) else { return false };
    if here && !empty {
        // The text of the window stays; it gets the names in front.
        state.borrow_mut().apply_m1_edit("Create Data File", |doc, sel| {
            *sel = None;
            doc.move_cursor_doc_start();
            let names: Vec<&str> = names.iter().map(|n| &n.1[..]).collect();
            doc.insert_merge_field_names(&names);
        });
        return true;
    }
    if !here {
        state.borrow_mut().new_document_tab();
    }
    let mut data = MergeDataSource { field_names: names.into_iter().map(|n| n.1).collect(), ..Default::default() };
    forms::quick_entry(&mut data);
    state.borrow_mut().apply_m1_edit("Create Data File", |doc, sel| {
        *sel = None;
        doc.set_merge_data(&data, table);
    });
    true
}

fn quick_entry(state: &State) -> bool {
    let Some(mut data) = state.borrow().document().merge_data() else {
        dialogs::show_error_dialog("This document has no field names and records yet. Choose Data in Tools, Merge.");
        return false;
    };
    let table = state.borrow().document().merge_file_kind() == Some(MergeFileKind::TableData);
    if data.field_names.is_empty() {
        let most = data.records.iter().map(|r| r.fields.len()).max().unwrap_or(1).max(1);
        data.field_names = (1..=most).map(|n| n.to_string()).collect();
    }
    if !forms::quick_entry(&mut data) {
        return false;
    }
    if !agree("Quick Data Entry", "Put the changes into the data file?", "&Yes") {
        return false;
    }
    state.borrow_mut().apply_m1_edit("Quick Data Entry", |doc, sel| {
        *sel = None;
        doc.set_merge_data(&data, table);
    });
    true
}

/// Create Form File: this window or a new one, and the data file that goes with it.
fn create_form(state: &State) -> bool {
    let empty = state.borrow().document().plain_text().trim().is_empty();
    let data_here = state.borrow().document().merge_data().is_some();
    let here = !data_here && (empty || match forms::use_this_window() {
        Some(here) => here,
        None => return false,
    });
    let (folder, now) = {
        let st = state.borrow();
        let now = if data_here { st.file_path().map(|p| p.to_string_lossy().into_owned()) } else { st.document().associated_merge_file() };
        (st.folder_of_document(), now.unwrap_or_default())
    };
    let Some(data) = forms::associate(&now, folder.as_deref()) else { return false };
    if !here {
        state.borrow_mut().new_document_tab();
    }
    set_kind(state, MergeFileKind::Form, data.as_deref());
    true
}

fn set_kind(state: &State, kind: MergeFileKind, other: Option<&str>) {
    state.borrow_mut().apply_m1_edit("Merge file", |doc, _| doc.set_merge_file(Some(kind), other));
}

/// The names of the fields of the data file that belongs to the form.
fn insert_field(state: &State) -> bool {
    let (mut chosen, mut changed) = (0, false);
    loop {
        let (folder, name) = {
            let st = state.borrow();
            (st.folder_of_document(), st.document().associated_merge_file())
        };
        let path = name.map(|n| find(&n, folder.as_deref()));
        let names = match &path {
            Some(p) => read_data(state, &p.to_string_lossy()).map(|d| d.field_names).unwrap_or_default(),
            None => Vec::new(),
        };
        match forms::insert_field(path.as_deref(), &names, chosen) {
            FieldAnswer::Close => return changed,
            FieldAnswer::DataFile => {
                let Some(file) = crate::file_dialog::choose_file(folder.as_deref()) else { continue };
                set_kind(state, MergeFileKind::Form, Some(&file.to_string_lossy()));
                chosen = 0;
            }
            FieldAnswer::Insert(name) => {
                chosen = names.iter().position(|n| *n == name).map_or(0, |i| (i + 1).min(names.len() - 1));
                state.borrow_mut().insert_merge_command(cmd::FIELD, &name);
            }
        }
        changed = true;
    }
}

/// Go to Data and Go to Form.
fn other_file(state: &State) -> bool {
    let (folder, name, is_form, own) = {
        let st = state.borrow();
        let is_form = st.document().merge_file_kind() == Some(MergeFileKind::Form);
        (st.folder_of_document(), st.document().associated_merge_file(), is_form, st.file_path().map(Path::to_path_buf))
    };
    let path = match name {
        Some(name) => find(&name, folder.as_deref()),
        None => match forms::no_associated_file() {
            None => return false,
            Some(OtherFile::Select) => {
                let Some(path) = crate::file_dialog::choose_file(folder.as_deref()) else { return false };
                let kind = state.borrow().document().merge_file_kind().unwrap_or(MergeFileKind::Form);
                set_kind(state, kind, Some(&path.to_string_lossy()));
                path
            }
            Some(OtherFile::Create) => {
                state.borrow_mut().new_document_tab();
                if is_form {
                    return create_data(state, false);
                }
                set_kind(state, MergeFileKind::Form, own.as_ref().map(|p| p.to_string_lossy().into_owned()).as_deref());
                if own.is_none() {
                    dialogs::show_error_dialog("The data file has no name yet, so the form does not know it. Save it, then choose it under Insert Field.");
                }
                return true;
            }
        },
    };
    let opened = state.borrow_mut().show_file(&path);
    if let Err(e) = opened {
        dialogs::show_error_dialog(&e);
        return false;
    }
    true
}

fn insert_codes(state: &State) -> bool {
    let (mut last, mut changed) = ("ASSIGN".to_string(), false);
    while let Some(name) = forms::insert_code(&last) {
        if let (Some(params), Some(command)) = (forms::code_parameters(&name), merge_command_by_name(&name)) {
            state.borrow_mut().insert_merge_command(command, &params);
            changed = true;
        }
        last = name;
    }
    changed
}

/// Do `action`. Tells whether the window has something new to show.
pub fn run(action: MergeAction, state: &State) -> bool {
    use MergeAction as M;
    match action {
        M::Start => match forms::merge() {
            None => return false,
            Some(MergeStep::Data { table }) => return create_data(state, table),
            Some(MergeStep::Form) => return create_form(state),
            Some(MergeStep::Perform) => return perform(state),
        },
        M::EndField => state.borrow_mut().insert_merge_command(cmd::ENDFIELD, ""),
        M::EndRecord => state.borrow_mut().insert_merge_command(cmd::ENDRECORD, ""),
        M::InsertField => return insert_field(state),
        M::Date => state.borrow_mut().insert_merge_command(cmd::DATE, ""),
        M::Codes => return insert_codes(state),
        M::Keyboard => {
            let Some(prompt) = forms::code_parameters("KEYBOARD") else { return false };
            state.borrow_mut().insert_merge_command(cmd::KEYBOARD, &prompt);
        }
        M::Perform => return perform(state),
        M::QuickEntry => return quick_entry(state),
        M::OtherFile => return other_file(state),
        M::Sort => {
            let Some(options) = dialogs::show_sort_dialog() else { return false };
            let sorted = state.borrow_mut().sort_active_document(&options);
            if let Err(e) = sorted {
                dialogs::show_error_dialog(&e);
            }
        }
        M::Display(display) => state.borrow_mut().set_merge_display(display),
        M::RemoveBar => state.borrow_mut().remove_merge_bar(),
    }
    true
}
