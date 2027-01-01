//! Streams of a compound file ("OLE 2", [MS-CFB]), for Word and Excel files.
//!
//! Damaged files are read as far as they go: every chain is cut at the number of sectors the file
//! can hold, so none can be endless.

/// End of a chain, or no sector at all.
const LAST_SECTOR: u32 = 0xFFFF_FFF9;
/// Largest file this reads, as a guard for 32-bit machines.
const MAX_FILE: usize = 512 << 20;

pub struct Ole<'a> {
    data: &'a [u8],
    sector: usize,
    small_sector: usize,
    /// Streams shorter than this are in the small sectors.
    cut: u32,
    fat: Vec<u32>,
    small_fat: Vec<u32>,
    small_data: Vec<u8>,
    entries: Vec<Entry>,
}

struct Entry {
    name: String,
    first: u32,
    size: u32,
    is_stream: bool,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?))
}

pub const MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

impl<'a> Ole<'a> {
    pub fn open(data: &'a [u8]) -> Option<Self> {
        if data.len() < 512 || data.len() > MAX_FILE || data[..8] != MAGIC {
            return None;
        }
        let shift = u16_at(data, 30)?;
        let small_shift = u16_at(data, 32)?;
        if !(7..=16).contains(&shift) || !(4..=12).contains(&small_shift) || small_shift > shift {
            return None;
        }
        let sector = 1usize << shift;
        let mut ole = Self {
            data,
            sector,
            small_sector: 1 << small_shift,
            cut: u32_at(data, 56)?,
            fat: Vec::new(),
            small_fat: Vec::new(),
            small_data: Vec::new(),
            entries: Vec::new(),
        };
        let max_sectors = data.len() / sector + 1;
        // Where the sectors of the allocation table are: 109 places in the header, more in a list.
        let mut tables: Vec<u32> = (0..109).filter_map(|i| u32_at(data, 76 + 4 * i)).collect();
        let mut next = u32_at(data, 68)?;
        for _ in 0..max_sectors {
            let Some(s) = ole.sector_at(next).filter(|s| s.len() == sector) else { break };
            tables.extend((0..sector / 4 - 1).filter_map(|i| u32_at(s, 4 * i)));
            next = u32_at(s, sector - 4)?;
        }
        tables.retain(|&t| t < LAST_SECTOR);
        tables.truncate(max_sectors);
        for t in tables {
            if let Some(s) = ole.sector_at(t) {
                ole.fat.extend(s.chunks_exact(4).filter_map(|c| u32_at(c, 0)));
            }
        }
        let directory = ole.chain(u32_at(data, 48)?, usize::MAX);
        for e in directory.chunks_exact(128) {
            let length = usize::from(u16_at(e, 64)?).min(64);
            let kind = e[66];
            if kind == 0 || length < 2 {
                continue;
            }
            let units: Vec<u16> = e[..length - 2].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            ole.entries.push(Entry {
                name: String::from_utf16_lossy(&units),
                first: u32_at(e, 116)?,
                size: u32_at(e, 120)?,
                is_stream: kind == 2,
            });
        }
        let small_table = ole.chain(u32_at(data, 60)?, usize::MAX);
        ole.small_fat = small_table.chunks_exact(4).filter_map(|c| u32_at(c, 0)).collect();
        if let Some(root) = ole.entries.first().filter(|e| !e.is_stream) {
            ole.small_data = ole.chain(root.first, root.size as usize);
        }
        Some(ole)
    }

    fn sector_at(&self, n: u32) -> Option<&'a [u8]> {
        if n >= LAST_SECTOR {
            return None;
        }
        let start = (n as usize).checked_add(1)?.checked_mul(self.sector)?;
        let end = start.checked_add(self.sector)?.min(self.data.len());
        // The last sector may be cut short.
        self.data.get(start..end).filter(|s| !s.is_empty())
    }

    fn chain(&self, first: u32, size: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let mut at = first;
        for _ in 0..=self.data.len() / self.sector {
            let Some(s) = self.sector_at(at).filter(|_| out.len() < size) else { break };
            out.extend_from_slice(s);
            at = self.fat.get(at as usize).copied().unwrap_or(u32::MAX);
        }
        out.truncate(size);
        out
    }

    pub fn has(&self, name: &str) -> bool {
        self.entries.iter().any(|e| e.is_stream && e.name == name)
    }

    /// The first stream of this name, in whatever folder.
    pub fn stream(&self, name: &str) -> Option<Vec<u8>> {
        let e = self.entries.iter().find(|e| e.is_stream && e.name.eq_ignore_ascii_case(name))?;
        let size = e.size as usize;
        if e.size >= self.cut {
            return Some(self.chain(e.first, size));
        }
        let mut out = Vec::new();
        let mut at = e.first as usize;
        for _ in 0..=self.small_data.len() / self.small_sector {
            let start = at.saturating_mul(self.small_sector);
            let end = start.saturating_add(self.small_sector).min(self.small_data.len());
            let Some(s) = self.small_data.get(start..end).filter(|s| !s.is_empty() && out.len() < size) else { break };
            out.extend_from_slice(s);
            at = self.small_fat.get(at).map_or(usize::MAX, |&n| n as usize);
        }
        out.truncate(size);
        Some(out)
    }
}
