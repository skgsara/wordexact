//! Pixel rows from the top of a line of text to its baseline in WP 8.1's window.
//!
//! No formula was found that gives WP's row from the height and depth of a face, so for WP's three default faces it
//! is a table, as for the strikeout: the first font size (1/50 point) with each number of rows. Measured on
//! 2027-01-01 with one line in each of 42 to 47 sizes from 6 to 36 point (note 29, section 9.14). The row depends on
//! the size and the zoom only, not on where the line stands.

use wp_core::layout::FontStyle;

type Steps = &'static [(u16, u8)];

const ROMAN_100: Steps = &[
    (300, 9), (350, 10), (400, 11), (450, 12), (500, 13), (550, 14), (600, 15), (650, 16), (700, 17), (750, 18),
    (800, 19), (850, 20), (900, 21), (950, 22), (1000, 23), (1050, 24), (1100, 25), (1150, 26), (1200, 27), (1250,
    28), (1300, 29), (1350, 30), (1400, 31), (1450, 32), (1500, 34), (1600, 36), (1700, 38), (1800, 40),
];
const HELVE_100: Steps = &[
    (300, 10), (350, 11), (400, 12), (450, 13), (500, 14), (575, 15), (625, 16), (675, 17), (725, 18), (750, 19),
    (775, 20), (825, 21), (875, 22), (925, 23), (975, 24), (1025, 25), (1100, 26), (1150, 27), (1200, 28), (1250,
    29), (1300, 31), (1350, 32), (1400, 33), (1450, 34), (1500, 35), (1600, 36), (1700, 38), (1800, 41),
];
const COURIER_100: Steps = &[
    (300, 6), (325, 7), (375, 8), (425, 9), (475, 10), (525, 11), (600, 12), (625, 13), (650, 12), (675, 13),
    (725, 14), (775, 15), (825, 16), (875, 17), (925, 18), (975, 19), (1025, 20), (1100, 21), (1125, 22), (1200,
    23), (1225, 24), (1250, 25), (1300, 26), (1350, 27), (1400, 28), (1450, 29), (1500, 30), (1600, 32), (1700,
    34), (1800, 36),
];
const ROMAN_150: Steps = &[
    (300, 13), (325, 15), (375, 16), (425, 18), (475, 19), (525, 21), (575, 22), (625, 24), (675, 25), (725, 27),
    (775, 28), (825, 30), (875, 31), (900, 32), (925, 33), (975, 34), (1000, 35), (1025, 36), (1050, 37), (1100,
    38), (1150, 40), (1200, 41), (1250, 43), (1300, 44), (1350, 46), (1425, 47), (1600, 53), (1700, 56),
];
const HELVE_150: Steps = &[
    (300, 14), (325, 15), (375, 17), (425, 18), (475, 20), (525, 21), (550, 22), (600, 24), (650, 25), (675, 26),
    (725, 28), (775, 29), (825, 31), (875, 32), (900, 33), (950, 35), (1000, 36), (1050, 37), (1100, 39), (1125,
    40), (1200, 43), (1250, 44), (1300, 46), (1350, 47), (1425, 50), (1600, 55), (1700, 57),
];
const COURIER_150: Steps = &[
    (300, 9), (350, 11), (425, 13), (450, 14), (525, 16), (575, 17), (625, 19), (675, 20), (725, 22), (775, 23),
    (800, 24), (825, 25), (900, 27), (950, 28), (1000, 30), (1050, 31), (1100, 33), (1150, 34), (1200, 36), (1300,
    38), (1325, 39), (1400, 41), (1425, 42), (1600, 47), (1700, 50),
];

/// Rows from the top of a line to the baseline of text in `style`, at 100 or 150 %, for the sizes measured.
pub(crate) fn rows_to_baseline(style: &FontStyle, zoom: i32) -> Option<i32> {
    if style.family.screen().is_some() {
        return None;
    }
    let family = style.family.as_str();
    let of = |name: &str| family.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
    let (at_100, at_150) = if of("Roman-WP") {
        (ROMAN_100, ROMAN_150)
    } else if of("Helve-WP") {
        (HELVE_100, HELVE_150)
    } else if of("Courier-WP") {
        (COURIER_100, COURIER_150)
    } else {
        return None;
    };
    let (steps, most) = match zoom {
        100 => (at_100, 1800),
        150 => (at_150, 1700),
        _ => return None,
    };
    let size = style.size_50pt;
    if !(300..=most).contains(&size) {
        return None;
    }
    steps.iter().rev().find(|&&(from, _)| u32::from(from) <= size).map(|&(_, rows)| i32::from(rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_those_of_wp() {
        let rows = |family: &str, size_50pt, zoom| {
            rows_to_baseline(&FontStyle { family: family.into(), bold: false, italic: false, size_50pt }, zoom)
        };
        assert_eq!([600, 625, 650].map(|s| rows("Roman-WP", s, 100)), [Some(15), Some(15), Some(16)]);
        assert_eq!([500, 650, 700].map(|s| rows("Helve-WP", s, 100)), [Some(14), Some(16), Some(17)]);
        assert_eq!([600, 1000].map(|s| rows("Courier-WP", s, 150)), [Some(17), Some(30)]);
        assert_eq!((rows("Roman-WP", 600, 75), rows("Roman-WP", 5000, 100), rows("Zurich", 600, 100)), (None, None, None));
    }
}
