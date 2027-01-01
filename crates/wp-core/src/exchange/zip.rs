//! ZIP files as far as `.docx` and `.xlsx` need them: stored and deflated members, no
//! encryption, no ZIP64. What a member may grow to is limited, so a small file cannot fill the memory.

use std::io::{Read, Write};

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};

/// Largest member, and largest sum of the members read.
const MAX_MEMBER: u64 = 128 << 20;
const MAX_ALL: u64 = 256 << 20;
const MAX_MEMBERS: usize = 20_000;

struct Member {
    name: String,
    method: u16,
    packed: usize,
    at: usize,
}

pub struct Archive<'a> {
    data: &'a [u8],
    members: Vec<Member>,
    read: std::cell::Cell<u64>,
}

fn u16_at(b: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(o..o.checked_add(2)?)?.try_into().ok()?).into())
}

fn u32_at(b: &[u8], o: usize) -> Option<usize> {
    usize::try_from(u32::from_le_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?)).ok()
}

impl<'a> Archive<'a> {
    pub fn open(data: &'a [u8]) -> Option<Self> {
        if !data.starts_with(b"PK\x03\x04") {
            return None;
        }
        // The directory is found from its end, which a comment of up to 64 KB may follow.
        let lowest = data.len().saturating_sub(65_557);
        let end = (lowest..data.len().saturating_sub(21)).rev().find(|&i| data[i..].starts_with(b"PK\x05\x06"))?;
        let count = u16_at(data, end + 10)?.min(MAX_MEMBERS);
        let mut at = u32_at(data, end + 16)?;
        let mut members = Vec::new();
        for _ in 0..count {
            let Some(head) = data.get(at..).filter(|h| h.starts_with(b"PK\x01\x02") && h.len() >= 46) else { break };
            let (name, extra, comment) = (u16_at(head, 28)?, u16_at(head, 30)?, u16_at(head, 32)?);
            let Some(bytes) = head.get(46..46 + name) else { break };
            // Bit 0 of the flags: encrypted.
            if head[8] & 1 == 0 {
                members.push(Member {
                    name: String::from_utf8_lossy(bytes).replace('\\', "/"),
                    method: head[10].into(),
                    packed: u32_at(head, 20)?,
                    at: u32_at(head, 42)?,
                });
            }
            at = at.checked_add(46 + name + extra + comment)?;
        }
        Some(Self { data, members, read: std::cell::Cell::new(0) })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.members.iter().map(|m| m.name.as_str())
    }

    /// The content of a member; a damaged one as far as it can be unpacked.
    pub fn file(&self, name: &str) -> Option<Vec<u8>> {
        let m = self.members.iter().find(|m| m.name.eq_ignore_ascii_case(name.trim_start_matches('/')))?;
        let head = self.data.get(m.at..)?;
        if !head.starts_with(b"PK\x03\x04") {
            return None;
        }
        let start = 30usize.checked_add(u16_at(head, 26)?)?.checked_add(u16_at(head, 28)?)?;
        let body = head.get(start..)?;
        let body = &body[..m.packed.min(body.len())];
        let room = MAX_MEMBER.min(MAX_ALL.saturating_sub(self.read.get()));
        let mut out = Vec::new();
        match m.method {
            0 => out.extend_from_slice(&body[..body.len().min(usize::try_from(room).unwrap_or(usize::MAX))]),
            8 => {
                // An error in the middle leaves what came before it.
                let _ = DeflateDecoder::new(body).take(room).read_to_end(&mut out);
            }
            _ => return None,
        }
        self.read.set(self.read.get() + out.len() as u64);
        Some(out)
    }
}

/// Writes members in the order given. The result depends only on the content: the time is 1980-01-01.
#[derive(Default)]
pub struct Writer {
    out: Vec<u8>,
    directory: Vec<u8>,
    count: u16,
    plain: bool,
}

impl Writer {
    /// A writer that packs nothing.
    pub fn stored() -> Self {
        Self { plain: true, ..Self::default() }
    }

    pub fn add(&mut self, name: &str, content: &[u8]) {
        let mut crc = Crc::new();
        crc.update(content);
        let mut packer = DeflateEncoder::new(Vec::new(), Compression::default());
        let packed = packer.write_all(content).and_then(|()| packer.finish()).unwrap_or_default();
        let (method, body): (u16, &[u8]) =
            if !self.plain && !packed.is_empty() && packed.len() < content.len() { (8, &packed) } else { (0, content) };
        let mut common = Vec::new();
        common.extend(20u16.to_le_bytes());
        common.extend(0x0800u16.to_le_bytes()); // names are UTF-8
        common.extend(method.to_le_bytes());
        common.extend(0u16.to_le_bytes());
        common.extend(0x0021u16.to_le_bytes());
        common.extend(crc.sum().to_le_bytes());
        common.extend((body.len() as u32).to_le_bytes());
        common.extend((content.len() as u32).to_le_bytes());
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes());
        let at = self.out.len() as u32;
        self.out.extend_from_slice(b"PK\x03\x04");
        self.out.extend_from_slice(&common);
        self.out.extend_from_slice(name.as_bytes());
        self.out.extend_from_slice(body);
        self.directory.extend_from_slice(b"PK\x01\x02");
        self.directory.extend(20u16.to_le_bytes());
        self.directory.extend_from_slice(&common);
        self.directory.extend_from_slice(&[0; 10]); // comment, disk, attributes
        self.directory.extend(at.to_le_bytes());
        self.directory.extend_from_slice(name.as_bytes());
        self.count += 1;
    }

    pub fn finish(mut self) -> Vec<u8> {
        let at = self.out.len() as u32;
        self.out.extend_from_slice(&self.directory);
        self.out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        self.out.extend(self.count.to_le_bytes());
        self.out.extend(self.count.to_le_bytes());
        self.out.extend((self.directory.len() as u32).to_le_bytes());
        self.out.extend(at.to_le_bytes());
        self.out.extend(0u16.to_le_bytes());
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn members_come_back() {
        let mut w = Writer::default();
        w.add("a.txt", b"short");
        w.add("dir/b.xml", "long ".repeat(1000).as_bytes());
        let bytes = w.finish();
        let a = Archive::open(&bytes).unwrap();
        assert_eq!(a.names().collect::<Vec<_>>(), ["a.txt", "dir/b.xml"]);
        assert_eq!(a.file("a.txt").unwrap(), b"short");
        assert_eq!(a.file("dir/b.xml").unwrap().len(), 5000);
        assert!(a.file("none").is_none());
    }
}
