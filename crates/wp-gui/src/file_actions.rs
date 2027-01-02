//! Commands of the File menu, of Insert > Spreadsheet/Database and of WP's control window
//! (docs/re/41-file-menu.md).

use crate::dialogs::{button_dialog, show_error_dialog, PrintWhat};
use crate::file_dialog::{self, Picked, SaveTarget};
use crate::file_forms::{self as forms, Job, Mail, Publisher, SheetChoice, TemplateAnswer};
use crate::state::AppState;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use wp_core::dates::DateTime;
use wp_core::prefs::FileMenuPrefs;
use wp_core::sheet_link::{self, SheetTarget};
use wp_core::templates;
use wp_core::versions::{self, VersionFile};
use wp_core::Document;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileAction {
    ExpressDocs,
    RemoteOpen,
    RemoteSave,
    VersionSave,
    VersionRetrieve,
    VersionRetrieveDocument,
    VersionPreferences,
    PrintDocument,
    InternetPublisher,
    SendMail,
    SendHtml,
    FileManager,
    PrinterControl,
    RemoteWindow,
    SheetImport,
    SheetLink,
    SheetEdit,
    SheetUpdate,
    SheetOptions,
    /// The web browser of the system.
    Browse,
}

impl FileAction {
    /// Whether it works on the file or all of the document, never on a header, note or box that is
    /// being edited.
    pub fn is_for_whole_document(&self) -> bool {
        !matches!(self, Self::SheetImport | Self::SheetLink | Self::SheetEdit | Self::SheetOptions)
    }
}

type State = Rc<RefCell<AppState>>;

fn fail(r: Result<(), String>) {
    if let Err(e) = r {
        show_error_dialog(&e);
    }
}

fn prefs(state: &State) -> FileMenuPrefs {
    state.borrow().preferences().file_menu.clone()
}

/// Change what the dialogs remember, and keep it for the next time the program runs.
pub(crate) fn set_prefs(state: &State, change: impl FnOnce(&mut FileMenuPrefs)) {
    let mut st = state.borrow_mut();
    let mut all = st.preferences().clone();
    change(&mut all.file_menu);
    if all.file_menu != st.preferences().file_menu {
        st.set_file_menu_prefs(all.file_menu);
        let path = st.prefs_path.clone().unwrap_or_else(AppState::default_prefs_path);
        let message = st.save_preferences_file(&path);
        drop(st);
        fail(message);
    }
}

fn directory(state: &State) -> Option<PathBuf> {
    state.borrow().file_path().and_then(Path::parent).map(Path::to_path_buf)
}

/// A directory of wordexact's own, beside its settings.
fn own_directory(state: &State, name: &str) -> PathBuf {
    let settings = state.borrow().prefs_path.clone().unwrap_or_else(AppState::default_prefs_path);
    settings.parent().unwrap_or(Path::new("")).join(name)
}

/// The chosen directory, or one of our own.
fn directory_of(state: &State, chosen: &str, name: &str) -> PathBuf {
    if chosen.trim().is_empty() { own_directory(state, name) } else { PathBuf::from(chosen) }
}

// ------------------------------------------------------------- Open and Save As

pub fn ask_save_as(state: &State, suggested: Option<&Path>) -> Option<SaveTarget> {
    let quick = prefs(state).quicklist;
    file_dialog::save_as(suggested, &quick, &mut |list| set_prefs(state, |p| p.quicklist = list))
}

/// File > Open and Program > File Manager.
pub fn open(state: &State, manager: bool) -> bool {
    let (dir, quick) = (directory(state), prefs(state).quicklist);
    let mut keep = |list: String| set_prefs(state, |p| p.quicklist = list);
    let picked = if manager {
        file_dialog::file_manager(dir.as_deref(), &quick, &mut keep)
    } else {
        file_dialog::open(dir.as_deref(), &quick, &mut keep)
    };
    match picked {
        Some(Picked::Open(path)) => crate::open_asking(state, &path),
        Some(Picked::Print(path)) => {
            print_file(state, &path);
            true
        }
        Some(Picked::SaveVersion(path)) => {
            let saved = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()));
            match saved {
                Ok(bytes) => save_version(state, &path, bytes),
                Err(e) => show_error_dialog(&e),
            }
            true
        }
        Some(Picked::Versions(path)) => retrieve(state, &path),
        None => false,
    }
}

/// Choose a picture to insert.
pub fn pick_image(state: &State) -> Option<(PathBuf, bool)> {
    let (dir, quick) = (directory(state), prefs(state).quicklist);
    file_dialog::insert_image(dir.as_deref(), &quick)
}

/// Choose a file without opening it, for a command that reads it.
pub fn pick(state: &State) -> Option<PathBuf> {
    let (dir, quick) = (directory(state), prefs(state).quicklist);
    file_dialog::insert_file(dir.as_deref(), &quick)
}

// ----------------------------------------------------------------------- Print

/// WP's Print Document: the whole document to the usual printer, without a dialog.
fn print_now(state: &State) {
    state.borrow_mut().finish_layout();
    let result = {
        let st = state.borrow();
        let title = st.document_display_name(st.active_document_index());
        st.print_active_document(&print_options(title, st.document().duplex()))
    };
    told(state, result);
}

/// The Print dialog's OK.
pub fn print_as_asked(
    state: &State,
    what: &PrintWhat,
    range: Option<&wp_core::PrintRange>,
    no_graphics: bool,
    with_summary: bool,
    opts: &wp_core::PrintJobOptions,
) -> Result<wp_core::PrintJobReport, String> {
    let st = state.borrow();
    let doc = st.document();
    let whole = || doc.document_summary().map(|s| summary_page(&s)).ok_or_else(|| "This document has no summary".to_string());
    let report = match what {
        PrintWhat::Document => st.print_range_of(doc, range, opts, no_graphics),
        PrintWhat::Summary => st.print_document_with(&whole()?, opts, no_graphics),
        PrintWhat::SelectedText => {
            let (a, b) = st.normalized_selection().ok_or("No text is selected")?;
            st.print_document_with(&only_selection(doc, a, b), opts, no_graphics)
        }
        PrintWhat::File(path) => {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let (doc, _) = wp_core::import_document(&bytes, None, Some(path), None).map_err(|e| format!("{}: {e}", path.display()))?;
            st.print_document_with(&doc, opts, no_graphics)
        }
    }?;
    // A job of its own; into a file only one goes.
    if with_summary && *what == PrintWhat::Document && opts.spool_to_file.is_none() {
        st.print_document_with(&whole()?, opts, false)?;
    }
    Ok(report)
}

/// Print the document summary alone.
pub(crate) fn print_summary(state: &State) {
    let page = state.borrow().document_summary().map(|s| summary_page(&s));
    let Some(page) = page else { return };
    let result = state.borrow().print_document(&page, &print_options("Document Summary".into(), page.duplex()));
    told(state, result);
}

/// Print a document that is in no window, such as an envelope.
pub(crate) fn print_alone(state: &State, doc: &Document, title: &str) {
    let result = state.borrow().print_document(doc, &print_options(title.into(), doc.duplex()));
    told(state, result);
}

/// A page of the help, printed by its Print button.
pub(crate) fn print_help(state: &State, title: &str, text: &str) {
    let mut doc = Document::new();
    doc.insert_str(text);
    let result = state.borrow().print_document(&doc, &print_options(format!("Help - {title}"), doc.duplex()));
    told(state, result);
}

/// The document summary as a page.
pub(crate) fn summary_page(s: &wp_core::DocumentSummary) -> Document {
    let mut doc = Document::new();
    let date = |d: &Option<wp_core::SummaryDate>| d.as_ref().map(wp_core::SummaryDate::format_iso).unwrap_or_default();
    for (name, value) in [
        ("Descriptive Name", s.descriptive_name.clone()),
        ("Descriptive Type", s.descriptive_type.clone()),
        ("Creation Date", date(&s.creation_date)),
        ("Revision Date", date(&s.revision_date)),
        ("Author", s.author.clone()),
        ("Typist", s.typist.clone()),
        ("Subject", s.subject.clone()),
        ("Account", s.account.clone()),
        ("Keywords", s.keywords.clone()),
        ("Abstract", s.abstract_text.clone()),
    ] {
        if !value.trim().is_empty() {
            doc.toggle_attribute(wp_core::Attribute::Bold);
            doc.insert_str(&format!("{name}:"));
            doc.toggle_attribute(wp_core::Attribute::Bold);
            doc.insert_str(&format!(" {value}\n\n"));
        }
    }
    doc
}

/// The selected text alone, with the formatting that holds where it begins.
fn only_selection(doc: &Document, a: usize, b: usize) -> Document {
    use wp_core::Token;
    let text = |t: &Token| {
        t.is_paragraph_end()
            || t.to_plain_text().is_some()
            || matches!(t, Token::RawVariable(f) if matches!(f.group, 0xD0 | 0xD7 | 0xDF | 0xE0) || (f.group == 0xD4 && (0x2A..=0x2C).contains(&f.subgroup)))
    };
    let first = doc.min_cursor();
    let tokens: Vec<Token> =
        doc.tokens().iter().enumerate().take(b).skip(first).filter(|(i, t)| *i >= a || !text(t)).map(|(_, t)| t.clone()).collect();
    let mut out = doc.clone();
    out.replace_body_tokens_preserving_prefix(tokens);
    out
}

/// Files > Print File(s): a file that stays closed.
fn print_file(state: &State, path: &Path) {
    let doc = std::fs::read(path)
        .map_err(|e| format!("{}: {e}", path.display()))
        .and_then(|b| wp_core::import_document(&b, None, Some(path), None).map_err(|e| format!("{}: {e}", path.display())));
    let result = doc.and_then(|(doc, _)| {
        let title = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        state.borrow().print_document(&doc, &print_options(title, doc.duplex()))
    });
    told(state, result);
}

fn print_options(title: String, duplex: wp_core::DuplexMode) -> wp_core::PrintJobOptions {
    wp_core::PrintJobOptions {
        job_title: title,
        duplex,
        export_options: wp_core::ExportOptions { font_embed_mode: wp_core::FontEmbedMode::EmbedType1, ..Default::default() },
        ..Default::default()
    }
}

fn told(state: &State, result: Result<wp_core::PrintJobReport, String>) {
    match result {
        Ok(r) => state.borrow_mut().set_status_message(format!("Printed ({} bytes)", r.payload_bytes)),
        Err(e) => show_error_dialog(&e),
    }
}

fn output(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program).args(args).stdin(Stdio::null()).output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if said.is_empty() { format!("{program} failed") } else { said })
}

fn printer_control() {
    let read = || {
        let printers = wp_core::list_printers().into_iter().map(|p| format!("{}{}", p.name, if p.is_default { " (default)" } else { "" })).collect();
        // `name-12   ann   1024   Fri 01 Jan 2027`
        let jobs = output("lpstat", &["-o"]).unwrap_or_default();
        let jobs = jobs
            .lines()
            .filter_map(|l| l.split_once(char::is_whitespace))
            .map(|(id, about)| Job { id: id.into(), about: about.split_whitespace().collect::<Vec<_>>().join(" ") })
            .collect();
        (printers, jobs)
    };
    let cancel = |id: &str| {
        if id.starts_with('-') {
            return Err(format!("{id} is no job"));
        }
        output("cancel", &[id]).map(|_| ())
    };
    forms::printer_control(&read, &cancel);
}

// ------------------------------------------------------------------ ExpressDocs

fn express_docs(state: &State) -> bool {
    // As WP does, the Personal Info is asked for at the first use.
    if prefs(state).personal.iter().all(String::is_empty) {
        if let Some(info) = forms::personal_info(&Default::default()) {
            set_prefs(state, |p| p.personal = info);
        }
    }
    loop {
        let p = prefs(state);
        let folder = directory_of(state, &p.templates_dir, "templates");
        let all = templates::list(Some(&folder));
        let choice = match forms::express_docs(&all, &folder) {
            None => return false,
            Some(TemplateAnswer::PersonalInfo) => {
                if let Some(info) = forms::personal_info(&p.personal) {
                    set_prefs(state, |p| p.personal = info);
                }
                continue;
            }
            Some(TemplateAnswer::FileInfo(entry)) => {
                if let (Some(text), Some(path)) = (forms::template_info(&entry), &entry.path) {
                    fail(templates::describe(path, &text));
                }
                continue;
            }
            Some(TemplateAnswer::Folder) => {
                let question = "Directory with your own templates (.wpt files). Empty for the usual one:";
                if let Some(d) = forms::ask_path("ExpressDocs Directory", question, &p.templates_dir) {
                    set_prefs(state, |p| p.templates_dir = d);
                }
                continue;
            }
            Some(TemplateAnswer::Use(c)) => c,
        };
        let filled = templates::open(&choice.entry).and_then(|form| templates::fill(&form, &p.personal, None, &mut |q, title| forms::prompt(title, q)));
        return match filled {
            Ok(Some(doc)) => {
                let mut st = state.borrow_mut();
                if choice.new_window || !st.document().plain_text().is_empty() {
                    st.open_made_document(doc, &choice.entry.description);
                } else {
                    st.replace_empty_document(doc);
                }
                true
            }
            Ok(None) => false,
            Err(e) => {
                show_error_dialog(&e);
                false
            }
        };
    }
}

// -------------------------------------------------------------- Version Control

/// The version file of a document: in the one directory, or beside it. One that is there counts.
fn version_file(state: &State, document: &Path) -> PathBuf {
    let p = prefs(state);
    let name = versions::file_name(document);
    let single = directory_of(state, &p.versions_dir, "versions").join(&name);
    let beside = document.parent().unwrap_or(Path::new("")).join(&name);
    match (single.exists(), beside.exists()) {
        (true, false) => single,
        (false, true) => beside,
        _ if p.versions_single => single,
        _ => beside,
    }
}

fn full(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// Who saves a version: the name of the preferences, else that of the system.
fn user_name(state: &State) -> String {
    let name = state.borrow().preferences().environment.user_name.trim().to_string();
    let system = || std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
    if name.is_empty() { system() } else { name }
}

/// Put `data`, the file `document` as it is, among its versions.
fn save_version(state: &State, document: &Path, data: Vec<u8>) {
    let document = full(document);
    let file = version_file(state, &document);
    let mut all = match VersionFile::open(&file, &document) {
        Ok(f) => f,
        Err(e) => return show_error_dialog(&e),
    };
    let n = DateTime::now();
    let time = versions::dos_time(n.year as i32, n.month.into(), n.day.into(), n.hour.into(), n.minute.into(), n.second.into());
    let (p, user) = (prefs(state), user_name(state));
    let (mut file, result) = (file, match &mut all {
        None => {
            let Some(first) = forms::first_version(p.versions_single, p.versions_most) else { return };
            let mut f = VersionFile { most: first.most, ..VersionFile::default() };
            let r = f.add(data, "Initial Version", &user, first.permanent, time);
            all = Some(f);
            r.map(|n| (n, Some(first.single)))
        }
        Some(f) => {
            let Some((permanent, comment)) = forms::next_version(f.next) else { return };
            f.add(data, &comment, &user, permanent, time).map(|n| (n, None))
        }
    });
    let stored = result.and_then(|(number, single)| {
        let name = versions::file_name(&document);
        match single {
            Some(true) => file = directory_of(state, &p.versions_dir, "versions").join(name),
            Some(false) => file = document.parent().unwrap_or(Path::new("")).join(name),
            None => {}
        }
        all.as_mut().map_or(Ok(()), |f| f.store(&file, &document)).map(|()| number)
    });
    match stored {
        Ok(n) => state.borrow_mut().set_status_message(format!("Version {n} saved in {}", file.display())),
        Err(e) => show_error_dialog(&e),
    }
}

/// Save Current: WP first saves the document, which needs a name.
fn save_current_version(state: &State) -> bool {
    if state.borrow().file_path().is_none() {
        let q = "The document must have a name before a version can be created.\nDo you want to name the document now?";
        if button_dialog("Version Control", q, ["&Yes", "&No"]) != Some(0) {
            return false;
        }
    }
    let saved = {
        let st = state.borrow();
        st.file_path().is_some() && !st.is_dirty()
    };
    if !saved && !crate::try_save_current(state, false) {
        return false;
    }
    let Some(path) = state.borrow().file_path().map(Path::to_path_buf) else { return false };
    match std::fs::read(&path) {
        Ok(bytes) => save_version(state, &path, bytes),
        Err(e) => show_error_dialog(&format!("{}: {e}", path.display())),
    }
    true
}

/// Show the versions of `document` and bring one back.
fn retrieve(state: &State, document: &Path) -> bool {
    let document = full(document);
    let file = version_file(state, &document);
    let all = match VersionFile::open(&file, &document) {
        Ok(Some(f)) if !f.versions.is_empty() => f,
        Ok(_) => {
            show_error_dialog(&format!("There are no versions of {}", document.display()));
            return false;
        }
        Err(e) => {
            show_error_dialog(&e);
            return false;
        }
    };
    let Some(number) = forms::retrieve_version(&all) else { return false };
    let Some(version) = all.versions.iter().find(|v| v.number == number) else { return false };
    let q = format!("Replace {} with this version?\n\nNo opens the version as a new document.", document.display());
    match button_dialog("Version Control", &q, ["&Yes", "&No", "&Cancel"]) {
        Some(0) => {
            // Changes in the window must not be lost. They come first: saving them changes the file.
            let open = state.borrow().document_index_of(&document);
            if let Some(i) = open {
                if !crate::confirm_close_index(state, i) {
                    return false;
                }
            }
            // So must what is in the file now: it becomes a version, if it is none yet.
            let now = match std::fs::read(&document) {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(e) => {
                    show_error_dialog(&format!("{}: {e}", document.display()));
                    return false;
                }
            };
            let mut kept = all.clone();
            if !now.is_empty() && !all.versions.iter().any(|v| v.data == now) {
                let n = DateTime::now();
                let time = versions::dos_time(n.year as i32, n.month.into(), n.day.into(), n.hour.into(), n.minute.into(), n.second.into());
                let done = kept
                    .add(now, &format!("Before version {number} came back"), &user_name(state), true, time)
                    .and_then(|_| kept.store(&file, &document));
                if let Err(e) = done {
                    show_error_dialog(&e);
                    return false;
                }
            }
            if state.borrow().in_use_elsewhere(&document) {
                show_error_dialog(&format!("{} is open in another program.", document.display()));
                return false;
            }
            if let Err(e) = wp_core::atomic_write(&document, &version.data) {
                show_error_dialog(&format!("{}: {e}", document.display()));
                return false;
            }
            if let Some(i) = open {
                state.borrow_mut().close_document_at(i);
            }
            crate::open_asking(state, &document)
        }
        Some(1) => match wp_core::import_document(&version.data, None, None, None) {
            Ok((doc, _)) => {
                state.borrow_mut().open_made_document(doc, &format!("Version {number}"));
                true
            }
            Err(e) => {
                show_error_dialog(&e.to_string());
                false
            }
        },
        _ => false,
    }
}

// ----------------------------------------------- Internet Publisher and Send to

fn publish(state: &State) {
    let suggested = {
        let st = state.borrow();
        st.file_path().map_or_else(|| PathBuf::from("document.html"), |p| p.with_extension("html"))
    };
    let Some((to, folder)) = forms::publish_to_html(&suggested.display().to_string()) else { return };
    if to.is_empty() {
        return;
    }
    // The links of a page are relative to it, so the directory stays beside it.
    if Path::new(&folder).is_absolute() || folder.contains("..") {
        return show_error_dialog("The directory of the images must be beside the page or below it.");
    }
    let to = PathBuf::from(to);
    if to.exists() && button_dialog("Publish to HTML", &format!("{} already exists.\nReplace it?", to.display()), ["&No", "&Yes"]) != Some(1) {
        return;
    }
    let result = wp_core::macro_files::publish_html(state.borrow().document(), &to, Some(&folder));
    match result {
        Ok(files) => {
            let mut st = state.borrow_mut();
            st.set_status_message(format!("Published {} ({} images)", to.display(), files.len() - 1));
        }
        Err(e) => show_error_dialog(&e),
    }
}

/// Codes a web page has no place for.
fn format_as_page(state: &State) {
    let count = state.borrow_mut().format_as_web_page();
    state.borrow_mut().set_status_message(format!("{count} codes that a web page cannot show were taken out (Undo brings them back)"));
}

fn internet_publisher(state: &State) -> bool {
    match forms::internet_publisher() {
        Some(Publisher::NewPage) => {
            let mut doc = Document::new();
            let heading = doc.ensure_builtin_heading_style(1);
            doc.insert_str("Title of the page\n\nText of the page\n");
            let (a, b) = doc.line_token_bounds(doc.min_cursor());
            doc.apply_style_to_range(heading, a, b);
            doc.move_cursor_doc_start();
            state.borrow_mut().open_made_document(doc, "Web page");
        }
        Some(Publisher::FormatAsPage) => format_as_page(state),
        Some(Publisher::Publish) => publish(state),
        Some(Publisher::Browse) => crate::help::browse_the_web(),
        None => return false,
    }
    true
}

/// A field of a message on one line, so that it cannot hold further fields.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn for_url(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~@,".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The program and its arguments that show `m` in the user's mail program. wordexact never sends:
/// all of these open a message for the user to read and send.
pub fn mail_command(m: &Mail) -> Result<(String, Vec<String>), String> {
    let (to, cc, bcc, subject) = (one_line(&m.to), one_line(&m.cc), one_line(&m.bcc), one_line(&m.subject));
    if [&to, &cc, &bcc].iter().any(|a| a.starts_with('-')) {
        return Err("An address cannot begin with a hyphen.".into());
    }
    let url = || {
        let mut out = format!("mailto:{}?subject={}", for_url(&to), for_url(&subject));
        for (k, v) in [("cc", &cc), ("bcc", &bcc), ("body", &m.message.replace('\n', "\r\n"))] {
            if !v.is_empty() {
                out += &format!("&{k}={}", for_url(v));
            }
        }
        out
    };
    let attachment = m.attachments.trim();
    if cfg!(windows) {
        return Ok(("rundll32.exe".into(), vec!["url.dll,FileProtocolHandler".into(), url()]));
    }
    if cfg!(target_os = "macos") {
        return Ok(if attachment.is_empty() {
            ("open".into(), vec![url()])
        } else {
            ("open".into(), vec!["-a".into(), "Mail".into(), attachment.into()])
        });
    }
    let mut args = vec!["--utf8".to_string()];
    for (k, v) in [("--cc", &cc), ("--bcc", &bcc), ("--subject", &subject), ("--body", &m.message), ("--attach", &attachment.to_string())] {
        if !v.is_empty() {
            args.extend([k.to_string(), v.clone()]);
        }
    }
    args.extend(Some(to).filter(|t| !t.is_empty()));
    Ok(("xdg-email".into(), args))
}

fn send_mail(state: &State) -> bool {
    // As WP: save the document and attach it, or write a message without it.
    let (name, dirty, saved) = {
        let st = state.borrow();
        (st.document_display_name(st.active_document_index()), st.is_dirty(), st.file_path().is_some())
    };
    let attach = match button_dialog("Send Mail", &format!("{}{name} and attach to mail?", if dirty || !saved { "Save " } else { "Take " }), ["&Yes", "&No", "&Cancel"]) {
        Some(0) => {
            if (dirty || !saved) && !crate::try_save_current(state, false) {
                return false;
            }
            state.borrow().file_path().map(|p| full(p).display().to_string()).unwrap_or_default()
        }
        Some(1) => String::new(),
        _ => return false,
    };
    let start = Mail { subject: if attach.is_empty() { String::new() } else { name }, attachments: attach, ..Mail::default() };
    let Some(mail) = forms::send_mail(&start) else { return true };
    let file = mail.attachments.trim();
    if !file.is_empty() && !Path::new(file).is_file() {
        show_error_dialog(&format!("File not found -- {file}"));
        return true;
    }
    let started = mail_command(&mail).and_then(|(program, args)| {
        let child = Command::new(&program).args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        child.map_err(|e| format!("Your mail program could not be started ({program}: {e})"))
    });
    match started {
        Ok(mut child) => {
            // The program may stay open as long as the message; nobody waits for it here.
            std::thread::spawn(move || child.wait());
            let more = if cfg!(windows) && !file.is_empty() { "; attach the file there" } else { "" };
            state.borrow_mut().set_status_message(format!("The message is in your mail program{more}"));
        }
        Err(e) => show_error_dialog(&e),
    }
    true
}

// --------------------------------------------------- Remote files and windows

thread_local! {
    static LAST_HOST: RefCell<String> = RefCell::default();
}

/// `host:path` for scp, or why it is none. Neither part can be taken for an option or a command.
pub fn remote_name(host: &str, path: &str) -> Result<String, String> {
    let good = |c: char| c.is_ascii_alphanumeric() || "@._-".contains(c);
    if host.is_empty() || host.starts_with('-') || !host.chars().all(good) {
        return Err(format!("{host:?} is not the name of a host"));
    }
    if path.is_empty() || path.chars().any(char::is_control) {
        return Err("Give the path and name of the file.".into());
    }
    Ok(format!("{host}:{path}"))
}

/// WP copies with `rcp`, which nobody runs any more. This is its successor `scp`, which needs a
/// key or an agent: there is no terminal to type a password in.
fn scp(from: &str, to: &str) -> Result<(), String> {
    output("scp", &["-B", "-q", "-o", "ConnectTimeout=15", "--", from, to]).map(|_| ())
}

/// A new directory for a file on its way, which nobody else can look into or has put there.
pub(crate) fn private_directory() -> Result<PathBuf, String> {
    for n in 0..1000 {
        let dir = std::env::temp_dir().join(format!("wordexact-remote-{}-{n}", std::process::id()));
        #[allow(unused_mut)]
        let mut new = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut new, 0o700);
        match new.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Err("no directory for the copy could be made".into())
}

fn remote_open(state: &State) -> bool {
    let host = LAST_HOST.with(|h| h.borrow().clone());
    let Some(r) = forms::remote(false, (&host, "")) else { return false };
    LAST_HOST.with(|h| h.borrow_mut().clone_from(&r.host));
    let name = match remote_name(&r.host, &r.path) {
        Ok(n) => n,
        Err(e) => {
            show_error_dialog(&e);
            return false;
        }
    };
    let dir = match private_directory() {
        Ok(d) => d,
        Err(e) => {
            show_error_dialog(&e);
            return false;
        }
    };
    let file = dir.join(Path::new(&r.path).file_name().unwrap_or("document".as_ref()));
    let got = scp(&name, &file.display().to_string());
    let result = got.and_then(|()| {
        if r.insert {
            return state.borrow_mut().insert_file(&file).map(|_| ());
        }
        let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
        let (doc, _) = wp_core::import_document(&bytes, None, Some(&file), None).map_err(|e| e.to_string())?;
        // A copy without a name: Save would otherwise write to the temporary file.
        state.borrow_mut().open_made_document(doc, &name);
        Ok(())
    });
    let _ = std::fs::remove_dir_all(&dir);
    fail(result.map_err(|e| format!("Remote File Error\n{e}")));
    true
}

fn remote_save(state: &State) -> bool {
    let (host, file) = (LAST_HOST.with(|h| h.borrow().clone()), state.borrow().file_path().map(Path::to_path_buf));
    let suggested = file.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some(r) = forms::remote(true, (&host, &suggested)) else { return false };
    LAST_HOST.with(|h| h.borrow_mut().clone_from(&r.host));
    let format = Path::new(&r.path).extension().and_then(|e| e.to_str()).and_then(wp_core::DocumentFormat::from_name);
    let format = format.filter(|f| f.is_written()).unwrap_or(wp_core::DocumentFormat::Wpd68);
    let result = remote_name(&r.host, &r.path).and_then(|name| {
        let bytes = wp_core::export_document(state.borrow().document(), format, None).map_err(|e| e.to_string())?;
        let dir = private_directory()?;
        let between = dir.join("document");
        let sent = std::fs::write(&between, &bytes).map_err(|e| e.to_string()).and_then(|()| scp(&between.display().to_string(), &name));
        let _ = std::fs::remove_dir_all(&dir);
        sent?;
        state.borrow_mut().set_status_message(format!("Saved a copy as {name}"));
        Ok(())
    });
    fail(result.map_err(|e| format!("Remote File Error\n{e}")));
    true
}

/// A window of a new wordexact on another X display.
fn remote_window() {
    if !cfg!(all(unix, not(target_os = "macos"))) {
        return show_error_dialog("Only the X Window System can show a window on another computer. This system does not use it.");
    }
    let Some(display) = forms::remote_display() else { return };
    let good = display.contains(':') && display.chars().all(|c| c.is_ascii_alphanumeric() || ".:-_[]/".contains(c));
    let started = if good {
        std::env::current_exe().and_then(|p| Command::new(p).env("DISPLAY", &display).env_remove("WAYLAND_DISPLAY").stdin(Stdio::null()).stderr(Stdio::piped()).spawn())
    } else {
        return show_error_dialog(&format!("{display:?} is not a display; write host:0"));
    };
    match started {
        Ok(mut child) => {
            // One that cannot open the display ends at once.
            std::thread::sleep(std::time::Duration::from_millis(1500));
            if matches!(child.try_wait(), Ok(Some(s)) if !s.success()) {
                show_error_dialog(&format!("The display {display} cannot be opened. It must allow windows of this computer."));
            }
            std::thread::spawn(move || child.wait());
        }
        Err(e) => show_error_dialog(&e.to_string()),
    }
}

// ------------------------------------------------------- Spreadsheet/Database

/// A path as text of a macro command.
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn target_name(t: SheetTarget) -> &'static str {
    match t {
        SheetTarget::Table => "WPTable!",
        SheetTarget::Text => "TabbedText!",
        SheetTarget::MergeData => "MergeData!",
    }
}

fn spreadsheet(state: &State, action: &FileAction) -> bool {
    let document = state.borrow().file_path().map(Path::to_path_buf);
    let editing = *action == FileAction::SheetEdit;
    let at = sheet_link::link_at(state.borrow().document());
    let now = match at.filter(|_| editing) {
        Some(i) => {
            let l = sheet_link::links(state.borrow().document()).swap_remove(i);
            SheetChoice { path: l.path, range: l.range, target: l.target }
        }
        None if editing => {
            show_error_dialog("Unable to find spreadsheet link");
            return false;
        }
        None => SheetChoice { path: String::new(), range: String::new(), target: SheetTarget::Table },
    };
    let (title, command) = match action {
        FileAction::SheetImport => ("Import Data", "ImportDoImport ()"),
        FileAction::SheetEdit => ("Edit Spreadsheet Link", "ImportDoEdit ()"),
        _ => ("Create Spreadsheet Link", "ImportDoLink ()"),
    };
    let Some(c) = forms::spreadsheet(title, &now, document.clone()) else { return false };
    let book = match sheet_link::load(&c.path, document.as_deref()) {
        Ok(b) => b,
        Err(e) => {
            show_error_dialog(&e);
            return false;
        }
    };
    let mut result = Ok(());
    let mut st = state.borrow_mut();
    st.apply_m1_edit(title, |doc, sel| {
        *sel = None;
        result = match at.filter(|_| editing) {
            Some(i) => sheet_link::change(doc, i, &book, &c.path, &c.range, c.target),
            None => {
                let link = (*action == FileAction::SheetLink).then_some(c.path.as_str());
                sheet_link::insert(doc, &book, &c.range, c.target, link)
            }
        };
    });
    for line in [
        "ImportSetSource (Spreadsheet!)".to_string(),
        format!("ImportSetDestination ({})", target_name(c.target)),
        format!("ImportSetFileName ({})", quoted(&c.path)),
        format!("ImportSetRange ({})", quoted(&c.range)),
        command.to_string(),
    ] {
        st.record_command(line);
    }
    drop(st);
    fail(result);
    true
}

fn update_links(state: &State) -> bool {
    if button_dialog("Update Spreadsheet Link", "Update All Spreadsheet Links?", ["&Yes", "&No"]) != Some(0) {
        return false;
    }
    if sheet_link::links(state.borrow().document()).is_empty() {
        show_error_dialog("Unable to find spreadsheet link");
        return false;
    }
    let document = state.borrow().file_path().map(Path::to_path_buf);
    let (mut done, mut problems) = (0, Vec::new());
    let mut st = state.borrow_mut();
    st.apply_m1_edit("Update Spreadsheet Links", |doc, sel| {
        *sel = None;
        (done, problems) = sheet_link::update_all(doc, document.as_deref());
    });
    st.record_command("ImportDoUpdate ()".into());
    st.set_status_message(format!("Spreadsheet links updated: {done}"));
    drop(st);
    if !problems.is_empty() {
        show_error_dialog(&problems.join("\n"));
    }
    true
}

/// Do a command; `true` if the window has to be drawn again.
pub fn run(action: FileAction, state: &State) -> bool {
    match action {
        FileAction::ExpressDocs => express_docs(state),
        FileAction::RemoteOpen => remote_open(state),
        FileAction::RemoteSave => remote_save(state),
        FileAction::VersionSave => save_current_version(state),
        FileAction::VersionRetrieve => {
            let path = state.borrow().file_path().map(Path::to_path_buf);
            match path {
                Some(p) => retrieve(state, &p),
                None => {
                    show_error_dialog("This document has no name and no versions yet.");
                    false
                }
            }
        }
        FileAction::Browse => {
            crate::help::browse_the_web();
            false
        }
        FileAction::VersionRetrieveDocument => file_dialog::choose_file(directory(state).as_deref()).is_some_and(|p| retrieve(state, &p)),
        FileAction::VersionPreferences => {
            let p = prefs(state);
            let usual = own_directory(state, "versions");
            if let Some((most, single, dir)) = forms::version_preferences(p.versions_most, p.versions_single, &p.versions_dir, &usual) {
                set_prefs(state, |p| (p.versions_most, p.versions_single, p.versions_dir) = (most, single, dir));
            }
            false
        }
        FileAction::PrintDocument => {
            print_now(state);
            true
        }
        FileAction::InternetPublisher => internet_publisher(state),
        FileAction::SendMail => send_mail(state),
        FileAction::SendHtml => {
            publish(state);
            true
        }
        FileAction::FileManager => open(state, true),
        FileAction::PrinterControl => {
            printer_control();
            false
        }
        FileAction::RemoteWindow => {
            remote_window();
            false
        }
        FileAction::SheetImport | FileAction::SheetLink | FileAction::SheetEdit => spreadsheet(state, &action),
        FileAction::SheetUpdate => update_links(state),
        FileAction::SheetOptions => {
            let p = prefs(state);
            let Some((on_open, icons)) = forms::link_options(p.links_on_open, p.link_icons) else { return false };
            set_prefs(state, |p| (p.links_on_open, p.link_icons) = (on_open, icons));
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_text_is_printed_alone_in_its_look() {
        let mut doc = Document::new();
        doc.insert_str("one\n");
        doc.insert_font_size(900);
        doc.insert_str("two three");
        let n = doc.tokens().len();
        let out = only_selection(&doc, n - 9, n - 6);
        assert_eq!(out.plain_text(), "two");
        assert!(out.reveal_codes_string().contains("[Font Size:18pt]two"), "{}", out.reveal_codes_string());
    }

    #[test]
    fn a_mail_is_only_shown_in_the_mail_program() {
        let m = Mail { to: "a@example.com".into(), subject: "Two\nBcc: x@example.com".into(), message: "Hi & bye\n".into(), attachments: "/tmp/a b.wpd".into(), ..Mail::default() };
        let (program, args) = mail_command(&m).unwrap();
        if cfg!(all(unix, not(target_os = "macos"))) {
            assert_eq!(program, "xdg-email");
            assert_eq!(args, ["--utf8", "--subject", "Two Bcc: x@example.com", "--body", "Hi & bye\n", "--attach", "/tmp/a b.wpd", "a@example.com"]);
        }
        assert!(mail_command(&Mail { to: "--attach /etc/passwd".into(), ..Mail::default() }).is_err());
        assert_eq!(for_url("a b&c=ä"), "a%20b%26c%3D%C3%A4");
    }

    #[test]
    fn remote_names_cannot_be_options() {
        assert_eq!(remote_name("ann@host.example", "/a b.wpd").unwrap(), "ann@host.example:/a b.wpd");
        for host in ["", "-oProxyCommand=x", "a b", "a;b", "a:b"] {
            assert!(remote_name(host, "x").is_err(), "{host}");
        }
        assert!(remote_name("host", "").is_err());
    }
}
