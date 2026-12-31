//! Timed Backup recovery files and Original Document Backup copies (std only, no FLTK).
//!
//! Every running instance owns a lock file in the recovery directory for as long as it lives,
//! so a later start can tell the files of a crashed instance (lock is free) from those of one
//! that is still running (lock is held). Each backed-up document has a data file (a normal
//! `.wpd`, in the user's Backup directory when one is set) and a small record next to the lock
//! that names it. The user's own document is never written here.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use wp_core::atomic_write_private;

const RECORD_MAGIC: &str = "wordexact-backup 1";
const SCAN_LOCK: &str = "scan.lock";

/// Recovery files of one open document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupSlot {
    record: PathBuf,
    data: PathBuf,
}

impl BackupSlot {
    fn remove(&self) {
        let _ = fs::remove_file(&self.data);
        let _ = fs::remove_file(&self.record);
    }
}

/// The held lock of a dead instance; its lock file goes away with the last of its records.
#[derive(Debug)]
struct Claim {
    _lock: Option<File>,
    path: PathBuf,
    root: PathBuf,
    id: String,
}

impl Drop for Claim {
    fn drop(&mut self) {
        if records_of(&self.root, &self.id).is_empty() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// A document left behind by an instance that did not exit cleanly.
#[derive(Debug)]
pub struct LeftoverBackup {
    slot: BackupSlot,
    _claim: Rc<Claim>,
    /// Document name as it was shown in the title bar.
    pub title: String,
    /// File the document came from, when it had one.
    pub original: Option<PathBuf>,
    pub saved_at: SystemTime,
    /// The first copy was written completely, so a missing data file means that its folder is
    /// not available (a drive that is not connected), not that there never was one.
    complete: bool,
    /// The data file cannot be found at the moment.
    pub missing: bool,
}

impl LeftoverBackup {
    #[cfg(test)]
    pub fn read(&self) -> io::Result<Vec<u8>> {
        fs::read(&self.slot.data)
    }

    pub fn data_path(&self) -> &Path {
        &self.slot.data
    }

    /// Delete the recovery files for good.
    pub fn delete(self) {
        self.slot.remove();
    }

    /// Stop offering this document; its data file, wherever it is now, is left alone.
    pub fn forget(self) {
        let _ = fs::remove_file(&self.slot.record);
    }
}

#[derive(Debug)]
struct Instance {
    id: String,
    lock_path: PathBuf,
    _lock: File,
}

/// Owner of this instance's recovery files.
#[derive(Debug)]
pub struct BackupStore {
    root: PathBuf,
    instance: Option<Instance>,
    next_num: u32,
}

/// Where recovery records live, and data files too while no Backup directory is set.
pub fn default_recovery_dir() -> PathBuf {
    match std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|h| !h.is_empty())
    {
        Some(home) => PathBuf::from(home).join(".wprc").join("backup"),
        None => std::env::temp_dir().join("wordexact-backup"),
    }
}

/// Expand a leading `~/` in a directory typed into the Files preferences.
pub fn preference_dir(raw: &str) -> Option<PathBuf> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return Some(PathBuf::from(home).join(rest));
        }
    }
    Some(PathBuf::from(raw))
}

impl BackupStore {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            instance: None,
            next_num: 1,
        }
    }

    fn instance_id(&mut self) -> io::Result<String> {
        if let Some(inst) = &self.instance {
            return Ok(inst.id.clone());
        }
        create_private_dir(&self.root)?;
        let _scan = lock_scan(&self.root)?;
        let base = format!(
            "{:x}-{}",
            unix_secs(SystemTime::now()),
            std::process::id()
        );
        for n in 0..1000u32 {
            let id = if n == 0 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            let lock_path = self.root.join(format!("{id}.lock"));
            let file = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(f) => f,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            };
            if let Err(e) = file.try_lock() {
                drop(file);
                let _ = fs::remove_file(&lock_path);
                return Err(e.into());
            }
            self.instance = Some(Instance {
                id: id.clone(),
                lock_path,
                _lock: file,
            });
            return Ok(id);
        }
        Err(io::Error::other("cannot reserve a backup name"))
    }

    /// Write (or refresh) the recovery copy of one document.
    ///
    /// `backup_dir` is the user's preference. If it cannot be used the copy goes to the recovery
    /// directory instead, and the reason is returned as a warning.
    pub fn write(
        &mut self,
        slot: Option<&BackupSlot>,
        backup_dir: Option<&Path>,
        title: &str,
        original: Option<&Path>,
        bytes: &[u8],
    ) -> io::Result<(BackupSlot, Option<String>)> {
        let id = self.instance_id()?;
        let (record, data_name) = match slot {
            Some(s) => (
                s.record.clone(),
                s.data
                    .file_name()
                    .map(PathBuf::from)
                    .ok_or_else(|| io::Error::other("bad backup name"))?,
            ),
            None => {
                let n = self.next_num;
                self.next_num += 1;
                (
                    self.root.join(format!("{id}_{n}.rec")),
                    PathBuf::from(format!("wp_bk{n}.{id}.wpd")),
                )
            }
        };
        let mut warning = None;
        let mut written = None;
        if let Some(dir) = backup_dir {
            // Absolute, so that a later start finds it from any working directory.
            let res = fs::create_dir_all(dir)
                .and_then(|()| std::path::absolute(dir))
                .and_then(|d| write_pair(&record, &d.join(&data_name), slot, title, original, bytes));
            match res {
                Ok(s) => written = Some(s),
                Err(e) => {
                    warning = Some(format!("Backup folder {}: {e}", dir.display()));
                }
            }
        }
        let new_slot = match written {
            Some(s) => s,
            None => {
                let root = std::path::absolute(&self.root)?;
                write_pair(&record, &root.join(&data_name), slot, title, original, bytes)?
            }
        };
        if let Some(old) = slot {
            if old.data != new_slot.data {
                let _ = fs::remove_file(&old.data);
            }
        }
        Ok((new_slot, warning))
    }

    pub fn remove(&self, slot: &BackupSlot) {
        slot.remove();
    }

    /// Release this instance's lock after its last document was closed cleanly.
    pub fn close(&mut self) {
        if let Some(inst) = self.instance.take() {
            let path = inst.lock_path.clone();
            drop(inst);
            let _ = fs::remove_file(path);
        }
    }

    /// Find documents of instances that are no longer running.
    pub fn find_leftovers(&self) -> Vec<LeftoverBackup> {
        let mut out = Vec::new();
        if !self.root.is_dir() {
            return out;
        }
        let Ok(_scan) = lock_scan(&self.root) else {
            return out;
        };
        for id in instance_ids(&self.root) {
            let path = self.root.join(format!("{id}.lock"));
            let lock = match OpenOptions::new().write(true).open(&path) {
                Ok(f) => match f.try_lock() {
                    Ok(()) => Some(f),
                    // Still running, or locks are unsupported here: leave it alone.
                    Err(_) => continue,
                },
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(_) => continue,
            };
            let claim = Rc::new(Claim {
                _lock: lock,
                path,
                root: self.root.clone(),
                id: id.clone(),
            });
            for record in records_of(&self.root, &id) {
                let Some(mut left) = parse_record(&record, &claim) else {
                    continue;
                };
                if !left.slot.data.is_file() {
                    // The crash hit before the first copy was complete.
                    if !left.complete
                        && fs::metadata(&left.slot.data)
                            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
                        && left.slot.data.parent().is_some_and(Path::is_dir)
                    {
                        let _ = fs::remove_file(&record);
                        continue;
                    }
                    left.missing = true;
                }
                if left.title.is_empty() {
                    left.title = "Untitled".to_string();
                }
                out.push(left);
            }
        }
        out.sort_by_key(|l| l.saved_at);
        out
    }
}

fn write_pair(
    record: &Path,
    data: &Path,
    old: Option<&BackupSlot>,
    title: &str,
    original: Option<&Path>,
    bytes: &[u8],
) -> io::Result<BackupSlot> {
    let fresh = old.is_none_or(|s| s.data != data);
    let original = original.and_then(|p| std::path::absolute(p).ok());
    let mut text = Vec::new(); // record of an incomplete backup
    text.extend_from_slice(RECORD_MAGIC.as_bytes());
    text.push(b'\n');
    push_field(&mut text, "data", &path_bytes(data)?);
    if let Some(p) = original.as_deref().and_then(|p| path_bytes(p).ok()) {
        push_field(&mut text, "original", &p);
    }
    push_field(&mut text, "title", title.as_bytes());
    push_field(
        &mut text,
        "saved",
        unix_secs(SystemTime::now()).to_string().as_bytes(),
    );
    let mut complete = text.clone();
    push_field(&mut complete, "complete", b"1");
    if fresh && old.is_some() {
        // Moving to another folder: the record keeps naming the old copy until the new one is
        // complete.
        atomic_write_private(data, bytes)?;
        if let Err(e) = atomic_write_private(record, &complete) {
            let _ = fs::remove_file(data);
            return Err(e);
        }
    } else {
        // The record goes first: a record without data is ignored, but data without a record
        // would never be offered or cleaned up.
        atomic_write_private(record, if fresh { &text } else { &complete })?;
        if let Err(e) = atomic_write_private(data, bytes) {
            if fresh {
                let _ = fs::remove_file(record);
            }
            return Err(e);
        }
        if fresh {
            // The backup is usable without this; the next refresh tries again.
            let _ = atomic_write_private(record, &complete);
        }
    }
    Ok(BackupSlot {
        record: record.to_path_buf(),
        data: data.to_path_buf(),
    })
}

fn push_field(out: &mut Vec<u8>, key: &str, value: &[u8]) {
    out.extend_from_slice(key.as_bytes());
    out.push(b'=');
    for &b in value {
        match b {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            _ => out.push(b),
        }
    }
    out.push(b'\n');
}

fn unescape(value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len());
    let mut it = value.iter();
    while let Some(&b) = it.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        match it.next() {
            Some(b'n') => out.push(b'\n'),
            Some(b'r') => out.push(b'\r'),
            Some(&other) => out.push(other),
            None => {}
        }
    }
    out
}

fn parse_record(record: &Path, claim: &Rc<Claim>) -> Option<LeftoverBackup> {
    let raw = fs::read(record).ok()?;
    let mut lines = raw.split(|&b| b == b'\n');
    if lines.next()? != RECORD_MAGIC.as_bytes() {
        return None;
    }
    let (mut data, mut original, mut title, mut saved) = (None, None, String::new(), 0u64);
    let mut complete = false;
    for line in lines {
        let Some(eq) = line.iter().position(|&b| b == b'=') else {
            continue;
        };
        let value = unescape(&line[eq + 1..]);
        match &line[..eq] {
            b"data" => data = bytes_path(value),
            b"original" => original = bytes_path(value),
            b"complete" => complete = true,
            b"title" => title = String::from_utf8_lossy(&value).into_owned(),
            b"saved" => saved = String::from_utf8_lossy(&value).parse().unwrap_or(0),
            _ => {}
        }
    }
    Some(LeftoverBackup {
        slot: BackupSlot {
            record: record.to_path_buf(),
            data: data?,
        },
        _claim: Rc::clone(claim),
        title,
        original,
        saved_at: UNIX_EPOCH
            .checked_add(Duration::from_secs(saved))
            .unwrap_or(UNIX_EPOCH),
        complete,
        missing: false,
    })
}

#[cfg(unix)]
fn path_bytes(p: &Path) -> io::Result<Vec<u8>> {
    use std::os::unix::ffi::OsStrExt;
    Ok(p.as_os_str().as_bytes().to_vec())
}

#[cfg(not(unix))]
fn path_bytes(p: &Path) -> io::Result<Vec<u8>> {
    p.to_str()
        .map(|s| s.as_bytes().to_vec())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path is not valid Unicode"))
}

#[cfg(unix)]
fn bytes_path(b: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_vec(b)))
}

#[cfg(not(unix))]
fn bytes_path(b: Vec<u8>) -> Option<PathBuf> {
    String::from_utf8(b).ok().map(PathBuf::from)
}

fn unix_secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn file_names(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

fn instance_ids(root: &Path) -> Vec<String> {
    let mut ids: Vec<String> = file_names(root)
        .iter()
        .filter(|n| n.as_str() != SCAN_LOCK)
        .filter_map(|n| {
            n.strip_suffix(".lock").or_else(|| {
                n.strip_suffix(".rec")
                    .and_then(|r| r.rsplit_once('_'))
                    .map(|(id, _)| id)
            })
        })
        .map(str::to_string)
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

fn records_of(root: &Path, id: &str) -> Vec<PathBuf> {
    file_names(root)
        .iter()
        .filter(|n| {
            n.strip_suffix(".rec")
                .and_then(|r| r.rsplit_once('_'))
                .is_some_and(|(rid, _)| rid == id)
        })
        .map(|n| root.join(n))
        .collect()
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(dir)
}

/// Serialize instance creation against scanning, so that nobody sees a lock file in the moment
/// before its owner locks it. Never waits longer than about a second.
fn lock_scan(root: &Path) -> io::Result<File> {
    let f = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(SCAN_LOCK))?;
    for _ in 0..50 {
        match f.try_lock() {
            Ok(()) => return Ok(f),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(20)),
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
    Err(io::Error::other("the backup folder is busy"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(tag: &str) -> Self {
            let d = std::env::temp_dir().join(format!("wx_backup_{}_{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        fn files(&self) -> Vec<String> {
            file_names(&self.0)
                .into_iter()
                .filter(|n| n != SCAN_LOCK)
                .collect()
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn leftovers_are_found_only_after_the_owner_is_gone() {
        let d = TestDir::new("owner");
        let orig = d.0.join("odd\nname.wpd");
        let mut a = BackupStore::new(d.0.clone());
        let mut b = BackupStore::new(d.0.clone());
        let (sa, _) = a.write(None, None, "a.wpd", Some(&orig), b"A1").unwrap();
        let (sa2, _) = a.write(Some(&sa), None, "a.wpd", Some(&orig), b"A2").unwrap();
        assert_eq!(sa, sa2, "a refresh reuses the same file");
        let (sb, _) = b.write(None, None, "Document1", None, b"B").unwrap();
        assert_ne!(sa.data, sb.data);
        assert!(BackupStore::new(d.0.clone()).find_leftovers().is_empty());

        drop(a); // like a crash: nothing is cleaned up, only the lock is released
        let third = BackupStore::new(d.0.clone());
        let mut left = third.find_leftovers();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].title, "a.wpd");
        assert_eq!(left[0].original.as_deref(), Some(orig.as_path()));
        assert_eq!(left[0].read().unwrap(), b"A2");
        // Another instance starting now must not be offered the same document.
        assert!(b.find_leftovers().is_empty());
        left.pop().unwrap().delete();
        assert!(!sa.data.exists() && !sa.record.exists());
        assert_eq!(fs::read(&sb.data).unwrap(), b"B");

        b.remove(&sb);
        b.close();
        assert!(d.files().is_empty(), "{:?}", d.files());
    }

    #[test]
    fn kept_leftovers_are_offered_again() {
        let d = TestDir::new("keep");
        let mut a = BackupStore::new(d.0.clone());
        a.write(None, None, "x", None, b"X").unwrap();
        a.write(None, None, "y", None, b"Y").unwrap();
        drop(a);
        let s = BackupStore::new(d.0.clone());
        assert_eq!(s.find_leftovers().len(), 2);
        assert_eq!(s.find_leftovers().len(), 2);
    }

    #[test]
    fn record_survives_while_the_backup_folder_is_not_available() {
        let d = TestDir::new("umount");
        let (root, usb) = (d.0.join("root"), d.0.join("usb"));
        let mut a = BackupStore::new(root.clone());
        let (slot, _) = a.write(None, Some(&usb), "x", None, b"X").unwrap();
        drop(a);
        // Not mounted: the mount point is there, but empty.
        fs::remove_file(&slot.data).unwrap();
        let left = BackupStore::new(root.clone()).find_leftovers();
        assert_eq!(left.len(), 1);
        assert!(left[0].missing);
        drop(left);
        // Mounted again: the document can be recovered.
        fs::write(&slot.data, b"X").unwrap();
        let left = BackupStore::new(root.clone()).find_leftovers();
        assert!(!left[0].missing);
        assert_eq!(left[0].read().unwrap(), b"X");
        // Forgetting it does not touch the data.
        left.into_iter().for_each(LeftoverBackup::forget);
        assert!(slot.data.exists());
        assert!(BackupStore::new(root.clone()).find_leftovers().is_empty());

        // A crash before the first copy was complete leaves nothing to offer.
        let record = root.join("dead-1_1.rec");
        let text = format!("{RECORD_MAGIC}\ndata={}\n", root.join("wp_bk1.wpd").display());
        fs::write(&record, text.replace('\\', "\\\\")).unwrap();
        assert!(BackupStore::new(root).find_leftovers().is_empty());
        assert!(!record.exists());
    }

    #[test]
    fn unusable_backup_dir_falls_back_and_dir_change_moves_the_copy() {
        let d = TestDir::new("dirs");
        let root = d.0.join("root");
        let blocker = d.0.join("file");
        fs::write(&blocker, b"not a folder").unwrap();
        let mut a = BackupStore::new(root.clone());
        let (s1, warn) = a
            .write(None, Some(&blocker.join("sub")), "x", None, b"1")
            .unwrap();
        assert!(warn.is_some());
        assert_eq!(s1.data.parent(), Some(root.as_path()));
        let user = d.0.join("mine");
        let (s2, warn) = a.write(Some(&s1), Some(&user), "x", None, b"2").unwrap();
        assert!(warn.is_none());
        assert_eq!(s2.data.parent(), Some(user.as_path()));
        assert!(!s1.data.exists());
        drop(a);
        let left = BackupStore::new(root).find_leftovers();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].read().unwrap(), b"2");
    }
}
