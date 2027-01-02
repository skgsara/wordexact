//! Window > New Window and Open Window: document windows of their own.
//!
//! Every window is a process of its own, with its own documents. They share the clipboard with its codes
//! through files in a directory that only the user can read, and that the last window removes.

use crate::state::AppState;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::{env, fs, io, process};
use wp_core::{CopiedText, Document, WpdPrefix};

/// Tells a window where the shared directory is.
const DIR_VARIABLE: &str = "WORDEXACT_WINDOWS";
/// The last File > Exit: who asked, and when.
const EXIT: &str = "exit";
const CODES: &str = "clipboard.wpd";
const TEXT: &str = "clipboard.txt";

static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Called at the start: join the windows that this one was opened from.
pub fn join() {
    if let Some(dir) = env::var_os(DIR_VARIABLE).map(PathBuf::from).filter(|d| d.is_dir()) {
        if fs::write(dir.join(process::id().to_string()), "").is_ok() {
            _ = DIR.set(dir);
        }
    }
}

fn private_dir() -> io::Result<PathBuf> {
    let base = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(env::temp_dir);
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let dir = base.join(format!("wordexact-{}-{time}", process::id()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
    }
    #[cfg(not(unix))]
    fs::create_dir(&dir)?;
    Ok(dir)
}

fn shared_dir() -> io::Result<&'static PathBuf> {
    if DIR.get().is_none() {
        let dir = private_dir()?;
        fs::write(dir.join(process::id().to_string()), "")?;
        _ = DIR.set(dir);
    }
    DIR.get().ok_or_else(|| io::Error::other("no shared directory"))
}

/// Open a window with a new document, or with the one at `path`.
pub fn open(state: &AppState, path: Option<&Path>) -> Result<(), String> {
    let mut command = Command::new(env::current_exe().map_err(|e| format!("No new window could be opened: {e}"))?);
    if let Ok(dir) = shared_dir() {
        command.env(DIR_VARIABLE, dir);
        share_clipboard(state);
    }
    // The usual file need not be there yet, and the window finds it by itself.
    if let Some(prefs) = state.prefs_path.as_ref().filter(|p| **p != AppState::default_prefs_path()) {
        command.arg("--prefs").arg(prefs);
    }
    if let Some(path) = path {
        command.arg(path);
    }
    command.stdin(Stdio::null());
    let mut child = command.spawn().map_err(|e| format!("No new window could be opened: {e}"))?;
    // Take note of its end, so that it does not stay behind in the list of processes.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// File > Exit ends the other windows too: each asks for its own documents.
pub fn ask_to_exit() {
    if let Some(dir) = DIR.get() {
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        _ = fs::write(dir.join(EXIT), format!("{} {time}", process::id()));
    }
}

/// What this window knows of the others.
pub struct Seen {
    settings: Option<std::time::SystemTime>,
    exit: Option<String>,
}

/// What has happened in other windows.
#[derive(Default)]
pub struct News {
    pub preferences: bool,
    pub exit: bool,
}

fn changed_at(state: &AppState) -> Option<std::time::SystemTime> {
    fs::metadata(state.prefs_path.as_ref()?).ok()?.modified().ok()
}

fn last_exit() -> Option<String> {
    fs::read_to_string(DIR.get()?.join(EXIT)).ok()
}

impl Seen {
    pub fn new(state: &AppState) -> Self {
        Self { settings: changed_at(state), exit: last_exit() }
    }

    /// Takes over preferences another window has kept.
    pub fn look(&mut self, state: &mut AppState) -> News {
        let mut news = News::default();
        let settings = changed_at(state);
        if settings != self.settings {
            self.settings = settings;
            news.preferences = state.take_kept_preferences();
        }
        let exit = last_exit();
        if exit != self.exit {
            self.exit = exit;
            news.exit = self.exit.is_some();
        }
        news
    }
}

/// This window ends. Without other windows nothing stays behind.
pub fn leave() {
    let Some(dir) = DIR.get() else { return };
    _ = fs::remove_file(dir.join(process::id().to_string()));
    let others = fs::read_dir(dir).into_iter().flatten().flatten();
    if !others.into_iter().any(|e| e.file_name().to_str().is_some_and(|n| n.parse::<u32>().is_ok())) {
        for name in [CODES, TEXT, EXIT] {
            _ = fs::remove_file(dir.join(name));
        }
        _ = fs::remove_dir(dir);
    }
}

/// Something was copied: give the other windows its codes too.
pub fn share_clipboard(state: &AppState) {
    let (Some(dir), Some((text, codes, prefix))) = (DIR.get(), state.clipboard()) else { return };
    write_to(dir, text, codes, prefix.as_ref());
}

fn write_to(dir: &Path, text: &str, codes: &CopiedText, prefix: Option<&WpdPrefix>) {
    let mut doc = Document::new();
    doc.insert_copied_from(prefix, codes);
    // First the codes: a window that reads in between finds the old text and leaves them alone.
    _ = fs::remove_file(dir.join(TEXT));
    // The file has no place for some letters. The text alone, which other windows get from the system, has them.
    if doc.letters_without_a_place().0 > 0 {
        return;
    }
    if fs::write(dir.join(CODES), doc.to_wpd_bytes()).is_ok() {
        _ = fs::write(dir.join(TEXT), text);
    }
}

fn read_from(dir: &Path, text: &str) -> Option<(CopiedText, Option<WpdPrefix>)> {
    if fs::read_to_string(dir.join(TEXT)).ok()? != text {
        return None;
    }
    let doc = Document::from_wpd_bytes(&fs::read(dir.join(CODES)).ok()?).ok()?;
    Some((doc.copied_range(doc.min_cursor(), doc.tokens().len()), doc.wpd_prefix().cloned()))
}

/// `text` is about to be pasted: if another window copied it, take its codes.
pub fn fetch_clipboard(state: &mut AppState, text: &str) {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    if state.clipboard().is_some_and(|c| c.0 == text) {
        return;
    }
    if let Some((codes, prefix)) = DIR.get().and_then(|dir| read_from(dir, &text)) {
        state.set_clipboard(text, codes, prefix);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wp_core::{Attribute, Token};

    #[test]
    fn codes_go_from_window_to_window() {
        let dir = private_dir().unwrap();
        let mut doc = Document::new();
        doc.insert_str("a");
        doc.insert_token(Token::AttrOn(Attribute::Bold));
        doc.insert_str("b");
        doc.insert_token(Token::AttrOff(Attribute::Bold));
        write_to(&dir, "ab", &doc.copied_range(doc.min_cursor(), doc.tokens().len()), doc.wpd_prefix());
        assert!(read_from(&dir, "other").is_none(), "what another program copied since");
        let (codes, _) = read_from(&dir, "ab").unwrap();
        assert!(codes.tokens().contains(&Token::AttrOn(Attribute::Bold)));
        doc.insert_str("\u{6F22}");
        write_to(&dir, "ab\u{6F22}", &doc.copied_range(doc.min_cursor(), doc.tokens().len()), doc.wpd_prefix());
        assert!(read_from(&dir, "ab\u{6F22}").is_none(), "the letter would come as a question mark");
        fs::remove_dir_all(dir).unwrap();
    }
}
