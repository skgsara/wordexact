//! Version Control: the `.cv` files of WP 8.1, which hold earlier states of a document.
//!
//! The format is "Versions V2.0", read from files that WP 8.1 wrote and tried the other way round:
//! WP lists and retrieves the versions of a file that this module made (docs/re/41). All numbers
//! are little-endian.
//!
//! ```text
//! "Versions V2.0 file" CR LF, a line of text, CR LF, 1A 00   (68 bytes)
//! 35 bytes that hold addresses in WP's files and are not read
//! u16 length, text "No description"; 10 bytes of the same sort
//! u16 most temporary versions; u16 number of versions; u16 number of the next one; u32 0
//! for each version: u16 length, comment; u16 length, user; u16 0; u16 number; u16 1 if
//!   permanent; u32 date and time as DOS has them; u32 place, u32 size, u32 size; 6 bytes not read
//! the files themselves, whole, one behind the other
//! ```

use std::path::Path;

const MAGIC: &[u8] = b"Versions V2.0 file\r\n";
const HEAD: usize = 68;
/// A mark in the bytes that WP does not read: the document this file belongs to.
const OWNER: &[u8; 4] = b"wxCV";
const MAX_VERSIONS: usize = 60_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub number: u16,
    /// Kept whatever the number of versions.
    pub permanent: bool,
    /// DOS date in the upper half, time in the lower.
    pub time: u32,
    pub user: String,
    pub comment: String,
    /// The file as it was saved.
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionFile {
    /// How many temporary versions are kept.
    pub most: u16,
    pub next: u16,
    pub versions: Vec<Version>,
    /// Checksum of the path of the document, in files of wordexact.
    pub owner: Option<u32>,
}

impl Default for VersionFile {
    fn default() -> Self {
        Self { most: 10, next: 1, versions: Vec::new(), owner: None }
    }
}

/// Date and time as DOS packs them; WP shows the year counted from 1980.
pub fn dos_time(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> u32 {
    let date = ((year.clamp(1980, 2107) - 1980) as u32) << 9 | (month & 15) << 5 | day & 31;
    date << 16 | (hour & 31) << 11 | (minute & 63) << 5 | (second / 2) & 31
}

impl Version {
    /// `01/31/2027 14:05`
    pub fn when(&self) -> String {
        let (d, t) = (self.time >> 16, self.time & 0xFFFF);
        format!("{:02}/{:02}/{} {:02}:{:02}", d >> 5 & 15, d & 31, 1980 + (d >> 9), t >> 11, t >> 5 & 63)
    }
}

/// Name of the version file of a document: its whole path with `$` for what is no letter, as WP
/// makes it (`/work/letter.wpd` has `$work$letter$wpd.cv`).
pub fn file_name(document: &Path) -> String {
    let mut out: String = document
        .to_string_lossy()
        .chars()
        .map(|c| if matches!(c, '/' | '\\' | '.' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '$' } else { c })
        .collect();
    // File systems take 255 bytes.
    if out.len() > 240 {
        let mut at = out.len() - 230;
        while !out.is_char_boundary(at) {
            at += 1;
        }
        out = format!("${:08x}{}", checksum(&document.to_string_lossy()), &out[at..]);
    }
    out + ".cv"
}

fn checksum(s: &str) -> u32 {
    s.bytes().fold(0x811C_9DC5, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

struct Reader<'a>(&'a [u8], usize);

impl Reader<'_> {
    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let b = self.0.get(self.1..self.1.checked_add(n)?)?;
        self.1 += n;
        Some(b)
    }
    fn u16(&mut self) -> Option<u16> {
        let b = self.bytes(2)?;
        Some(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        let b = self.bytes(4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn text(&mut self) -> Option<String> {
        let n = self.u16()?;
        Some(self.bytes(n.into())?.iter().map(|b| char::from(*b)).collect())
    }
}

fn latin(s: &str) -> Vec<u8> {
    s.chars().take(250).map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect()
}

impl VersionFile {
    /// Read a `.cv` file. A file that is cut off is an error, so that nobody writes over it.
    pub fn parse(b: &[u8]) -> Result<Self, String> {
        let damaged = || "the file of versions is damaged".to_string();
        if !b.starts_with(MAGIC) {
            return Err("not a file of versions of WordPerfect 8".into());
        }
        let owner = b
            .get(HEAD..HEAD + 8)
            .filter(|m| m.starts_with(OWNER))
            .map(|m| u32::from_le_bytes([m[4], m[5], m[6], m[7]]));
        let mut r = Reader(b, HEAD + 35);
        let mut read = || -> Option<Self> {
            r.text()?;
            r.bytes(10)?;
            let (most, count, next) = (r.u16()?, r.u16()?, r.u16()?);
            r.u32()?;
            let mut versions = Vec::new();
            // No two versions share their bytes, so together they are not larger than the file.
            let mut room = b.len();
            for _ in 0..count {
                let (comment, user) = (r.text()?, r.text()?);
                r.u16()?;
                let (number, permanent, time) = (r.u16()?, r.u16()? != 0, r.u32()?);
                let (at, size) = (r.u32()? as usize, r.u32()? as usize);
                r.bytes(10)?;
                room = room.checked_sub(size)?;
                let data = b.get(at..at.checked_add(size)?)?.to_vec();
                versions.push(Version { number, permanent, time, user, comment, data });
            }
            Some(Self { most, next, versions, owner })
        };
        read().ok_or_else(damaged)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let build = |start: usize| {
            let mut out = MAGIC.to_vec();
            out.resize(HEAD - 4, b' ');
            out.extend(b"\r\n\x1A\0");
            let mut unread = vec![0u8; 35];
            if let Some(o) = self.owner {
                unread[..4].copy_from_slice(OWNER);
                unread[4..8].copy_from_slice(&o.to_le_bytes());
            }
            out.extend(unread);
            let text = |out: &mut Vec<u8>, s: &[u8]| {
                out.extend((s.len() as u16).to_le_bytes());
                out.extend_from_slice(s);
            };
            text(&mut out, b"No description");
            out.extend([0; 10]);
            for n in [self.most, self.versions.len() as u16, self.next, 0, 0] {
                out.extend(n.to_le_bytes());
            }
            let mut at = start;
            for v in &self.versions {
                text(&mut out, &latin(&v.comment));
                text(&mut out, &latin(&v.user));
                for n in [0, v.number, u16::from(v.permanent)] {
                    out.extend(n.to_le_bytes());
                }
                for n in [v.time, at as u32, v.data.len() as u32, v.data.len() as u32] {
                    out.extend(n.to_le_bytes());
                }
                out.extend([0; 6]);
                at += v.data.len();
            }
            (out, at)
        };
        let (head, _) = build(0);
        let (mut out, size) = build(head.len());
        if u32::try_from(size).is_err() {
            return Err("the versions of this document take more than 4 GB".into());
        }
        self.versions.iter().for_each(|v| out.extend_from_slice(&v.data));
        Ok(out)
    }

    /// Add a version. Of the temporary ones only the last `most` stay; permanent ones always do.
    pub fn add(&mut self, data: Vec<u8>, comment: &str, user: &str, permanent: bool, time: u32) -> Result<u16, String> {
        if self.versions.len() >= MAX_VERSIONS || self.next == u16::MAX {
            return Err("this document has as many versions as its file can hold".into());
        }
        let number = self.next.max(1);
        self.next = number + 1;
        self.versions.push(Version { number, permanent, time, user: user.into(), comment: comment.into(), data });
        let most = usize::from(self.most.max(1));
        let mut extra = self.versions.iter().filter(|v| !v.permanent).count().saturating_sub(most);
        self.versions.retain(|v| {
            let drop = !v.permanent && extra > 0;
            extra -= usize::from(drop);
            !drop
        });
        Ok(number)
    }

    /// Read the versions of `document` from `file`; `None` if there are none yet.
    pub fn open(file: &Path, document: &Path) -> Result<Option<Self>, String> {
        let bytes = match std::fs::read(file) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        let found = Self::parse(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        // `/a/b.c` and `/a.b/c` have the same name of a version file.
        if found.owner.is_some_and(|o| o != checksum(&document.to_string_lossy())) {
            return Err(format!("{} holds the versions of another document", file.display()));
        }
        Ok(Some(found))
    }

    /// Write the versions of `document`. The old file stays until the new one is whole.
    pub fn store(&mut self, file: &Path, document: &Path) -> Result<(), String> {
        self.owner = Some(checksum(&document.to_string_lossy()));
        if let Some(d) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        let new = !file.exists();
        crate::atomic_write_private(file, &self.to_bytes()?).map_err(|e| format!("{}: {e}", file.display()))?;
        // The texts are those of the document: who may read it may read them, and nobody else.
        if let Some(about) = std::fs::metadata(document).ok().filter(|_| new) {
            let _ = std::fs::set_permissions(file, about.permissions());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> VersionFile {
        let mut f = VersionFile { most: 2, ..VersionFile::default() };
        let time = dos_time(2027, 1, 31, 14, 5, 0);
        f.add(b"one".to_vec(), "Initial Version", "ann", true, time).unwrap();
        for n in 2..=5 {
            f.add(vec![n; 3], &format!("Version {n}"), "", false, time).unwrap();
        }
        f
    }

    #[test]
    fn versions_come_back_and_only_old_temporary_ones_go() {
        let f = sample();
        assert_eq!(f.versions.iter().map(|v| v.number).collect::<Vec<_>>(), [1, 4, 5]);
        assert_eq!(VersionFile::parse(&f.to_bytes().unwrap()).unwrap(), f);
        assert_eq!(f.versions[0].when(), "01/31/2027 14:05");
        assert_eq!(file_name(Path::new("/work/letter.wpd")), "$work$letter$wpd.cv");
        assert!(file_name(Path::new(&"ä/".repeat(300))).len() <= 255);
    }

    #[test]
    fn damaged_files_are_refused() {
        let good = sample().to_bytes().unwrap();
        for n in 0..good.len() {
            assert!(VersionFile::parse(&good[..n]).is_err(), "{n}");
        }
        for i in 0..good.len() {
            let mut b = good.clone();
            b[i] ^= 0xFF;
            let _ = VersionFile::parse(&b);
        }
    }

    /// A table whose entries all name the same megabytes.
    #[test]
    fn versions_cannot_share_their_bytes() {
        let mut f = VersionFile::default();
        f.add(vec![7; 1000], "a", "", true, 0).unwrap();
        f.add(vec![8; 1000], "b", "", true, 0).unwrap();
        let mut b = f.to_bytes().unwrap();
        let end = b.len();
        // The second one as long as the file without its last byte, from the start.
        let entry = b.windows(3).rposition(|w| w == [1, 0, b'b']).unwrap() + 3 + 2 + 6 + 4;
        b[entry..entry + 4].copy_from_slice(&0u32.to_le_bytes());
        b[entry + 4..entry + 8].copy_from_slice(&(end as u32 - 1).to_le_bytes());
        assert!(VersionFile::parse(&b).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn versions_are_as_private_as_the_document() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("wx_private_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (document, file) = (dir.join("a.wpd"), dir.join("a.cv"));
        std::fs::write(&document, b"x").unwrap();
        std::fs::set_permissions(&document, std::fs::Permissions::from_mode(0o600)).unwrap();
        sample().store(&file, &document).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_of_another_document_is_not_touched() {
        let dir = std::env::temp_dir().join(format!("wx_versions_{}", std::process::id()));
        let file = dir.join("x.cv");
        let mut f = sample();
        f.store(&file, Path::new("/a/b.c")).unwrap();
        assert!(VersionFile::open(&file, Path::new("/a/b.c")).unwrap().is_some());
        assert!(VersionFile::open(&file, Path::new("/a.b/c")).is_err());
        assert_eq!(VersionFile::open(&dir.join("none.cv"), Path::new("/a")), Ok(None));
        let _ = std::fs::remove_dir_all(dir);
    }
}
