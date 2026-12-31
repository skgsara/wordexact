//! Optional widths that replace those of the font a text is drawn with.
//!
//! WP 8.1 breaks lines with the widths of its own faces. Where such a face is not installed, a
//! table of widths can still give the same line breaks while another font draws the letters. The
//! project ships no such table: `WORDEXACT_METRICS` or `reference/metrics/wp81.txt` names one.
//!
//! Text format, one item to a line; `#` starts a comment:
//!
//! ```text
//! face Printer Times Bold      full name of the face
//! vertical 674 217             cap height and descender depth, 1/1000 em
//! fixed                        all characters are equally wide
//! 0,65 722                     WP character set and number (or U+0041), width in 1/1000 em
//! ```

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use wp_core::layout::FontStyle;
use wp_core::wp_charsets::wp_extended_char_to_unicode;

/// Widths of one face.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FaceWidths {
    pub(crate) vertical: Option<(i32, i32)>,
    pub(crate) fixed: bool,
    widths: HashMap<char, i32>,
}

impl FaceWidths {
    pub(crate) fn width(&self, ch: char) -> Option<i32> {
        self.widths.get(&ch).copied()
    }
}

type StyleKey = (Arc<str>, bool, bool);

#[derive(Default)]
pub(crate) struct MetricsTable {
    /// Keyed by the full name in small letters.
    faces: HashMap<String, Rc<FaceWidths>>,
    found: RefCell<Option<(StyleKey, Option<Rc<FaceWidths>>)>>,
}

impl MetricsTable {
    /// The table named by the environment or the reference folder, or an empty one.
    pub(crate) fn discover() -> Self {
        let path = std::env::var_os("WORDEXACT_METRICS")
            .map_or_else(|| PathBuf::from("reference/metrics/wp81.txt"), PathBuf::from);
        Self::load(&path).unwrap_or_default()
    }

    fn load(path: &Path) -> Option<Self> {
        std::fs::read_to_string(path).ok().map(|text| Self::parse(&text))
    }

    pub(crate) fn parse(text: &str) -> Self {
        let mut faces: HashMap<String, FaceWidths> = HashMap::new();
        let mut name = String::new();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            if key == "face" {
                name = value.trim().to_ascii_lowercase();
                continue;
            }
            if key.is_empty() || name.is_empty() {
                continue;
            }
            let face = faces.entry(name.clone()).or_default();
            let mut numbers = value.split_whitespace().map(str::parse::<i32>);
            match (key, numbers.next(), numbers.next()) {
                ("fixed", ..) => face.fixed = true,
                ("vertical", Some(Ok(cap)), Some(Ok(depth))) => face.vertical = Some((cap, depth)),
                (_, Some(Ok(width)), None) => {
                    if let Some(ch) = character(key) {
                        face.widths.entry(ch).or_insert(width);
                    }
                }
                _ => {}
            }
        }
        let faces = faces.into_iter().map(|(name, face)| (name, Rc::new(face))).collect();
        Self { faces, found: RefCell::new(None) }
    }

    /// Widths for a style. Bold and italic text of a face without such a version has the widths
    /// of the face itself.
    pub(crate) fn face(&self, style: &FontStyle) -> Option<Rc<FaceWidths>> {
        if self.faces.is_empty() {
            return None;
        }
        if let Some(((family, bold, italic), face)) = &*self.found.borrow() {
            if (*bold, *italic) == (style.bold, style.italic) && *family == style.family {
                return face.clone();
            }
        }
        let found = variants(&style.family, style.bold, style.italic)
            .find_map(|name| self.faces.get(&name).cloned());
        let key = (style.family.clone(), style.bold, style.italic);
        *self.found.borrow_mut() = Some((key, found.clone()));
        found
    }
}

fn character(key: &str) -> Option<char> {
    if let Some(hex) = key.strip_prefix("U+") {
        return char::from_u32(u32::from_str_radix(hex, 16).ok()?);
    }
    let (set, number) = key.split_once(',')?;
    let (set, number) = (set.parse().ok()?, number.parse().ok()?);
    if set == 0 {
        return Some(char::from(number));
    }
    wp_extended_char_to_unicode(set, number)
}

/// Full names, in small letters, of the versions of a face to try for bold and italic text: first
/// the wanted one, then those with only one of the two, then the face itself.
pub(crate) fn variants(face: &str, bold: bool, italic: bool) -> impl Iterator<Item = String> {
    let face = face.trim().to_ascii_lowercase();
    let mut names = Vec::new();
    let plain = face.replace("bolditalic", "").replace("bold", "").replace("italic", "");
    let words: Vec<&str> = plain.split_whitespace().collect();
    let (is_bold, is_italic) = (face.contains("bold"), face.contains("italic"));
    if bold || italic {
        for (b, i) in [(bold, italic), (bold, false), (false, italic)] {
            let (b, i) = (b || is_bold, i || is_italic);
            if (b, i) == (is_bold, is_italic) {
                continue;
            }
            // Names have the weight before a `Condensed` and the slant at the end.
            let (stem, width) = match words.split_last() {
                Some((&"condensed", stem)) => (stem.join(" "), " condensed"),
                _ => (words.join(" "), ""),
            };
            let (weight, slant) = (if b { " bold" } else { "" }, if i { " italic" } else { "" });
            names.push(format!("{stem}{weight}{width}{slant}"));
            if b && i {
                names.push(format!("{stem} bolditalic"));
            }
        }
    }
    names.push(face);
    names.into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_gives_widths_by_style() {
        let table = MetricsTable::parse(
            "# test\nface Some Face\nvertical 700 200\n0,65 710 # A\nU+2014 990\n4,33 480\n\
             face Some Face Bold\n0,65 750\nface Mono\nfixed\n0,65 600\n",
        );
        let style = |family: &str, bold| FontStyle { family: family.into(), bold, ..FontStyle::default() };
        let regular = table.face(&style("Some Face", false)).unwrap();
        assert_eq!((regular.width('A'), regular.width('—'), regular.width('B')), (Some(710), Some(990), None));
        assert_eq!(regular.vertical, Some((700, 200)));
        assert_eq!(table.face(&style("some face", true)).unwrap().width('A'), Some(750));
        assert_eq!(table.face(&style("Some Face Bold", false)).unwrap().width('A'), Some(750));
        assert!(table.face(&style("Mono", true)).unwrap().fixed);
        assert!(table.face(&style("Other", false)).is_none());
    }

    #[test]
    fn names_of_bold_and_italic_versions() {
        let names = |face, b, i| variants(face, b, i).next().unwrap();
        assert_eq!(names("Humanist 521 Condensed", true, false), "humanist 521 bold condensed");
        assert_eq!(names("Zurich Bold", false, true), "zurich bold italic");
        assert_eq!(names("Zurich Bold", true, false), "zurich bold");
        assert_eq!(names("Zurich", false, false), "zurich");
        assert!(variants("Roman-WP", true, true).any(|n| n == "roman-wp bolditalic"));
    }
}
