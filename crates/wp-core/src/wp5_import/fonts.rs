//! Fonts of WP 5.x files.
//!
//! A Font code (`0xD1 0x01`) describes its font; the name stands in a list in the prefix. WP 5.1
//! for DOS writes the list as packet `0x0F` with the names in packet `0x07`, WP 5.1 for Windows
//! as packet `0x30`, WP 5.0 has names only. The first font of a list is the one the text starts
//! with if the Document Initial Codes hold no Font code. Rules checked against the files that
//! WP 8.1 makes of the test corpus, see `docs/re/22-real-file-comparison.md`.

use super::{c_string, word};
use crate::wpd::WpdPrefix;

/// Size of a font in the lists of WP 5.1 for DOS and of WP 5.1 for Windows.
const DOS_ENTRY: usize = 86;
const WINDOWS_ENTRY: usize = 171;

struct Entry {
    id: [u8; 3],
    /// The 18 bytes that a Font code repeats.
    metrics: Vec<u8>,
    name: String,
    /// In 1/50 point.
    size: u16,
    /// Start of the WP 6-8 descriptor, as far as the file has it.
    descriptor: Option<Vec<u8>>,
}

#[derive(Default)]
pub(super) struct Fonts {
    entries: Vec<Entry>,
    windows: bool,
    /// Names of a WP 5.0 file, in order.
    names: Vec<String>,
}

/// A font as the new file needs it.
pub(super) struct Font {
    name: String,
    descriptor: Option<Vec<u8>>,
}

impl Font {
    pub(super) fn packet(&self, prefix: &mut WpdPrefix) -> u16 {
        match &self.descriptor {
            Some(d) => prefix.add_font_descriptor(d, &self.name),
            None => prefix.add_desired_font_packet(&self.name),
        }
    }
}

impl Fonts {
    pub(super) fn parse(names: &[u8], dos: &[u8], windows: &[u8]) -> Self {
        if !windows.is_empty() {
            let entries = windows.chunks_exact(WINDOWS_ENTRY).map(windows_entry).collect();
            return Self { entries, windows: true, names: Vec::new() };
        }
        let entries = dos
            .chunks_exact(DOS_ENTRY)
            .map(|e| Entry {
                id: [e[20], e[21], e[22]],
                metrics: e[27..45].to_vec(),
                name: c_string(names.get(usize::from(word(e, 18).unwrap_or(0))..).unwrap_or(&[])),
                size: word(e, 47).unwrap_or(0),
                descriptor: None,
            })
            .collect();
        Self {
            entries,
            windows: false,
            names: names.split(|&b| b == 0).map(c_string).collect(),
        }
    }

    /// The font of a text without Font codes, the 18 bytes about it and its size.
    pub(super) fn first(&self) -> Option<(Font, &[u8], u16)> {
        let e = self.entries.first().filter(|e| e.size != 0 && !e.name.is_empty())?;
        Some((e.font(&e.metrics), &e.metrics, e.size))
    }

    /// The first of the three bytes counts something else, the others are the number of the font.
    fn is_of(entry: &Entry, body: &[u8]) -> bool {
        entry.id[1..] != [0; 2] && body.get(26..28) == Some(&entry.id[1..])
    }

    /// Size of the font of a Font code, if that is one of the list. It goes before the size in the code.
    pub(super) fn listed_size(&self, body: &[u8]) -> Option<u16> {
        self.entries.iter().find(|e| Self::is_of(e, body)).map(|e| e.size).filter(|&size| size != 0)
    }

    /// The font of a Font code.
    pub(super) fn of_code(&self, body: &[u8]) -> Font {
        let Some(metrics) = body.get(5..23) else {
            return Font { name: plain_name("", &[]), descriptor: None };
        };
        if body.len() < 31 && !self.windows {
            // WP 5.0 gives the place of the name.
            let at = if body[17] == 0 { 19 } else { 25 };
            let name = body.get(at).and_then(|&i| self.names.get(usize::from(i)));
            let name = name.map_or("", String::as_str);
            return Font { name: plain_name(name, metrics), descriptor: Some(descriptor(metrics, Some(name))) };
        }
        let entry = if self.windows {
            // WP does not look a font up that has no measures.
            word(body, 19).filter(|_| metrics[1..8] != [0; 7]).and_then(|i| self.entries.get(usize::from(i)))
        } else {
            self.entries
                .iter()
                .find(|e| Self::is_of(e, body))
                .or_else(|| self.entries.iter().find(|e| e.metrics == metrics))
        };
        match entry {
            // The list decides where its font has other measures than the code.
            Some(e) => e.font(if Self::is_of(e, body) { &e.metrics } else { metrics }),
            None => Font { name: plain_name("", metrics), descriptor: Some(descriptor(metrics, None)) },
        }
    }
}

impl Entry {
    fn font(&self, metrics: &[u8]) -> Font {
        Font {
            name: plain_name(&self.name, metrics),
            descriptor: Some(self.descriptor.clone().unwrap_or_else(|| descriptor(metrics, Some(&self.name)))),
        }
    }
}

fn windows_entry(e: &[u8]) -> Entry {
    let raw = &e[53..];
    // The driver of the printer decides whether its names take one byte or two per letter.
    let name = if raw.get(1) == Some(&0) {
        let low: Vec<u8> = raw.chunks_exact(2).map(|c| if c[1] == 0 { c[0] } else { b'?' }).collect();
        c_string(&low)
    } else {
        c_string(raw)
    };
    Entry {
        id: [0; 3],
        metrics: e[6..24].to_vec(),
        name,
        // A few files leave out two bytes before this. WP reads the wrong size there, and so do we.
        size: word(e, 26).unwrap_or(0),
        descriptor: Some(e[29..51].to_vec()),
    }
}

/// Whether the 18 bytes describe a font whose letters all have one width.
fn is_fixed_pitch(metrics: &[u8]) -> bool {
    metrics[9] & 0x04 != 0
}

/// WP 6-8 descriptor for the 18 bytes of WP 5.1 for DOS: average width, heights, slant, family,
/// weight, kind and where the font comes from (a printer). WP knows the family and whether a font is
/// fixed-pitch only for a font in the list of the file, where its name is `listed`. Read from what WP's converter makes of 90 variants of the bytes.
fn descriptor(metrics: &[u8], listed: Option<&str>) -> Vec<u8> {
    let in_list = listed.is_some();
    let (flags, kinds) = (metrics[8], metrics[9]);
    let has = |bit: u8| kinds & bit != 0;
    // Kind of letters and a number that goes with it.
    let (letters, class) = match () {
        _ if flags & 0x40 != 0 => (0xC, 0x1B),
        _ if flags & 0x05 != 0 => (0x1, 0x10),
        _ if has(0x04) => (0x8, 0x15),
        _ if has(0x10) => (0x8, 0x11),
        _ if has(0x02) => (0x8, 0x14),
        _ if has(0x20) => (0x8, 0x16),
        _ if has(0x08) => (0x8, 0x10),
        _ if flags & 0x80 != 0 => (0x8, 0x12),
        _ => (0x4, 0x10),
    };
    let sans = kinds & 0x3E == 0 && flags & 0x80 == 0 && metrics[10] & 0x24 == 0;
    // The fonts without a name that real files have are fixed-pitch in WP if the first bit says so.
    let fixed = if in_list { metrics[11] & 0x10 == 0 } else { has(0x04) };
    let (width, family) = match (fixed, sans) {
        (true, false) => (0x3C, [0x01, 0x39]),
        (true, true) => (0x30, [0x16, 0x41]),
        (false, false) => (0x29, [0x11, 0x09]),
        (false, true) => (0x2C, [0x16, 0x41]),
    };
    let family = if in_list { family } else { [0, 0] };
    let italic = metrics[11] & 0x08 != 0;
    // Slanted fonts have the bit of bold ones too. There the name decides.
    let bold = metrics[11] & 0x20 != 0 && (!italic || listed.is_some_and(|name| name.contains("Bold")));
    let mut out = vec![width, 0];
    out.extend_from_slice(&metrics[..8]);
    out.extend_from_slice(&family);
    let pitch = if fixed { 0x20 } else { 0x10 };
    // The low bits are off in every font but those of damaged codes, which hold text in place of measures.
    let weight = match metrics[11] & 0x07 {
        0 => if bold { 0x90 } else { 0x60 },
        low if low & 1 != 0 => 0x30,
        _ => 0x20,
    };
    out.extend_from_slice(&[0, 0, 0, weight, u8::from(italic), pitch | letters]);
    out.extend_from_slice(&[class, 0, 0x00, 0x10]);
    out
}

/// The name without the weight and pitch words WP removes.
fn plain_name(listed: &str, metrics: &[u8]) -> String {
    let mut name = listed.split('(').next().unwrap_or("").trim_end();
    while let Some((head, last)) = name.rsplit_once(' ') {
        if !["Bold", "Italic", "Oblique", "Condensed", "Narrow"].contains(&last) {
            break;
        }
        name = head.trim_end();
    }
    if !name.is_empty() {
        return name.to_string();
    }
    // No name in the file: choose by the kind of font.
    match metrics {
        [] => "Times New Roman",
        m if is_fixed_pitch(m) => "Courier New",
        m if m[9] & 0x10 == 0 => "Arial",
        _ => "Times New Roman",
    }
    .to_string()
}
