//! The dialogs of WP's File menu and of Insert > Spreadsheet/Database, laid out like captures of
//! live WP 8.1 (docs/re/41-file-menu.md).

use crate::file_dialog;
use crate::format_forms::{whole, Form};
use crate::part_dialogs::help_button;
use fltk::app;
use fltk::browser::HoldBrowser;
use fltk::button::{Button, CheckButton, ReturnButton};
use fltk::enums::{Align, Font, FrameType};
use fltk::frame::Frame;
use fltk::input::{Input, MultilineInput};
use fltk::prelude::*;
use fltk::window::Window;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wp_core::sheet_link::{self, SheetTarget};
use wp_core::templates::{TemplateEntry, PERSONAL_LABELS};
use wp_core::versions::VersionFile;

const PX: i32 = 12;

fn window(title: &str, w: i32, h: i32) -> Window {
    let mut win = Window::default().with_size(w, h).with_label(title);
    win.make_modal(true);
    win
}

fn wait(mut win: Window) {
    win.end();
    crate::fit_text::show(&mut win);
    while win.shown() {
        app::wait();
    }
}

fn small<W: WidgetExt>(mut w: W) -> W {
    w.set_label_size(PX);
    w
}

fn label(x: i32, y: i32, w: i32, text: &str) -> Frame {
    let mut f = Frame::new(x, y, w, 18, None).with_label(text);
    f.set_align(Align::Left | Align::Inside | Align::Clip);
    small(f)
}

fn list(x: i32, y: i32, w: i32, h: i32) -> HoldBrowser {
    let mut b = HoldBrowser::new(x, y, w, h, "");
    b.set_text_size(PX);
    b.set_format_char('\u{1}');
    b
}

fn line(y: i32, w: i32) {
    let mut f = Frame::new(0, y, w, 2, "");
    f.set_frame(FrameType::EngravedFrame);
}

/// A button that closes the window and says so in the cell.
fn closing(x: i32, y: i32, w: i32, text: &str, win: &Window) -> (Button, Rc<Cell<bool>>) {
    let mut b = small(Button::new(x, y, w, 26, None).with_label(text));
    let (pressed, mut win) = (Rc::new(Cell::new(false)), win.clone());
    let p = pressed.clone();
    b.set_callback(move |_| {
        p.set(true);
        win.hide();
    });
    (b, pressed)
}

/// The small button with a folder beside a file name: WP's file dialog.
/// WP's button with a folder, behind a field for a file or directory.
pub(crate) fn folder_button(x: i32, y: i32) -> Button {
    let mut b = Button::new(x, y, 26, 22, None);
    crate::icons::apply_icon(&mut b, crate::icons::IconId::Open);
    b.set_tooltip("Browse");
    b
}

/// A button that puts a file chosen in the file dialog into `field`.
pub(crate) fn browse_button(x: i32, y: i32, field: &Input) -> Button {
    let mut b = folder_button(x, y);
    let mut field = field.clone();
    b.set_callback(move |_| {
        if let Some(p) = file_dialog::choose_file(None) {
            field.set_value(&p.display().to_string());
            field.do_callback();
        }
    });
    b
}

// ------------------------------------------------------------------- ExpressDocs

/// Personal Info (237 x 239).
pub fn personal_info(now: &[String; 7]) -> Option<[String; 7]> {
    let f = Form::new("Personal Info", 300, 250);
    let fields: Vec<Input> =
        PERSONAL_LABELS.iter().zip(now).enumerate().map(|(i, (l, v))| f.text(110, 10 + 26 * i as i32, 180, l, v)).collect();
    f.run(198).then(|| std::array::from_fn(|i| fields[i].value().trim().to_string()))
}

pub struct TemplateChoice {
    pub entry: TemplateEntry,
    pub new_window: bool,
}

pub enum TemplateAnswer {
    Use(TemplateChoice),
    PersonalInfo,
    Folder,
    FileInfo(TemplateEntry),
}

/// WP's ExpressDocs dialog (468 x 333).
pub fn express_docs(all: &[TemplateEntry], folder: &Path) -> Option<TemplateAnswer> {
    let win = window("ExpressDocs", 468, 333);
    label(8, 4, 200, "Document Template");
    let mut templates = list(8, 24, 380, 190);
    all.iter().for_each(|e| templates.add(&e.description));
    let (_b0, file_info) = closing(396, 24, 66, "File Info", &win);
    let (_b2, info) = closing(396, 54, 66, "User Info", &win);
    let (_b1, folder_pressed) = closing(396, 84, 66, "Folder...", &win);
    let mut own = Frame::new(8, 218, 450, 18, None).with_label(&format!("Your templates: {}", folder.display()).replace('@', "@@"));
    own.set_align(Align::Left | Align::Inside | Align::Clip);
    own.set_label_size(PX);
    let mut new_window = small(CheckButton::new(8, 238, 230, 22, "Open New Document Window"));
    new_window.set_value(true);
    let mut file = label(8, 262, 400, "Filename:");
    line(286, 468);
    let mut select = ReturnButton::new(10, 296, 66, 28, "Select");
    let (_close, _) = closing(210, 297, 56, "Close", &win);
    let _help = help_button(412, 297, 48, 26);
    let chosen: Rc<Cell<Option<usize>>> = Rc::default();
    let take = {
        let (templates, chosen, win) = (templates.clone(), chosen.clone(), win.clone());
        move || {
            if let Ok(i) = usize::try_from(templates.value() - 1) {
                chosen.set(Some(i));
                win.clone().hide();
            }
        }
    };
    {
        let take = take.clone();
        select.set_callback(move |_| take());
    }
    let names: Vec<String> = all.iter().map(|e| e.file.clone()).collect();
    templates.set_callback(move |l| {
        let at = usize::try_from(l.value() - 1).ok();
        file.set_label(&format!("Filename: {}", at.and_then(|i| names.get(i)).map_or("", String::as_str)));
        if app::event_clicks() {
            take();
        }
    });
    templates.select(1);
    templates.do_callback();
    let _ = templates.take_focus();
    let marked = templates.clone();
    wait(win);
    let at = usize::try_from(marked.value() - 1).ok();
    match chosen.get() {
        Some(i) => Some(TemplateAnswer::Use(TemplateChoice { entry: all.get(i)?.clone(), new_window: new_window.value() })),
        None if file_info.get() => at.and_then(|i| all.get(i)).cloned().map(TemplateAnswer::FileInfo),
        None if info.get() => Some(TemplateAnswer::PersonalInfo),
        None if folder_pressed.get() => Some(TemplateAnswer::Folder),
        None => None,
    }
}

/// "File Info" of ExpressDocs (380 x 150): the file, and the description the list shows.
pub fn template_info(entry: &TemplateEntry) -> Option<String> {
    let f = Form::new("File Info", 400, 160);
    f.note(8, 6, 380, 18, "Template Filename:");
    let name = entry.path.as_ref().map_or_else(|| format!("{} (of wordexact)", entry.file), |p| p.display().to_string());
    f.note(8, 24, 380, 18, &name);
    f.note(8, 48, 380, 18, "Template Description:");
    let mut text = f.text(8, 68, 380, "", &entry.description);
    if entry.path.is_none() {
        text.deactivate();
        text.set_tooltip("The templates of wordexact cannot be changed; those of your directory can");
    }
    f.run(110).then(|| text.value().trim().to_string()).filter(|t| entry.path.is_some() && !t.is_empty() && *t != entry.description)
}

/// One question of a template (232 x 107). `None` is Cancel, which an empty answer is not.
pub fn prompt(title: &str, question: &str) -> Option<String> {
    let win = window(if title.trim().is_empty() { "ExpressDocs" } else { title }, 320, 107);
    label(8, 6, 304, &question.replace('@', "@@"));
    let mut field = Input::new(8, 28, 304, 24, "");
    field.set_text_size(PX);
    line(62, 320);
    let ok = small(ReturnButton::new(10, 72, 60, 27, "OK"));
    let cancel = small(Button::new(254, 72, 56, 26, "Cancel"));
    let _ = field.take_focus();
    crate::dialogs::run_modal(win, ok, cancel).then(|| field.value())
}

/// One line of text with OK, Cancel and Help.
pub fn ask_path(title: &str, question: &str, value: &str) -> Option<String> {
    let f = Form::new(title, 380, 110);
    f.note(10, 6, 360, 18, question);
    let field = f.text(10, 28, 332, "", value);
    browse_button(346, 28, &field);
    f.run(62).then(|| field.value().trim().to_string())
}

// --------------------------------------------------------------- Version Control

pub struct FirstVersion {
    pub permanent: bool,
    pub single: bool,
    pub most: u16,
}

/// "Version Control Save Current" (228 x 176): the first version of a document.
pub fn first_version(single: bool, most: u16) -> Option<FirstVersion> {
    let f = Form::new("Version Control Save Current", 260, 180);
    f.frame(6, 20, 248, 92, "Versions");
    let permanent = f.check(12, 26, "Make first version permanent", false);
    let single_box = f.check(12, 52, "Save file to single location", single);
    let most_field = f.number(200, 80, 46, "Max number of Temp versions:", most.into());
    f.run(124).then(|| FirstVersion { permanent: permanent.value(), single: single_box.value(), most: whole(&most_field, 1, 999, most.into()) as u16 })
}

/// "Version Control Save" (328 x 183): permanent or not, and the comment.
pub fn next_version(number: u16) -> Option<(bool, String)> {
    let f = Form::new("Version Control Save", 328, 183);
    f.frame(6, 20, 316, 106, "Versions");
    let permanent = f.check(12, 26, "Permanent", false);
    let comment = f.text(72, 54, 240, "Comment:", &format!("Version {number}"));
    f.note(12, 82, 300, 36, "Hint - Select Permanent to keep a copy for future use. Permanent copies are in addition to temporary versions.");
    f.run(136).then(|| (permanent.value(), comment.value()))
}

/// "Version Control Retrieve" (427 x 233): the number of the version to bring back.
pub fn retrieve_version(file: &VersionFile) -> Option<u16> {
    let win = window("Version Control Retrieve", 460, 250);
    let mut head = label(11, 6, 440, &format!("{:<5}{:>3} {:<17}{:<9}{}", "Perm", "#", "Date", "User", "Comment"));
    head.set_label_font(Font::Courier);
    let mut versions = list(8, 26, 444, 164);
    let order: Vec<u16> = file.versions.iter().rev().map(|v| v.number).collect();
    for v in file.versions.iter().rev() {
        versions.add(&format!("\u{1}f\u{1}.{:<5}{:>3} {:<17}{:<9}{}", if v.permanent { "Y" } else { "N" }, v.number, v.when(), v.user, v.comment));
    }
    line(200, 460);
    let mut retrieve = small(ReturnButton::new(10, 212, 74, 28, "Retrieve"));
    retrieve.deactivate();
    let cancel = small(Button::new(200, 213, 56, 26, "Cancel"));
    let _help = help_button(402, 213, 48, 26);
    {
        let mut retrieve = retrieve.clone();
        versions.set_callback(move |l| {
            if l.value() > 0 {
                retrieve.activate();
                if app::event_clicks() {
                    retrieve.do_callback();
                }
            }
        });
    }
    if !crate::dialogs::run_modal(win, retrieve, cancel) {
        return None;
    }
    usize::try_from(versions.value() - 1).ok().and_then(|i| order.get(i).copied())
}

/// "Version Control Preferences" (336 x 180): number, single location, its path.
pub fn version_preferences(most: u16, single: bool, path: &str, usual: &Path) -> Option<(u16, bool, String)> {
    let f = Form::new("Version Control Preferences", 356, 190);
    f.frame(6, 20, 344, 110, "Versions");
    let most_field = f.number(230, 28, 50, "Default number of temporary versions:", most.into());
    let single_box = f.check(12, 54, "Default versioning at single location", single);
    let path_field = f.text(52, 80, 262, "Path:", path);
    {
        let mut field = path_field.clone();
        folder_button(318, 80).set_callback(move |_| {
            let now = PathBuf::from(field.value());
            if let Some(p) = file_dialog::choose_directory(Some(&now)) {
                field.set_value(&p.display().to_string());
            }
        });
    }
    f.note(52, 104, 290, 18, &format!("Empty: {}", usual.display()));
    f.run(140).then(|| (whole(&most_field, 1, 999, most.into()) as u16, single_box.value(), path_field.value().trim().to_string()))
}

// ------------------------------------------------------- Spreadsheets and databases

pub struct SheetChoice {
    pub path: String,
    pub range: String,
    pub target: SheetTarget,
}

/// "Import Data", "Create Spreadsheet Link" and "Edit Spreadsheet Link" (297 x 301).
pub fn spreadsheet(title: &str, now: &SheetChoice, document: Option<PathBuf>) -> Option<SheetChoice> {
    let link = title != "Import Data";
    let f = Form::new(title, 330, 301);
    let _kind = f.choice(170, 10, 150, "Data Type:", &["Spreadsheet"], 0);
    let target = f.choice(170, 40, 150, if link { "Link As:" } else { "Import As:" }, &["Table", "Text", "Merge Data File"], match now.target {
        SheetTarget::Table => 0,
        SheetTarget::Text => 1,
        SheetTarget::MergeData => 2,
    });
    line(70, 330);
    let mut path = f.text(74, 80, 216, "Filename:", &now.path);
    browse_button(294, 80, &path);
    label(8, 104, 200, "Named Ranges:");
    let mut names = list(8, 122, 314, 86);
    let mut range = f.text(60, 216, 262, "Range:", &now.range);
    let choices: Rc<RefCell<Vec<String>>> = Rc::default();
    // The ranges show when the name is complete: Return, Tab or the folder button.
    let fill = {
        let (choices, mut names, mut range) = (choices.clone(), names.clone(), range.clone());
        move |path: &str, keep: bool| {
            names.clear();
            choices.borrow_mut().clear();
            if path.trim().is_empty() {
                return;
            }
            match sheet_link::load(path, document.as_deref()) {
                Ok(book) => {
                    for (name, r) in book.choices() {
                        names.add(&format!("{name}    {r}"));
                        choices.borrow_mut().push(r);
                    }
                    if !keep {
                        range.set_value(&book.range("").map_or(String::new(), |r| book.range_name(&r)));
                    }
                }
                Err(e) => names.add(&e),
            }
        }
    };
    let mut first = fill.clone();
    first(&now.path, !now.range.is_empty());
    {
        let mut fill = fill;
        path.set_trigger(fltk::enums::CallbackTrigger::EnterKey | fltk::enums::CallbackTrigger::Release);
        path.set_callback(move |p| fill(&p.value(), false));
    }
    let chosen_range = range.clone();
    names.set_callback(move |l| {
        if let Some(r) = usize::try_from(l.value() - 1).ok().and_then(|i| choices.borrow().get(i).cloned()) {
            range.set_value(&r);
        }
    });
    f.run(252).then(|| SheetChoice {
        path: path.value().trim().to_string(),
        range: chosen_range.value().trim().to_string(),
        target: [SheetTarget::Table, SheetTarget::Text, SheetTarget::MergeData][target.value().clamp(0, 2) as usize],
    })
}

/// "Spreadsheet Link Options" (193 x 136).
pub fn link_options(on_open: bool, icons: bool) -> Option<(bool, bool)> {
    let f = Form::new("Spreadsheet Link Options", 230, 120);
    let open = f.check(10, 10, "Update on Retrieve", on_open);
    let shown = f.check(10, 36, "Show Link Icons", icons);
    f.run(70).then(|| (open.value(), shown.value()))
}

// ------------------------------------------------------ Internet Publisher and Send to

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Publisher {
    NewPage,
    FormatAsPage,
    Publish,
    Browse,
}

/// WP's Internet Publisher (400 x 355): buttons with what they do beside them. Its Browser Preferences is
/// left out: the system's own browser is used.
pub fn internet_publisher() -> Option<Publisher> {
    let win = window("Internet Publisher", 430, 278);
    let rows = [
        ("New Web Document...", "Start a page from a template for the web.", Publisher::NewPage),
        ("Format as Web Document", "Take out of this document what a page cannot show, such as headers, columns and page numbers.", Publisher::FormatAsPage),
        ("Publish to HTML...", "Write this document as a web page, with its pictures beside it.", Publisher::Publish),
        ("Browse the Web", "Start your web browser.", Publisher::Browse),
    ];
    let chosen: Rc<Cell<Option<Publisher>>> = Rc::default();
    for (i, (name, about, what)) in rows.into_iter().enumerate() {
        let y = 12 + 52 * i as i32;
        let mut b = small(Button::new(10, y, 158, 36, name));
        let (chosen, mut win) = (chosen.clone(), win.clone());
        b.set_callback(move |_| {
            chosen.set(Some(what));
            win.hide();
        });
        let mut f = small(Frame::new(178, y, 244, 40, about));
        f.set_align(Align::Left | Align::Inside | Align::Wrap);
    }
    line(228, 430);
    let (_close, _) = closing(10, 240, 60, "Close", &win);
    let _help = help_button(370, 240, 50, 26);
    wait(win);
    chosen.get()
}

/// "Publish to HTML" (262 x 147): the page, and the directory of its pictures.
pub fn publish_to_html(page: &str) -> Option<(String, String)> {
    let f = Form::new("Publish to HTML", 360, 150);
    f.note(8, 4, 340, 18, "Publish to:");
    let mut to = f.text(8, 24, 312, "", page);
    let _browse = browse_button(326, 24, &to);
    f.note(8, 50, 340, 18, "Save images and sound clips in:");
    let folder = |p: &str| Path::new(p).file_name().map(|n| format!("{}.htg", n.to_string_lossy())).unwrap_or_default();
    let mut images = f.text(8, 70, 344, "", &folder(page));
    {
        let mut images = images.clone();
        to.set_trigger(fltk::enums::CallbackTrigger::Changed);
        to.set_callback(move |t| images.set_value(&folder(&t.value())));
    }
    let _ = images.set_position(0);
    f.run(104).then(|| (to.value().trim().to_string(), images.value().trim().to_string()))
}

#[derive(Default)]
pub struct Mail {
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub message: String,
    pub attachments: String,
}

/// "Send UNIX Mail" (430 x 334), here "Send Mail". The mail program sends, not wordexact.
pub fn send_mail(now: &Mail) -> Option<Mail> {
    let f = Form::new("Send Mail", 440, 350);
    let to = f.text(60, 8, 150, "To:", &now.to);
    let cc = f.text(276, 8, 156, "CC:", &now.cc);
    let bcc = f.text(276, 34, 156, "BC:", &now.bcc);
    let subject = f.text(60, 60, 372, "Subject:", &now.subject);
    f.note(8, 84, 200, 18, "Message:");
    let mut message = MultilineInput::new(8, 104, 424, 120, "");
    message.set_text_size(PX);
    message.set_wrap(true);
    message.set_value(&now.message);
    f.note(8, 226, 200, 18, "Attachments:");
    let attachments = f.text(8, 246, 394, "", &now.attachments);
    browse_button(406, 246, &attachments);
    f.note(8, 272, 424, 30, "OK shows the message in your mail program. Nothing is sent until you send it there.");
    f.run(308).then(|| Mail {
        to: to.value(),
        cc: cc.value(),
        bcc: bcc.value(),
        subject: subject.value(),
        message: message.value(),
        attachments: attachments.value(),
    })
}

// -------------------------------------------------- Remote files, windows and printers

pub struct RemoteFile {
    pub host: String,
    pub path: String,
    pub insert: bool,
}

/// The hosts of the user's `~/.ssh/config` and of `/etc/hosts`, without this machine's own names.
fn known_hosts() -> Vec<String> {
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
    hosts_in(&read(home.join(".ssh").join("config")), &read(PathBuf::from("/etc/hosts")))
}

fn hosts_in(ssh: &str, hosts: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in ssh.lines() {
        let mut words = line.split(|c: char| c.is_whitespace() || c == '=').filter(|w| !w.is_empty());
        if words.next().is_some_and(|w| w.eq_ignore_ascii_case("host")) {
            out.extend(words.filter(|w| !w.contains(['*', '?', '!'])).map(String::from));
        }
    }
    for line in hosts.lines() {
        let mut words = line.split('#').next().unwrap_or("").split_whitespace();
        let here = words.next().is_none_or(|a| a.starts_with("127.") || a.contains(':'));
        out.extend(words.next().filter(|_| !here).map(String::from));
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|h| seen.insert(h.clone()));
    out
}

/// "Remote Open" (292 x 176) and "Remote Save" (292 x 104).
pub fn remote(save: bool, now: (&str, &str)) -> Option<RemoteFile> {
    let f = Form::new(if save { "Remote Save" } else { "Remote Open" }, 320, 190);
    let host = f.text(120, 8, 160, "Hostname:", now.0);
    // WP lists the hosts the system knows.
    let mut hosts = fltk::menu::MenuButton::new(284, 8, 26, 22, "");
    hosts.set_tooltip("Hosts");
    hosts.set_text_size(PX);
    let known = known_hosts();
    if known.is_empty() {
        hosts.deactivate();
    }
    known.iter().for_each(|h| _ = hosts.add_choice(&h.replace('/', "\\/")));
    {
        let mut host = host.clone();
        hosts.set_callback(move |m| {
            if let Some(h) = m.choice() {
                host.set_value(&h);
            }
        });
    }
    let path = f.text(120, 34, 190, "Path and filename:", now.1);
    let options = (!save).then(|| {
        f.frame(8, 76, 304, 54, "Options");
        f.radios(&[(14, 80, "Open New Document Window"), (14, 104, "Insert File Into Current Document")], 0)
    });
    f.run(if save { 66 } else { 140 }).then(|| RemoteFile {
        host: host.value().trim().to_string(),
        path: path.value().trim().to_string(),
        insert: options.is_some_and(|o| o.chosen() == 1),
    })
}

/// "Remote Display" (193 x 152): the X display for another window.
pub fn remote_display() -> Option<String> {
    let f = Form::new("Remote Display", 300, 120);
    f.note(8, 6, 284, 18, "Enter Remote Display (host:number):");
    let field = f.text(8, 30, 284, "", "");
    f.run(66).then(|| field.value().trim().to_string()).filter(|d| !d.is_empty())
}

/// A printer's list of jobs.
pub struct Job {
    pub id: String,
    pub about: String,
}

/// Program > Printer Control: the printers and their jobs. `cancel` takes the number of a job,
/// `read` gives the lists again.
pub fn printer_control(read: &dyn Fn() -> (Vec<String>, Vec<Job>), cancel: &dyn Fn(&str) -> Result<(), String>) {
    let mut again = true;
    let mut problem = String::new();
    while std::mem::take(&mut again) {
        let (printers, jobs) = read();
        let win = window("Printer Control", 460, 330);
        label(8, 4, 200, "Printers");
        let mut left = list(8, 24, 444, 70);
        printers.iter().for_each(|p| left.add(p));
        if printers.is_empty() {
            left.add("No printers were found.");
        }
        label(8, 98, 200, "Print Jobs");
        let mut queue = list(8, 118, 444, 140);
        jobs.iter().for_each(|j| queue.add(&format!("{}   {}", j.id, j.about)));
        label(8, 262, 444, &problem);
        line(284, 460);
        let (_b, stop) = closing(10, 295, 110, "Cancel Job", &win);
        let (_r, refresh) = closing(130, 295, 80, "Refresh", &win);
        let (_c, _) = closing(320, 295, 60, "Close", &win);
        let _help = help_button(402, 295, 48, 26);
        wait(win);
        problem.clear();
        if stop.get() {
            again = true;
            if let Some(j) = usize::try_from(queue.value() - 1).ok().and_then(|i| jobs.get(i)) {
                problem = cancel(&j.id).err().unwrap_or_else(|| format!("{} cancelled", j.id));
            }
        } else if refresh.get() {
            again = true;
        }
    }
}
