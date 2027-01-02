//! WP's dialogs for Tools > Merge: Merge, Create Merge File, Create Data File, Quick Data Entry,
//! Insert Merge Codes, Insert Field Name or Number, Create Form File, Perform Merge with its
//! options, Select Records and envelopes. Laid out like captures of live WP 8.1
//! (docs/re/40-tools-menu.md); the explaining texts are ours.

use crate::format_forms::{whole, Form};
use crate::reference_forms::{ask_name, push, rows};
use crate::dialogs;
use fltk::button::CheckButton;
use fltk::enums::CallbackTrigger;
use fltk::frame::Frame;
use fltk::group::{Scroll, ScrollType};
use fltk::input::{Input, MultilineInput};
use fltk::menu::MenuButton;
use fltk::misc::Spinner;
use fltk::prelude::*;
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use wp_core::merge_codes::{merge_command_by_name, merge_command_names};
use wp_core::merge_data::command_parameters;
use wp_core::merge_select::RecordSelection;
use wp_core::{EnvelopeSize, EnvelopeSpec, MergeDataSource, MergeRecord};

const PX: i32 = 12;

fn small_note(x: i32, y: i32, w: i32, h: i32, text: &str) -> Frame {
    let mut f = Frame::new(x, y, w, h, None).with_label(text);
    f.set_label_size(PX);
    f.set_align(fltk::enums::Align::Left | fltk::enums::Align::Inside | fltk::enums::Align::Wrap);
    f
}

/// Whether the control at hand was used to end the dialog.
fn index_of(cells: &[Rc<Cell<bool>>]) -> Option<usize> {
    cells.iter().position(|c| c.get())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeStep {
    Data { table: bool },
    Form,
    Perform,
}

/// WP's Merge dialog: three steps, each with its button.
pub fn merge() -> Option<MergeStep> {
    let form = Form::new("Merge", 300, 300);
    form.frame(8, 20, 284, 68, "Data File");
    let data = form.end_button(18, 30, 64, "Data...");
    small_note(92, 26, 196, 30, "Make a list of names, addresses and so on.");
    let table = form.check(92, 60, "Place Records in a Table", false);
    form.frame(8, 110, 284, 54, "Form File");
    let letter = form.end_button(18, 124, 64, "Form...");
    small_note(92, 118, 196, 36, "Make the letter, label or form that the records go into.");
    form.frame(8, 186, 284, 54, "Perform Merge");
    let perform = form.end_button(18, 200, 64, "Merge...");
    small_note(92, 194, 196, 36, "Join both. Records and options can be chosen.");
    let on = table.clone();
    form.run_until(250, "Cancel");
    match index_of(&[data, letter, perform])? {
        0 => Some(MergeStep::Data { table: on.value() }),
        1 => Some(MergeStep::Form),
        _ => Some(MergeStep::Perform),
    }
}

/// WP's Create Merge File: `true` for the document in the window.
pub fn use_this_window() -> Option<bool> {
    let form = Form::new("Create Merge File", 230, 110);
    let which = form.radios(&[(10, 8, "Use File in Active Window"), (10, 34, "New Document Window")], 0);
    form.run(66).then(|| which.chosen() == 0)
}

/// WP's Create Data File: the names of the fields, each with its place in `now` if it has one.
pub fn field_names(title: &str, now: &[String]) -> Option<Vec<(Option<usize>, String)>> {
    let form = Form::new(title, 340, 280);
    form.note(8, 4, 200, 18, "Name a Field:");
    let mut name = form.text(8, 24, 220, "", "");
    form.note(8, 54, 200, 18, "Field Name List:");
    let list = rows(8, 74, 220, 150, now, 0);
    let fields: Rc<RefCell<Vec<(Option<usize>, String)>>> =
        Rc::new(RefCell::new(now.iter().cloned().enumerate().map(|(i, n)| (Some(i), n)).collect()));
    type Change = fn(&mut Vec<(Option<usize>, String)>, usize, String) -> usize;
    let changes: [(i32, &str, Change); 5] = [
        (24, "Add", |all, at, new| {
            if new.is_empty() || all.iter().any(|f| f.1.eq_ignore_ascii_case(&new)) {
                return at;
            }
            let to = (at + 1).min(all.len());
            all.insert(to, (None, new));
            to
        }),
        (54, "Replace", |all, at, new| {
            let other = all.iter().enumerate().any(|(i, f)| i != at && f.1.eq_ignore_ascii_case(&new));
            if let Some(field) = all.get_mut(at).filter(|_| !new.is_empty() && !other) {
                field.1 = new;
            }
            at
        }),
        (84, "Delete", |all, at, _| {
            if at < all.len() {
                all.remove(at);
            }
            at.min(all.len().saturating_sub(1))
        }),
        (124, "Move Up", |all, at, _| {
            if at > 0 && at < all.len() {
                all.swap(at, at - 1);
                return at - 1;
            }
            at
        }),
        (154, "Move Down", |all, at, _| {
            if at + 1 < all.len() {
                all.swap(at, at + 1);
                return at + 1;
            }
            at
        }),
    ];
    for (y, label, change) in changes {
        let mut b = push(240, y, 90, label);
        let (mut name, mut list, fields) = (name.clone(), list.clone(), Rc::clone(&fields));
        b.set_callback(move |_| {
            let mut all = fields.borrow_mut();
            let at = (list.value() - 1).max(0) as usize;
            // `;` separates the names in the file.
            let at = change(&mut all, at, name.value().replace(';', " ").trim().to_string());
            list.clear();
            all.iter().for_each(|f| list.add(&format!("@.{}", f.1)));
            list.select(at as i32 + 1);
            name.set_value("");
            let _ = name.take_focus();
        });
    }
    let _ = name.take_focus();
    form.run(234).then(|| fields.borrow().clone()).filter(|f| !f.is_empty())
}

/// Move the fields of every record to where `names` puts them.
pub fn rearrange(data: &mut MergeDataSource, names: &[(Option<usize>, String)]) {
    for record in &mut data.records {
        record.fields = names.iter().map(|(from, _)| from.and_then(|i| record.fields.get(i).cloned()).unwrap_or_default()).collect();
    }
    data.field_names = names.iter().map(|n| n.1.clone()).collect();
}

/// WP's Quick Data Entry: see and change one record after another. `true` if `data` was changed.
pub fn quick_entry(data: &mut MergeDataSource) -> bool {
    let mut at = 0usize;
    let mut changed = false;
    loop {
        let names = data.field_names.clone();
        let form = Form::new("Quick Data Entry", 480, 340);
        let now = Rc::new(RefCell::new((std::mem::take(data), at, changed)));
        {
            let mut state = now.borrow_mut();
            if state.0.records.is_empty() {
                state.0.records.push(MergeRecord::default());
            }
            state.1 = at.min(state.0.records.len() - 1);
        }
        let mut shown = small_note(8, 4, 340, 18, "");
        let mut pane = Scroll::new(8, 24, 344, 250, "");
        pane.set_type(ScrollType::Vertical);
        pane.set_frame(fltk::enums::FrameType::DownBox);
        let inputs: Vec<MultilineInput> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let y = 30 + 28 * i as i32;
                let mut label = small_note(14, y, 104, 24, name);
                label.set_align(label.align() | fltk::enums::Align::Clip);
                let mut field = MultilineInput::new(122, y, 208, 24, "");
                field.set_text_size(PX);
                field.set_tab_nav(true);
                field
            })
            .collect();
        pane.end();
        // Take what was typed into the record; a field that stayed the same keeps its codes.
        let keep = {
            let (now, inputs) = (Rc::clone(&now), inputs.clone());
            move || {
                let mut state = now.borrow_mut();
                let at = state.1;
                let record = &mut state.0.records[at];
                record.fields.resize(record.fields.len().max(inputs.len()), Vec::new());
                let mut touched = false;
                for (i, input) in inputs.iter().enumerate() {
                    if input.value() != record.field_text(i).trim_end_matches('\n') {
                        record.fields[i] = MergeRecord::from_strings(vec![input.value()]).fields.remove(0);
                        touched = true;
                    }
                }
                state.2 |= touched;
            }
        };
        let show = {
            let (now, mut inputs) = (Rc::clone(&now), inputs.clone());
            move || {
                let state = now.borrow();
                let record = &state.0.records[state.1];
                for (i, input) in inputs.iter_mut().enumerate() {
                    input.set_value(record.field_text(i).trim_end_matches('\n'));
                }
                shown.set_label(&format!("Record {} of {}", state.1 + 1, state.0.records.len()));
                if let Some(first) = inputs.first_mut() {
                    let _ = first.take_focus();
                }
            }
        };
        let show = Rc::new(RefCell::new(show));
        (*show.borrow_mut())();
        type Step = fn(&mut MergeDataSource, usize, &mut bool) -> usize;
        let steps: [(i32, i32, i32, &str, Step); 6] = [
            (362, 24, 110, "New Record", |d, at, changed| {
                d.records.insert(at + 1, MergeRecord::default());
                *changed = true;
                at + 1
            }),
            (362, 54, 110, "Delete Record", |d, at, changed| {
                d.records.remove(at);
                if d.records.is_empty() {
                    d.records.push(MergeRecord::default());
                }
                *changed = true;
                at.min(d.records.len() - 1)
            }),
            (8, 282, 60, "First", |_, _, _| 0),
            (72, 282, 76, "Previous", |_, at, _| at.saturating_sub(1)),
            (152, 282, 60, "Next", |d, at, _| (at + 1).min(d.records.len() - 1)),
            (216, 282, 60, "Last", |d, _, _| d.records.len() - 1),
        ];
        for (x, y, w, label, step) in steps {
            let (keep, show, now) = (keep.clone(), Rc::clone(&show), Rc::clone(&now));
            push(x, y, w, label).set_callback(move |_| {
                keep();
                {
                    let (data, at, changed) = &mut *now.borrow_mut();
                    *at = step(data, *at, changed);
                }
                (*show.borrow_mut())();
            });
        }
        {
            let (keep, show, now) = (keep.clone(), Rc::clone(&show), Rc::clone(&now));
            push(362, 94, 110, "Find...").set_callback(move |_| {
                keep();
                let Some(text) = ask_name("Find Text", "Find:", "").map(|t| t.to_lowercase()).filter(|t| !t.is_empty()) else { return };
                let found = {
                    let state = now.borrow();
                    let n = state.0.records.len();
                    (1..=n).map(|d| (state.1 + d) % n).find(|&i| {
                        let record = &state.0.records[i];
                        (0..record.fields.len()).any(|f| record.field_text(f).to_lowercase().contains(&text))
                    })
                };
                match found {
                    Some(i) => now.borrow_mut().1 = i,
                    None => dialogs::show_error_dialog("No record has this text."),
                }
                (*show.borrow_mut())();
            });
        }
        let change_names = form.end_button(362, 124, 110, "Field Names...");
        // Closing by any way keeps what was typed; the next dialog asks whether to save.
        form.run_until(316, "Close");
        keep();
        drop(show);
        (*data, at, changed) = std::mem::take(&mut *now.borrow_mut());
        if !change_names.get() {
            break;
        }
        if let Some(new) = field_names("Edit Field Names", &data.field_names) {
            rearrange(data, &new);
            changed = true;
        }
    }
    data.records.retain(|r| r.fields.iter().any(|f| !f.is_empty()));
    changed
}

/// WP's Insert Merge Codes: a command of the list, or a typed one. `last` is chosen at the start.
pub fn insert_code(last: &str) -> Option<String> {
    let form = Form::new("Insert Merge Codes", 260, 260);
    form.note(8, 4, 200, 18, "Merge Codes:");
    let names = merge_command_names();
    let shown: Vec<String> = names
        .iter()
        .map(|n| match command_parameters(n) {
            "" => n.to_string(),
            p => format!("{n}({p})"),
        })
        .collect();
    let chosen = names.iter().position(|n| *n == last).unwrap_or(0);
    let mut list = rows(8, 24, 244, 130, &shown, chosen);
    list.middle_line(chosen as i32 + 1);
    form.note(8, 160, 200, 18, "Search/Selection:");
    let mut search = form.text(8, 180, 244, "", "");
    search.set_trigger(CallbackTrigger::Changed);
    search.set_callback({
        let (mut list, names) = (list.clone(), names.clone());
        move |s| {
            let typed = s.value().trim().to_uppercase();
            if let Some(at) = names.iter().position(|n| n.starts_with(&typed)) {
                list.select(at as i32 + 1);
                list.middle_line(at as i32 + 1);
            }
        }
    });
    let _ = search.take_focus();
    let ok = form.run_as(212, Some("Insert"), "Close");
    ok.then(|| names.get((list.value() - 1).max(0) as usize).map(|n| n.to_string())).flatten()
}

/// WP's Insert Merge Code: the parameters of one command. Commands without any need no dialog.
pub fn code_parameters(name: &str) -> Option<String> {
    let given = command_parameters(name);
    if given.is_empty() || merge_command_by_name(name).is_none() {
        return Some(String::new());
    }
    let form = Form::new("Insert Merge Code", 280, 120);
    form.note(8, 4, 260, 18, &format!("FORMAT: {name}({given})"));
    form.note(8, 24, 260, 18, if name == "KEYBOARD" { "Enter Prompt:" } else { "Enter Parameters:" });
    let mut text = form.text(8, 44, 264, "", "");
    let _ = text.take_focus();
    form.run(76).then(|| text.value())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldAnswer {
    Insert(String),
    DataFile,
    Close,
}

/// WP's Insert Field Name or Number.
pub fn insert_field(file: Option<&Path>, names: &[String], chosen: usize) -> FieldAnswer {
    let form = Form::new("Insert Field Name or Number", 330, 240);
    let shown = file.map_or("(none)".to_string(), |p| p.to_string_lossy().into_owned());
    small_note(8, 4, 220, 22, &format!("Filename: {shown}"));
    form.note(8, 28, 200, 18, "Field Names:");
    let other = form.end_button(240, 8, 82, "Data File...");
    let list = rows(8, 48, 220, 120, names, chosen);
    let mut typed = form.text(8, 174, 220, "", names.get(chosen).map_or("", |n| n));
    list.clone().set_callback({
        let (mut typed, names) = (typed.clone(), names.to_vec());
        move |l| typed.set_value(names.get((l.value() - 1).max(0) as usize).map_or("", |n| n))
    });
    let _ = typed.take_focus();
    let ok = form.run_as(204, Some("Insert"), "Close");
    if other.get() {
        return FieldAnswer::DataFile;
    }
    match typed.value().trim() {
        name if ok && !name.is_empty() => FieldAnswer::Insert(name.to_string()),
        _ => FieldAnswer::Close,
    }
}

fn browse(mut field: Input, folder: Option<std::path::PathBuf>, x: i32, y: i32) {
    push(x, y, 60, "Find...").set_callback(move |_| {
        if let Some(path) = crate::file_dialog::choose_file(folder.as_deref()) {
            field.set_value(&path.to_string_lossy());
        }
    });
}

/// WP's Create Form File: the data file that goes with it, or none.
pub fn associate(now: &str, folder: Option<&Path>) -> Option<Option<String>> {
    let form = Form::new("Create Form File", 330, 180);
    let which = form.radios(&[(8, 6, "Associate a Data File"), (8, 62, "None")], 0);
    let mut name = form.text(26, 34, 220, "", now);
    browse(name.clone(), folder.map(Path::to_path_buf), 254, 34);
    small_note(8, 88, 310, 32, "The data file is the one whose fields are offered here and which Perform Merge takes.");
    let _ = name.take_focus();
    form.run(124).then(|| Some(name.value().trim().to_string()).filter(|n| which.chosen() == 0 && !n.is_empty()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtherFile {
    Select,
    Create,
}

/// WP's Associate: the file that Go to Data or Go to Form should open is not known.
pub fn no_associated_file() -> Option<OtherFile> {
    let form = Form::new("Associate", 260, 90);
    form.note(70, 6, 160, 20, "No Associated File");
    let select = form.end_button(34, 32, 84, "Select...");
    let create = form.end_button(142, 32, 84, "Create");
    form.run_until(64, "Cancel");
    [OtherFile::Select, OtherFile::Create].into_iter().zip([select, create]).find(|(_, c)| c.get()).map(|p| p.0)
}

/// What a merge is done with. Kept while the program runs, like WP's dialog.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeSettings {
    pub form: String,
    pub data: String,
    pub output: String,
    pub separate_pages: bool,
    pub copies: usize,
    pub remove_blank_lines: bool,
    pub selection: RecordSelection,
    pub envelope: Option<EnvelopeSpec>,
}

pub const CURRENT: &str = "<Current Document>";
pub const NO_DATA: &str = "<None>";
/// The address book of the person.
pub const BOOK: &str = "<Address Book>";
pub const NEW: &str = "<New Document>";
pub const PRINTER: &str = "<Printer>";

impl Default for MergeSettings {
    fn default() -> Self {
        Self {
            form: CURRENT.into(),
            data: NO_DATA.into(),
            output: NEW.into(),
            separate_pages: true,
            copies: 1,
            remove_blank_lines: true,
            selection: RecordSelection::default(),
            envelope: None,
        }
    }
}

/// How the records are chosen, in words for the dialog.
fn selection_words(s: &MergeSettings) -> String {
    let mut words = match (&s.selection.marked, s.selection.range) {
        (Some(m), _) => format!("{} Marked Records", m.len()),
        (None, Some((a, b))) => format!("Records {a} to {b}"),
        _ => "All Records".to_string(),
    };
    if s.selection.conditions.iter().flatten().any(|c| !c.trim().is_empty()) {
        words += ", with Conditions";
    }
    if s.copies > 1 {
        words += &format!(", {} Copies", s.copies);
    }
    if s.envelope.is_some() {
        words += ", Envelopes";
    }
    words
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerformAnswer {
    Merge,
    Options,
    Select,
    Envelopes,
    Reset,
    Close,
}

/// WP's Perform Merge. What is typed goes into `now`, whatever button ends the dialog.
pub fn perform(now: &mut MergeSettings, folder: Option<&Path>) -> PerformAnswer {
    let form = Form::new("Perform Merge", 470, 200);
    form.frame(8, 20, 330, 106, "Files to Merge");
    let mut fields = Vec::new();
    for (i, (label, value, own)) in [
        ("Form File:", &now.form, &[CURRENT][..]),
        ("Data File:", &now.data, &[CURRENT, BOOK, NO_DATA]),
        ("Output File:", &now.output, &[NEW, CURRENT, PRINTER]),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 30 + 32 * i as i32;
        let field = form.text(96, y, 196, label, value);
        let mut menu = MenuButton::new(298, y, 30, 22, "");
        menu.set_text_size(PX);
        for name in own {
            menu.add_choice(name.trim_matches(['<', '>']));
        }
        menu.add_choice("Select File...");
        let (mut target, own, folder) = (field.clone(), own.to_vec(), folder.map(Path::to_path_buf));
        menu.set_callback(move |m| match own.get(m.value().max(0) as usize) {
            Some(name) => target.set_value(name),
            None => {
                if let Some(path) = crate::file_dialog::choose_file(folder.as_deref()) {
                    target.set_value(&path.to_string_lossy());
                }
            }
        });
        fields.push(field);
    }
    let buttons: Vec<Rc<Cell<bool>>> = [(20, "Options..."), (48, "Select Records..."), (76, "Envelopes..."), (104, "Reset")]
        .into_iter()
        .map(|(y, label)| form.end_button(348, y, 114, label))
        .collect();
    form.note(8, 134, 440, 18, &selection_words(now));
    let ok = form.run(158);
    let value = |i: usize| fields.get(i).map(|f: &Input| f.value().trim().to_string()).unwrap_or_default();
    (now.form, now.data, now.output) = (value(0), value(1), value(2));
    match index_of(&buttons) {
        Some(i) => [PerformAnswer::Options, PerformAnswer::Select, PerformAnswer::Envelopes, PerformAnswer::Reset][i],
        None if ok => PerformAnswer::Merge,
        None => PerformAnswer::Close,
    }
}

/// WP's Perform Merge Options.
pub fn options(now: &mut MergeSettings) {
    let form = Form::new("Perform Merge Options", 340, 160);
    form.frame(8, 20, 324, 96, "Output File");
    let pages = form.check(16, 28, "Separate Each Merged Document With a Page Break", now.separate_pages);
    form.note(16, 56, 200, 20, "Number of Copies for Each Record:");
    let mut copies = Spinner::new(226, 56, 60, 22, None);
    copies.set_range(1.0, 999.0);
    copies.set_step(1.0);
    copies.set_value(now.copies as f64);
    let empty = form.choice(170, 86, 150, "If Empty Field in Data File:", &["Remove Blank Line", "Leave Blank Line"], usize::from(!now.remove_blank_lines));
    if form.run(122) {
        now.separate_pages = pages.value();
        now.copies = copies.value().clamp(1.0, 999.0) as usize;
        now.remove_blank_lines = empty.value() == 0;
    }
}

/// WP's Select Records: conditions on fields, a range of numbers, or marked records.
pub fn select_records(now: &mut RecordSelection, data: &MergeDataSource) {
    let form = Form::new("Select Records", 520, 380);
    form.note(8, 4, 110, 20, "Selection Method");
    let by_mark = now.marked.is_some();
    let method = form.radios(&[(120, 4, "Specify Conditions"), (270, 4, "Mark Records")], usize::from(by_mark));
    // By conditions.
    let conditions = fltk::group::Group::new(0, 28, 520, 300, "");
    let count = data.records.len().max(1);
    let range = form.check(8, 34, "Record Number Range", now.range.is_some());
    let (lo, hi) = now.range.unwrap_or((1, count));
    let from = form.number(220, 34, 56, "From:", lo as i64);
    let to = form.number(310, 34, 56, "To:", hi as i64);
    let mut heads = Vec::new();
    let names: Vec<String> = data.field_names.clone();
    for (i, field) in now.fields.iter().enumerate() {
        let chosen = names.iter().position(|n| n.eq_ignore_ascii_case(field)).unwrap_or(0);
        heads.push(form.choice(62 + 150 * i as i32, 68, 144, if i == 0 { "Field:" } else { "" }, &names, chosen));
    }
    let mut cells: Vec<Input> = Vec::new();
    for row in 0..4 {
        for col in 0..3 {
            let label = if col == 0 { format!("Cond {}:", row + 1) } else { String::new() };
            let value = now.conditions.get(row).map_or("", |r| &r[col][..]);
            cells.push(form.text(62 + 150 * col as i32, 98 + 28 * row as i32, 144, &label, value));
        }
    }
    small_note(
        8, 214, 380, 76,
        "One value:  Oslo\nSome values:  Oslo;Rome\nFrom one to another:  10-20\nAll but these:  !Oslo;Rome\n* stands for any letters, ? for one letter.",
    );
    push(404, 214, 100, "Clear All").set_callback({
        let mut cells = cells.clone();
        move |_| cells.iter_mut().for_each(|c| c.set_value(""))
    });
    conditions.end();
    form.return_ends(&conditions);
    // By marks.
    let marks = fltk::group::Group::new(0, 28, 520, 300, "");
    form.note(8, 34, 200, 18, "Record List:");
    let mut list = fltk::browser::CheckBrowser::new(8, 54, 380, 260, None);
    crate::reference_forms::use_keys(&mut list);
    list.set_text_size(PX);
    for (i, record) in data.records.iter().enumerate() {
        let text: Vec<String> = (0..3.min(record.fields.len())).map(|f| record.field_text(f).replace('\n', " ")).collect();
        let on = now.marked.as_ref().is_some_and(|m| m.contains(&(i + 1)));
        list.add(&format!("{}  {}", i + 1, text.join(", ")), on);
    }
    for (y, label, on) in [(54, "Mark All", true), (84, "Unmark All", false)] {
        let list = list.clone();
        let n = data.records.len() as i32;
        push(404, y, 100, label).set_callback(move |_| {
            let mut list = list.clone();
            for i in (1..=n).filter(|i| list.checked(*i) != on).collect::<Vec<_>>() {
                list.set_checked(i);
            }
        });
    }
    marks.end();
    form.return_ends(&marks);
    let show = move |marked: bool| {
        let (mut a, mut b) = (conditions.clone(), marks.clone());
        if marked { (a.hide(), b.show()) } else { (b.hide(), a.show()) };
    };
    show(by_mark);
    for i in 0..2 {
        let show = show.clone();
        method.on_choice(i, move || show(i == 1));
    }
    if !form.run(334) {
        return;
    }
    if method.chosen() == 1 {
        let marked = (1..=data.records.len()).filter(|i| list.checked(*i as i32)).collect();
        *now = RecordSelection { marked: Some(marked), ..RecordSelection::default() };
        return;
    }
    let limit = count as i64;
    now.marked = None;
    now.range = range.value().then(|| (whole(&from, 1, limit, 1) as usize, whole(&to, 1, limit, limit) as usize));
    for (field, head) in now.fields.iter_mut().zip(&heads) {
        *field = head.choice().unwrap_or_default();
    }
    now.conditions = cells.chunks(3).map(|c| [c[0].value(), c[1].value(), c[2].value()]).collect();
}

const SIZES: [(&str, EnvelopeSize); 4] = [
    ("#10 Commercial", EnvelopeSize::Com10), ("#9 Commercial", EnvelopeSize::Com9), ("Monarch", EnvelopeSize::Monarch), ("ISO DL", EnvelopeSize::Dl),
];

/// The envelopes of a merge: one for each record, after the letters.
pub fn envelope(now: Option<&EnvelopeSpec>, names: &[String]) -> Option<EnvelopeSpec> {
    let start = now.cloned().unwrap_or_default();
    let form = Form::new("Envelope", 520, 260);
    let area = |x: i32, title: &str, text: &str| {
        form.frame(x, 20, 248, 124, title);
        let mut f = MultilineInput::new(x + 8, 30, 232, 104, None);
        f.set_text_size(PX);
        f.set_value(text);
        f
    };
    let from = area(8, "Return Addresses", &start.return_address);
    let mut to = area(264, "Mailing Addresses", &start.mailing_address);
    let mut field = MenuButton::new(264, 156, 90, 22, "Field...");
    field.set_label_size(PX);
    field.set_text_size(PX);
    for name in names {
        field.add_choice(&crate::format_forms::menu_text(name));
    }
    field.set_callback({
        let (mut to, names) = (to.clone(), names.to_vec());
        move |m| {
            if let Some(name) = names.get(m.value().max(0) as usize) {
                let _ = to.insert(&format!("FIELD({name})"));
                let _ = to.take_focus();
            }
        }
    });
    let labels: Vec<&str> = SIZES.iter().map(|s| s.0).collect();
    let size = form.choice(130, 156, 124, "Envelope Definitions:", &labels, SIZES.iter().position(|s| s.1 == start.size).unwrap_or(0));
    let bar: CheckButton = form.check(8, 186, "Bar Code of a US ZIP Code", start.include_postnet);
    let _ = to.take_focus();
    form.run(216).then(|| EnvelopeSpec {
        size: SIZES[size.value().clamp(0, 3) as usize].1.clone(),
        return_address: from.value(),
        mailing_address: to.value(),
        include_postnet: bar.value(),
        ..EnvelopeSpec::default()
    }).filter(|e| !e.mailing_address.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_move_with_their_names() {
        let mut data = MergeDataSource {
            field_names: vec!["A".into(), "B".into()],
            records: vec![MergeRecord::from_strings(vec!["1".into(), "2".into()])],
            prefix: None,
        };
        rearrange(&mut data, &[(Some(1), "Bee".into()), (None, "New".into()), (Some(0), "A".into())]);
        assert_eq!(data.field_names, ["Bee", "New", "A"]);
        let got: Vec<String> = (0..3).map(|i| data.records[0].field_text(i)).collect();
        assert_eq!(got, ["2", "", "1"]);
    }

    #[test]
    fn the_dialog_says_what_is_merged() {
        let mut s = MergeSettings::default();
        assert_eq!(selection_words(&s), "All Records");
        s.selection.range = Some((2, 3));
        s.copies = 2;
        assert_eq!(selection_words(&s), "Records 2 to 3, 2 Copies");
    }
}
