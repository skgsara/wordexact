//! The Help menu: our own pages from `docs/user/`, built into the program.
//!
//! As in WP 8.1, help is a window of its own with Contents, Search, History and Back. F1 opens it;
//! in a dialog, F1 and the Help button open the page about that dialog (docs/re/35-help.md).
//! The pages are Markdown, of which [`render`] knows the part they use.

use fltk::app;
use fltk::browser::HoldBrowser;
use fltk::button::{Button, ReturnButton};
use fltk::enums::{CallbackTrigger, Color, Cursor, Event, Font, FrameType, Key};
use fltk::frame::Frame;
use fltk::input::Input;
use fltk::menu::MenuButton;
use fltk::prelude::*;
use fltk::text::{PositionType, StyleTableEntryExt, TextAttr, TextBuffer, TextDisplay, WrapMode};
use fltk::window::Window;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

pub const PROJECT_PAGE: &str = "https://github.com/skgsara/wordexact";
pub const CONTENTS: &str = "index.md";
pub const MACROS: &str = "macros.md";

/// Every page: its file name, which is what links use, and its text.
const PAGES: [(&str, &str); 18] = [
    ("index.md", include_str!("../../../docs/user/index.md")),
    ("first-steps.md", include_str!("../../../docs/user/first-steps.md")),
    ("how-do-i.md", include_str!("../../../docs/user/how-do-i.md")),
    ("reveal-codes.md", include_str!("../../../docs/user/reveal-codes.md")),
    ("keys.md", include_str!("../../../docs/user/keys.md")),
    ("file.md", include_str!("../../../docs/user/file.md")),
    ("edit.md", include_str!("../../../docs/user/edit.md")),
    ("view.md", include_str!("../../../docs/user/view.md")),
    ("insert.md", include_str!("../../../docs/user/insert.md")),
    ("format.md", include_str!("../../../docs/user/format.md")),
    ("tools.md", include_str!("../../../docs/user/tools.md")),
    ("window.md", include_str!("../../../docs/user/window.md")),
    ("help.md", include_str!("../../../docs/user/help.md")),
    ("macros.md", include_str!("../../../docs/user/macros.md")),
    ("macro-commands.md", include_str!("../../../docs/user/macro-commands.md")),
    ("files.md", include_str!("../../../docs/user/files.md")),
    ("command-line.md", include_str!("../../../docs/user/command-line.md")),
    ("limits.md", include_str!("../../../docs/user/limits.md")),
];

fn pages() -> impl Iterator<Item = (&'static str, &'static str)> {
    PAGES.into_iter()
}

/// Letters of the style buffer, in the order of the table in [`styles`].
const TEXT: char = 'A';
const TITLE: char = 'B';
const HEADING: char = 'C';
const BOLD: char = 'D';
const LINK: char = 'E';
const CODE: char = 'F';
const CODE_BOLD: char = 'G';

fn styles() -> Vec<StyleTableEntryExt> {
    let style = |color, font, size, attr| StyleTableEntryExt {
        color,
        font,
        size,
        attr,
        bgcolor: Color::White,
    };
    let (black, blue) = (Color::Black, Color::from_rgb(0, 0, 160));
    vec![
        style(black, Font::Helvetica, 13, TextAttr::None),
        style(blue, Font::HelveticaBold, 18, TextAttr::None),
        style(blue, Font::HelveticaBold, 14, TextAttr::None),
        style(black, Font::HelveticaBold, 13, TextAttr::None),
        style(Color::from_rgb(0, 110, 0), Font::Helvetica, 13, TextAttr::Underline),
        style(black, Font::Courier, 12, TextAttr::None),
        style(black, Font::CourierBold, 12, TextAttr::None),
    ]
}

/// A page as the window shows it.
#[derive(Default)]
struct Rendered {
    text: String,
    /// One letter for every byte of `text`.
    style: String,
    links: Vec<(Range<usize>, String)>,
    /// Where each heading starts, by the name links give it.
    anchors: HashMap<String, usize>,
}

impl Rendered {
    fn push(&mut self, text: &str, style: char) {
        self.text.push_str(text);
        self.style.extend(std::iter::repeat_n(style, text.len()));
    }

    /// Text with `**bold**`, `` `code` `` and `[links](page.md)`.
    fn push_inline(&mut self, mut text: &str, plain: char) {
        while let Some(at) = text.find(['*', '`', '[']) {
            self.push(&text[..at], plain);
            text = &text[at..];
            let marked = |mark: &str| {
                let rest = text.strip_prefix(mark)?;
                let end = rest.find(mark)?;
                Some((&rest[..end], &rest[end + mark.len()..]))
            };
            if let Some((bold, rest)) = marked("**") {
                // Code names such as [HRt] stand inside; nothing else is nested.
                self.push(bold, BOLD);
                text = rest;
            } else if let Some((code, rest)) = marked("`") {
                self.push(code, CODE);
                text = rest;
            } else if let Some((label, target, rest)) = link(text) {
                let start = self.text.len();
                self.push(label, LINK);
                self.links.push((start..self.text.len(), target.to_string()));
                text = rest;
            } else {
                self.push(&text[..1], plain);
                text = &text[1..];
            }
        }
        self.push(text, plain);
    }

    /// A table in columns of a fixed-pitch font; the last column may be long.
    fn push_table(&mut self, rows: &[Vec<&str>]) {
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        let width = |c: usize| {
            rows.iter().filter_map(|r| r.get(c)).map(|t| t.chars().count()).max().unwrap_or(0)
        };
        for (i, row) in rows.iter().enumerate() {
            let style = if i == 0 { CODE_BOLD } else { CODE };
            let mut line = String::from(" ");
            for (c, cell) in row.iter().enumerate() {
                line.push_str(cell);
                if c + 1 < columns {
                    line.extend(std::iter::repeat_n(' ', width(c) + 2 - cell.chars().count()));
                }
            }
            self.push(line.trim_end(), style);
            self.push("\n", style);
        }
        self.push("\n", TEXT);
    }
}

/// `[label](target)rest`.
fn link(text: &str) -> Option<(&str, &str, &str)> {
    let (label, rest) = text.strip_prefix('[')?.split_once("](")?;
    let (target, rest) = rest.split_once(')')?;
    (!label.contains(['[', '\n'])).then_some((label, target, rest))
}

/// The name of a heading in links: small letters, `-` for spaces, no other signs (as GitHub does).
fn anchor(heading: &str) -> String {
    heading
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c.to_ascii_lowercase()),
            _ => None,
        })
        .collect()
}

fn render(source: &str) -> Rendered {
    let mut out = Rendered::default();
    let mut table: Vec<Vec<&str>> = Vec::new();
    let mut in_code = false;
    for line in source.lines() {
        if let Some(row) = line.strip_prefix('|').filter(|_| !in_code) {
            if !row.starts_with("---") {
                table.push(row.trim_end_matches('|').split('|').map(str::trim).collect());
            }
            continue;
        }
        if !table.is_empty() {
            out.push_table(&std::mem::take(&mut table));
        }
        if line.starts_with("```") {
            in_code = !in_code;
        } else if in_code {
            out.push(&format!("    {line}\n"), CODE);
        } else if line.starts_with("<!--") {
        } else if let Some(title) = line.strip_prefix("# ") {
            out.push(title, TITLE);
            out.push("\n", TITLE);
        } else if let Some(heading) = line.strip_prefix("## ") {
            out.anchors.insert(anchor(heading), out.text.len());
            out.push(heading, HEADING);
            out.push("\n", HEADING);
        } else if let Some(item) = line.strip_prefix("- ") {
            out.push("  \u{2022} ", TEXT);
            out.push_inline(item, TEXT);
            out.push("\n", TEXT);
        } else if !(line.is_empty() && (out.text.ends_with("\n\n") || out.style.ends_with(HEADING))) {
            out.push_inline(line, TEXT);
            out.push("\n", TEXT);
        }
    }
    if !table.is_empty() {
        out.push_table(&table);
    }
    out
}

/// A part of a page that can be looked up.
#[derive(Debug, Clone, PartialEq)]
struct Topic {
    heading: &'static str,
    /// `file.md` or `file.md#heading`.
    target: String,
    /// The words this part is listed under, and the names of the dialogs it is about.
    index: Vec<&'static str>,
    body: &'static str,
}

fn topics() -> Vec<Topic> {
    let mut out: Vec<Topic> = Vec::new();
    for (file, source) in pages() {
        let mut starts: Vec<usize> = vec![0];
        starts.extend(source.match_indices("\n## ").map(|(i, _)| i + 1));
        starts.push(source.len());
        for part in starts.windows(2) {
            let body = &source[part[0]..part[1]];
            let heading = body.lines().next().unwrap_or("").trim_start_matches(['#', ' ']);
            let index = body
                .lines()
                .nth(1)
                .and_then(|l| l.strip_prefix("<!-- index: ")?.strip_suffix(" -->"))
                .map(|l| l.split("; ").collect())
                .unwrap_or_default();
            let target = if part[0] == 0 { file.into() } else { format!("{file}#{}", anchor(heading)) };
            out.push(Topic { heading, target, index, body });
        }
    }
    out
}

/// The index, in the order of the alphabet: a word and where it leads.
fn index() -> Vec<(&'static str, String)> {
    let mut all: Vec<(&'static str, String)> = topics()
        .into_iter()
        .flat_map(|t| t.index.clone().into_iter().map(move |w| (w, t.target.clone())))
        .collect();
    all.sort_by_key(|(w, _)| w.to_lowercase());
    all
}

/// The page about a dialog, by the title of its window.
pub fn topic_for_dialog(title: &str) -> String {
    let title = title.trim().trim_end_matches("...").to_lowercase();
    let index = index();
    let exact = index.iter().find(|(w, _)| w.to_lowercase() == title);
    // "Header A", "Edit Footnote 3": the longest entry the title begins with.
    let close = || {
        index
            .iter()
            .filter(|(w, _)| w.len() > 3 && title.starts_with(&w.to_lowercase()))
            .max_by_key(|(w, _)| w.len())
    };
    exact.or_else(close).map_or(CONTENTS.to_string(), |(_, target)| target.clone())
}

/// What is on the screen, and how it was reached.
struct HelpWindow {
    win: Window,
    view: TextDisplay,
    back: Button,
    modal: bool,
    page: RefCell<Rendered>,
    /// The targets visited, the present one last.
    visited: RefCell<Vec<String>>,
}

type Printer = Box<dyn Fn(&str, &str)>;

/// What the Print button does with the title and the text of a page.
pub fn set_printer(print: impl Fn(&str, &str) + 'static) {
    PRINTER.set(Some(Box::new(print)));
}

thread_local! {
    static PRINTER: RefCell<Option<Printer>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<Rc<HelpWindow>>> = const { RefCell::new(None) };
    /// The Search window is open, perhaps from a button of the help window.
    static SEARCHING: Cell<bool> = const { Cell::new(false) };
    /// The position the mouse went down at, to tell a click from selecting text.
    static PRESSED: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
}

impl HelpWindow {
    /// `modal` when a dialog is open, which otherwise would keep the mouse from this window.
    fn new(modal: bool) -> Rc<HelpWindow> {
        let (sx, sy, sw, sh) = app::screen_work_area(0);
        let (w, h) = (580.min(sw), 600.min(sh));
        // Where WP puts it: the upper right corner of the screen.
        let mut win = Window::new(sx + sw - w, sy, w, h, "wordexact Help");
        win.make_modal(modal);
        win.make_resizable(true);
        win.size_range(360, 240, 0, 0);
        let button = |x: i32, w: i32, label: &str| Button::new(x, 6, w, 26, None).with_label(label);
        let mut contents = button(8, 76, "&Contents");
        let mut search = button(88, 66, "&Search");
        let mut history = MenuButton::new(158, 6, 84, 26, "&History");
        let mut back = button(246, 56, "&Back");
        let mut print = button(306, 56, "&Print");
        let mut close = button(366, 56, "C&lose");
        let mut view = TextDisplay::new(4, 38, w - 8, h - 42, "");
        view.set_buffer(TextBuffer::default());
        view.set_frame(FrameType::DownBox);
        view.set_color(Color::White);
        view.wrap_mode(WrapMode::AtBounds, 0);
        view.show_cursor(false);
        view.set_scrollbar_size(16);
        win.end();
        win.resizable(&view);

        let help = Rc::new(HelpWindow {
            win: win.clone(),
            view: view.clone(),
            back: back.clone(),
            modal,
            page: RefCell::default(),
            visited: RefCell::default(),
        });
        win.handle(|win, ev| {
            let escape = matches!(ev, Event::KeyDown | Event::Shortcut) && app::event_key() == Key::Escape;
            if escape {
                win.hide();
            }
            escape
        });
        contents.set_callback(|_| {
            with(|h| h.go(CONTENTS));
        });
        search.set_callback(|_| {
            if let Some(target) = show_search_dialog() {
                show(&target);
            }
        });
        back.set_callback(|_| {
            with(HelpWindow::go_back);
        });
        print.set_callback(|_| {
            let page = with(|h| h.visited.borrow().last().cloned()).flatten().unwrap_or(CONTENTS.into());
            let file = page.split('#').next().unwrap_or(CONTENTS).to_string();
            if let Some((_, source)) = pages().find(|(name, _)| *name == file) {
                PRINTER.with_borrow(|p| p.as_ref().map(|print| print(&title_of(&file), &render(source).text)));
            }
        });
        close.set_callback(|_| {
            with(|h| h.win.clone().hide());
        });
        history.set_callback(|menu| {
            // The entries are the pages from the latest to the first.
            let at = menu.value();
            with(|h| {
                let target = usize::try_from(at).ok().and_then(|at| h.visited.borrow().iter().rev().nth(at).cloned());
                if let Some(target) = target {
                    h.go(&target);
                }
            });
        });
        history.handle(|menu, ev| {
            if matches!(ev, Event::Push | Event::Shortcut) {
                menu.clear();
                with(|h| {
                    for target in h.visited.borrow().iter().rev() {
                        menu.add_choice(&title_of(target).replace('/', "\\/"));
                    }
                });
            }
            false
        });
        view.handle(|view, ev| match ev {
            Event::Move => {
                let over = with(|h| h.link_at_mouse(view).is_some()).unwrap_or(false);
                fltk::draw::set_cursor(if over { Cursor::Hand } else { Cursor::Default });
                false
            }
            Event::Push => {
                PRESSED.set(app::event_coords());
                false
            }
            Event::Released if app::event_mouse_button() == app::MouseButton::Left => {
                let ((x0, y0), (x, y)) = (PRESSED.get(), app::event_coords());
                if (x - x0).abs() < 4 && (y - y0).abs() < 4 {
                    if let Some(Some(target)) = with(|h| h.link_at_mouse(view)) {
                        // After the display has finished with the event.
                        app::add_timeout3(0.0, move |_| {
                            with(|h| h.go(&target));
                        });
                    }
                }
                false
            }
            _ => false,
        });
        help
    }

    fn link_at_mouse(&self, view: &TextDisplay) -> Option<String> {
        let (x, y) = app::event_coords();
        let at = view.xy_to_position(x, y, PositionType::Character) as usize;
        let page = self.page.borrow();
        page.links.iter().find(|(range, _)| range.contains(&at)).map(|(_, t)| t.clone())
    }

    fn go(&self, target: &str) {
        let (file, heading) = target.split_once('#').unwrap_or((target, ""));
        let Some((_, source)) = pages().find(|(name, _)| *name == file) else {
            return;
        };
        {
            let mut visited = self.visited.borrow_mut();
            if visited.last().map(String::as_str) != Some(target) {
                visited.push(target.to_string());
            }
        }
        let page = render(source);
        let mut view = self.view.clone();
        let mut style = TextBuffer::default();
        style.set_text(&page.style);
        if let Some(mut buffer) = view.buffer() {
            buffer.set_text(&page.text);
        }
        view.set_highlight_data_ext(style, styles());
        // The lines depend on the width, so count them as they are broken.
        let at = page.anchors.get(heading).copied().unwrap_or(0) as i32;
        let line = if at > 0 { view.count_lines(0, at, true) + 1 } else { 1 };
        view.scroll(line, 0);
        *self.page.borrow_mut() = page;
        self.show_state();
        view.redraw();
    }

    fn go_back(&self) {
        let before = {
            let mut visited = self.visited.borrow_mut();
            visited.pop();
            visited.pop()
        };
        self.go(&before.unwrap_or(CONTENTS.to_string()));
    }

    fn show_state(&self) {
        let mut back = self.back.clone();
        if self.visited.borrow().len() > 1 {
            back.activate();
        } else {
            back.deactivate();
        }
        let title = self.visited.borrow().last().map(|t| title_of(t)).unwrap_or_default();
        self.win.clone().set_label(&format!("wordexact Help - {title}"));
    }
}

/// Run something on the help window, if there is one.
fn with<T>(f: impl FnOnce(&HelpWindow) -> T) -> Option<T> {
    let window = WINDOW.with_borrow(Clone::clone);
    window.map(|w| f(&w))
}

fn title_of(target: &str) -> String {
    topics().into_iter().find(|t| t.target == target).map_or(target.to_string(), |t| t.heading.to_string())
}

/// Show a page, in the window that is open or a new one.
pub fn show(target: &str) {
    // A modal dialog keeps the mouse and the keyboard from every other window, unless that one is
    // modal too. The help window's own Search dialog is no reason for a new one.
    let in_dialog = app::modal().is_some_and(|w| with(|h| h.win.is_same(&w)) != Some(true));
    let fits = with(|h| h.modal == in_dialog || (h.win.shown() && !in_dialog)).unwrap_or(false);
    if !fits {
        if let Some(old) = WINDOW.replace(None) {
            old.win.clone().hide();
            Window::delete(old.win.clone());
        }
        WINDOW.set(Some(HelpWindow::new(in_dialog)));
    }
    with(|h| {
        let mut win = h.win.clone();
        win.show();
        // The lines cannot be counted before the text has been drawn once.
        win.wait_for_expose();
        app::flush();
        let _ = h.view.clone().take_focus();
        h.go(target);
    });
}

/// WP's Search window: a list of keywords, a field to type one, Go To, Find Topics and Cancel.
/// Returns where to go.
pub fn show_search_dialog() -> Option<String> {
    let mut win = Window::default().with_size(330, 340).with_label("Search");
    win.make_modal(true);
    let mut label = Frame::new(10, 6, 310, 20, "Keywords:");
    label.set_align(fltk::enums::Align::Left | fltk::enums::Align::Inside);
    let mut list = HoldBrowser::new(10, 28, 310, 210, "");
    let mut typed = Input::new(10, 264, 310, 24, "Search for:");
    typed.set_align(fltk::enums::Align::TopLeft);
    typed.set_trigger(CallbackTrigger::Changed);
    let mut go = ReturnButton::new(10, 302, 90, 28, "&Go To");
    let mut find = Button::new(110, 302, 110, 28, "&Find Topics");
    let mut cancel = Button::new(230, 302, 90, 28, "Cancel");
    win.end();

    let words = index();
    let targets = Rc::new(RefCell::new(Vec::new()));
    let fill = {
        let (mut list, mut label, targets) = (list.clone(), label.clone(), Rc::clone(&targets));
        move |title: &str, rows: Vec<(String, String)>| {
            label.set_label(title);
            list.clear();
            for (text, _) in &rows {
                // "@." keeps the browser from taking a "@" or "." in a word for a command.
                list.add(&format!("@.{text}"));
            }
            if !rows.is_empty() {
                list.select(1);
            }
            *targets.borrow_mut() = rows.into_iter().map(|(_, t)| t).collect();
        }
    };
    let keywords: Vec<(String, String)> = words
        .iter()
        .map(|(w, t)| {
            // A word that leads to several places says which.
            let same = words.iter().filter(|(o, _)| o.eq_ignore_ascii_case(w)).count();
            let text = if same > 1 { format!("{w} ({})", title_of(t)) } else { w.to_string() };
            (text, t.clone())
        })
        .collect();
    fill.clone()("Keywords:", keywords.clone());

    let chosen: Rc<RefCell<Option<String>>> = Rc::default();
    let take = {
        let (list, chosen, targets, mut win) =
            (list.clone(), Rc::clone(&chosen), Rc::clone(&targets), win.clone());
        move || {
            let row = usize::try_from(list.value() - 1).ok();
            if let Some(target) = row.and_then(|r| targets.borrow().get(r).cloned()) {
                *chosen.borrow_mut() = Some(target);
                win.hide();
            }
        }
    };
    {
        let (mut list, mut fill, keywords, label) = (list.clone(), fill.clone(), keywords, label.clone());
        typed.set_callback(move |t| {
            if label.label() != "Keywords:" {
                fill("Keywords:", keywords.clone());
            }
            let start = t.value().trim().to_lowercase();
            if let Some(row) = keywords.iter().position(|(w, _)| w.to_lowercase() >= start) {
                list.select(row as i32 + 1);
                list.top_line(row as i32 + 1);
            }
        });
    }
    {
        let (mut fill, mut typed) = (fill, typed.clone());
        find.set_callback(move |_| {
            let _ = typed.take_focus();
            let found = find_topics(&typed.value());
            fill(if found.is_empty() { "No topics found." } else { "Topics found:" }, found);
        });
    }
    {
        let mut take = take.clone();
        go.set_callback(move |_| take());
    }
    {
        let mut take = take;
        list.set_callback(move |_| {
            if app::event_clicks() {
                take();
            }
        });
    }
    {
        let mut win = win.clone();
        cancel.set_callback(move |_| win.hide());
    }
    let _ = typed.take_focus();
    SEARCHING.set(true);
    win.show();
    while win.shown() {
        app::wait();
    }
    SEARCHING.set(false);
    let target = chosen.borrow().clone();
    target
}

/// The parts of the pages that have every word of `what`, as (heading, target).
fn find_topics(what: &str) -> Vec<(String, String)> {
    let words: Vec<String> = what.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    topics()
        .into_iter()
        .filter(|t| {
            let body = t.body.to_lowercase();
            words.iter().all(|w| body.contains(w))
        })
        .map(|t| {
            let page = title_of(t.target.split('#').next().unwrap_or(""));
            let text = if page == t.heading { page } else { format!("{} ({page})", t.heading) };
            (text, t.target)
        })
        .collect()
}

/// Help > Search for Help on...
pub fn search() {
    if let Some(target) = show_search_dialog() {
        show(&target);
    }
}

/// Help > Online Help...: the project's page, after a question.
pub fn online_help() {
    let msg = format!("Open the project's page in your web browser?\n\n{PROJECT_PAGE}");
    if crate::dialogs::button_dialog("Online Help", &msg, ["&Cancel", "&Open"]) == Some(1) {
        if let Err(e) = open_in_browser(PROJECT_PAGE) {
            crate::dialogs::show_error_dialog(&format!("The web browser could not be started: {e}"));
        }
    }
}

/// The web browser on a page with nothing of ours on it.
pub fn browse_the_web() {
    if let Err(e) = open_in_browser("https://www.wikipedia.org/") {
        crate::dialogs::show_error_dialog(&format!("The web browser could not be started: {e}"));
    }
}

pub(crate) fn open_in_browser(url: &str) -> std::io::Result<()> {
    let (program, args): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(windows) {
        ("rundll32.exe", &["url.dll,FileProtocolHandler"])
    } else {
        ("xdg-open", &[])
    };
    let mut child = std::process::Command::new(program)
        .args(args)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    // xdg-open may wait for the browser; nobody waits for it here.
    std::thread::spawn(move || child.wait());
    Ok(())
}

extern "C" {
    fn Fl_add_handler(handler: Option<extern "C" fn(std::ffi::c_int) -> std::ffi::c_int>);
}

/// F1 in a dialog. FLTK offers a key nobody took to this last.
pub fn watch_for_f1() {
    // `fltk::app::add_handler` of fltk 1.5 hands FLTK a function that returns a `bool` where an
    // `int` is read, so that every key counts as taken, Escape for example.
    // SAFETY: the function is part of cfltk, which fltk links in, and the handler has its type.
    unsafe { Fl_add_handler(Some(on_unhandled)) };
}

extern "C" fn on_unhandled(event: std::ffi::c_int) -> std::ffi::c_int {
    if event != Event::Shortcut.bits() || app::event_key() != Key::F1 {
        return 0;
    }
    let Some(dialog) = app::modal() else {
        return 0;
    };
    // In the help's own windows the key does nothing: a new help window would take the place of the
    // one whose button opened Search.
    if !SEARCHING.get() && with(|h| h.win.is_same(&dialog)) != Some(true) {
        show(&topic_for_dialog(&dialog.label()));
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menus::{menu_entries, plain_path};

    #[test]
    fn every_link_leads_to_a_page_and_a_heading() {
        let rendered: HashMap<&str, Rendered> = pages().map(|(f, s)| (f, render(s))).collect();
        let mut seen = 0;
        for (file, page) in &rendered {
            assert_eq!(page.text.len(), page.style.len(), "{file}");
            for (_, target) in &page.links {
                let (to, heading) = target.split_once('#').unwrap_or((target, ""));
                let there = rendered.get(to).unwrap_or_else(|| panic!("{file}: no page {target}"));
                assert!(heading.is_empty() || there.anchors.contains_key(heading), "{file}: {target}");
                seen += 1;
            }
        }
        assert!(seen > 20, "{seen}");
        // Every page can be reached from the contents.
        let contents: Vec<&str> = rendered["index.md"].links.iter().map(|(_, t)| t.as_str()).collect();
        for (file, _) in pages().skip(1) {
            assert!(contents.contains(&file), "the contents do not lead to {file}");
        }
    }

    /// A new menu command needs a line in `docs/user/<menu>.md`: `**Submenu > Command...**`.
    #[test]
    fn every_menu_command_is_explained() {
        let mut missing = Vec::new();
        for entry in menu_entries().into_iter().chain(crate::menus::web_menu_entries()) {
            let path = plain_path(&entry.path.replace("&&", "\u{1}")).replace('\u{1}', "&").replace("\\/", "\u{2}");
            let mut parts: Vec<String> = path.split('/').map(|p| p.replace('\u{2}', "/")).collect();
            let menu = parts.remove(0).to_lowercase();
            let file = format!("{menu}.md");
            let source = pages().find(|(f, _)| *f == file).unwrap_or_else(|| panic!("no page {file}")).1;
            let name = format!("**{}**", parts.join(" > "));
            if !source.contains(&name) {
                missing.push(format!("{name} in docs/user/{file}"));
            }
        }
        assert!(missing.is_empty(), "not explained: {missing:#?}");
    }

    #[test]
    fn dialogs_find_their_topics() {
        for (title, target) in [
            ("Font", "format.md#font"),
            ("HTML Document Properties", "format.md#pages-of-the-web"),
            ("Chart Options", "insert.md#graphics"),
            ("Margins", "file.md#page-setup"),
            ("Print", "file.md#print-and-export"),
            ("Find and Replace", "edit.md#find"),
            ("Headers/Footers", "insert.md#headers-and-footers"),
            ("Table Borders & Fill", "format.md#table"),
            ("Undelete", "edit.md#undo"),
            ("Merge", "tools.md#merge"),
            ("no such dialog", CONTENTS),
        ] {
            assert_eq!(topic_for_dialog(title), target, "{title}");
        }
    }

    /// The Help button of every dialog of the menus opens a page about it, not the contents.
    #[test]
    fn every_dialog_has_a_topic() {
        let titles = [
            "Add Compare Markings", "Address Book", "Advance", "Bookmark", "Bullets & Numbers", "Center Page(s)",
            "Chart Editor", "Chart Options", "Condense/Save Subdocuments", "Count Pages", "Counter Numbering",
            "Create Graphics Line", "Create Hypertext Link", "Create Spreadsheet Link", "Create Table", "Custom Box",
            "Date/Time", "Define Columns", "Delay Codes", "Document Character Map", "Document Information",
            "Document Summary", "Edit Endnote", "Edit Footnote", "Edit Graphics Line", "Edit Macro", "Endnote Number",
            "Endnote Options", "Endnote Placement", "Envelope", "Expand Master Document", "File Browser",
            "File Manager", "Find and Replace Text", "Font", "Footnote Number", "Footnote Options", "Force Page",
            "Generate", "Go To", "Graphics Styles", "Guidelines", "HTML Document Properties", "Headers/Footers",
            "Highlight Color", "Import Data", "Include Subdocument", "Insert File", "Insert Image",
            "Internet Publisher", "Keep Text Together", "Labels", "Language", "Line Height", "Line Hyphenation",
            "Line Numbering", "Line Spacing", "Make It Fit", "Manual Kerning", "Margins", "Merge", "Multiple Pages",
            "Open", "Other Codes", "Outline Define", "Output Options", "Overstrike", "POSTNET Bar Code",
            "Page Border", "Page Numbering", "Paper Size", "Paragraph Border", "Paragraph Format", "Paste Special",
            "Personal Info", "Play Macro", "Print", "Printer Command", "Printer Control", "Publish to HTML",
            "QuickCorrect", "QuickFormat", "Record Macro", "Redline Method", "Remote Display", "Remote Open",
            "Remote Save", "Remove Markings", "Repeat", "Save As", "Set Zoom", "Sort", "Spreadsheet Link Options",
            "Style List", "Subdivide Page", "Suppress", "Symbols", "Tabs", "Text/Background Colors", "Toolbars",
            "Two-Sided Printing", "Undo/Redo History", "Version Control Preferences", "Version Control Save Current",
            "WP Draw", "Watermark", "Web View", "Word Spacing and Letterspacing",
        ];
        let lost: Vec<&str> = titles.into_iter().filter(|t| topic_for_dialog(t) == CONTENTS).collect();
        assert!(lost.is_empty(), "no topic: {lost:?}");
    }

    #[test]
    fn the_search_finds_words_in_the_text() {
        let found = find_topics("widow");
        assert!(found.iter().any(|(_, t)| t == "how-do-i.md#keep-lines-together-on-a-page"), "{found:?}");
        assert!(find_topics("").is_empty());
        assert!(find_topics("xyzzy").is_empty());
    }

    #[test]
    fn markdown_is_shown_without_its_marks() {
        let page = render("# T\n<!-- index: x -->\n\nA **b** `c` [d](file.md#e), [HRt].\n\n| K | L |\n|---|---|\n| a | bc |\n");
        assert_eq!(page.text, "T\n\nA b c d, [HRt].\n\n K  L\n a  bc\n\n");
        let at = page.text.find("d,").unwrap();
        assert_eq!(page.links, [(at..at + 1, "file.md#e".to_string())]);
    }

    /// The page lists only commands the interpreter knows, and its example runs.
    #[test]
    fn the_listed_macro_commands_are_known() {
        let source = pages().find(|(f, _)| *f == "macro-commands.md").unwrap().1;
        let mut count = 0;
        for part in source.split("\n## ").skip(1).filter(|p| !p.starts_with("Functions")) {
            for name in part.split('`').skip(1).step_by(2) {
                let mut doc = wp_core::Document::new();
                let mut host = wp_core::HeadlessMacroHost::new(&mut doc);
                // A command without its values may fail; it must not be unknown.
                if let Ok(run) = wp_core::execute_macro(&format!("{name} ()\n"), &mut host, 1000) {
                    // `StyleOn ()` in the list means a style that is not known, not the command.
                    let unknown = run.unknown_commands.iter().any(|c| c.eq_ignore_ascii_case(name));
                    assert!(!unknown, "{name}");
                }
                count += 1;
            }
        }
        assert!(count > 300, "{count}");
        let macros = pages().find(|(f, _)| *f == "macros.md").unwrap().1;
        let example = macros.split("```").nth(1).unwrap();
        let mut doc = wp_core::Document::new();
        let mut host = wp_core::HeadlessMacroHost::new(&mut doc);
        let run = wp_core::execute_macro(example, &mut host, 1000).unwrap();
        assert!(run.unknown_commands.is_empty());
        assert_eq!(doc.plain_text(), "Line 1\nLine 2\nLine 3\n");
    }
}
