//! Crash- and disk-full-safe file replacement (std only).
//!
//! [`atomic_write`] never truncates the previous version of a file: the new contents go to a
//! temporary file in the same directory, are flushed to disk, and only then renamed over the
//! target. When the write fails (disk full, I/O error, lost permission) the old file is
//! untouched and the temporary file is removed. The file that a killed program leaves is removed
//! by a later save in the same directory.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const MAX_SYMLINK_DEPTH: usize = 40;
const MAX_TEMP_ATTEMPTS: usize = 64;
const TEMP_PREFIX: &str = ".wxsave-";
const TEMP_SUFFIX: &str = ".tmp";
/// Age from which a temporary file cannot belong to a running save, on this or another computer.
const STALE_AFTER: Duration = Duration::from_secs(3600);

/// Atomically replace (or create) `path` with `bytes`.
///
/// - Symbolic links are followed; the link itself is kept.
/// - Permission bits of an existing file are kept, and a file the caller may not write is
///   refused exactly as a plain write would refuse it.
/// - Files that a rename would damage (several hard links, an owner we cannot keep, a
///   directory we cannot create files in) are updated in place, reserving the space first so
///   that a full disk still leaves the old contents intact.
/// - Devices and pipes (`/dev/stdout`, `/dev/null`, ...) are written directly.
pub fn atomic_write(path: impl AsRef<Path>, bytes: &[u8]) -> io::Result<()> {
    write_impl(path.as_ref(), bytes, false)
}

/// Like [`atomic_write`], but a newly created file is readable by its owner only (Unix).
pub fn atomic_write_private(path: impl AsRef<Path>, bytes: &[u8]) -> io::Result<()> {
    write_impl(path.as_ref(), bytes, true)
}

fn write_impl(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    if is_stream_target(path) {
        let mut f = OpenOptions::new().write(true).open(path)?;
        f.write_all(bytes)?;
        return f.flush();
    }
    let target = resolve_symlinks(path)?;
    let existing = match fs::metadata(&target) {
        Ok(m) if m.is_dir() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "target is a directory",
            ));
        }
        Ok(m) => {
            // Honour read-only files, ACLs and Windows share locks before replacing anything.
            drop(OpenOptions::new().write(true).open(&target)?);
            Some(m)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };

    if existing.as_ref().is_some_and(has_other_hard_links) {
        return overwrite_in_place(&target, bytes);
    }

    let (mut file, tmp) = match create_temp_beside(&target, private || existing.is_some()) {
        Ok(v) => v,
        Err(e) if existing.is_some() && e.kind() == io::ErrorKind::PermissionDenied => {
            return overwrite_in_place(&target, bytes);
        }
        Err(e) => return Err(e),
    };
    if let Some(meta) = &existing {
        if !keep_owner(&file, meta) {
            drop(file);
            drop(tmp);
            return overwrite_in_place(&target, bytes);
        }
    }
    file.write_all(bytes)?;
    if let Some(meta) = &existing {
        file.set_permissions(meta.permissions())?;
    }
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp.0, &target)?;
    std::mem::forget(tmp);
    sync_parent_dir(&target);
    remove_stale_temps(parent_dir(&target));
    Ok(())
}

/// Copy the existing version of `target` aside before it is replaced ("Original Document
/// Backup"). Returns the path of the copy, or `None` when there is no previous version.
///
/// As in live WP 8.1 the copy is `<name>BK!` in the document's own folder, whatever the Backup
/// directory preference says, and each save replaces the previous copy.
pub fn backup_original(target: &Path) -> io::Result<Option<PathBuf>> {
    let perms = match fs::metadata(target) {
        Ok(m) if m.is_file() => m.permissions(),
        Ok(_) => return Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let Some(name) = target.file_name() else {
        return Ok(None);
    };
    let mut copy_name = name.to_os_string();
    copy_name.push("BK!");
    let dest = target.with_file_name(copy_name);
    let bytes = fs::read(target)?;
    let is_new = !dest.exists();
    atomic_write_private(&dest, &bytes)?;
    if is_new {
        let _ = fs::set_permissions(&dest, perms);
    }
    Ok(Some(dest))
}

/// Removes the temporary file unless the rename succeeded.
struct TempPath(PathBuf);

impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn is_stream_target(path: &Path) -> bool {
    if cfg!(unix) && (path.starts_with("/dev") || path.starts_with("/proc")) {
        return !path.starts_with("/dev/shm");
    }
    fs::metadata(path).is_ok_and(|m| !m.is_file() && !m.is_dir())
}

fn resolve_symlinks(path: &Path) -> io::Result<PathBuf> {
    let mut cur = path.to_path_buf();
    for _ in 0..MAX_SYMLINK_DEPTH {
        match fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => {
                let link = fs::read_link(&cur)?;
                cur = match cur.parent() {
                    Some(dir) => dir.join(link),
                    None => link,
                };
            }
            _ => return Ok(cur),
        }
    }
    Err(io::Error::other("too many levels of symbolic links"))
}

fn parent_dir(target: &Path) -> &Path {
    match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

/// Remove the temporary files of programs that were killed while they saved. Best effort.
fn remove_stale_temps(dir: &Path) {
    let is_number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let ids = name.to_str().and_then(|n| n.strip_prefix(TEMP_PREFIX)?.strip_suffix(TEMP_SUFFIX)?.split_once('-'));
        if !ids.is_some_and(|(process, count)| is_number(process) && is_number(count)) {
            continue;
        }
        let age = entry.metadata().ok().filter(fs::Metadata::is_file).and_then(|m| m.modified().ok()?.elapsed().ok());
        if age.is_some_and(|age| age > STALE_AFTER) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn create_temp_beside(target: &Path, private: bool) -> io::Result<(File, TempPath)> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let dir = parent_dir(target);
    let mut last_err = None;
    for _ in 0..MAX_TEMP_ATTEMPTS {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!("{TEMP_PREFIX}{}-{n}{TEMP_SUFFIX}", std::process::id()));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        match opts.open(&tmp) {
            Ok(f) => return Ok((f, TempPath(tmp))),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last_err = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last_err.unwrap_or_else(|| io::Error::other("cannot create a temporary file")))
}

#[cfg(unix)]
fn has_other_hard_links(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.nlink() > 1
}

#[cfg(not(unix))]
fn has_other_hard_links(_meta: &fs::Metadata) -> bool {
    false
}

/// Give the temporary file the owner and group of the file it replaces.
#[cfg(unix)]
fn keep_owner(file: &File, meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    let same = |m: &fs::Metadata| m.uid() == meta.uid() && m.gid() == meta.gid();
    if file.metadata().is_ok_and(|m| same(&m)) {
        return true;
    }
    std::os::unix::fs::fchown(file, Some(meta.uid()), Some(meta.gid())).is_ok()
}

#[cfg(not(unix))]
fn keep_owner(_file: &File, _meta: &fs::Metadata) -> bool {
    true
}

#[cfg(unix)]
fn sync_parent_dir(target: &Path) {
    // Best effort: some file systems do not support syncing a directory.
    if let Ok(d) = File::open(parent_dir(target)) {
        let _ = d.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_parent_dir(_target: &Path) {}

/// Update a file that must keep its inode. The part that grows the file is written first, so
/// running out of space is noticed (and undone) before any old byte is overwritten.
fn overwrite_in_place(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new().write(true).open(target)?;
    let old_len = f.metadata()?.len();
    let keep = usize::try_from(old_len).unwrap_or(usize::MAX).min(bytes.len());
    if bytes.len() > keep {
        let grown = f
            .seek(SeekFrom::Start(old_len))
            .and_then(|_| f.write_all(&bytes[keep..]))
            .and_then(|_| f.sync_all());
        if let Err(e) = grown {
            let _ = f.set_len(old_len);
            return Err(e);
        }
    }
    f.seek(SeekFrom::Start(0))?;
    f.write_all(&bytes[..keep])?;
    f.set_len(bytes.len() as u64)?;
    f.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(tag: &str) -> Self {
            let d = std::env::temp_dir().join(format!("wx_atomic_{}_{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        fn names(&self) -> Vec<String> {
            let mut v: Vec<String> = fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn creates_and_replaces_without_leftovers() {
        let d = TestDir::new("basic");
        let p = d.0.join("a.wpd");
        atomic_write(&p, b"one").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"one");
        atomic_write(&p, b"second version").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"second version");
        atomic_write(&p, b"3").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"3");
        assert_eq!(d.names(), ["a.wpd"]);
    }

    #[test]
    fn files_of_killed_saves_are_removed_later() {
        let d = TestDir::new("stale");
        let old = std::time::SystemTime::now() - 2 * STALE_AFTER;
        for name in [".wxsave-1-0.tmp", ".wxsave-my-notes.tmp", "a.tmp"] {
            File::create(d.0.join(name)).unwrap().set_modified(old).unwrap();
        }
        fs::write(d.0.join(".wxsave-2-0.tmp"), b"being saved").unwrap();
        atomic_write(d.0.join("a.wpd"), b"one").unwrap();
        assert_eq!(d.names(), [".wxsave-2-0.tmp", ".wxsave-my-notes.tmp", "a.tmp", "a.wpd"]);
    }

    #[test]
    fn failure_reports_error_and_leaves_nothing_behind() {
        let d = TestDir::new("fail");
        assert!(atomic_write(d.0.join("missing").join("a.wpd"), b"x").is_err());
        assert!(atomic_write(&d.0, b"x").is_err(), "a directory is not a target");
        assert!(d.names().is_empty());
    }

    #[test]
    fn in_place_update_grows_and_shrinks() {
        let d = TestDir::new("inplace");
        let p = d.0.join("a");
        fs::write(&p, b"12345").unwrap();
        overwrite_in_place(&p, b"abcdefgh").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"abcdefgh");
        overwrite_in_place(&p, b"xy").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"xy");
    }

    #[cfg(unix)]
    #[test]
    fn keeps_mode_symlinks_and_hard_links() {
        use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
        let d = TestDir::new("unix");
        let real = d.0.join("real.wpd");
        fs::write(&real, b"old").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
        let link = d.0.join("link.wpd");
        symlink("real.wpd", &link).unwrap();
        atomic_write(&link, b"new").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&real).unwrap(), b"new");
        assert_eq!(fs::metadata(&real).unwrap().mode() & 0o777, 0o640);

        // A dangling link creates its target, as a plain write does.
        let dangling = d.0.join("dangling.wpd");
        symlink("created.wpd", &dangling).unwrap();
        atomic_write(&dangling, b"x").unwrap();
        assert_eq!(fs::read(d.0.join("created.wpd")).unwrap(), b"x");

        let hard = d.0.join("hard.wpd");
        fs::hard_link(&real, &hard).unwrap();
        atomic_write(&real, b"both names").unwrap();
        assert_eq!(fs::read(&hard).unwrap(), b"both names");

        let private = d.0.join("private");
        atomic_write_private(&private, b"p").unwrap();
        assert_eq!(fs::metadata(&private).unwrap().mode() & 0o777, 0o600);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn devices_are_written_directly() {
        atomic_write("/dev/null", b"x").unwrap();
        // `/dev/full` fails every write with ENOSPC; it must neither succeed nor be replaced.
        let e = atomic_write("/dev/full", b"x").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::StorageFull);
        assert!(!fs::metadata("/dev/full").unwrap().is_file());
    }

    #[test]
    fn original_backup_keeps_the_previous_version() {
        let d = TestDir::new("orig");
        let doc = d.0.join("letter.wpd");
        assert_eq!(backup_original(&doc).unwrap(), None);
        fs::write(&doc, b"v1").unwrap();
        let bk = backup_original(&doc).unwrap().unwrap();
        assert_eq!(bk, d.0.join("letter.wpdBK!"));
        assert_eq!(fs::read(&bk).unwrap(), b"v1");
        fs::write(&doc, b"v2").unwrap();
        backup_original(&doc).unwrap();
        assert_eq!(fs::read(&bk).unwrap(), b"v2");
    }
}
