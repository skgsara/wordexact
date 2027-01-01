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

    /// The font of a Font code.
    pub(super) fn of_code(&self, body: &[u8]) -> Font {
        let Some(metrics) = body.get(5..23) else {
            return Font { name: plain_name("", &[]), descriptor: None };
        };
        if body.len() < 31 {
            // WP 5.0 gives the place of the name.
            let at = if body[17] == 0 { 19 } else { 25 };
            let name = body.get(at).and_then(|&i| self.names.get(usize::from(i)));
            return Font {
                name: plain_name(name.map_or("", String::as_str), metrics),
                descriptor: Some(descriptor(metrics)),
            };
        }
        let entry = if self.windows {
            word(body, 19).and_then(|i| self.entries.get(usize::from(i)))
        } else {
            self.entries
                .iter()
                .find(|e| e.id[..] == body[25..28])
                .or_else(|| self.entries.iter().find(|e| e.metrics == metrics))
        };
        match entry {
            Some(e) => e.font(metrics),
            None => Font { name: plain_name("", metrics), descriptor: Some(descriptor(metrics)) },
        }
    }
}

impl Entry {
    fn font(&self, metrics: &[u8]) -> Font {
        Font {
            name: plain_name(&self.name, metrics),
            descriptor: Some(self.descriptor.clone().unwrap_or_else(|| descriptor(metrics))),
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
/// weight, kind and where the font comes from (a printer).
fn descriptor(metrics: &[u8]) -> Vec<u8> {
    let (width, family, kind) = if is_fixed_pitch(metrics) {
        (0x3C, [0x01, 0x39], 0x28)
    } else if metrics[9] & 0x10 != 0 {
        (0x29, [0x11, 0x09], 0x18)
    } else {
        // Fonts without this bit get the kind of the line printer's face, and WP prints them in Courier.
        if metrics[11] & 0x10 != 0 { (0x2C, [0x16, 0x41], 0x14) } else { (0x30, [0x16, 0x41], 0x24) }
    };
    let class = match metrics[9] {
        b if b & 0x04 != 0 => 0x15,
        b if b & 0x10 != 0 => 0x11,
        _ => 0x10,
    };
    let bold = metrics[11] & 0x20 != 0;
    let italic = metrics[11] & 0x08 != 0;
    let mut out = vec![width, 0];
    out.extend_from_slice(&metrics[..8]);
    out.extend_from_slice(&family);
    out.extend_from_slice(&[0, 0, 0, if bold { 0x90 } else { 0x60 }, u8::from(italic), kind]);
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
