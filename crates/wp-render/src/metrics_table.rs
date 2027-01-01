//! Widths that replace those of the font a text is drawn with.
//!
//! WP 8.1 breaks lines with the widths of its own faces. Where such a face is not installed, a
//! table of widths can still give the same line breaks while another font draws the letters. The
//! tables that come with the project hold the six faces for printer fonts and 14 of WP's own
//! faces, as measured from WP's output. `WORDEXACT_METRICS` or `reference/metrics/wp81.txt` can
//! name a file with more faces, or with other widths for these.
//!
//! Text format, one item to a line; `#` starts a comment:
//!
//! ```text
//! face Printer Times Bold      full name of the face
//! vertical 674 217             cap height and descender depth, 1/1000 em
//! fixed                        all characters are equally wide
//! raise 389                    how far superscript is raised, 1/1000 em
//! dash -2 990                  left and right edge of the printed em dash, 1/1000 em
//! like Printer Times           face to take the widths from that are missing in this one
//! 0,65 722 630                 WP character set and number (or U+0041), and the widths in 1/1000 em
//!                              of this character and those that follow it
//! ```

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wp_core::layout::{FontName, FontStyle};
use wp_core::wp_charsets::wp_extended_char_to_unicode;

type Faces = HashMap<String, Rc<FaceWidths>>;

const PRINTER_FACES: &str = include_str!("../assets/metrics/printer-faces.txt");
/// Faces that come with WP 8.1, measured in the same way: first from its window, then, for more
/// characters and faces and for the baselines, from its print.
const WP_FACES: &str =
    concat!(include_str!("../assets/metrics/wp-faces.txt"), "\n", include_str!("../assets/metrics/print-faces.txt"), "\n",
        include_str!("../assets/metrics/print-marks.txt"));

/// Widths of one face.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FaceWidths {
    pub(crate) vertical: Option<(i32, i32)>,
    pub(crate) fixed: bool,
    pub(crate) raise: Option<i32>,
    pub(crate) dash: Option<(i32, i32)>,
    widths: HashMap<char, i32>,
}

impl FaceWidths {
    pub(crate) fn width(&self, ch: char) -> Option<i32> {
        self.widths.get(&ch).copied()
    }
}

type StyleKey = (FontName, bool, bool);

#[derive(Default)]
pub(crate) struct MetricsTable {
    /// Keyed by the full name in small letters.
    faces: Faces,
    /// Faces that come with the project, read when a document first uses one of them: those of
    /// printer fonts, and WP's own.
    printer_faces: Option<OnceCell<Faces>>,
    wp_faces: OnceCell<Faces>,
    found: RefCell<Option<(StyleKey, Option<Rc<FaceWidths>>)>>,
}

impl MetricsTable {
    /// The faces that come with the project, and before them those of the table named by the
    /// environment or the reference folder.
    pub(crate) fn discover() -> Self {
        let path = std::env::var_os("WORDEXACT_METRICS")
            .map_or_else(|| PathBuf::from("reference/metrics/wp81.txt"), PathBuf::from);
        let table = Self::load(&path).unwrap_or_default();
        Self { printer_faces: Some(OnceCell::new()), ..table }
    }

    fn load(path: &Path) -> Option<Self> {
        std::fs::read_to_string(path).ok().map(|text| Self::parse(&text))
    }

    pub(crate) fn parse(text: &str) -> Self {
        Self { faces: parse_faces(text), ..Self::default() }
    }

    /// Widths for a style. Bold and italic text of a face without such a version has the widths
    /// of the face itself.
    pub(crate) fn face(&self, style: &FontStyle) -> Option<Rc<FaceWidths>> {
        let Some(shipped) = &self.printer_faces else {
            if self.faces.is_empty() {
                return None;
            }
            return self.find(style, None);
        };
        let text = if is_printer_face(&style.family) { (shipped, PRINTER_FACES) } else { (&self.wp_faces, WP_FACES) };
        self.find(style, Some(text))
    }

    fn find(&self, style: &FontStyle, shipped: Option<(&OnceCell<Faces>, &str)>) -> Option<Rc<FaceWidths>> {
        if let Some(((family, bold, italic), face)) = &*self.found.borrow() {
            if (*bold, *italic) == (style.bold, style.italic) && *family == style.family {
                return face.clone();
            }
        }
        let found = variants(&style.family, style.bold, style.italic)
            .find_map(|name| self.faces.get(&name).cloned())
            .or_else(|| {
                let (cell, text) = shipped?;
                let faces = cell.get_or_init(|| parse_faces(text));
                variants(&style.family, style.bold, style.italic).find_map(|name| faces.get(&name).cloned())
            });
        let key = (style.family, style.bold, style.italic);
        *self.found.borrow_mut() = Some((key, found.clone()));
        found
    }
}

fn is_printer_face(family: &str) -> bool {
    family.trim_start().get(..8).is_some_and(|start| start.eq_ignore_ascii_case("printer "))
}

fn parse_faces(text: &str) -> Faces {
    let mut faces: HashMap<String, FaceWidths> = HashMap::new();
    let mut like = Vec::new();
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
        if key == "like" {
            like.push((name.clone(), value.trim().to_ascii_lowercase()));
            continue;
        }
        let face = faces.entry(name.clone()).or_default();
        let numbers: Vec<i32> = value.split_whitespace().map_while(|n| n.parse().ok()).collect();
        match (key, numbers.as_slice()) {
            ("fixed", _) => face.fixed = true,
            ("vertical", &[cap, depth]) => face.vertical = Some((cap, depth)),
            ("raise", &[em]) => face.raise = Some(em),
            ("dash", &[left, right]) => face.dash = Some((left, right)),
            (_, widths) => {
                for (offset, &width) in widths.iter().enumerate() {
                    if let Some(ch) = character(key, offset) {
                        face.widths.entry(ch).or_insert(width);
                    }
                }
            }
        }
    }
    for (name, other) in like {
        let Some(widths) = faces.get(&other).map(|face| face.widths.clone()) else { continue };
        if let Some(face) = faces.get_mut(&name) {
            for (ch, width) in widths {
                face.widths.entry(ch).or_insert(width);
            }
        }
    }
    faces.into_iter().map(|(name, face)| (name, Rc::new(face))).collect()
}

/// The character `offset` places after the one that `key` names.
fn character(key: &str, offset: usize) -> Option<char> {
    if let Some(hex) = key.strip_prefix("U+") {
        return char::from_u32(u32::from_str_radix(hex, 16).ok()?.checked_add(u32::try_from(offset).ok()?)?);
    }
    let (set, number) = key.split_once(',')?;
    let set = set.parse().ok()?;
    let number = u8::try_from(number.parse::<usize>().ok()?.checked_add(offset)?).ok()?;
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
    fn runs_of_widths_and_faces_alike() {
        let table = MetricsTable::parse("face A\n0,65 710 720 730\nU+2014 990\nface B\nlike A\n0,66 5\n");
        let widths = |name: &str| {
            let face = table.face(&FontStyle { family: name.into(), ..FontStyle::default() }).unwrap();
            ['A', 'B', 'C', '—', 'D'].map(|c| face.width(c))
        };
        assert_eq!(widths("A"), [Some(710), Some(720), Some(730), Some(990), None]);
        assert_eq!(widths("B"), [Some(710), Some(5), Some(730), Some(990), None]);
    }

    /// Widths that WP 8.1 gave these characters in its output.
    #[test]
    fn printer_faces_come_with_the_project() {
        let table = MetricsTable { printer_faces: Some(OnceCell::new()), ..MetricsTable::default() };
        let face = |family: &str, bold, italic| {
            table.face(&FontStyle { family: family.into(), bold, italic, ..FontStyle::default() })
        };
        let widths = |family, bold, italic| {
            let face = face(family, bold, italic).unwrap();
            ['A', 'M', 'm', 'r', '0'].map(|c| face.width(c).unwrap())
        };
        assert_eq!(widths("Printer Times", false, false), [722, 907, 778, 370, 500]);
        assert_eq!(widths("Printer Times", true, false), [722, 944, 820, 444, 500]);
        assert_eq!(widths("Printer Times", false, true), [600, 820, 722, 380, 500]);
        assert_eq!(widths("Printer Times", true, true), [667, 880, 778, 380, 500]);
        assert_eq!(widths("Printer Univers", false, false), [740, 900, 860, 352, 620]);
        assert_eq!(widths("Printer Univers Italic", false, false), [740, 900, 860, 352, 620]);
        // Greek was not measured in the bold italic face.
        let alpha = |italic| face("Printer Times", true, italic).unwrap().width('α');
        assert!(alpha(true).is_some());
        assert_eq!(alpha(true), alpha(false));
        assert!(face("Some Other Face", false, false).is_none());
    }

    /// Widths that WP 8.1 gave these characters of its own faces (60 point, cursor positions).
    #[test]
    fn faces_of_wp_come_with_the_project() {
        let table = MetricsTable { printer_faces: Some(OnceCell::new()), ..MetricsTable::default() };
        let widths = |family: &str, bold, italic| {
            let face = table.face(&FontStyle { family: family.into(), bold, italic, ..FontStyle::default() }).unwrap();
            ['A', 'M', 'a', 'q', '('].map(|c| face.width(c).unwrap())
        };
        assert_eq!(widths("Roman-WP", false, false), [742, 889, 444, 510, 333]);
        assert_eq!(widths("Roman-WP", true, false)[..3], [722, 944, 500]);
        assert_eq!(widths("Roman-WP", false, true)[..3], [611, 833, 500]);
        assert_eq!(widths("Roman-WP", true, true)[..3], [667, 889, 500]);
        assert_eq!(widths("Roman-WP BoldItalic", false, false)[..3], [667, 889, 500]);
        assert_eq!(widths("Bitstream Arrus", false, false), [713, 1035, 501, 572, 396]);
        assert_eq!(widths("Bitstream Arrus", true, true)[..3], [746, 1045, 571]);
        assert_eq!(widths("Humanist 521 Condensed", false, false)[..3], [370, 488, 343]);
        assert_eq!(widths("Humanist 521 Condensed", true, false)[..3], [493, 699, 450]);
        assert_eq!(widths("Helve-WP", false, true)[..3], [667, 833, 556]);
        // WP 8.1 has no italic Zurich and takes another font by that name: the upright one has to do.
        assert_eq!(widths("Zurich", false, true), widths("Zurich", false, false));
        assert_eq!(widths("Helve-WP", true, false)[..3], [711, 821, 548]);
        // A table without the project's faces has none of them.
        assert!(MetricsTable::parse("face X\n0,65 1\n").face(&FontStyle { family: "Roman-WP".into(), ..FontStyle::default() }).is_none());
    }

    /// A local table comes first, and the faces it lacks are still there.
    #[test]
    fn local_table_goes_before_the_printer_faces() {
        let local = MetricsTable::parse("face Printer Times\n0,65 1\n");
        let table = MetricsTable { printer_faces: Some(OnceCell::new()), ..local };
        let width = |family: &str| {
            table.face(&FontStyle { family: family.into(), ..FontStyle::default() }).unwrap().width('A')
        };
        assert_eq!((width("Printer Times"), width("Printer Univers")), (Some(1), Some(740)));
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
