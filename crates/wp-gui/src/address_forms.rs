//! Tools > Address Book, and the same list where an address is chosen for an envelope, labels or a
//! merge. WP 8.1 for Linux has no book of its own (docs/re/40-tools-menu.md); this one is ours.

use crate::dialogs;
use crate::format_forms::Form;
use crate::reference_forms::{ask_name, push};
use crate::state::AppState;
use crate::wp_dialogs;
use fltk::browser::{BrowserScrollbar, MultiBrowser};
use fltk::enums::{CallbackTrigger, Event, Key};
use fltk::input::MultilineInput;
use fltk::menu::{Choice, MenuButton};
use fltk::prelude::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use wp_core::address_book::{book_in, export, import, AddressBook, Entry, FIELDS};

const PX: i32 = 12;
const ALL: &str = "Everybody";

/// The file of the book, beside the preferences.
pub fn book_path(state: &AppState) -> PathBuf {
    let settings = state.prefs_path.clone().unwrap_or_else(AppState::default_prefs_path);
    book_in(settings.parent().unwrap_or(std::path::Path::new(".")))
}

/// New or changed entry. `groups`: all groups of the book.
fn edit_entry(now: &Entry, groups: &[String]) -> Option<Entry> {
    let form = Form::new(if now.id == 0 { "New Address" } else { "Edit Address" }, 480, 400);
    let mut entry = now.clone();
    let mut short = Vec::new();
    let mut long = Vec::new();
    let mut y = 8;
    for (i, (name, value)) in FIELDS.iter().zip(now.fields()).enumerate() {
        let label = format!("{name}:");
        if matches!(*name, "Street" | "Notes") {
            let mut f = MultilineInput::new(110, y, 360, 44, None).with_label(&label);
            f.set_label_size(PX);
            f.set_text_size(PX);
            f.set_tab_nav(true);
            f.set_value(value);
            long.push((i, f));
            y += 50;
            continue;
        }
        // Two short fields side by side.
        let (x, w, down) = match *name {
            "First Name" | "City" | "ZIP" | "Phone" | "Fax" => (110, 130, 0),
            "Last Name" | "State" | "Country" | "Mobile" | "E-mail" => (340, 130, 28),
            _ => (110, 360, 28),
        };
        let f = form.text(x, y, w, &label, value);
        short.push((i, f));
        y += down;
    }
    let mut member = MenuButton::new(110, y + 2, 130, 22, "Groups");
    member.set_label_size(PX);
    member.set_text_size(PX);
    let chosen = Rc::new(RefCell::new(now.groups.clone()));
    form.note(16, y + 2, 90, 22, "Member of:");
    let mut shown = fltk::frame::Frame::new(250, y + 2, 220, 22, None).with_label(&now.groups.join(", "));
    shown.set_label_size(PX);
    shown.set_align(fltk::enums::Align::Left | fltk::enums::Align::Inside | fltk::enums::Align::Clip);
    for g in groups {
        member.add_choice(&g.replace('/', "\\/"));
    }
    if groups.is_empty() {
        member.deactivate();
    }
    member.set_callback({
        let (chosen, groups) = (Rc::clone(&chosen), groups.to_vec());
        move |m| {
            let Some(group) = groups.get(m.value().max(0) as usize) else { return };
            let mut all = chosen.borrow_mut();
            match all.iter().position(|g| g == group) {
                Some(i) => drop(all.remove(i)),
                None => all.push(group.clone()),
            }
            shown.set_label(&all.join(", "));
        }
    });
    if let Some((_, first)) = short.first_mut() {
        let _ = first.take_focus();
    }
    if !form.run(y + 32) {
        return None;
    }
    let fields = entry.fields_mut();
    for (i, f) in &short {
        *fields[*i] = f.value().trim().to_string();
    }
    for (i, f) in &long {
        *fields[*i] = f.value().trim().to_string();
    }
    entry.groups = chosen.borrow().clone();
    if entry.is_empty() {
        dialogs::show_error_dialog("Type at least a name.");
        return None;
    }
    Some(entry)
}

struct View {
    path: PathBuf,
    book: AddressBook,
    /// The numbers of the entries in the list.
    shown: Vec<u64>,
    list: MultiBrowser,
    group: Choice,
    search: fltk::input::Input,
}

impl View {
    fn fill_groups(&mut self, chosen: &str) {
        self.group.clear();
        self.group.add_choice(ALL);
        for g in &self.book.groups {
            self.group.add_choice(&g.replace('\\', "\\\\").replace('/', "\\/").replace('&', "&&"));
        }
        let at = self.book.groups.iter().position(|g| g == chosen).map_or(0, |i| i + 1);
        self.group.set_value(at as i32);
    }

    fn group_name(&self) -> Option<String> {
        usize::try_from(self.group.value() - 1).ok().and_then(|i| self.book.groups.get(i).cloned())
    }

    fn fill(&mut self, select: &[u64]) {
        let group = self.group_name();
        let found = self.book.search(&self.search.value(), group.as_deref());
        self.list.clear();
        self.shown = found.iter().map(|e| e.id).collect();
        for e in &found {
            let clean = |t: &str| t.replace(['\t', '\n'], " ");
            let company = if e.name() == e.organization { String::new() } else { clean(&e.organization) };
            self.list.add(&format!("@.{}\t@.{company}\t@.{}\t@.{}", clean(&e.name()), clean(&e.city), clean(&e.email)));
        }
        for (i, id) in self.shown.iter().enumerate() {
            if select.contains(id) {
                self.list.select(i as i32 + 1);
            }
        }
    }

    fn selected(&self) -> Vec<u64> {
        self.shown.iter().enumerate().filter(|(i, _)| self.list.selected(*i as i32 + 1)).map(|(_, id)| *id).collect()
    }

    fn entries(&self, ids: &[u64]) -> Vec<&Entry> {
        // In the order of the list.
        self.shown.iter().filter(|id| ids.contains(id)).filter_map(|id| self.book.entries.iter().find(|e| e.id == *id)).collect()
    }

    /// Change the file and show it again.
    fn change<T>(&mut self, select: &[u64], change: impl FnOnce(&mut AddressBook) -> T) -> Option<T> {
        match AddressBook::update(&self.path, change) {
            Ok((book, out)) => {
                let group = self.group_name().unwrap_or_default();
                self.book = book;
                self.fill_groups(&group);
                self.fill(select);
                Some(out)
            }
            Err(e) => {
                dialogs::show_error_dialog(&format!("Nothing was changed.\n{e}"));
                None
            }
        }
    }
}

/// The address book. With `action`, such as Insert, the chosen entries are returned by that button.
pub fn address_book(path: PathBuf, action: &str) -> Option<Vec<Entry>> {
    let book = match AddressBook::load(&path) {
        Ok(book) => book,
        Err(e) => {
            dialogs::show_error_dialog(&e);
            return None;
        }
    };
    let form = Form::new("Address Book", 620, 370);
    let group = form.choice(70, 8, 150, "Group:", &[ALL], 0);
    let mut search = form.text(300, 8, 190, "Find:", "");
    let mut list = MultiBrowser::new(8, 62, 490, 250, None);
    list.set_text_size(PX);
    list.set_has_scrollbar(BrowserScrollbar::VerticalAlways);
    list.set_column_char('\t');
    list.set_column_widths(&[150, 130, 90]);
    for (x, text) in [(10, "Name"), (160, "Organization"), (290, "City"), (380, "E-mail")] {
        form.note(x, 42, 100, 18, text);
    }
    let view = Rc::new(RefCell::new(View { path, book, shown: Vec::new(), list: list.clone(), group: group.clone(), search: search.clone() }));
    view.borrow_mut().fill_groups("");
    view.borrow_mut().fill(&[]);

    search.set_trigger(CallbackTrigger::Changed);
    search.set_callback({
        let view = Rc::clone(&view);
        move |_| view.borrow_mut().fill(&[])
    });
    group.clone().set_callback({
        let view = Rc::clone(&view);
        move |_| view.borrow_mut().fill(&[])
    });
    let one = |view: &Rc<RefCell<View>>| -> Option<Entry> {
        let view = view.borrow();
        let ids = view.selected();
        let first = view.entries(&ids).first().map(|e| (*e).clone());
        if first.is_none() {
            dialogs::show_error_dialog("Choose an entry of the list first.");
        }
        first
    };
    let edit = {
        let view = Rc::clone(&view);
        move || {
            let Some(old) = one(&view) else { return };
            let groups = view.borrow().book.groups.clone();
            if let Some(new) = edit_entry(&old, &groups) {
                view.borrow_mut().change(&[old.id], |b| b.put(new));
            }
        }
    };
    let mut new = push(508, 62, 104, "New...");
    new.set_callback({
        let view = Rc::clone(&view);
        move |_| {
            let (groups, here) = {
                let v = view.borrow();
                (v.book.groups.clone(), v.group_name())
            };
            let start = Entry { groups: here.into_iter().collect(), ..Entry::default() };
            if let Some(entry) = edit_entry(&start, &groups) {
                let mut v = view.borrow_mut();
                v.search.set_value("");
                if let Some(id) = v.change(&[], |b| b.put(entry)) {
                    v.fill(&[id]);
                }
            }
        }
    });
    push(508, 90, 104, "Edit...").set_callback({
        let edit = edit.clone();
        move |_| edit()
    });
    let choose = form.press_ok();
    list.handle(move |_, event| {
        if event == Event::KeyDown && matches!(fltk::app::event_key(), Key::Enter | Key::KPEnter) {
            return choose();
        }
        if event == Event::Push && fltk::app::event_clicks() {
            edit();
            return true;
        }
        false
    });
    push(508, 118, 104, "Delete").set_callback({
        let view = Rc::clone(&view);
        move |_| {
            let ids = view.borrow().selected();
            if ids.is_empty() {
                return dialogs::show_error_dialog("Choose entries of the list first.");
            }
            let text = match ids.len() {
                1 => view.borrow().entries(&ids)[0].name(),
                n => format!("{n} entries"),
            };
            if dialogs::button_dialog("Address Book", &format!("Delete {text} from the address book?"), ["&Delete", "&Cancel"]) == Some(0) {
                view.borrow_mut().change(&[], |b| b.remove(&ids));
            }
        }
    });
    let mut groups = MenuButton::new(508, 154, 104, 22, "Groups");
    groups.set_label_size(PX);
    groups.set_text_size(PX);
    for name in ["New Group...", "Add Chosen to Group...", "Take Chosen out of This Group", "Delete This Group"] {
        groups.add_choice(name);
    }
    groups.set_callback({
        let view = Rc::clone(&view);
        move |m| {
            let (ids, here) = {
                let v = view.borrow();
                (v.selected(), v.group_name())
            };
            match m.value() {
                0 | 1 => {
                    if m.value() == 1 && ids.is_empty() {
                        return dialogs::show_error_dialog("Choose entries of the list first.");
                    }
                    let title = if m.value() == 0 { "New Group" } else { "Add to Group" };
                    let Some(name) = ask_name(title, "Name of the group:", "") else { return };
                    let members = if m.value() == 1 { ids.clone() } else { Vec::new() };
                    view.borrow_mut().change(&ids, |b| {
                        b.add_group(&name);
                        // A name that is there in other letters means that group.
                        let known = b.groups.iter().find(|g| g.eq_ignore_ascii_case(name.trim())).cloned().unwrap_or(name);
                        b.set_group(&members, &known, true);
                    });
                }
                which => {
                    let Some(here) = here else {
                        return dialogs::show_error_dialog("Choose the group in the list above first.");
                    };
                    view.borrow_mut().change(&[], |b| if which == 2 { b.set_group(&ids, &here, false) } else { b.remove_group(&here) });
                }
            }
        }
    });
    push(508, 190, 104, "Import...").set_callback({
        let view = Rc::clone(&view);
        move |_| {
            let Some(path) = wp_dialogs::open_file_dialog(None) else { return };
            match import(&path) {
                Ok(entries) => {
                    let n = entries.len();
                    if let Some(added) = view.borrow_mut().change(&[], |b| b.add_all(entries)) {
                        let rest = if added < n { format!(" {} were in the book already.", n - added) } else { String::new() };
                        dialogs::button_dialog("Address Book", &format!("{added} entries were added.{rest}"), ["&OK"]);
                    }
                }
                Err(e) => dialogs::show_error_dialog(&e),
            }
        }
    });
    push(508, 218, 104, "Export...").set_callback({
        let view = Rc::clone(&view);
        move |_| {
            let Some(path) = wp_dialogs::save_file_dialog(Some(std::path::Path::new("addresses.vcf"))) else { return };
            if path.exists() && dialogs::button_dialog("Address Book", &format!("{} exists already. Write over it?", path.display()), ["&Replace", "&Cancel"]) != Some(0) {
                return;
            }
            let v = view.borrow();
            let chosen = v.selected();
            // Without a choice all that is listed.
            let ids = if chosen.is_empty() { v.shown.clone() } else { chosen };
            if let Err(e) = export(&path, &v.entries(&ids)) {
                dialogs::show_error_dialog(&e);
            }
        }
    });
    let _ = search.take_focus();
    if !form.run_as(322, Some(action), "Close") {
        return None;
    }
    let v = view.borrow();
    let mut ids = v.selected();
    if ids.is_empty() && v.shown.len() == 1 {
        ids = v.shown.clone();
    }
    Some(v.entries(&ids).into_iter().cloned().collect()).filter(|e: &Vec<Entry>| !e.is_empty())
}

/// A button that fills a field of addresses from the book. `many`: all that are chosen, with a blank
/// line between them, else the first.
pub fn address_button(x: i32, y: i32, w: i32, field: &MultilineInput, many: bool) {
    let mut field = field.clone();
    push(x, y, w, "Address Book...").set_callback(move |_| {
        // The dialogs of envelopes and labels know no state; the book has one place.
        let Some(path) = BOOK.with(|b| b.borrow().clone()) else { return };
        let Some(entries) = address_book(path, "Choose") else { return };
        let all: Vec<String> = entries.iter().map(Entry::address).collect();
        field.set_value(&if many { all.join("\n\n") } else { all[0].clone() });
    });
}

thread_local! {
    static BOOK: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Say where the book is, before dialogs with an [`address_button`] open.
pub fn use_book(path: PathBuf) {
    BOOK.with(|b| *b.borrow_mut() = Some(path));
}
