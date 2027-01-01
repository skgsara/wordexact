//! What the menus of WP's file dialog and its File Manager do to files. Nothing here writes over
//! a file: who calls asks first, and then deletes.

use std::fs;
use std::path::{Path, PathBuf};

/// A directory as WP's file dialog lists it: files on the left, directories on the right.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub files: Vec<String>,
    pub dirs: Vec<String>,
    /// Sum of the sizes of the files.
    pub bytes: u64,
}

/// Read `dir`: names sorted, hidden entries left out unless `hidden`.
pub fn list_dir(dir: &Path, hidden: bool) -> Listing {
    let mut out = Listing::default();
    let Ok(entries) = fs::read_dir(dir) else { return out };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') && !hidden {
            continue;
        }
        // Through a link to what it names, as an open would.
        match fs::metadata(e.path()).or_else(|_| e.metadata()) {
            Ok(m) if m.is_dir() => out.dirs.push(name),
            Ok(m) => {
                out.bytes += m.len();
                out.files.push(name);
            }
            Err(_) => {}
        }
    }
    out.files.sort_by_key(|n| n.to_lowercase());
    out.dirs.sort_by_key(|n| n.to_lowercase());
    out
}

/// What a name typed into the Filename field means in `dir`.
pub fn typed_path(dir: &Path, typed: &str) -> PathBuf {
    let typed = typed.trim();
    match typed.strip_prefix("~/").zip(std::env::var_os("HOME")) {
        Some((rest, home)) => PathBuf::from(home).join(rest),
        None => dir.join(typed),
    }
}

fn say(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// Where a file goes that is copied or moved to `to`: into it, if it is a directory.
pub fn destination(from: &Path, to: &Path) -> PathBuf {
    match from.file_name() {
        Some(name) if to.is_dir() => to.join(name),
        _ => to.to_path_buf(),
    }
}

/// Copy `from` to the new file `to`. An existing `to` is an error, also when it appears meanwhile.
pub fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let mut source = fs::File::open(from).map_err(|e| say(from, e))?;
    let mut target = fs::File::options().write(true).create_new(true).open(to).map_err(|e| say(to, e))?;
    // Who could not read the file cannot read the copy, from its first byte on.
    let modes = source.metadata().and_then(|m| target.set_permissions(m.permissions()));
    modes.and_then(|()| std::io::copy(&mut source, &mut target)).and_then(|_| target.sync_all()).map_err(|e| {
        let _ = fs::remove_file(to);
        say(to, e)
    })
}

/// Whether both are one file, by whatever way: another spelling, a link, or letters of another
/// case where the system makes no difference.
pub fn same(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Move or rename. To another disk it copies and then deletes the original.
pub fn rename(from: &Path, to: &Path) -> Result<(), String> {
    if same(from, to) {
        // Only the letters of the name change.
        let plain = from.parent() == to.parent() && !to.is_symlink();
        return if plain { fs::rename(from, to).map_err(|e| say(from, e)) } else { Err(format!("{} is the same file", to.display())) };
    }
    if to.exists() {
        return Err(format!("{} already exists", to.display()));
    }
    fs::rename(from, to).or_else(|_| {
        copy(from, to)?;
        fs::remove_file(from).map_err(|e| say(from, e))
    })
}

pub fn delete(path: &Path) -> Result<(), String> {
    fs::remove_file(path).map_err(|e| say(path, e))
}

/// The nine permission bits of a file; `None` where the system has none.
pub fn mode(path: &Path) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).ok().map(|m| m.permissions().mode() & 0o777)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

pub fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o777)).map_err(|e| say(path, e))
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        Err(format!("{}: this system has no such modes", path.display()))
    }
}

/// `rw-r--r--`
pub fn mode_string(mode: u32) -> String {
    (0..9).map(|i| if mode >> (8 - i) & 1 != 0 { ['r', 'w', 'x'][i % 3] } else { '-' }).collect()
}

/// Whether `name` fits a pattern with `*` and `?`, letters of any case.
pub fn fits(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.to_lowercase().chars().collect(), name.to_lowercase().chars().collect());
    let (mut i, mut j, mut star) = (0, 0, None);
    while j < n.len() {
        if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if i < p.len() && (p[i] == '?' || p[i] == n[j]) {
            (i, j) = (i + 1, j + 1);
        } else if let Some((s, from)) = star {
            (i, j) = (s + 1, from + 1);
            star = Some((s, from + 1));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// Largest file that is read to look for words or to be shown.
const MAX_READ: u64 = 32 << 20;

fn read_document(path: &Path) -> Option<(wp_core::Document, wp_core::DocumentFormat)> {
    let about = fs::metadata(path).ok()?;
    if !about.is_file() || about.len() > MAX_READ {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    wp_core::import_document(&bytes, None, Some(path), None).ok()
}

/// Text of a file and the name of its format, for the viewer.
pub fn view(path: &Path) -> Result<(String, String), String> {
    let about = fs::metadata(path).map_err(|e| say(path, e))?;
    if !about.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    if about.len() > MAX_READ {
        return Err(format!("{} is too large to show", path.display()));
    }
    let bytes = fs::read(path).map_err(|e| say(path, e))?;
    wp_core::import_document(&bytes, None, Some(path), None)
        .map(|(d, f)| (d.plain_text(), f.display_name().to_string()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The descriptive name in the summary of a WordPerfect file.
pub fn descriptive_name(path: &Path) -> Option<String> {
    use std::io::Read;
    // The summary is in the prefix, in front of the text; most prefixes are far smaller.
    let mut head = Vec::new();
    fs::File::open(path).ok()?.take(1 << 20).read_to_end(&mut head).ok()?;
    if !head.starts_with(b"\xFFWPC") {
        return None;
    }
    let prefix = wp_core::wpd::WpdPrefix::parse(&head).ok()?;
    prefix.document_summary().map(|s| s.descriptive_name).filter(|n| !n.trim().is_empty())
}

/// Whether a document holds a word pattern (`*` and `?` for letters). `first_page` looks only at
/// the text up to the first page break, 4000 letters at most.
pub fn holds_words(path: &Path, words: &str, first_page: bool) -> bool {
    let Some((doc, _)) = read_document(path) else { return false };
    let mut text = doc.plain_text();
    if first_page {
        let end = text.char_indices().nth(4000).map_or(text.len(), |c| c.0);
        text.truncate(text[..end].find('\u{C}').unwrap_or(end));
    }
    let words = words.trim().to_lowercase();
    if !words.contains(['*', '?']) {
        return text.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ").contains(&words);
    }
    let split = |s: &str| -> Vec<String> {
        s.split(|c: char| !(c.is_alphanumeric() || matches!(c, '*' | '?' | '\'' | '-'))).filter(|w| !w.is_empty()).map(str::to_string).collect()
    };
    let (text, words) = (split(&text), split(&words));
    !words.is_empty() && text.windows(words.len()).any(|t| t.iter().zip(&words).all(|(t, w)| fits(w, t)))
}

/// What QuickFinder looks for.
#[derive(Debug, Clone, Default)]
pub struct Search {
    pub folder: PathBuf,
    pub subfolders: bool,
    /// Patterns for names, separated by blanks or `;`.
    pub names: String,
    pub words: String,
    /// Only files changed in so many days, if not 0.
    pub days: u64,
    pub documents_only: bool,
}

/// The files that fit, sorted. Links to directories are not followed, so this ends.
pub fn find(s: &Search) -> Vec<PathBuf> {
    let patterns: Vec<&str> = s.names.split([';', ' ']).filter(|p| !p.is_empty()).collect();
    let (mut todo, mut out, mut seen) = (vec![(s.folder.clone(), 0)], Vec::new(), 0usize);
    while let Some((dir, depth)) = todo.pop() {
        for e in fs::read_dir(&dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 200_000 || out.len() >= 5000 {
                break;
            }
            let (path, Ok(kind)) = (e.path(), e.file_type()) else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if kind.is_dir() && s.subfolders && depth < 32 {
                todo.push((path, depth + 1));
                continue;
            }
            let young = || {
                let age = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok());
                s.days == 0 || age.is_none_or(|a| a.as_secs() <= s.days * 86_400)
            };
            let is_document = || {
                use std::io::Read;
                let mut head = [0u8; 4];
                fs::File::open(&path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head == *b"\xFFWPC"
            };
            if kind.is_file()
                && (patterns.is_empty() || patterns.iter().any(|p| fits(p, &name)))
                && young()
                && (!s.documents_only || is_document())
                && (s.words.trim().is_empty() || holds_words(&path, &s.words, false))
            {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("wx_{name}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(d.join("Sub")).unwrap();
            Self(d)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_directory_is_listed_as_files_and_directories_without_hidden_entries() {
        let d = Dir::new("list");
        let dir = &d.0;
        fs::write(dir.join("b.wpd"), b"12345").unwrap();
        fs::write(dir.join("A.txt"), b"1").unwrap();
        fs::write(dir.join(".hidden"), b"1").unwrap();
        let l = list_dir(dir, false);
        assert_eq!((l.files.clone(), l.dirs.clone(), l.bytes), (vec!["A.txt".to_string(), "b.wpd".to_string()], vec!["Sub".to_string()], 6));
        assert_eq!(list_dir(dir, true).files.len(), 3);
        assert_eq!(typed_path(dir, " b.wpd "), dir.join("b.wpd"));
        // A full path stands for itself ("/etc/x" is not one on Windows, where it lacks a drive).
        let full = dir.join("Sub").join("x");
        assert_eq!(typed_path(dir, full.to_str().unwrap()), full);
        assert_eq!(list_dir(&dir.join("missing"), false), Listing::default());
    }

    #[test]
    fn copies_and_moves_never_write_over_a_file() {
        let d = Dir::new("copy");
        let (a, b, sub) = (d.0.join("a"), d.0.join("b"), d.0.join("Sub"));
        fs::write(&a, b"A").unwrap();
        fs::write(&b, b"B").unwrap();
        assert!(copy(&a, &b).is_err() && rename(&a, &b).is_err());
        // The same file by another way: moving it there must not delete it.
        let around = sub.join("..").join("a");
        assert!(same(&a, &around) && !same(&a, &b));
        assert!(rename(&a, &around).is_err() && fs::read(&a).unwrap() == b"A");
        assert_eq!(fs::read(&b).unwrap(), b"B");
        copy(&a, &destination(&a, &sub)).unwrap();
        #[cfg(unix)]
        {
            set_mode(&a, 0o600).unwrap();
            copy(&a, &d.0.join("private")).unwrap();
            assert_eq!(mode(&d.0.join("private")), Some(0o600));
        }
        rename(&a, &d.0.join("c")).unwrap();
        assert!(!a.exists() && fs::read(sub.join("a")).unwrap() == b"A" && fs::read(d.0.join("c")).unwrap() == b"A");
    }

    #[test]
    fn files_are_found_by_name_and_words() {
        assert!(fits("*.wp?", "Letter.WPD") && !fits("*.wp?", "letter.wp") && fits("*", "") && fits("a*b*c", "aXbYbc"));
        let d = Dir::new("find");
        let mut doc = wp_core::Document::new();
        doc.insert_str("The quick brown\nfox");
        fs::write(d.0.join("one.wpd"), doc.to_wpd_bytes()).unwrap();
        fs::write(d.0.join("Sub/two.txt"), b"quick notes").unwrap();
        let search = |names: &str, words: &str, subfolders, documents_only| {
            find(&Search { folder: d.0.clone(), subfolders, names: names.into(), words: words.into(), days: 0, documents_only }).len()
        };
        assert_eq!(search("", "quick", true, false), 2);
        assert_eq!(search("", "quick", false, false), 1);
        assert_eq!(search("*.txt", "", true, false), 1);
        assert_eq!(search("", "brown fox", true, true), 1);
        assert_eq!(search("", "qu?ck br*", true, false), 1);
        assert_eq!(search("", "missing", true, false), 0);
    }

    #[test]
    fn modes_are_shown_as_letters() {
        assert_eq!(mode_string(0o754), "rwxr-xr--");
    }
}
