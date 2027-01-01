//! Lock on the file of an open document. WP 8.1 locks a file while it is open: a second window or a
//! second WP opens it read-only, and no other document can be saved over it. What programs
//! without the lock do to the file is not noticed; the next save replaces it
//! (live, 2027-01-01; docs/re/28).

use std::fs::File;
use std::path::Path;

/// What a document has of the file it was read from or saved to.
#[derive(Debug, Default)]
pub enum FileLock {
    /// No file, or one that cannot be locked (some network drives).
    #[default]
    None,
    /// The file is ours while this is kept.
    Held {
        _file: File,
    },
    /// Another window or program had the file first: "Save" asks for a name.
    ReadOnly,
}

impl FileLock {
    /// Lock the file at `path`. The lock this document has on it already must be given back first.
    pub fn take(path: &Path) -> Self {
        // Opening a pipe would wait for its other end.
        if !path.is_file() {
            return Self::None;
        }
        let Ok(file) = File::open(path) else { return Self::None };
        match try_lock(&file) {
            Some(true) => Self::Held { _file: file },
            Some(false) => Self::ReadOnly,
            None => Self::None,
        }
    }

    pub fn is_held(&self) -> bool {
        matches!(self, Self::Held { .. })
    }

    pub fn is_read_only(&self) -> bool {
        matches!(self, Self::ReadOnly)
    }

    /// Whether a document with this lock and the file `own` may not be saved to `path`, because
    /// that file is open elsewhere.
    pub fn refuses(&self, own: Option<&Path>, path: &Path) -> bool {
        let same = || own.is_some_and(|own| own == path || matches!((own.canonicalize(), path.canonicalize()), (Ok(a), Ok(b)) if a == b));
        !(self.is_held() && same()) && Self::take(path).is_read_only()
    }
}

/// Write a file that belongs to no window. It is refused while a window or program has it open.
pub fn write_unopened(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if FileLock::take(path).is_read_only() {
        return Err(format!("{} is open in another window or program.", path.display()));
    }
    wp_core::atomic_write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// `Some(true)` with the lock, `Some(false)` if somebody else has it, `None` where files cannot be locked.
#[cfg(not(windows))]
fn try_lock(file: &File) -> Option<bool> {
    match file.try_lock() {
        Ok(()) => Some(true),
        Err(std::fs::TryLockError::WouldBlock) => Some(false),
        Err(std::fs::TryLockError::Error(_)) => None,
    }
}

/// Windows keeps others from reading and writing what is locked. So one byte far behind the end of
/// any document is locked, which only programs that look for this lock notice.
#[cfg(windows)]
fn try_lock(file: &File) -> Option<bool> {
    use std::os::windows::io::AsRawHandle;
    extern "system" {
        fn LockFile(file: *mut std::ffi::c_void, low: u32, high: u32, count_low: u32, count_high: u32) -> i32;
    }
    const ERROR_LOCK_VIOLATION: i32 = 33;
    // SAFETY: the handle is open for the whole call; the other arguments are numbers.
    if unsafe { LockFile(file.as_raw_handle().cast(), 0, 0x4000_0000, 1, 0) } != 0 {
        return Some(true);
    }
    (std::io::Error::last_os_error().raw_os_error() == Some(ERROR_LOCK_VIOLATION)).then_some(false)
}
