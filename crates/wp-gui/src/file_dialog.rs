//! WP 8.1's Open and Save As dialogs and its File Manager, which are one dialog with other
//! buttons (docs/re/34-wp-dialogs.md, docs/re/41-file-menu.md).

use crate::dialogs::{button_dialog, show_error_dialog};
use crate::file_tools::{self as tools, Search};
use crate::format_forms::Form;
use crate::part_dialogs::help_button;
use fltk::app;
use fltk::browser::HoldBrowser;
use fltk::button::{Button, CheckButton, ReturnButton};
use fltk::enums::{Align, CallbackTrigger, Font, FrameType, Shortcut};
use fltk::frame::Frame;
use fltk::group::Group;
use fltk::input::Input;
use fltk::menu::{Choice, MenuBar, MenuFlag};
use fltk::prelude::*;
use fltk::text::{TextBuffer, TextDisplay, WrapMode};
use fltk::window::Window;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wp_core::DocumentFormat as Format;

const PX: i32 = 11;

/// The File Format list of Save As: names of WP's list in its order, then those WP had not.
const SAVE_FORMATS: [(&str, Format, &str); 14] = [
    ("WordPerfect 6.x/7/8", Format::Wpd68, "wpd"),
    ("WordPerfect 5.1/5.2", Format::Wp51, "wp"),
    ("WordPerfect 5.0", Format::Wp50, "wp"),
    ("WordPerfect 4.2", Format::Wp42, "wp"),
    ("ASCII Delimited Text", Format::AsciiDelimited, "csv"),
    ("ASCII Generic Word Processor", Format::AsciiGeneric, "txt"),
    ("ASCII Text", Format::AsciiText, "txt"),
    ("ISO Latin Generic Word Processor", Format::LatinGeneric, "txt"),
    ("ISO Latin Text", Format::LatinText, "txt"),
    ("Rich Text Format (RTF)", Format::Rtf, "rtf"),
    ("Microsoft Word 2007 and later (docx)", Format::Docx, "docx"),
    ("HTML", Format::Html, "html"),
    ("Unicode Text (UTF-8)", Format::PlainText, "txt"),
    ("WordPerfect 7/8 in a compound file", Format::WpdOle2, "wpd"),
];

/// What Save As answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveTarget {
    pub path: PathBuf,
    /// The format of the list, if it was chosen there; else the name decides.
    pub format: Option<Format>,
    /// "Save with Password" is marked.
    pub password: bool,
}

/// What a File Manager or Open dialog answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    Open(PathBuf),
    /// Files > Print File(s)...
    Print(PathBuf),
    /// Files > Corel Versions: Save, or History.
    SaveVersion(PathBuf),
    Versions(PathBuf),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Open,
    Save,
    Manage,
    /// Insert > File.
    Insert,
    /// Insert > Graphics > From File.
    Image,
    /// A file for a field or a command that only reads it.
    Choose,
    /// A directory for a field.
    Directory,
}

/// Settings of the dialog that last as long as the program runs.
#[derive(Clone, Default)]
struct Remembered {
    hidden: bool,
    descriptions: bool,
    quicklist: bool,
}

thread_local! {
    static REMEMBERED: RefCell<Remembered> = RefCell::default();
}

/// The parts of the dialog that change while it is open.
struct Browser {
    dir: PathBuf,
    /// What a search found in the directory; `None` shows all of it.
    found: Option<Vec<String>>,
    now: Remembered,
    names: Vec<String>,
    quick: Vec<(PathBuf, String)>,
    files: HoldBrowser,
    dirs: HoldBrowser,
    quicklist: HoldBrowser,
    label: Frame,
    counts: Frame,
    heading: Frame,
    field: Input,
}

type Shared = Rc<RefCell<Browser>>;

fn heading(x: i32, y: i32, w: i32, text: &str) -> Frame {
    let mut f = Frame::new(x, y, w, 16, None).with_label(text);
    f.set_align(Align::Left | Align::Inside);
    f.set_label_font(Font::HelveticaBold);
    f.set_label_size(PX);
    f
}

fn list(x: i32, y: i32, w: i32, h: i32) -> HoldBrowser {
    let mut b = HoldBrowser::new(x, y, w, h, "");
    b.set_text_size(PX);
    // No letter of a name is a code of the list.
    b.set_format_char('\u{1}');
    b
}

fn button(x: i32, y: i32, w: i32, h: i32, label: &str) -> Button {
    let mut b = Button::new(x, y, w, h, None).with_label(label);
    b.set_label_size(PX);
    b
}

impl Browser {
    fn refresh(&mut self) {
        let listing = tools::list_dir(&self.dir, self.now.hidden);
        self.names = match &self.found {
            Some(found) => listing.files.iter().filter(|n| found.contains(n)).cloned().collect(),
            None => listing.files.clone(),
        };
        self.files.clear();
        for (i, n) in self.names.iter().enumerate() {
            let about = if self.now.descriptions && i < 400 { tools::descriptive_name(&self.dir.join(n)) } else { None };
            self.files.add(&about.map_or_else(|| n.clone(), |d| format!("{n}   {d}")));
        }
        self.dirs.clear();
        self.dirs.add(".  Current");
        self.dirs.add("..  Parent");
        listing.dirs.iter().for_each(|d| self.dirs.add(d));
        let mut shown = self.dir.display().to_string();
        if !shown.ends_with(['/', '\\']) {
            shown.push('/');
        }
        self.label.set_label(&shown.replace('@', "@@"));
        self.heading.set_label(if self.found.is_some() { "File List (Search Results)" } else { "File List (Regular Mode)" });
        self.counts.set_label(&format!("Files: {}     Dirs: {}     Usage: {} Bytes", self.names.len(), listing.dirs.len() + 2, listing.bytes));
        self.quicklist.clear();
        for (path, name) in &self.quick {
            self.quicklist.add(if name.is_empty() { path.to_str().unwrap_or("") } else { name });
        }
    }

    fn go(&mut self, to: PathBuf) {
        self.dir = to.canonicalize().unwrap_or(to);
        self.found = None;
        self.refresh();
    }

    /// The file marked in the list.
    fn chosen(&self) -> Option<PathBuf> {
        let at = usize::try_from(self.files.value() - 1).ok()?;
        self.names.get(at).map(|n| self.dir.join(n))
    }
}

/// The QuickList as the preferences keep it.
pub fn quicklist_of(text: &str) -> Vec<(PathBuf, String)> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split_once('|').map_or((l.into(), String::new()), |(p, d)| (p.into(), d.to_string())))
        .collect()
}

fn quicklist_text(all: &[(PathBuf, String)]) -> String {
    all.iter().map(|(p, d)| format!("{}|{d}", p.display())).collect::<Vec<_>>().join("\n")
}

/// Ask for one line of text, as the small dialogs of WP's Files menu do.
fn ask(title: &str, question: &str, value: &str) -> Option<String> {
    let f = Form::new(title, 300, 120);
    f.note(10, 8, 280, 18, question);
    let field = f.text(10, 30, 280, "", value);
    let _ = field.clone().take_focus();
    f.run(66).then(|| field.value()).filter(|v| !v.trim().is_empty())
}

/// Ask before a file is written over; `false` leaves it.
pub(crate) fn may_replace(path: &Path) -> bool {
    let msg = format!("{} already exists.\nReplace it?", path.display());
    button_dialog("Confirm Replace", &msg, ["&No", "&Yes"]) == Some(1)
}

fn copy_or_move(b: &Shared, moving: bool) {
    let Some(from) = b.borrow().chosen() else { return no_file() };
    let name = from.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (title, verb) = if moving { ("Move/Rename", "Move") } else { ("Copy", "Copy") };
    let Some(to) = ask(title, &format!("{verb} \"{name}\" file to:"), &name) else { return };
    let to = tools::destination(&from, &tools::typed_path(&b.borrow().dir, &to));
    if to == from {
        return;
    }
    let result = if tools::same(&from, &to) {
        // Another way to the same file, or its name in letters of another case.
        if moving { tools::rename(&from, &to) } else { Err(format!("{} is the same file", to.display())) }
    } else if to.is_file() {
        if !may_replace(&to) {
            return;
        }
        // The new file is whole before the old one goes.
        let between = to.with_file_name(format!(".{}.wx{}", to.file_name().unwrap_or_default().to_string_lossy(), std::process::id()));
        tools::copy(&from, &between)
            .and_then(|()| std::fs::rename(&between, &to).map_err(|e| format!("{}: {e}", to.display())))
            .and_then(|()| if moving { tools::delete(&from) } else { Ok(()) })
    } else if moving {
        tools::rename(&from, &to)
    } else {
        tools::copy(&from, &to)
    };
    if let Err(e) = result {
        show_error_dialog(&e);
    }
    b.borrow_mut().refresh();
}

fn no_file() {
    show_error_dialog("Mark a file in the list first.");
}

fn delete(b: &Shared) {
    let Some(path) = b.borrow().chosen() else { return no_file() };
    if button_dialog("Delete", &format!("Delete {}?", path.display()), ["&No", "&Yes"]) == Some(1) {
        if let Err(e) = tools::delete(&path) {
            show_error_dialog(&e);
        }
        b.borrow_mut().refresh();
    }
}

/// Change Mode: who may read, write and run the file, with the mode as letters and in octal.
fn change_mode(b: &Shared) {
    let Some(path) = b.borrow().chosen() else { return no_file() };
    let Some(mode) = tools::mode(&path) else {
        return show_error_dialog("This system keeps no such modes for files.");
    };
    let f = Form::new("Change Mode", 230, 200);
    f.note(10, 6, 210, 18, &path.file_name().unwrap_or_default().to_string_lossy());
    let mut boxes = Vec::new();
    for (c, title) in ["User", "Group", "Other"].iter().enumerate() {
        let x = 8 + 72 * c as i32;
        f.frame(x, 44, 68, 74, title);
        for (r, what) in ["Read", "Write", "Execute"].iter().enumerate() {
            let bit = 8 - (3 * c + r);
            let mut k = f.check(x + 2, 46 + 23 * r as i32, what, mode >> bit & 1 != 0);
            k.set_size(64, 22);
            boxes.push((bit, k));
        }
    }
    let mut shown = Frame::new(10, 124, 210, 18, None).with_label(&format!("Mode String: {}    Octal: {mode:03o}", tools::mode_string(mode)));
    shown.set_label_size(12);
    let value = {
        let boxes = boxes.clone();
        move || boxes.iter().map(|(bit, k)| u32::from(k.value()) << bit).sum::<u32>()
    };
    for (_, k) in &mut boxes {
        let (mut shown, value) = (shown.clone(), value.clone());
        k.set_callback(move |_| {
            let m = value();
            shown.set_label(&format!("Mode String: {}    Octal: {m:03o}", tools::mode_string(m)));
        });
    }
    if f.run(150) && value() != mode {
        if let Err(e) = tools::set_mode(&path, value()) {
            show_error_dialog(&e);
        }
    }
}

fn other_directory(b: &Shared) {
    let now = b.borrow().dir.display().to_string();
    if let Some(to) = ask("Other Directory", "Default Directory:", &now) {
        let to = tools::typed_path(Path::new(&now), &to);
        if to.is_dir() {
            b.borrow_mut().go(to);
        } else {
            show_error_dialog(&format!("Directory not found -- {}", to.display()));
        }
    }
}

fn create_directory(b: &Shared) {
    if let Some(name) = ask("Create Directory", "New Directory:", "") {
        let path = tools::typed_path(&b.borrow().dir, &name);
        if let Err(e) = std::fs::create_dir(&path) {
            show_error_dialog(&format!("{}: {e}", path.display()));
        }
        b.borrow_mut().refresh();
    }
}

/// Search > First Page or Entire Document: only files with the words stay in the list.
fn search_words(b: &Shared, first_page: bool) {
    let Some(words) = ask(if first_page { "First Page" } else { "Entire Document" }, "Word Pattern:", "") else { return };
    let mut b = b.borrow_mut();
    let dir = b.dir.clone();
    b.found = None;
    b.refresh();
    let hits = b.names.iter().filter(|n| tools::holds_words(&dir.join(n), &words, first_page)).cloned().collect();
    b.found = Some(hits);
    b.refresh();
}

/// WP's QuickFinder (528 x 249), without its index: it reads the files themselves. The chosen file.
pub fn quickfinder(dir: &Path) -> Option<PathBuf> {
    let mut win = Window::default().with_size(528, 420).with_label("QuickFinder");
    win.make_modal(true);
    let label = |x, y, text: &str| heading(x, y, 130, text);
    let _ = (label(10, 8, "File Pattern:"), label(10, 36, "Search For:"), label(10, 64, "Search In:"));
    let field = |y: i32, value: &str| {
        let mut f = Input::new(110, y, 300, 22, "");
        f.set_text_size(PX);
        f.set_value(value);
        f
    };
    let (names, words, folder) = (field(6, "*"), field(34, ""), field(62, &dir.display().to_string()));
    let mut place = Choice::new(110, 90, 160, 22, "");
    place.add_choice("Directory|Subtree");
    place.set_value(1);
    let mut days = fltk::input::IntInput::new(340, 90, 70, 22, "Last days:");
    days.set_value("0");
    days.set_tooltip("Only files changed in so many days; 0 for all");
    let mut only = CheckButton::new(108, 116, 240, 22, "WordPerfect Documents Only");
    for w in [&mut place as &mut dyn LabelSize, &mut days, &mut only] {
        w.small();
    }
    let mut results = list(10, 144, 508, 226);
    let mut state = Frame::new(110, 380, 250, 26, "");
    state.set_label_size(PX);
    let mut go = ReturnButton::new(430, 6, 88, 26, "Find");
    let mut open = Button::new(10, 380, 88, 28, "Open");
    let mut close = Button::new(370, 380, 70, 28, "Close");
    let _help = help_button(450, 380, 68, 28);
    win.end();
    let found: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
    let chosen: Rc<RefCell<Option<PathBuf>>> = Rc::default();
    {
        let (found, mut results, mut state) = (found.clone(), results.clone(), state.clone());
        go.set_callback(move |_| {
            state.set_label("Searching...");
            app::flush();
            let hits = tools::find(&Search {
                folder: PathBuf::from(folder.value()),
                subfolders: place.value() == 1,
                names: names.value(),
                words: words.value(),
                days: days.value().parse().unwrap_or(0),
                documents_only: only.value(),
            });
            results.clear();
            hits.iter().for_each(|p| results.add(&p.display().to_string()));
            state.set_label(&format!("{} files found", hits.len()));
            *found.borrow_mut() = hits;
        });
    }
    let take = {
        let (found, chosen, results, win) = (found.clone(), chosen.clone(), results.clone(), win.clone());
        move || {
            let at = usize::try_from(results.value() - 1).ok();
            if let Some(p) = at.and_then(|i| found.borrow().get(i).cloned()) {
                *chosen.borrow_mut() = Some(p);
                win.clone().hide();
            }
        }
    };
    {
        let take = take.clone();
        open.set_callback(move |_| take());
    }
    results.set_callback(move |_| {
        if app::event_clicks() {
            take();
        }
    });
    {
        let mut w = win.clone();
        close.set_callback(move |_| w.hide());
    }
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    let out = chosen.borrow().clone();
    out
}

trait LabelSize {
    fn small(&mut self);
}
impl<W: WidgetExt> LabelSize for W {
    fn small(&mut self) {
        self.set_label_size(PX);
    }
}

/// WP's viewer (489 x 396): the text of the marked file, and what kind of file it is.
fn open_viewer(b: &Shared) {
    let Some(path) = b.borrow().chosen() else { return no_file() };
    let (shown, format) = match tools::view(&path) {
        Ok(v) => v,
        Err(e) => return show_error_dialog(&e),
    };
    let mut win = Window::default().with_size(489, 396).with_label("Viewer");
    win.make_modal(true);
    let mut buffer = TextBuffer::default();
    buffer.set_text(&shown);
    let about = format!("{}   {format}", path.file_name().unwrap_or_default().to_string_lossy());
    heading(8, 4, 473, &about.replace('@', "@@"));
    let mut text = TextDisplay::new(8, 24, 473, 324, "");
    text.set_buffer(buffer);
    text.set_text_size(12);
    text.wrap_mode(WrapMode::AtBounds, 0);
    let mut wrap = CheckButton::new(8, 358, 110, 24, "Word Wrap On");
    wrap.set_value(true);
    wrap.set_label_size(PX);
    wrap.set_callback(move |c| text.wrap_mode(if c.value() { WrapMode::AtBounds } else { WrapMode::None }, 0));
    let mut close = button(330, 358, 70, 26, "Close");
    let _help = help_button(411, 358, 70, 26);
    win.end();
    {
        let mut w = win.clone();
        close.set_callback(move |_| w.hide());
    }
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
}

/// What the File Manager shows of files, and the QuickList.
fn manager_setup(b: &Shared) -> Option<String> {
    let f = Form::new("File Manager Setup", 398, 330);
    let now = b.borrow().now.clone();
    f.frame(8, 20, 382, 76, "List Options");
    let names = f.check(14, 24, "Show WP Descriptive Names", now.descriptions);
    let hidden = f.check(14, 46, "Show Dot Files", now.hidden);
    let quick = f.check(14, 68, "QuickList", now.quicklist);
    f.frame(8, 116, 382, 150, "QuickList");
    f.note(14, 120, 370, 18, "One directory in a line, its name behind a bar: /home/me/letters|Letters");
    let mut text = fltk::input::MultilineInput::new(14, 142, 370, 116, "");
    text.set_text_size(12);
    text.set_value(&quicklist_text(&b.borrow().quick));
    if !f.run(276) {
        return None;
    }
    let mut b = b.borrow_mut();
    (b.now.descriptions, b.now.hidden, b.now.quicklist) = (names.value(), hidden.value(), quick.value());
    b.quick = quicklist_of(&text.value());
    b.refresh();
    Some(quicklist_text(&b.quick))
}

enum Answer {
    Nothing,
    File(PathBuf, Option<usize>, bool),
    Picked(Picked),
}

struct Shown {
    answer: Answer,
    /// The new QuickList, if it was changed.
    quicklist: Option<String>,
}

fn show(kind: Kind, start: &Path, preset: &str, quick: &str) -> Shown {
    let save = kind == Kind::Save;
    let title = match kind {
        Kind::Open => "Open",
        Kind::Save => "Save As",
        Kind::Manage => "File Manager",
        Kind::Insert => "Insert File",
        Kind::Choose => "File Browser",
        Kind::Image => "Insert Image",
        Kind::Directory => "Select Directory",
    };
    let image = kind == Kind::Image;
    let h = if save || image { 523 } else { 462 };
    let mut win = Window::default().with_size(505, h).with_label(title);
    win.make_modal(true);
    let mut menu = MenuBar::new(0, 0, 505, 26, "");
    menu.set_frame(FrameType::UpBox);

    heading(12, 36, 200, if save { "Filename/Current Selection:" } else { "Current Selection:" });
    let mut name = Input::new(12, 56, 230, 22, "");
    name.set_text_size(PX);
    name.set_value(preset);
    heading(262, 36, 200, "Current Directory:");
    let mut label = Frame::new(262, 56, 232, 22, "");
    label.set_align(Align::Left | Align::Inside | Align::Clip);
    label.set_label_size(PX);
    let files_heading = heading(12, 94, 200, "File List (Regular Mode)");
    let mut files = list(12, 110, 232, 186);
    let mut quick_heading = heading(262, 94, 200, "QuickList");
    let mut quicklist = list(262, 110, 232, 84);
    let mut dirs_heading = heading(262, 94, 200, "Directory List");
    let mut dirs = list(262, 110, 232, 186);
    heading(12, 314, 200, "Name Search:");
    let mut search = Input::new(12, 332, 232, 24, "");
    search.set_text_size(PX);
    let mut view = button(262, 334, 40, 22, "View...");
    let mut finder = button(422, 334, 72, 22, "QuickFinder...");
    let mut counts = Frame::new(12, 368, 232, 36, "");
    counts.set_frame(FrameType::EngravedFrame);
    counts.set_label_size(PX);
    let mut toggles = Group::new(262, 368, 232, 36, "");
    toggles.set_frame(FrameType::EngravedFrame);
    let mut show_dirs = CheckButton::new(268, 375, 110, 22, "Directory List");
    show_dirs.set_value(true);
    show_dirs.set_label_size(PX);
    let mut show_quick = CheckButton::new(418, 375, 74, 22, "QuickList");
    show_quick.set_label_size(PX);
    toggles.end();

    let mut format = Choice::new(84, 432, 250, 24, "File Format:");
    format.set_text_size(PX);
    format.set_label_size(PX);
    let mut with_password = CheckButton::new(360, 433, 132, 22, "Save with Password");
    with_password.set_label_size(PX);
    let mut on_disk = CheckButton::new(24, 433, 200, 22, "Image on Disk");
    on_disk.set_label_size(PX);
    if image {
        let mut options = Frame::new(12, 422, 482, 44, "Retrieve Options");
        options.set_frame(FrameType::EngravedFrame);
        options.set_align(Align::TopLeft);
        options.set_label_font(Font::HelveticaBold);
        options.set_label_size(PX);
        format.hide();
        with_password.hide();
    } else {
        on_disk.hide();
    }
    if save {
        let mut options = Frame::new(12, 422, 482, 44, "Save Options");
        options.set_frame(FrameType::EngravedFrame);
        options.set_align(Align::TopLeft);
        options.set_label_font(Font::HelveticaBold);
        options.set_label_size(PX);
        for (label, ..) in SAVE_FORMATS {
            format.add_choice(&label.replace('/', "\\/"));
        }
        format.set_value(0);
        // Only files of WordPerfect 6/7/8 can have a password.
        let mut p = with_password.clone();
        format.set_callback(move |c| {
            if c.value() == 0 {
                p.activate();
            } else {
                p.set_value(false);
                p.deactivate();
            }
        });
    } else {
        format.hide();
        with_password.hide();
    }

    let mut line = Frame::new(0, h - 56, 505, 2, "");
    line.set_frame(FrameType::EngravedFrame);
    let mut ok = ReturnButton::new(12, h - 40, 56, 28, match kind {
        Kind::Open | Kind::Manage => "Open",
        Kind::Insert | Kind::Image => "Insert",
        Kind::Save | Kind::Directory | Kind::Choose => "OK",
    });
    let mut cancel = Button::new(226, h - 38, 56, 26, "Cancel");
    let _help = help_button(446, h - 38, 48, 26);
    for w in [&mut ok as &mut dyn LabelSize, &mut cancel] {
        w.small();
    }

    let b: Shared = Rc::new(RefCell::new(Browser {
        dir: if start.is_dir() { start.to_path_buf() } else { PathBuf::from("/") },
        found: None,
        now: REMEMBERED.with(|r| r.borrow().clone()),
        names: Vec::new(),
        quick: quicklist_of(quick),
        files: files.clone(),
        dirs: dirs.clone(),
        quicklist: quicklist.clone(),
        label,
        counts,
        heading: files_heading,
        field: name.clone(),
    }));
    b.borrow_mut().refresh();
    let result: Rc<RefCell<Answer>> = Rc::new(RefCell::new(Answer::Nothing));
    let changed: Rc<RefCell<Option<String>>> = Rc::default();

    // The right half holds the directories, the QuickList, or both above each other.
    let arrange = {
        let (mut dirs, mut quicklist, mut show_quick, show_dirs) = (dirs.clone(), quicklist.clone(), show_quick.clone(), show_dirs.clone());
        let (b, mut win) = (b.clone(), win.clone());
        move || {
            let quick = b.borrow().now.quicklist;
            show_quick.set_value(quick);
            let both = quick && show_dirs.value();
            quicklist.resize(262, 110, 232, if both { 80 } else { 186 });
            dirs.resize(262, if both { 210 } else { 110 }, 232, if both { 86 } else { 186 });
            dirs_heading.set_pos(262, if both { 194 } else { 94 });
            for (on, list, title) in [(quick, &mut quicklist, &mut quick_heading), (show_dirs.value(), &mut dirs, &mut dirs_heading)] {
                if on {
                    list.show();
                    title.show();
                } else {
                    list.hide();
                    title.hide();
                }
            }
            win.redraw();
        }
    };
    let arrange = Rc::new(RefCell::new(arrange));
    (arrange.borrow_mut())();
    {
        let arrange = arrange.clone();
        let (also, b) = (arrange.clone(), b.clone());
        show_dirs.set_callback(move |_| (also.borrow_mut())());
        show_quick.set_callback(move |c| {
            b.borrow_mut().now.quicklist = c.value();
            (arrange.borrow_mut())();
        });
    }

    // OK with a directory in the field goes there; with a file name it answers.
    let accept: Rc<RefCell<dyn FnMut()>> = {
        let (b, result) = (b.clone(), result.clone());
        let password = if image { on_disk.clone() } else { with_password.clone() };
        let (mut name, format, mut w) = (name.clone(), format.clone(), win.clone());
        Rc::new(RefCell::new(move || {
            let typed = name.value();
            if kind == Kind::Directory {
                let dir = tools::typed_path(&b.borrow().dir, &typed);
                let dir = if typed.trim().is_empty() { b.borrow().dir.clone() } else { dir };
                if !dir.is_dir() {
                    return show_error_dialog(&format!("Directory not found -- {}", dir.display()));
                }
                *result.borrow_mut() = Answer::File(dir, None, false);
                return w.hide();
            }
            if typed.trim().is_empty() {
                return;
            }
            let mut path = tools::typed_path(&b.borrow().dir, &typed);
            if path.is_dir() {
                name.set_value("");
                return b.borrow_mut().go(path);
            }
            let chosen = usize::try_from(format.value()).unwrap_or(0);
            if save {
                if chosen > 0 && path.extension().is_none() {
                    path.set_extension(SAVE_FORMATS[chosen].2);
                }
                if path.exists() && !may_replace(&path) {
                    return;
                }
            } else if !path.is_file() {
                return show_error_dialog(&format!("File not found -- {}", path.display()));
            }
            *result.borrow_mut() = Answer::File(path, (save && chosen > 0).then_some(chosen), password.value());
            w.hide();
        }))
    };
    {
        let accept = accept.clone();
        ok.set_callback(move |_| (accept.borrow_mut())());
        let mut w = win.clone();
        cancel.set_callback(move |_| w.hide());
    }
    {
        // A click names the file, a double click takes it.
        let (accept, b) = (accept.clone(), b.clone());
        files.set_callback(move |_| {
            {
                let mut b = b.borrow_mut();
                let at = usize::try_from(b.files.value() - 1).ok().and_then(|i| b.names.get(i).cloned());
                let Some(n) = at else { return };
                b.field.set_value(&n);
            }
            if app::event_clicks() {
                (accept.borrow_mut())();
            }
        });
    }
    {
        let b = b.clone();
        dirs.set_callback(move |l| {
            if !app::event_clicks() {
                return;
            }
            let here = b.borrow().dir.clone();
            let next = match l.value() {
                0 | 1 => return,
                2 => here.parent().map(Path::to_path_buf).unwrap_or(here),
                _ => here.join(l.selected_text().unwrap_or_default()),
            };
            b.borrow_mut().go(next);
        });
    }
    {
        let b = b.clone();
        quicklist.set_callback(move |l| {
            if app::event_clicks() {
                let to = usize::try_from(l.value() - 1).ok().and_then(|i| b.borrow().quick.get(i).map(|q| q.0.clone()));
                match to {
                    Some(p) if p.is_dir() => b.borrow_mut().go(p),
                    Some(p) => show_error_dialog(&format!("Directory not found -- {}", p.display())),
                    None => {}
                }
            }
        });
    }
    {
        // Name Search: the first file that starts with what is typed.
        let b = b.clone();
        search.set_trigger(CallbackTrigger::Changed);
        search.set_callback(move |s| {
            let typed = s.value().to_lowercase();
            let mut b = b.borrow_mut();
            let hit = b.names.iter().position(|n| !typed.is_empty() && n.to_lowercase().starts_with(&typed));
            if let Some(i) = hit {
                let n = b.names[i].clone();
                b.files.select(i as i32 + 1);
                b.files.middle_line(i as i32 + 1);
                b.field.set_value(&n);
            }
        });
    }
    {
        let b = b.clone();
        view.set_callback(move |_| open_viewer(&b));
    }
    let find = {
        let (b, accept) = (b.clone(), accept.clone());
        move || {
            let dir = b.borrow().dir.clone();
            if let Some(p) = quickfinder(&dir) {
                let mut field = b.borrow().field.clone();
                if let Some(d) = p.parent() {
                    b.borrow_mut().go(d.to_path_buf());
                }
                field.set_value(&p.file_name().unwrap_or_default().to_string_lossy());
                if kind != Kind::Save {
                    (accept.borrow_mut())();
                }
            }
        }
    };
    {
        let find = find.clone();
        finder.set_callback(move |_| find());
    }

    let none = Shortcut::None;
    let mut add = |path: &str, flags: MenuFlag, mut run: Box<dyn FnMut(&Shared)>| {
        let b = b.clone();
        menu.add(path, none, flags, move |_| run(&b));
    };
    let plain = MenuFlag::Normal;
    add("&Files/&Move\\/Rename...", plain, Box::new(|b| copy_or_move(b, true)));
    add("&Files/&Copy...", plain, Box::new(|b| copy_or_move(b, false)));
    add("&Files/&Delete...", plain, Box::new(delete));
    add("&Files/Change M&ode...", MenuFlag::MenuDivider, Box::new(change_mode));
    if matches!(kind, Kind::Open | Kind::Manage) {
        let mut pick = |path: &str, flags: MenuFlag, make: fn(PathBuf) -> Picked| {
            let (result, mut w) = (result.clone(), win.clone());
            add(path, flags, Box::new(move |b| match b.borrow().chosen() {
                Some(p) => {
                    *result.borrow_mut() = Answer::Picked(make(p));
                    w.hide();
                }
                None => no_file(),
            }));
        };
        pick("&Files/&Print File(s)...", plain, Picked::Print);
        pick("&Files/&Versions/&Save...", plain, Picked::SaveVersion);
        pick("&Files/&Versions/&History...", plain, Picked::Versions);
    }
    add("&Files/Other Di&rectory...", plain, Box::new(other_directory));
    add("&Files/Cr&eate Directory...", plain, Box::new(create_directory));
    let checked = |on: bool| if on { MenuFlag::Toggle | MenuFlag::Value } else { MenuFlag::Toggle };
    let now = b.borrow().now.clone();
    add("&Display/Show &File View", plain, Box::new(open_viewer));
    add("&Display/Show &WP Descriptive Names", checked(now.descriptions), Box::new(|b| {
        let mut b = b.borrow_mut();
        b.now.descriptions ^= true;
        b.refresh();
    }));
    add("&Display/Show &Dot Files", checked(now.hidden) | MenuFlag::MenuDivider, Box::new(|b| {
        let mut b = b.borrow_mut();
        b.now.hidden ^= true;
        b.refresh();
    }));
    {
        let (changed, arrange) = (changed.clone(), arrange.clone());
        add("&Display/&Change File Manager Setup...", plain, Box::new(move |b| {
            if let Some(list) = manager_setup(b) {
                *changed.borrow_mut() = Some(list);
                (arrange.borrow_mut())();
            }
        }));
    }
    add("&Search/&QuickFinder...", MenuFlag::MenuDivider, Box::new(move |_| find()));
    add("&Search/&First Page...", plain, Box::new(|b| search_words(b, true)));
    add("&Search/&Entire Document...", plain, Box::new(|b| search_words(b, false)));
    add("&Search/&Undo Search", plain, Box::new(|b| {
        let mut b = b.borrow_mut();
        b.found = None;
        b.refresh();
    }));
    menu.set_text_size(PX);

    let _ = name.take_focus();
    let _ = name.set_position(0);
    let _ = name.set_mark(name.value().len() as i32);
    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
    REMEMBERED.with(|r| r.borrow_mut().clone_from(&b.borrow().now));
    Shown { answer: result.replace(Answer::Nothing), quicklist: changed.take() }
}

fn here() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"))
}

/// Save a QuickList that the dialog changed; set once by the program.
pub type KeepList<'a> = &'a mut dyn FnMut(String);

/// WP's Open dialog (F4), opened on `dir` (the directory of the document in the window) or on
/// the current directory.
pub fn open(dir: Option<&Path>, quick: &str, keep: KeepList) -> Option<Picked> {
    pick(Kind::Open, dir, quick, keep)
}

/// Program > Open Window: a file for a window of its own.
pub fn open_in_window(dir: Option<&Path>) -> Option<PathBuf> {
    one(Kind::Open, dir, "")
}

/// Program > File Manager.
pub fn file_manager(dir: Option<&Path>, quick: &str, keep: KeepList) -> Option<Picked> {
    pick(Kind::Manage, dir, quick, keep)
}

fn pick(kind: Kind, dir: Option<&Path>, quick: &str, keep: KeepList) -> Option<Picked> {
    let cwd = here();
    let shown = show(kind, dir.filter(|d| d.is_dir()).unwrap_or(&cwd), "", quick);
    shown.quicklist.map(keep);
    match shown.answer {
        Answer::File(path, ..) => Some(Picked::Open(path)),
        Answer::Picked(p) => Some(p),
        Answer::Nothing => None,
    }
}

/// Insert > File.
pub fn insert_file(dir: Option<&Path>, quick: &str) -> Option<PathBuf> {
    one(Kind::Insert, dir, quick)
}

/// Insert > Graphics > From File: the file, and whether the picture stays on disk.
pub fn insert_image(dir: Option<&Path>, quick: &str) -> Option<(PathBuf, bool)> {
    let cwd = here();
    match show(Kind::Image, dir.filter(|d| d.is_dir()).unwrap_or(&cwd), "", quick).answer {
        Answer::File(path, _, on_disk) => Some((path, on_disk)),
        _ => None,
    }
}

/// A directory for a field of another dialog.
pub fn choose_directory(dir: Option<&Path>) -> Option<PathBuf> {
    one(Kind::Directory, dir, "")
}

fn one(kind: Kind, dir: Option<&Path>, quick: &str) -> Option<PathBuf> {
    match pick(kind, dir, quick, &mut |_| ()) {
        Some(Picked::Open(p)) => Some(p),
        _ => None,
    }
}

/// A file for a field of another dialog.
pub fn choose_file(dir: Option<&Path>) -> Option<PathBuf> {
    one(Kind::Choose, dir, "")
}

/// A name under which another dialog saves something.
pub fn choose_target(suggested: Option<&Path>) -> Option<PathBuf> {
    save_as(suggested, "", &mut |_| ()).map(|t| t.path)
}

/// WP's Save As dialog (F3), opened on the directory and name of `suggested`.
pub fn save_as(suggested: Option<&Path>, quick: &str, keep: KeepList) -> Option<SaveTarget> {
    let dir = suggested.and_then(Path::parent).filter(|d| d.is_dir()).map(Path::to_path_buf).unwrap_or_else(here);
    let name = suggested.and_then(Path::file_name).and_then(|n| n.to_str()).unwrap_or("");
    let shown = show(Kind::Save, &dir, name, quick);
    shown.quicklist.map(keep);
    match shown.answer {
        Answer::File(path, format, password) => Some(SaveTarget { path, format: format.map(|i| SAVE_FORMATS[i].1), password }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_of_the_list_can_be_written() {
        for (name, format, ext) in SAVE_FORMATS {
            assert!(format.is_written(), "{name}");
            assert!(Format::from_name(ext).is_some() || ext == "wp", "{name}");
        }
    }

    #[test]
    fn the_quicklist_comes_back() {
        let all = quicklist_of("/a/b|Letters\n/c\n\n");
        assert_eq!(all, [(PathBuf::from("/a/b"), "Letters".to_string()), ("/c".into(), String::new())]);
        assert_eq!(quicklist_of(&quicklist_text(&all)), all);
    }
}
