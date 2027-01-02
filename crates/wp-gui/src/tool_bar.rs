//! The bar WP shows under the property bar for a tool: Tools > Reference > List, Index,
//! Cross-Reference, Table of Contents and Table of Authorities, and the bars of the windows in
//! which a full form or a style is edited. The order and names of the controls are WP 8.1's
//! (docs/re/40-tools-menu.md).

use crate::canvas::UiAction;
use crate::merge_actions::MergeAction as M;
use crate::tools_actions::ToolsAction as T;
use fltk::button::Button;
use fltk::enums::{Align, Color, FrameType};
use fltk::frame::Frame;
use fltk::group::Group;
use fltk::input::Input;
use fltk::menu::MenuButton;
use fltk::misc::InputChoice;
use fltk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::merge_codes::MergeDisplay;
use wp_core::{CrossRefKind, Document};

pub const TOOL_BAR_H: i32 = 32;
const PX: i32 = 12;

type Dispatch = Rc<dyn Fn(UiAction)>;

/// What the bar is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BarKind {
    List,
    Index,
    CrossReference,
    Contents,
    Authorities,
    /// The window of a full form: its short form and section.
    FullForm { short_form: String, section: String },
    /// The window of a style: its name and description. `own`: these can be changed. `document`: it is the
    /// initial style, which can become that of new documents.
    Style { name: String, about: String, own: bool, document: bool },
    /// The window of a comment.
    Comment,
    /// WP's Macro Toolbar: the text of the window is the source of a macro.
    Macro,
    /// A form file of a merge.
    Form,
    /// A data file of a merge.
    Data { table: bool },
}

/// What the buttons of the comment window write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentStamp {
    Initials,
    Name,
    Date,
    Time,
}

/// The lists the fields of a bar offer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BarNames {
    pub first: Vec<String>,
    /// Subheadings of the index, with their heading.
    pub subs: Vec<(String, Vec<String>)>,
}

impl BarNames {
    pub fn of(kind: &BarKind, doc: &Document) -> Self {
        match kind {
            BarKind::List => Self { first: doc.list_names(), ..Self::default() },
            BarKind::Index => {
                let subs = doc.index_headings();
                Self { first: subs.iter().map(|h| h.0.clone()).collect(), subs }
            }
            BarKind::CrossReference => Self { first: doc.target_names(), ..Self::default() },
            BarKind::Authorities => {
                Self { first: doc.full_forms().into_iter().map(|f| f.short_form).collect(), ..Self::default() }
            }
            BarKind::FullForm { .. } => Self { first: doc.section_names(), ..Self::default() },
            _ => Self::default(),
        }
    }
}

/// Kinds of cross-references in the order of WP's Reference button.
const REFERENCES: [(&str, CrossRefKind); 7] = [
    ("Page", CrossRefKind::Page),
    ("Secondary Page", CrossRefKind::SecondaryPage),
    ("Chapter", CrossRefKind::Chapter),
    ("Volume", CrossRefKind::Volume),
    ("Paragraph\\/Outline", CrossRefKind::ParagraphNumber),
    ("Footnote", CrossRefKind::FootnoteNumber),
    ("Endnote", CrossRefKind::EndnoteNumber),
];

#[derive(Clone)]
pub struct ToolBar {
    pub group: Group,
    dispatch: Dispatch,
    shown: Rc<RefCell<Option<(BarKind, BarNames)>>>,
    fields: Rc<RefCell<Vec<InputChoice>>>,
    /// The kind of reference and the name of a counter that the next reference gets.
    reference: Rc<RefCell<CrossRefKind>>,
}

/// Puts controls side by side.
struct Row {
    x: i32,
    y: i32,
    dispatch: Dispatch,
    fields: Rc<RefCell<Vec<InputChoice>>>,
}

impl Row {
    fn width(text: &str) -> i32 {
        fltk::draw::set_font(fltk::enums::Font::Helvetica, PX);
        fltk::draw::measure(text, false).0
    }

    fn label(&mut self, text: &str) {
        let w = Self::width(text) + 6;
        let mut f = Frame::new(self.x, self.y, w, 24, None).with_label(text);
        f.set_label_size(PX);
        f.set_align(Align::Right | Align::Inside);
        self.x += w + 4;
    }

    fn field(&mut self, w: i32, names: &[String], value: &str, tip: &str) -> InputChoice {
        let mut c = InputChoice::new(self.x, self.y, w, 24, None);
        for name in names {
            c.add(&name.replace('\\', "\\\\").replace('/', "\\/"));
        }
        c.set_value(value);
        c.input().set_text_size(PX);
        c.menu_button().set_text_size(PX);
        c.input().set_tooltip(tip);
        self.x += w + 6;
        self.fields.borrow_mut().push(c.clone());
        c
    }

    fn input(&mut self, w: i32, value: &str, tip: &str) -> Input {
        let mut i = Input::new(self.x, self.y, w, 24, None);
        i.set_value(value);
        i.set_text_size(PX);
        i.set_tooltip(tip);
        self.x += w + 6;
        i
    }

    /// A button; `action` is asked when it is pressed.
    fn button(&mut self, text: &str, tip: &str, action: impl Fn() -> Option<T> + 'static) {
        let w = Self::width(text) + 12;
        let mut b = Button::new(self.x, self.y, w, 24, None).with_label(text);
        b.set_label_size(PX);
        b.visible_focus(false);
        b.set_tooltip(tip);
        let dispatch = Rc::clone(&self.dispatch);
        b.set_callback(move |_| {
            if let Some(action) = action() {
                dispatch(UiAction::Tools(action));
            }
        });
        self.x += w + 2;
    }
}

fn said(message: &str) -> Option<T> {
    Some(T::Say(message.to_string()))
}

impl ToolBar {
    /// An empty bar, hidden.
    pub fn new(x: i32, y: i32, w: i32, command: Dispatch) -> Self {
        // A command can open a dialog and change the bar. It starts when the button that asked for
        // it is done: FLTK must not lose a button while it still works on its click.
        let dispatch: Dispatch = Rc::new(move |action| {
            let command = Rc::clone(&command);
            fltk::app::add_timeout3(0.0, move |_| command(action.clone()));
        });
        let mut group = Group::new(x, y, w, TOOL_BAR_H, "");
        group.set_frame(FrameType::UpBox);
        group.set_color(Color::from_rgb(211, 211, 211));
        group.end();
        // Changing its width must not stretch the fields.
        group.make_resizable(false);
        group.hide();
        Self { group, dispatch, shown: Rc::default(), fields: Rc::default(), reference: Rc::new(RefCell::new(CrossRefKind::Page)) }
    }

    pub fn is_shown(&self) -> bool {
        self.shown.borrow().is_some()
    }

    /// Show the bar for `kind`, or none. Nothing happens if it shows that already.
    pub fn show(&mut self, kind: Option<(BarKind, BarNames)>) -> bool {
        if *self.shown.borrow() == kind {
            return false;
        }
        let before = self.shown.borrow().as_ref().map(|s| std::mem::discriminant(&s.0));
        let typed = self.typed();
        *self.shown.borrow_mut() = kind.clone();
        self.fields.borrow_mut().clear();
        // The old controls go at the next turn of the event loop.
        for i in (0..self.group.children()).rev() {
            if let Some(child) = self.group.child(i) {
                self.group.remove(&child);
                fltk::app::delete_widget(child);
            }
        }
        let Some((kind, names)) = kind else {
            self.group.hide();
            return true;
        };
        // What was typed stays when only the lists changed.
        let typed = if before == Some(std::mem::discriminant(&kind)) { typed } else { Vec::new() };
        self.group.begin();
        self.build(&kind, &names, &typed);
        self.group.end();
        // `end` makes the parent current; a dialog opened then would become a part of the window.
        Group::set_current(None::<&Group>);
        self.group.show();
        self.group.redraw();
        true
    }

    /// What is typed into the fields.
    fn typed(&self) -> Vec<String> {
        self.fields.borrow().iter().map(|f| f.value().unwrap_or_default()).collect()
    }

    fn build(&self, kind: &BarKind, names: &BarNames, typed: &[String]) {
        let mut row = Row { x: self.group.x() + 6, y: self.group.y() + 4, dispatch: Rc::clone(&self.dispatch), fields: Rc::clone(&self.fields) };
        let old = |i: usize| typed.get(i).cloned().unwrap_or_default();
        {
            let topic = match kind {
                BarKind::Style { .. } => "format.md",
                BarKind::Macro => "macros.md",
                BarKind::Comment => "insert.md#comments",
                BarKind::Form | BarKind::Data { .. } => "tools.md#merge",
                _ => "tools.md#reference",
            };
            let mut b = Button::new(row.x, row.y, 26, 24, "?");
            b.set_label_color(Color::from_rgb(160, 0, 0));
            b.set_label_font(fltk::enums::Font::HelveticaBold);
            b.visible_focus(false);
            b.set_tooltip("Help on this bar");
            b.set_callback(move |_| crate::help::show(topic));
            row.x += 32;
        }
        let close = |row: &mut Row| row.button("Close", "Close this bar", || Some(T::CloseBar));
        let generate = |row: &mut Row| {
            row.button("Generate...", "Write all tables, lists and references", || Some(T::Generate));
        };
        match kind {
            BarKind::List => {
                row.label("List:");
                let name = row.field(130, &names.first, &old(0), "Name of the list");
                row.button("Mark", "Mark the selected text for this list", move || {
                    match name.value().filter(|n| !n.trim().is_empty()) {
                        Some(name) => Some(T::MarkList(name)),
                        None => said("Type the name of a list first."),
                    }
                });
                row.button("Define...", "Make, change and insert lists", || Some(T::DefineLists));
                close(&mut row);
                generate(&mut row);
            }
            BarKind::Index => {
                row.label("Heading:");
                let mut heading = row.field(130, &names.first, &old(0), "Heading; empty for the selected text");
                row.label("Subheading:");
                let sub = row.field(130, &[], &old(1), "Subheading, or nothing");
                let subs = names.subs.clone();
                let mut target = sub.clone();
                heading.set_callback(move |h| {
                    target.clear();
                    let value = h.value().unwrap_or_default();
                    for s in subs.iter().filter(|s| s.0.eq_ignore_ascii_case(&value)).flat_map(|s| &s.1) {
                        target.add(&s.replace('/', "\\/"));
                    }
                });
                row.button("Mark", "Put an index mark here", move || {
                    Some(T::MarkIndex { heading: heading.value().unwrap_or_default(), subheading: sub.value().unwrap_or_default() })
                });
                row.button("Define...", "Say what the index looks like and put it here", || Some(T::DefineIndex));
                close(&mut row);
                generate(&mut row);
            }
            BarKind::CrossReference => {
                let now = self.reference.borrow().clone();
                let shown = match &now {
                    CrossRefKind::Counter(name) => format!("Counter {name}"),
                    CrossRefKind::Box(_) => "Caption Number".to_string(),
                    now => REFERENCES.iter().find(|r| r.1 == *now).map_or("Page", |r| r.0).replace("\\/", "/"),
                };
                let mut menu = MenuButton::new(row.x, row.y, 92, 24, "Reference");
                menu.set_label_size(PX);
                menu.set_text_size(PX);
                menu.set_tooltip("What the reference names");
                row.x += 98;
                let mut label = Frame::new(row.x, row.y, 130, 24, None).with_label(&shown);
                label.set_label_size(PX);
                label.set_align(Align::Left | Align::Inside | Align::Clip);
                row.x += 132;
                for (name, _) in &REFERENCES {
                    menu.add_choice(name);
                }
                menu.add_choice("Caption Number");
                menu.add_choice("Counter...");
                let (reference, dispatch) = (Rc::clone(&self.reference), Rc::clone(&self.dispatch));
                menu.set_callback(move |m| {
                    let i = m.value().max(0) as usize;
                    if i > 7 {
                        dispatch(UiAction::Tools(T::ChooseCounter));
                        return;
                    }
                    let kind = REFERENCES.get(i).map_or(CrossRefKind::Box(String::new()), |r| r.1.clone());
                    label.set_label(&REFERENCES.get(i).map_or("Caption Number", |r| r.0).replace("\\/", "/"));
                    *reference.borrow_mut() = kind;
                });
                row.label("Target:");
                let target = row.field(130, &names.first, &old(0), "Name of the place the reference goes to");
                let named = |target: InputChoice, make: Box<dyn Fn(String) -> T>| {
                    move || match target.value().filter(|t| !t.trim().is_empty()) {
                        Some(name) => Some(make(name)),
                        None => said("Type the name of a target first."),
                    }
                };
                let reference = Rc::clone(&self.reference);
                let mark = named(target.clone(), Box::new(move |name| T::MarkReference(reference.borrow().clone(), name)));
                row.button("Mark Reference", "Put a reference to the target here", mark);
                row.button("Mark Target", "Name this place as the target", named(target, Box::new(T::MarkTarget)));
                close(&mut row);
                generate(&mut row);
            }
            BarKind::Contents => {
                row.label("Table of Contents Level:");
                for level in 1..=5u8 {
                    row.button(&format!("Mark {level}"), &format!("Mark the selected text for level {level}"), move || {
                        Some(T::MarkContents(level))
                    });
                }
                row.button("Define...", "Say what the table of contents looks like and put it here", || Some(T::DefineContents));
                close(&mut row);
                generate(&mut row);
            }
            BarKind::Authorities => {
                row.label("Short Form:");
                let short = row.field(130, &names.first, &old(0), "Short name of the authority");
                row.button("Mark", "Put a mark with this short form here", move || {
                    match short.value().filter(|n| !n.trim().is_empty()) {
                        Some(name) => Some(T::MarkShortForm(name)),
                        None => said("Type or choose a short form first."),
                    }
                });
                row.button("Create Full Form...", "Make the full form from the selected text", || Some(T::CreateFullForm));
                row.button("Edit Full Form...", "Change a full form", || Some(T::EditFullForm));
                row.button("Define...", "Make, change and insert the sections", || Some(T::DefineAuthorities));
                close(&mut row);
                generate(&mut row);
            }
            BarKind::FullForm { short_form, section } => {
                row.label("Section Name:");
                let section = row.field(150, &names.first, section, "Section of the table of authorities");
                row.label("Short Form:");
                let short = row.input(130, short_form, "Short name of the authority");
                row.button("Close", "Keep the full form and go back to the document", move || {
                    Some(T::CloseFullForm { short_form: short.value(), section: section.value().unwrap_or_default() })
                });
            }
            BarKind::Style { name, about, own, document } => {
                row.label("Style Name:");
                let mut name = row.input(120, name, "Name of the style");
                row.label("Description:");
                let mut about = row.input(150, about, "What the style is for");
                if !own {
                    name.deactivate();
                    about.deactivate();
                }
                let default = document.then(|| {
                    let w = Row::width("Use as Default") + 26;
                    let mut c = fltk::button::CheckButton::new(row.x, row.y, w, 24, "Use as Default");
                    c.set_label_size(PX);
                    c.set_tooltip("New documents start with this style too");
                    row.x += w + 4;
                    c
                });
                let own = *own;
                let names = move || own.then(|| (name.value(), about.value()));
                let (to_properties, to_off_codes) = (names.clone(), names.clone());
                row.button("OK", "Keep the codes as the contents of the style", move || {
                    Some(T::CloseStyle {
                        keep: true,
                        names: names(),
                        default: default.as_ref().is_some_and(|d| d.value()),
                    })
                });
                row.button("Cancel", "Leave the style as it was", || Some(T::CloseStyle { keep: false, names: None, default: false }));
                if own {
                    row.button("Properties...", "Type and Enter key of the style", move || Some(T::StyleProperties(to_properties())));
                    row.button("Off Codes...", "Edit the codes that end the style", move || Some(T::StyleOffCodes(to_off_codes())));
                }
            }
            BarKind::Form => {
                let m = |action: M| move || Some(T::Merge(action.clone()));
                row.button("Insert Field...", "Put the place of a field into the form", m(M::InsertField));
                row.button("Date", "Put in the code for the day of the merge", m(M::Date));
                row.button("Merge Codes...", "Choose any merge command", m(M::Codes));
                row.button("Keyboard...", "Ask for text while merging", m(M::Keyboard));
                row.button("Merge...", "Join the form with the records", m(M::Perform));
                row.button("Go to Data", "Show the data file of this form", m(M::OtherFile));
                self.merge_options(&mut row, false);
            }
            BarKind::Data { table } => {
                let m = |action: M| move || Some(T::Merge(action.clone()));
                if !table {
                    row.button("End Field", "End the field here", m(M::EndField));
                    row.button("End Record", "End the record here", m(M::EndRecord));
                }
                row.button("Merge Codes...", "Choose any merge command", m(M::Codes));
                row.button("Quick Entry...", "See and change one record after another", m(M::QuickEntry));
                row.button("Merge...", "Join a form with these records", m(M::Perform));
                row.button("Go to Form", "Show the form file of these records", m(M::OtherFile));
                self.merge_options(&mut row, true);
            }
            BarKind::Comment => {
                row.button("@<<", "Previous Comment", || Some(T::StepComment { back: true }));
                row.button("@>>", "Next Comment", || Some(T::StepComment { back: false }));
                for (stamp, tip) in [
                    (CommentStamp::Initials, "Put your initials into the comment"),
                    (CommentStamp::Name, "Put your name into the comment"),
                    (CommentStamp::Date, "Put today's date into the comment"),
                    (CommentStamp::Time, "Put the time into the comment"),
                ] {
                    row.button(&format!("{stamp:?}"), tip, move || Some(T::StampComment(stamp)));
                }
                let dispatch = Rc::clone(&self.dispatch);
                let mut b = Button::new(row.x, row.y, Row::width("Close"), 24, "Close");
                b.set_label_size(PX);
                b.visible_focus(false);
                b.set_tooltip("Keep the comment and go back to the document");
                b.set_callback(move |_| dispatch(UiAction::CloseDoc));
            }
            BarKind::Macro => {
                row.button("Play", "Play the macro in this window", || Some(T::PlayWindow));
                row.button("Command Inserter...", "Choose a command and put it into the text", || Some(T::InsertCommand));
                row.button("Save && Compile", "Check the macro and save it", || Some(T::SaveMacro { new_name: false }));
                row.button("Save As", "Save the macro under another name", || Some(T::SaveMacro { new_name: true }));
                let mut menu = MenuButton::new(row.x, row.y, 80, 24, "Options");
                menu.set_label_size(PX);
                menu.set_text_size(PX);
                menu.add_choice("Close Macro");
                menu.add_choice("Remove Macro Bar");
                let dispatch = Rc::clone(&self.dispatch);
                menu.set_callback(move |m| {
                    dispatch(if m.value() == 0 { UiAction::CloseDoc } else { UiAction::Tools(T::CloseBar) });
                });
            }
        }
    }

    /// The Options button of the merge bars.
    fn merge_options(&self, row: &mut Row, data: bool) {
        let mut menu = MenuButton::new(row.x, row.y, 80, 24, "Options");
        menu.set_label_size(PX);
        menu.set_text_size(PX);
        let mut actions = Vec::new();
        if data {
            actions.push(("Sort...", UiAction::Tools(T::Merge(M::Sort))));
            actions.push(("Print...", UiAction::ShowPrintExportDialog));
        }
        for (name, display) in [("Display Codes", MergeDisplay::Show), ("Display as Markers", MergeDisplay::Marker), ("Hide Codes", MergeDisplay::Hide)] {
            actions.push((name, UiAction::Tools(T::Merge(M::Display(display)))));
        }
        actions.push(("Remove Merge Bar", UiAction::Tools(T::Merge(M::RemoveBar))));
        for (name, _) in &actions {
            menu.add_choice(name);
        }
        let dispatch = Rc::clone(&self.dispatch);
        menu.set_callback(move |m| {
            if let Some((_, action)) = actions.get(m.value().max(0) as usize) {
                dispatch(action.clone());
            }
        });
    }

    /// The next reference shows the counter `name`.
    pub fn use_counter(&mut self, name: &str) {
        *self.reference.borrow_mut() = CrossRefKind::Counter(name.to_string());
        // Shown again with the new name.
        let shown = self.shown.borrow().clone();
        self.shown.borrow_mut().take();
        self.show(shown);
    }
}
