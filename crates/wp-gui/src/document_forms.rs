//! Dialogs about the document as a whole and about places in it, laid out like captures of live
//! WP 8.1 (docs/re/42-menu-gate.md): Document Summary, Document Information, the comparison of two
//! files, Sort, Go To, Bookmark, Hypertext Link, Date/Time, Bullets & Numbers, Create Table.

use crate::dialogs::{self, show_error_dialog, DateDialogResult};
use crate::format_forms::{whole, Form};
use fltk::app;
use fltk::browser::CheckBrowser;
use fltk::button::Button;
use fltk::enums::{Align, CallbackTrigger};
use fltk::frame::Frame;
use fltk::group::{Scroll, ScrollType};
use fltk::input::{Input, IntInput, MultilineInput};
use fltk::menu::{Choice, MenuButton};
use fltk::draw;
use fltk::enums::Color;
use fltk::prelude::*;
use wp_core::table_looks::TABLE_LOOKS;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wp_core::bullets::BULLETS;
use wp_core::dates::{date_format_from_text, date_format_to_text, DateTime};
use wp_core::refs::MACRO_LINK;
use wp_core::{
    CompareGranularity, DocumentSummary, HyperlinkDef, RemoveMarkingsMode, SortKey, SortKeyType, SortOptions, SortOrder,
    SortRecordType, SummaryDate,
};

const PX: i32 = 12;

/// `1/31/2027`, as WP writes the dates of a summary.
fn date_text(d: &SummaryDate, time: bool) -> String {
    let mut out = format!("{}/{}/{}", d.month, d.day, d.year);
    if time {
        let hour = (d.hour + 11) % 12 + 1;
        out += &format!(" {hour}:{:02} {}", d.minute, if d.hour < 12 { "AM" } else { "PM" });
    }
    out
}

fn date_from(text: &str) -> Option<SummaryDate> {
    let mut parts = text.trim().split('/').map(|p| p.trim().parse::<u16>().ok());
    let (month, day, year) = (parts.next()??, parts.next()??, parts.next()??);
    let year = if year < 100 { year + if year < 50 { 2000 } else { 1900 } } else { year };
    let ok = (1..=12).contains(&month) && (1..=31).contains(&day) && parts.next().is_none();
    ok.then_some(SummaryDate { year, month: month as u8, day: day as u8, hour: 0, minute: 0, second: 0 })
}

/// A month to choose a day from, for the button beside a date.
fn calendar(now: SummaryDate) -> Option<SummaryDate> {
    const MONTHS: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let shown = Rc::new(Cell::new((i32::from(now.year), i32::from(now.month))));
    let form = Form::new("Calendar", 236, 240);
    let mut title = Frame::new(40, 6, 156, 22, None);
    title.set_label_size(PX);
    let mut before = form.button(8, 6, 26, "@-24>");
    let mut after = form.button(202, 6, 26, "@-26>");
    before.set_tooltip("Month before");
    after.set_tooltip("Next month");
    for (i, d) in ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"].iter().enumerate() {
        form.caption(6 + 32 * i as i32, 30, 32, d);
    }
    let days: Vec<Button> = (0..42).map(|i| form.button(6 + 32 * (i % 7), 50 + 24 * (i / 7), 31, "")).collect();
    let length = |y: i32, m: i32| match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    // Sunday is 0; the day of the week of the first of a month.
    let first = |y: i32, m: i32| {
        let (m2, y2) = if m > 2 { (m, y) } else { (m + 12, y - 1) };
        (1 + 13 * (m2 + 1) / 5 + y2 + y2 / 4 - y2 / 100 + y2 / 400 + 6).rem_euclid(7)
    };
    let fill = {
        let (shown, days, title) = (Rc::clone(&shown), days.clone(), title.clone());
        Rc::new(move || {
            let (y, m) = shown.get();
            title.clone().set_label(&format!("{} {y}", MONTHS[(m - 1) as usize]));
            for (i, b) in days.iter().enumerate() {
                let day = i as i32 - first(y, m) + 1;
                let mut b = b.clone();
                let there = (1..=length(y, m)).contains(&day);
                b.set_label(&if there { day.to_string() } else { String::new() });
                if there { b.show() } else { b.hide() }
            }
            if let Some(mut w) = title.window() {
                w.redraw();
            }
        })
    };
    fill();
    for (mut b, step) in [(before, -1), (after, 1)] {
        let (shown, fill) = (Rc::clone(&shown), Rc::clone(&fill));
        b.set_callback(move |_| {
            let (y, m) = shown.get();
            let n = y * 12 + m - 1 + step;
            shown.set((n.div_euclid(12).clamp(1900, 2100), n.rem_euclid(12) + 1));
            fill();
        });
    }
    let picked = Rc::new(Cell::new(None));
    for mut b in days {
        let (picked, shown, mut win) = (Rc::clone(&picked), Rc::clone(&shown), form.window());
        b.set_callback(move |b| {
            if let Ok(day) = b.label().parse::<u8>() {
                let (y, m) = shown.get();
                picked.set(Some(SummaryDate { year: y as u16, month: m as u8, day, hour: 0, minute: 0, second: 0 }));
                win.hide();
            }
        });
    }
    form.run_until(198, "Cancel");
    picked.get()
}

/// The fields of a summary that are text, by WP's names.
const SUMMARY_FIELDS: [&str; 10] = [
    "Descriptive Name", "Descriptive Type", "Creation Date", "Revision Date", "Author", "Typist", "Subject", "Account",
    "Keywords", "Abstract",
];

/// What was asked for with the Options button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummaryWish {
    Print,
    Delete,
    Extract,
    SaveAs,
}

pub struct SummaryAnswer {
    pub summary: DocumentSummary,
    pub wish: Option<SummaryWish>,
}

/// WP's Document Summary dialog. `shown` are the fields and their order, which Configure changes;
/// `extract` fills in what can be taken from the text.
pub fn summary(
    now: &DocumentSummary,
    shown: &mut Vec<String>,
    extract: impl Fn(&DocumentSummary) -> DocumentSummary + 'static,
) -> Option<SummaryAnswer> {
    let state = Rc::new(RefCell::new(now.clone()));
    let extract = Rc::new(extract);
    loop {
        let form = Form::new("Document Summary", 357, 280);
        form.frame(4, 18, 348, 166, "Document Summary");
        let mut scroll = Scroll::new(8, 22, 340, 158, None);
        scroll.set_type(ScrollType::VerticalAlways);
        scroll.set_scrollbar_size(15);
        let inner = form.group(8, 22, 322, 30 * shown.len() as i32 + 50);
        let mut texts: Vec<(usize, Input)> = Vec::new();
        let mut abstract_text: Option<MultilineInput> = None;
        let mut y = 28;
        for name in shown.iter() {
            let Some(i) = SUMMARY_FIELDS.iter().position(|f| f == name) else { continue };
            let label = format!("{name}:");
            let s = state.borrow();
            match i {
                3 => {
                    form.note(14, y, 90, 22, "Revision Date:");
                    let text = s.revision_date.as_ref().map_or_else(String::new, |d| date_text(d, true));
                    form.note(112, y, 200, 22, &text);
                }
                2 => {
                    let f = form.text(110, y, 126, &label, &s.creation_date.as_ref().map_or_else(String::new, |d| date_text(d, false)));
                    let mut b = form.file_button(240, y);
                    crate::icons::apply_icon(&mut b, crate::icons::IconId::Table);
                    b.set_tooltip("Calendar");
                    let mut field = f.clone();
                    b.set_callback(move |_| {
                        let n = DateTime::now();
                        let today = SummaryDate { year: n.year as u16, month: n.month, day: n.day, hour: 0, minute: 0, second: 0 };
                        if let Some(d) = calendar(date_from(&field.value()).unwrap_or(today)) {
                            field.set_value(&date_text(&d, false));
                        }
                    });
                    texts.push((i, f));
                }
                9 => {
                    let mut f = MultilineInput::new(110, y, 210, 60, None).with_label(&label);
                    f.set_label_size(PX);
                    f.set_text_size(PX);
                    f.set_wrap(true);
                    f.set_value(&s.abstract_text);
                    abstract_text = Some(f);
                    y += 38;
                }
                _ => {
                    let value = [
                        &s.descriptive_name, &s.descriptive_type, &s.author, &s.author, &s.author, &s.typist, &s.subject,
                        &s.account, &s.keywords,
                    ][i];
                    texts.push((i, form.text(110, y, 210, &label, value)));
                }
            }
            y += 28;
        }
        inner.end();
        let mut inner = inner;
        inner.resize(8, 22, 322, y - 18);
        scroll.end();
        let configure = form.end_button(62, 194, 76, "Configure...");
        let mut options = MenuButton::new(226, 194, 70, 22, "Options");
        options.set_label_size(PX);
        options.set_text_size(PX);
        options.add_choice("Print Summary|Delete Summary From Document|Extract Information From Document|Save Summary As New Document");
        let wish = Rc::new(Cell::new(None));
        {
            let (wish, mut win) = (Rc::clone(&wish), form.window());
            options.set_callback(move |m| {
                let wishes = [SummaryWish::Print, SummaryWish::Delete, SummaryWish::Extract, SummaryWish::SaveAs];
                wish.set(usize::try_from(m.value()).ok().and_then(|i| wishes.get(i)).copied());
                win.hide();
            });
        }
        let ok = form.run(226);
        {
            let mut s = state.borrow_mut();
            for (i, f) in &texts {
                let v = f.value();
                match i {
                    0 => s.descriptive_name = v,
                    1 => s.descriptive_type = v,
                    2 => {
                        let old = s.creation_date.as_ref().map_or_else(String::new, |d| date_text(d, false));
                        if v.trim() != old {
                            s.creation_date = date_from(&v);
                        }
                    }
                    4 => s.author = v,
                    5 => s.typist = v,
                    6 => s.subject = v,
                    7 => s.account = v,
                    _ => s.keywords = v,
                }
            }
            if let Some(f) = abstract_text {
                s.abstract_text = f.value();
            }
        }
        if configure.get() {
            if let Some(new) = configure_summary(shown) {
                *shown = new;
            }
            continue;
        }
        match wish.get() {
            Some(SummaryWish::Extract) => {
                let new = extract(&state.borrow());
                *state.borrow_mut() = new;
            }
            Some(w) => return Some(SummaryAnswer { summary: state.borrow().clone(), wish: Some(w) }),
            None => return ok.then(|| SummaryAnswer { summary: state.borrow().clone(), wish: None }),
        }
    }
}

/// The fields a summary shows at first.
pub fn standard_summary_fields() -> Vec<String> {
    SUMMARY_FIELDS.iter().map(|f| f.to_string()).collect()
}

/// WP's Document Summary Configuration: which fields are shown, and in what order.
fn configure_summary(now: &[String]) -> Option<Vec<String>> {
    let form = Form::new("Document Summary Configuration", 320, 330);
    form.note(8, 4, 120, 16, "Selected Fields:");
    form.note(150, 4, 120, 16, "Available Fields:");
    let chosen = Rc::new(RefCell::new(now.to_vec()));
    let selected = form.list(8, 22, 130, 200, now, 0);
    let mut available = CheckBrowser::new(150, 22, 160, 200, None);
    crate::reference_forms::use_keys(&mut available);
    available.set_text_size(PX);
    let mut names = SUMMARY_FIELDS;
    names.sort_unstable();
    names.iter().for_each(|n| _ = available.add(n, now.iter().any(|m| m == n)));
    let fill = {
        let (chosen, selected) = (Rc::clone(&chosen), selected.clone());
        Rc::new(move |line: i32| {
            let mut list = selected.clone();
            list.clear();
            chosen.borrow().iter().for_each(|n| list.add(n));
            list.select(line);
        })
    };
    {
        let (chosen, fill) = (Rc::clone(&chosen), Rc::clone(&fill));
        available.set_callback(move |b| {
            let mut c = chosen.borrow_mut();
            for (i, n) in names.iter().enumerate() {
                let (on, there) = (b.checked(i as i32 + 1), c.iter().position(|m| m == n));
                match (on, there) {
                    (true, None) => c.push(n.to_string()),
                    (false, Some(at)) => _ = c.remove(at),
                    _ => {}
                }
            }
            drop(c);
            fill(1);
        });
    }
    form.note(8, 224, 130, 18, "Order of the chosen field");
    for (x, label, step) in [(8, "Up", -1i32), (62, "Down", 1)] {
        let mut b = form.button(x, 244, 50, label);
        let (chosen, selected, fill) = (Rc::clone(&chosen), selected.clone(), Rc::clone(&fill));
        b.set_callback(move |_| {
            let at = selected.value() - 1;
            let to = at + step;
            let len = chosen.borrow().len() as i32;
            if at >= 0 && (0..len).contains(&to) {
                chosen.borrow_mut().swap(at as usize, to as usize);
                fill(to + 1);
            }
        });
    }
    {
        let mut clear = form.button(150, 244, 76, "Clear All");
        let (chosen, fill) = (Rc::clone(&chosen), Rc::clone(&fill));
        clear.set_callback(move |_| {
            available.check_none();
            chosen.borrow_mut().clear();
            fill(0);
        });
    }
    form.run(276).then(|| chosen.borrow().clone())
}

/// What the Document Information dialog counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub characters: usize,
    pub words: usize,
    pub lines: usize,
    pub sentences: usize,
    pub paragraphs: usize,
    pub pages: usize,
    pub word_length: usize,
    pub words_per_sentence: usize,
    pub most_words_per_sentence: usize,
}

/// WP's Document Information window, with the file and the page below it, which WP does not show.
pub fn information(c: &Counts, more: &str) {
    let form = Form::new("Document Information", 300, 300);
    let rows = [
        (c.characters, "Character Count"),
        (c.words, "Word Count"),
        (c.lines, "Line Count"),
        (c.sentences, "Sentence Count"),
        (c.paragraphs, "Paragraph Count"),
        (c.pages, "Page Count"),
        (c.word_length, "Average Word Length"),
        (c.words_per_sentence, "Average Words Per Sentence"),
        (c.most_words_per_sentence, "Maximum Words Per Sentence"),
    ];
    for (i, (n, label)) in rows.iter().enumerate() {
        let y = 10 + 17 * i as i32;
        let mut f = Frame::new(8, y, 62, 17, None).with_label(&n.to_string());
        f.set_align(Align::Right | Align::Inside);
        f.set_label_size(PX);
        form.note(80, y, 210, 17, label);
    }
    form.note(10, 170, 282, 66, &more.replace('@', "@@"));
    form.run_close_as(244, "OK");
}

/// WP's Add Compare Markings dialog.
pub fn add_compare(current: Option<&Path>) -> Option<(PathBuf, CompareGranularity)> {
    let form = Form::new("Add Compare Markings", 250, 230);
    form.note(6, 4, 220, 16, "Compare Current Document to:");
    let name = form.text(8, 24, 196, "", &current.map_or_else(String::new, |p| p.display().to_string()));
    let mut browse = form.file_button(214, 24);
    {
        let mut name = name.clone();
        browse.set_callback(move |_| {
            if let Some(path) = dialogs::open_file_dialog() {
                name.set_value(&path.to_string_lossy());
            }
        });
    }
    form.frame(6, 66, 238, 62, "Compare by:");
    let by = form.radios(&[(12, 70, "Word"), (12, 98, "Phrase"), (110, 70, "Sentence"), (110, 98, "Paragraph")], 0);
    form.note(6, 134, 240, 34, "Adds redline to changes in current document.\nDisplays text from compared file as strikeout.");
    let path = form.run(176).then(|| name.value().trim().to_string())?;
    if path.is_empty() {
        show_error_dialog("Please name the file to compare with.");
        return None;
    }
    let kinds =
        [CompareGranularity::Word, CompareGranularity::Phrase, CompareGranularity::Sentence, CompareGranularity::Paragraph];
    Some((PathBuf::from(path), kinds[by.chosen()]))
}

/// WP's Remove Markings dialog, with a third choice of ours that brings the other version back.
pub fn remove_compare() -> Option<RemoveMarkingsMode> {
    let form = Form::new("Remove Markings", 300, 140);
    let rows = [
        (8, 8, "Remove Redline Markings and Strikeout Text"),
        (8, 34, "Remove Strikeout Text Only"),
        (8, 60, "Remove Redline Text and Strikeout Markings"),
    ];
    let choice = form.radios(&rows, 0);
    form.run(90).then(|| {
        [RemoveMarkingsMode::RemoveRedlineAndStrikeout, RemoveMarkingsMode::RemoveStrikeoutOnly, RemoveMarkingsMode::RejectChanges]
            [choice.chosen()]
    })
}

/// What Go To leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    LastPosition,
    PreviousTable,
    NextTable,
    TopOfPage,
    BottomOfPage,
    Page(usize),
    Bookmark(String),
    /// A table by its name and a cell such as `B2`.
    Table(String, String),
}

/// WP's Go To dialog. `tables` are the names of the tables with one of them if the cursor is in it.
pub fn go_to(page: usize, bookmarks: &[String], tables: &[String], in_table: Option<&str>) -> Option<Destination> {
    const PLACES: [(&str, Destination); 5] = [
        ("Last Position", Destination::LastPosition),
        ("Previous Table", Destination::PreviousTable),
        ("Next Table", Destination::NextTable),
        ("Top of Current Page", Destination::TopOfPage),
        ("Bottom of Current Page", Destination::BottomOfPage),
    ];
    let form = Form::new("Go To", 264, 292);
    let rows = [(6, 8, "Position:"), (6, 88, "Page Number:"), (6, 126, "Bookmark:"), (6, 166, "Table:")];
    let kind = form.radios(&rows, 1);
    let names: Vec<&str> = PLACES.iter().map(|p| p.0).collect();
    let places = form.list(102, 8, 152, 68, &names, 0);
    let number = form.spin(102, 88, 152, "", page as i64, (1, 99999));
    let marks = form.choice(102, 126, 152, "", bookmarks, 0);
    let table = form.choice(102, 166, 152, "", tables, in_table.and_then(|t| tables.iter().position(|n| n == t)).unwrap_or(0));
    let cell = form.text(102, 206, 152, "Cell/Range:", "A1");
    let on = |kind: &crate::format_forms::Radios, which: usize| {
        let kind = kind.clone();
        move || kind.choose(which)
    };
    {
        let f = on(&kind, 0);
        places.clone().set_callback(move |_| f());
        let f = on(&kind, 1);
        let mut n = number.clone();
        n.set_trigger(CallbackTrigger::Changed);
        n.set_callback(move |_| f());
        let f = on(&kind, 2);
        marks.clone().set_callback(move |_| f());
        let f = on(&kind, 3);
        table.clone().set_callback(move |_| f());
        let f = on(&kind, 3);
        let mut c = cell.clone();
        c.set_trigger(CallbackTrigger::Changed);
        c.set_callback(move |_| f());
    }
    kind.enable(2, !bookmarks.is_empty());
    kind.enable(3, !tables.is_empty());
    for (mut w, there) in [(marks.clone(), !bookmarks.is_empty()), (table.clone(), !tables.is_empty())] {
        if !there {
            w.deactivate();
        }
    }
    if tables.is_empty() {
        cell.clone().deactivate();
    }
    let mut first = number.clone();
    let _ = first.take_focus();
    let _ = first.set_mark(first.value().len() as i32);
    if !form.run(242) {
        return None;
    }
    let at = |c: &Choice| c.value().max(0) as usize;
    Some(match kind.chosen() {
        0 => PLACES[(places.value() - 1).clamp(0, 4) as usize].1.clone(),
        2 => Destination::Bookmark(bookmarks.get(at(&marks))?.clone()),
        3 => Destination::Table(tables.get(at(&table))?.clone(), cell.value().trim().to_uppercase()),
        _ => Destination::Page(whole(&number, 1, 99999, page as i64) as usize),
    })
}

/// A button of the Bookmark dialog, for the chosen bookmark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookmarkAct {
    GoTo(String),
    GoToAndSelect(String),
    Create(String),
    Move(String),
    Rename(String, String),
    Delete(String),
    SetQuickMark,
    FindQuickMark,
}

fn bookmark_name(title: &str, now: &str, taken: &[String]) -> Option<String> {
    let form = Form::new(title, 260, 90);
    let name = form.text(106, 10, 146, "Bookmark Name:", now);
    let mut field = name.clone();
    let _ = field.take_focus();
    let _ = field.set_mark(0);
    let _ = field.set_position(now.len() as i32);
    let text = form.run(42).then(|| name.value().trim().to_string()).filter(|n| !n.is_empty())?;
    if text != now && taken.contains(&text) {
        show_error_dialog("There is a bookmark of this name already.");
        return None;
    }
    Some(text)
}

/// WP's Bookmark dialog. `marks`: name, and whether it holds a selection. `quick`: set the QuickMark when the
/// file is saved, go to it when it is opened; the answer has them as they are left.
pub fn bookmarks(marks: &[(String, bool)], suggested: &str, quick: &mut [bool; 2], has_quickmark: bool) -> Option<BookmarkAct> {
    let form = Form::new("Bookmark", 436, 330);
    form.note(4, 4, 120, 16, "Bookmarks:");
    form.note(300, 4, 50, 16, "Type");
    let mut list = form.list::<&str>(4, 26, 340, 140, &[], 0);
    list.set_column_widths(&[290]);
    list.set_column_char('\t');
    marks.iter().for_each(|m| list.add(&format!("{}\t{}", m.0, if m.1 { "Selected" } else { "Insertion" })));
    list.select(1);
    let answer: Rc<RefCell<Option<BookmarkAct>>> = Rc::default();
    let chosen = {
        let (list, marks) = (list.clone(), marks.to_vec());
        move || usize::try_from(list.value() - 1).ok().and_then(|i| marks.get(i)).map(|m| m.0.clone())
    };
    let taken: Vec<String> = marks.iter().map(|m| m.0.clone()).collect();
    type Ask = Box<dyn Fn() -> Option<BookmarkAct>>;
    let press = |x: i32, y: i32, w: i32, label: &str, active: bool, ask: Ask| {
        let mut b = form.button(x, y, w, label);
        if !active {
            b.deactivate();
        }
        let (answer, mut win) = (Rc::clone(&answer), form.window());
        b.set_callback(move |_| {
            if let Some(a) = ask() {
                *answer.borrow_mut() = Some(a);
                win.hide();
            }
        });
    };
    let any = !marks.is_empty();
    let selected = marks.iter().any(|m| m.1);
    let c = chosen.clone();
    press(352, 8, 76, "Go To", any, Box::new(move || c().map(BookmarkAct::GoTo)));
    let c = chosen.clone();
    press(352, 35, 76, "Go To && Select", selected, Box::new(move || c().map(BookmarkAct::GoToAndSelect)));
    let (t, s) = (taken.clone(), suggested.to_string());
    press(352, 62, 76, "Create...", true, Box::new(move || bookmark_name("Create Bookmark", &s, &t).map(BookmarkAct::Create)));
    let c = chosen.clone();
    press(352, 89, 76, "Move", any, Box::new(move || c().map(BookmarkAct::Move)));
    let (c, t) = (chosen.clone(), taken);
    press(352, 116, 76, "Rename...", any, Box::new(move || {
        let old = c()?;
        bookmark_name("Rename Bookmark", &old, &t).map(|new| BookmarkAct::Rename(old, new))
    }));
    press(352, 143, 76, "Delete...", any, Box::new(move || {
        let name = chosen()?;
        let sure = dialogs::button_dialog("Delete Bookmark", &format!("Delete the bookmark {name}?"), ["&Yes", "&No"]);
        (sure == Some(0)).then_some(BookmarkAct::Delete(name))
    }));
    press(14, 186, 84, "Set QuickMark", true, Box::new(|| Some(BookmarkAct::SetQuickMark)));
    press(110, 186, 88, "Find QuickMark", has_quickmark, Box::new(|| Some(BookmarkAct::FindQuickMark)));
    let save = form.check(8, 218, "Set QuickMark on file save", quick[0]);
    let open = form.check(8, 244, "Go to QuickMark on file open", quick[1]);
    {
        let (answer, mut win, chosen_list) = (Rc::clone(&answer), form.window(), marks.to_vec());
        list.set_callback(move |l| {
            if app::event_clicks() {
                let name = usize::try_from(l.value() - 1).ok().and_then(|i| chosen_list.get(i));
                *answer.borrow_mut() = name.map(|m| BookmarkAct::GoTo(m.0.clone()));
                win.hide();
            }
        });
    }
    form.run_close(274);
    *quick = [save.value(), open.value()];
    let out = answer.borrow_mut().take();
    out
}

/// The answer of the Hypertext Link dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkAnswer {
    Apply(HyperlinkDef),
    Remove,
}

/// WP's Create Hypertext Link and Edit Hypertext Link dialogs. `now` is the link at the cursor.
pub fn hypertext_link(now: Option<&HyperlinkDef>, bookmarks: &[String], active: &mut bool) -> Option<LinkAnswer> {
    let form = Form::new(if now.is_some() { "Edit Hypertext Link" } else { "Create Hypertext Link" }, 356, 280);
    form.frame(4, 18, 348, 138, "Action");
    let none = HyperlinkDef { target: String::new(), bookmark: String::new() };
    let old = now.unwrap_or(&none);
    let macro_name = old.target.strip_prefix(MACRO_LINK);
    let chosen = match (macro_name, old.target.is_empty()) {
        (Some(_), _) => 2,
        (_, false) => 1,
        _ => 0,
    };
    let kind = form.radios(&[(8, 24, "Go To Bookmark:"), (8, 58, "Go To Other Document:"), (8, 126, "Run Macro:")], chosen);
    let here = form.text(184, 24, 126, "", if chosen == 0 { &old.bookmark } else { "" });
    let file = form.text(184, 58, 126, "", if chosen == 1 { &old.target } else { "" });
    let there = form.text(184, 92, 126, "Bookmark:", if chosen == 1 { &old.bookmark } else { "" });
    let run = form.text(184, 126, 126, "", macro_name.unwrap_or(""));
    file.clone().set_tooltip("A document, or the address of a page such as http://www.example.org");
    let mut pick = MenuButton::new(314, 24, 26, 22, None);
    pick.set_text_size(PX);
    pick.set_tooltip("Bookmarks of this document");
    bookmarks.iter().for_each(|b| _ = pick.add_choice(&crate::format_forms::menu_text(b)));
    let names = bookmarks.to_vec();
    for (i, f) in [(0, &here), (1, &file), (1, &there), (2, &run)] {
        let (mut f, kind) = (f.clone(), kind.clone());
        f.set_trigger(CallbackTrigger::Changed);
        f.set_callback(move |_| kind.choose(i));
    }
    {
        let (mut here, kind) = (here.clone(), kind.clone());
        pick.set_callback(move |m| {
            if let Some(n) = usize::try_from(m.value()).ok().and_then(|i| names.get(i)) {
                here.set_value(n);
                kind.choose(0);
            }
        });
    }
    for (y, which, field) in [(58, 1, file.clone()), (126, 2, run.clone())] {
        let (mut b, kind, mut field) = (form.file_button(314, y), kind.clone(), field);
        b.set_callback(move |_| {
            if let Some(path) = dialogs::open_file_dialog() {
                field.set_value(&path.to_string_lossy());
                kind.choose(which);
            }
        });
    }
    let activate = form.check(8, 172, "Activate hyperlinks", *active);
    let remove = form.end_button_if(now.is_some(), 250, 172, 90, "Remove Link");
    let ok = form.run(206);
    *active = activate.value();
    if remove.get() {
        return Some(LinkAnswer::Remove);
    }
    if !ok {
        return None;
    }
    let text = |f: &Input| f.value().trim().to_string();
    let def = match kind.chosen() {
        0 => HyperlinkDef { target: String::new(), bookmark: text(&here) },
        1 => HyperlinkDef { target: text(&file), bookmark: text(&there) },
        _ => HyperlinkDef { target: format!("{MACRO_LINK}{}", text(&run)), bookmark: String::new() },
    };
    let empty = def.target.trim_start_matches(MACRO_LINK).is_empty() && def.bookmark.is_empty();
    (!empty).then_some(LinkAnswer::Apply(def))
}

/// The formats of WP's Date/Time dialog in its order.
const DATE_FORMATS: [&str; 15] = [
    "[Month] [Day(#)], [Year(4#)]",
    "[Month(#)]/[Day(#)]/[Year(2#)]",
    "[Mth] [Day(#)], [Year(4#)]",
    "[Day(#)] [Month] [Year(4#)]",
    "[Weekday], [Month] [Day(#)], [Year(4#)]",
    "[Hour(12)]:[Minute(0#)] [am]",
    "[Day(0#)][Mth][Year(2#)]",
    "[Month] [Day(#)], [Year(4#)] ([Hour(12)]:[Minute(0#)][am])",
    "[Weekday], [Month] [Day(#)], [Year(4#)] ([Hour(12)]:[Minute(0#)][am])",
    "[Hour(24)]:[Minute(0#)]",
    "[Month(0#)]/[Day(0#)]/[Year(4#)]",
    "[Year(4#)]-[Month(0#)]-[Day(0#)]",
    "[Day(#)].[Month(#)].[Year(4#)]",
    "[Month] [Year(4#)]",
    "[Month(#)]/[Day(#)]/[Year(4#)]",
];

/// What the Date/Time dialog asks for.
pub enum DateAnswer {
    Insert(DateDialogResult),
    /// Only the format, for dates that come later.
    Format(Vec<u16>),
}

/// WP's Date/Time dialog.
pub fn date_time(current: &[u16]) -> Option<DateAnswer> {
    let form = Form::new("Date/Time", 270, 330);
    let now = DateTime::now();
    let own = date_format_to_text(current);
    let formats = Rc::new(RefCell::new(DATE_FORMATS.iter().map(|f| f.to_string()).collect::<Vec<_>>()));
    if !formats.borrow().contains(&own) {
        formats.borrow_mut().insert(0, own.clone());
    }
    form.note(6, 8, 256, 18, &format!("Current Format:  {}", now.format(current)));
    form.note(6, 38, 200, 16, "Date/Time formats:");
    let chosen = formats.borrow().iter().position(|f| *f == own).unwrap_or(0);
    let shown: Vec<String> = formats.borrow().iter().map(|f| now.format(&date_format_from_text(f))).collect();
    let mut list = form.list(8, 56, 252, 136, &shown, chosen);
    let automatic = form.check(8, 198, "Keep the inserted date current", false);
    let mut new = form.button(12, 232, 80, "New Format...");
    let apply = form.end_button(106, 232, 80, "Apply Format");
    let at = {
        let (list, formats) = (list.clone(), Rc::clone(&formats));
        move || formats.borrow().get((list.value() - 1).max(0) as usize).cloned().unwrap_or_default()
    };
    {
        let (formats, mut list, at) = (Rc::clone(&formats), list.clone(), at.clone());
        new.set_callback(move |_| {
            if let Some(f) = new_date_format(&at()) {
                list.insert(1, &DateTime::now().format(&date_format_from_text(&f)));
                formats.borrow_mut().insert(0, f);
                list.select(1);
                list.top_line(1);
            }
        });
    }
    let press = form.press_ok();
    list.set_callback(move |_| {
        if app::event_clicks() {
            press();
        }
    });
    let ok = form.run_as(266, Some("Insert"), "Cancel");
    let format = date_format_from_text(&at());
    if apply.get() {
        return Some(DateAnswer::Format(format));
    }
    (ok && !format.is_empty()).then_some(DateAnswer::Insert(DateDialogResult { format, automatic: automatic.value() }))
}

/// WP's Custom Date/Time Format dialog: a line with names in brackets, and lists to choose them from.
fn new_date_format(now: &str) -> Option<String> {
    const DATES: [(&str, &str); 19] = [
        ("Day", "[Weekday]"), ("Day Abrv.", "[Wkd]"), ("Day Abrv. Caps", "[WKD]"), ("Day Caps", "[WEEKDAY]"), ("Day#", "[Day(#)]"),
        ("Day[0]#", "[Day(0#)]"), ("Day[ ]#", "[Day( #)]"), ("Month", "[Month]"), ("Month Abrv.", "[Mth]"),
        ("Month Abrv. Caps", "[MTH]"), ("Month Caps", "[MONTH]"), ("Month#", "[Month(#)]"), ("Month[0]#", "[Month(0#)]"),
        ("Month[ ]#", "[Month( #)]"), ("Month Roman", "[Month(R)]"), ("Year(4)#", "[Year(4#)]"), ("Year(2)#", "[Year(2#)]"),
        ("Year Roman", "[Year(R)]"), ("Day Roman", "[Day(R)]"),
    ];
    const TIMES: [(&str, &str); 14] = [
        ("Am/Pm", "[am]"), ("Am/Pm Abrv.", "[a]"), ("Am/Pm Abrv. Caps", "[A]"), ("Am/Pm Caps", "[AM]"),
        ("Hour[00]#", "[Hour(024)]"), ("Hour(24)#", "[Hour(24)]"), ("Hour(12)#", "[Hour(12)]"), ("Hour[0](12)#", "[Hour(012)]"),
        ("Hour(0-11)#", "[Hour(0-11)]"), ("Minute[0]#", "[Minute(0#)]"), ("Minute#", "[Minute(#)]"), ("Minute[ ]#", "[Minute( #)]"),
        ("Second[0]#", "[Second(0#)]"), ("Second#", "[Second(#)]"),
    ];
    let form = Form::new("Custom Date/Time Format", 340, 290);
    let preview = |text: &str| format!("Date Preview:  {}", DateTime::now().format(&date_format_from_text(text))).replace('@', "@@");
    let mut shown = Frame::new(6, 6, 328, 18, None).with_label(&preview(now));
    shown.set_align(Align::Left | Align::Inside);
    shown.set_label_size(PX);
    form.note(6, 30, 200, 16, "Edit Date Format:");
    let mut text = form.text(6, 50, 326, "", now);
    text.set_trigger(CallbackTrigger::Changed);
    {
        let mut shown = shown.clone();
        text.set_callback(move |t| shown.set_label(&preview(&t.value())));
    }
    for (x, title, button, items) in [(6, "Date Codes:", "Insert Date Code", &DATES[..]), (176, "Time Codes:", "Insert Time Code", &TIMES[..])] {
        form.note(x, 80, 120, 16, title);
        let names: Vec<&str> = items.iter().map(|i| i.0).collect();
        let list = form.list(x, 98, 156, 92, &names, 0);
        let mut b = form.button(x, 196, 112, button);
        let (mut text, mut shown) = (text.clone(), shown.clone());
        b.set_callback(move |_| {
            if let Some(i) = usize::try_from(list.value() - 1).ok().and_then(|i| items.get(i)) {
                let _ = text.insert(i.1);
                shown.set_label(&preview(&text.value()));
            }
        });
    }
    form.run(230).then(|| text.value()).filter(|t| !t.is_empty())
}

/// What the Bullets & Numbers dialog answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulletAnswer {
    /// Takes the bullet or number away.
    None,
    Style { which: usize, start: Option<u16>, level: u8, go_on: bool },
    /// The Edit button: the entry, whose style is opened.
    Edit(usize),
}

/// WP's Bullets & Numbers dialog. `last` is the entry chosen before.
pub fn bullets(last: usize, go_on: bool) -> Option<BulletAnswer> {
    let form = Form::new("Bullets & Numbers", 314, 420);
    form.note(4, 6, 100, 16, "Styles:");
    let mut list = form.list::<&str>(6, 24, 302, 198, &[], 0);
    list.set_column_widths(&[160]);
    list.set_column_char('\t');
    list.add("<None>");
    BULLETS.iter().for_each(|b| list.add(&format!("{}\t{}", b.0, b.1)));
    list.select(last as i32 + 2);
    let numbered = form.check(8, 230, "Starting Value:", false);
    let value = form.spin(106, 230, 50, "", 1, (1, 32767));
    let level = form.spin(106, 258, 50, "Paragraph Level:", 1, (1, 8));
    let edit = form.end_button(270, 232, 36, "Edit...");
    let on_enter = form.check(8, 290, "New Bullet or Number on ENTER", go_on);
    form.note(6, 322, 300, 34, "The last bullet or number can be inserted again with Shift+Ctrl+B.");
    let set = {
        let (list, numbered, value, level) = (list.clone(), numbered.clone(), value.clone(), level.clone());
        move || {
            let n = list.value() - 2;
            let on = |w: &mut dyn FnMut(bool), yes: bool| w(yes);
            let is_number = (5..10).contains(&n);
            on(&mut |y| if y { numbered.clone().activate() } else { numbered.clone().deactivate() }, is_number);
            on(&mut |y| if y { value.clone().activate() } else { value.clone().deactivate() }, is_number);
            on(&mut |y| if y { level.clone().activate() } else { level.clone().deactivate() }, n == 10);
        }
    };
    set();
    {
        let mut numbered = numbered.clone();
        let mut value = value.clone();
        value.set_trigger(CallbackTrigger::Changed);
        value.set_callback(move |_| numbered.set_value(true));
    }
    let press = form.press_ok();
    list.set_callback(move |_| {
        set();
        if app::event_clicks() {
            press();
        }
    });
    let ok = form.run(366);
    let which = usize::try_from(list.value() - 2).ok();
    if edit.get() {
        return which.map(BulletAnswer::Edit);
    }
    ok.then(|| match which {
        None => BulletAnswer::None,
        Some(which) => BulletAnswer::Style {
            which,
            start: numbered.value().then(|| whole(&value, 1, 32767, 1) as u16),
            level: whole(&level, 1, 8, 1) as u8,
            go_on: on_enter.value(),
        },
    })
}

/// What the Create Table dialog answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableAnswer {
    Table { columns: usize, rows: usize, look: Option<usize> },
    FloatingCell,
}

/// WP's Create Table dialog.
pub fn create_table() -> Option<TableAnswer> {
    let form = Form::new("Create Table", 214, 210);
    form.frame(4, 18, 90, 64, "Create");
    let kind = form.radios(&[(8, 26, "Table"), (8, 52, "Floating Cell")], 0);
    form.frame(104, 18, 106, 64, "Table Size");
    let columns = form.spin(154, 26, 50, "Columns:", 3, (1, 64));
    let rows = form.spin(154, 54, 50, "Rows:", 1, (1, 32766));
    let mut speed = form.button(8, 96, 82, "SpeedFormat...");
    form.note(98, 98, 70, 18, "Table style:");
    let mut named = Frame::new(8, 120, 200, 18, "<None>");
    named.set_align(fltk::enums::Align::Right | fltk::enums::Align::Inside);
    named.set_label_size(12);
    let look: Rc<Cell<Option<usize>>> = Rc::default();
    {
        let look = look.clone();
        speed.set_callback(move |_| {
            if let Some((new, _)) = speed_format(look.get(), false) {
                look.set(new);
                named.set_label(new.and_then(|i| TABLE_LOOKS.get(i)).map_or("<None>", |l| l.name));
            }
        });
    }
    form.run(146).then(|| {
        let (columns, rows) = (whole(&columns, 1, 64, 3) as usize, whole(&rows, 1, 32766, 1) as usize);
        if kind.chosen() == 1 { TableAnswer::FloatingCell } else { TableAnswer::Table { columns, rows, look: look.get() } }
    })
}

/// WP's Table SpeedFormat: the look, `None` for plain single lines, and whether to take away the lines and
/// fills that cells have. `here`: for the table of the cursor.
pub fn speed_format(now: Option<usize>, here: bool) -> Option<(Option<usize>, bool)> {
    let form = Form::new("Table SpeedFormat", 480, 300);
    form.note(8, 4, 120, 18, "Available Styles");
    let names: Vec<&str> = std::iter::once("<None>").chain(TABLE_LOOKS.iter().map(|l| l.name)).collect();
    let list = form.list(8, 24, 150, 218, &names, now.map_or(0, |i| i + 1));
    let shown = list.clone();
    let picture = form.preview(168, 24, 304, 160, move |x, y, w, h| {
        draw::draw_rect_fill(x, y, w, h, Color::White);
        draw::set_draw_color(Color::Black);
        draw::draw_rect(x, y, w, h);
        let look = usize::try_from(shown.value() - 2).ok().and_then(|i| TABLE_LOOKS.get(i)).unwrap_or(&TABLE_LOOKS[6]);
        let (rows, cols) = (6, 5);
        let (cw, rh, left, top) = (54, 22, x + 16, y + 13);
        let text = ["", "Jan", "Feb", "Mar", "Total", "Nuts", "72", "91", "81", "244", "Bolts", "35", "47", "38", "120", "Nails", "77", "98", "89", "264", "Nuts", "12", "20", "31", "63", "Total", "196", "256", "239", "691"];
        draw::set_font(fltk::enums::Font::Times, 12);
        let color = |c: [u8; 3]| Color::from_rgb(c[0], c[1], c[2]);
        for r in 0..rows {
            for c in 0..cols {
                let cell = look.cell(r, c, rows, cols);
                let (cx, cy) = (left + cw * c as i32, top + rh * r as i32);
                if let Some(fill) = cell.fill_rgb {
                    draw::draw_rect_fill(cx, cy, cw + 1, rh + 1, color(fill));
                }
            }
        }
        for r in 0..rows {
            for c in 0..cols {
                let cell = look.cell(r, c, rows, cols);
                let (cx, cy) = (left + cw * c as i32, top + rh * r as i32);
                draw::set_draw_color(Color::Black);
                draw::draw_text2(text[r * cols + c], cx + 4, cy, cw - 8, rh, if c == 0 { fltk::enums::Align::Left } else { fltk::enums::Align::Right });
                let inner = look.joined_head() && r == 0;
                for (side, edge) in [cell.border_left, cell.border_right, cell.border_top, cell.border_bottom].into_iter().enumerate() {
                    if (inner && side == 0 && c > 0) || (inner && side == 1 && c + 1 < cols) {
                        continue;
                    }
                    let Some(edge) = edge else { continue };
                    let (wide, gap) = match edge.style {
                        wp_core::BorderLineStyle::None => continue,
                        wp_core::BorderLineStyle::Thick => (2, 0),
                        wp_core::BorderLineStyle::Double => (1, 2),
                        _ => (1, 0),
                    };
                    for o in [0, gap] {
                        match side {
                            0 => draw::draw_rectf(cx + o, cy, wide, rh + 1),
                            1 => draw::draw_rectf(cx + cw + o, cy, wide, rh + 1),
                            2 => draw::draw_rectf(cx, cy + o, cw + 1, wide),
                            _ => draw::draw_rectf(cx, cy + rh + o, cw + 1, wide),
                        }
                    }
                }
            }
        }
    });
    {
        let mut picture = picture;
        list.clone().set_callback(move |_| picture.redraw());
    }
    let mut by_cell = form.check(168, 192, "Apply Style on a Cell by Cell Basis", true);
    by_cell.deactivate();
    form.note(188, 212, 284, 18, "(Style will not update if table size changes)");
    let mut clear = form.check(168, 230, "Clear Current Table Settings Before Applying", false);
    if !here {
        clear.deactivate();
    }
    form.run_as(254, Some("Apply"), "Close").then(|| (usize::try_from(list.value() - 2).ok(), clear.value()))
}

/// WP's Endnote Placement dialog: whether the numbers begin again.
pub fn endnote_placement() -> Option<bool> {
    let form = Form::new("Endnote Placement", 320, 110);
    let rows = [(6, 8, "Insert Endnotes at Insertion Point"), (6, 34, "Insert Endnotes at Insertion Point and Restart Numbering")];
    let kind = form.radios(&rows, 0);
    form.run(62).then(|| kind.chosen() == 1)
}

/// What the Sort dialog asks for.
pub struct SortRequest {
    pub input: Option<PathBuf>,
    pub output: Option<PathBuf>,
    pub options: SortOptions,
    /// Only take the records of *Select Records*, in their order.
    pub select_only: bool,
}

/// WP's Sort dialog. `in_table`: the cursor is in a table, `merge`: the document is a data file.
pub fn sort(in_table: bool, merge: bool) -> Option<SortRequest> {
    const MOST: usize = 9;
    let keys = Rc::new(RefCell::new(vec![SortKey::default()]));
    let form = Form::new("Sort", 484, 470);
    let input = form.text(72, 8, 370, "Input File:", "<Current Document>");
    let output = form.text(72, 40, 370, "Output File:", "<Current Document>");
    for (y, f) in [(8, input.clone()), (40, output.clone())] {
        let (mut b, mut f) = (form.file_button(450, y), f);
        b.set_callback(move |_| {
            if let Some(p) = dialogs::open_file_dialog() {
                f.set_value(&p.to_string_lossy());
            }
        });
    }
    form.frame(6, 90, 472, 28, "Sort By:");
    let rows = [(12, 93, "Line"), (100, 93, "Paragraph"), (196, 93, "Merge Record"), (306, 93, "Table Row"), (396, 93, "Column")];
    let by = form.radios(&rows, if in_table { 3 } else if merge { 2 } else { 0 });
    by.enable(3, in_table);
    by.enable(4, false);
    form.frame(6, 140, 472, 210, "Key Definitions:");
    for (x, title) in [(12, "Key"), (60, "Type"), (160, "Sort Order"), (270, "Field"), (316, "Line"), (362, "Word")] {
        form.note(x, 142, 80, 16, title);
    }
    struct KeyRow {
        name: Frame,
        kind: Choice,
        order: Choice,
        numbers: [IntInput; 3],
    }
    let lines: Vec<KeyRow> = (0..MOST)
        .map(|i| {
            let y = 160 + 18 * i as i32;
            let mut name = Frame::new(12, y, 40, 18, None).with_label(&(i + 1).to_string());
            name.set_align(Align::Left | Align::Inside);
            name.set_label_size(PX);
            let small = |mut c: Choice| {
                c.set_size(c.w(), 18);
                c
            };
            let number = |x: i32| {
                let mut f = form.number(x, y, 38, "", 1);
                f.set_size(38, 18);
                f
            };
            KeyRow {
                name,
                kind: small(form.choice(60, y, 90, "", &["Alpha", "Numeric"], 0)),
                order: small(form.choice(160, y, 100, "", &["Ascending", "Descending"], 0)),
                numbers: [number(270), number(316), number(362)],
            }
        })
        .collect();
    let lines = Rc::new(lines);
    let uppercase = form.check(12, 324, "Uppercase First", false);
    let mut add = form.button(132, 324, 64, "Add Key");
    let mut insert = form.button(204, 324, 72, "Insert Key");
    let mut delete = form.button(284, 324, 72, "Delete Key");
    let read = {
        let (keys, lines) = (Rc::clone(&keys), Rc::clone(&lines));
        Rc::new(move || {
            for (k, row) in keys.borrow_mut().iter_mut().zip(lines.iter()) {
                let n = |i: usize| whole(&row.numbers[i], -999, 999, 1);
                *k = SortKey {
                    key_type: if row.kind.value() == 1 { SortKeyType::Numeric } else { SortKeyType::Alpha },
                    order: if row.order.value() == 1 { SortOrder::Descending } else { SortOrder::Ascending },
                    field: n(0).max(1) as usize,
                    line: n(1).max(1) as usize,
                    word: if n(2) == 0 { 1 } else { n(2) as i32 },
                };
            }
        })
    };
    let show = {
        let (keys, lines, delete, add, insert) = (Rc::clone(&keys), Rc::clone(&lines), delete.clone(), add.clone(), insert.clone());
        Rc::new(move || {
            let keys = keys.borrow();
            for (i, row) in lines.iter().enumerate() {
                let k = keys.get(i);
                let set = |w: &mut dyn FnMut(bool)| w(k.is_some());
                set(&mut |on| if on { row.name.clone().show() } else { row.name.clone().hide() });
                set(&mut |on| if on { row.kind.clone().show() } else { row.kind.clone().hide() });
                set(&mut |on| if on { row.order.clone().show() } else { row.order.clone().hide() });
                for f in &row.numbers {
                    set(&mut |on| if on { f.clone().show() } else { f.clone().hide() });
                }
                let Some(k) = k else { continue };
                row.kind.clone().set_value(i32::from(k.key_type == SortKeyType::Numeric));
                row.order.clone().set_value(i32::from(k.order == SortOrder::Descending));
                for (f, n) in row.numbers.iter().zip([k.field as i64, k.line as i64, i64::from(k.word)]) {
                    f.clone().set_value(&n.to_string());
                }
            }
            if keys.len() > 1 { delete.clone().activate() } else { delete.clone().deactivate() }
            for b in [&add, &insert] {
                if keys.len() < MOST { b.clone().activate() } else { b.clone().deactivate() }
            }
        })
    };
    show();
    // Which key the insertion and deletion mean: the one with the keyboard, else the first or last.
    let current = {
        let lines = Rc::clone(&lines);
        move || lines.iter().position(|r| r.kind.has_focus() || r.order.has_focus() || r.numbers.iter().any(|n| n.has_focus()))
    };
    for b in [&mut add, &mut insert, &mut delete] {
        b.clear_visible_focus();
    }
    type Change = Box<dyn Fn(&mut Vec<SortKey>, Option<usize>)>;
    let changes: [(&mut Button, Change); 3] = [
        (&mut add, Box::new(|k, _| k.push(SortKey::default()))),
        (&mut insert, Box::new(|k, at| k.insert(at.unwrap_or(0), SortKey::default()))),
        (&mut delete, Box::new(|k, at| _ = k.remove(at.unwrap_or(k.len() - 1).min(k.len() - 1)))),
    ];
    for (b, change) in changes {
        let (keys, read, show, current) = (Rc::clone(&keys), Rc::clone(&read), Rc::clone(&show), current.clone());
        b.set_callback(move |_| {
            read();
            let at = current();
            change(&mut keys.borrow_mut(), at);
            show();
        });
    }
    let select = form.text(100, 360, 374, "Select Records:", "");
    select.clone().set_tooltip("Such as key1=Smith*(key2>100), with the keys from above; * is and, + is or");
    let only = form.check(8, 390, "Select Without Sorting", false);
    let mut view = form.button(190, 390, 104, "View Input File...");
    {
        let input = input.clone();
        let mut b = view.clone();
        b.deactivate();
        let mut f = input.clone();
        f.set_trigger(CallbackTrigger::Changed);
        f.set_callback(move |f| if Path::new(f.value().trim()).is_file() { b.activate() } else { b.deactivate() });
        view.set_callback(move |_| {
            let path = PathBuf::from(input.value().trim());
            let text = std::fs::read(&path).ok().and_then(|b| wp_core::import_document(&b, None, Some(&path), None).ok());
            match text {
                Some((doc, _)) => show_text("View Input File", &doc.plain_text()),
                None => show_error_dialog("The file cannot be read."),
            }
        });
    }
    if !form.run(424) {
        return None;
    }
    read();
    let file = |f: &Input| {
        let t = f.value().trim().to_string();
        (!t.is_empty() && !t.starts_with('<')).then(|| PathBuf::from(t))
    };
    let expression = select.value().trim().to_string();
    let options = SortOptions {
        record_type: [SortRecordType::Line, SortRecordType::Paragraph, SortRecordType::MergeRecord, SortRecordType::TableRow][by.chosen().min(3)],
        keys: keys.borrow().clone(),
        case_sensitive: uppercase.value(),
        select_expr: (!expression.is_empty()).then_some(expression),
        ..SortOptions::default()
    };
    Some(SortRequest { input: file(&input), output: file(&output), options, select_only: only.value() })
}

/// A window with text to read.
pub(crate) fn show_text(title: &str, text: &str) {
    let form = Form::new(title, 560, 420);
    let mut buffer = fltk::text::TextBuffer::default();
    buffer.set_text(text);
    let mut view = fltk::text::TextDisplay::new(6, 6, 548, 356, None);
    view.set_buffer(buffer);
    view.wrap_mode(fltk::text::WrapMode::AtBounds, 0);
    view.set_text_size(PX);
    form.run_close(370);
}

/// The answer of the Repeat dialog: how often, and the number to offer from now on.
pub struct RepeatAnswer {
    pub times: Option<u32>,
    pub default: Option<u32>,
}

/// WP's Repeat dialog.
pub fn repeat(now: u32) -> RepeatAnswer {
    let form = Form::new("Repeat", 270, 126);
    let n = form.spin(210, 10, 50, "Number of Times to Repeat Next Action:", now.into(), (1, 9999));
    let keep = Rc::new(Cell::new(None));
    let mut default = form.button(92, 44, 86, "Use as Default");
    {
        let (keep, n) = (Rc::clone(&keep), n.clone());
        default.set_callback(move |_| keep.set(Some(whole(&n, 1, 9999, now.into()) as u32)));
    }
    let ok = form.run(76);
    RepeatAnswer { times: ok.then(|| whole(&n, 1, 9999, now.into()) as u32), default: keep.get() }
}
