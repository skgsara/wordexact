//! Pixel rows from the top of a line of text to its baseline in WP 8.1's window.
//!
//! With A the ascent of the face by which the line is laid out and X that of the face its letters come from, both in
//! WPU with the leading of the line, the baseline is `round(A + X) - round(A)` rows below the first row of the line,
//! each rounded to pixels on its own. Measured on 2027-01-02 with a line of text in each of 4200 combinations of a
//! face and a size (`docs/re/29-glyph-rasterizer.md`, section 9.15).

use wp_core::afm::WP81_AUTO_LEADING_WPU;

/// Ascent in WPU of a face with the cap height and descender depth `(cap, depth)`, in 1/1000 em. What the letters
/// leave free is halved above and below. Faces of one width have no leading.
pub(crate) fn ascent(size_50pt: u32, (cap, depth): (i32, i32), fixed_pitch: bool) -> i32 {
    let em = (size_50pt / 3) as i32;
    let wpu = |v: i32| ((i64::from(v) * i64::from(size_50pt) + 1500) / 3000) as i32;
    let (cap, depth) = (wpu(cap), wpu(depth));
    let rest = em - cap - depth;
    let leading = if fixed_pitch { 0 } else { WP81_AUTO_LEADING_WPU };
    em + leading + leading / 2 - depth - rest.div_euclid(2) - rest.rem_euclid(2)
}

/// Rows from the top of a line with the ascent `line` to the baseline of letters with the ascent `letters`.
/// `len_px` rounds a length to pixels.
pub(crate) fn rows(line: i32, letters: i32, len_px: &impl Fn(i32) -> i32) -> i32 {
    len_px(line.saturating_add(letters)) - len_px(line)
}

/// The same where the spacing of the lines is not single; the letters do not matter then. Measured in Roman-WP with
/// spacings of 0.9, 1.25, 1.5 and 2, each in 75 sizes, at 100 and 150 %.
pub(crate) fn rows_spaced(line: i32, is_wide: bool, len_px: &impl Fn(i32) -> i32) -> i32 {
    if is_wide {
        // A fourth of a pixel is enough to go to the next row.
        (crate::rules::round_down(len_px, line.saturating_mul(4)) + 3).div_euclid(4)
    } else {
        len_px(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sizes in 1/50 point at which WP's window has another number of rows, at 100 %.
    #[test]
    fn rows_are_those_of_wp() {
        let px = |v: i32| (v + 6).div_euclid(12);
        let of = |face, size| {
            let a = ascent(size, face, false);
            rows(a, a, &px)
        };
        let roman = |size| of((662, 210), size);
        assert_eq!([319, 321, 323, 325, 335].map(roman), [10, 9, 10, 9, 10]);
        assert_eq!([505, 507, 509, 511, 519, 533].map(roman), [13, 14, 13, 14, 13, 14]);
        assert_eq!([600, 700, 900, 1200].map(roman), [15, 17, 21, 27]);
        let helve = |size| of((718, 207), size);
        assert_eq!([628, 630, 632, 634, 642, 654].map(helve), [16, 17, 16, 17, 16, 17]);
        // Letters of another face in a line of Roman-WP, and a face of one width.
        let (line, letters) = (ascent(1500, (662, 210), false), ascent(1500, (685, 250), false));
        assert_eq!((rows(line, line, &px), rows(line, letters, &px)), (34, 33));
        // Wider and narrower spacing.
        let spaced = |size, wide| rows_spaced(ascent(size, (662, 210), false), wide, &px);
        assert_eq!([424, 436, 472, 522].map(|s| spaced(s, true)), [12, 12, 13, 14]);
        assert_eq!([412, 424, 466, 478].map(|s| spaced(s, false)), [11, 12, 12, 13]);
        let courier = ascent(500, (564, 154), true);
        assert_eq!((courier, rows(courier, courier, &px)), (117, 10));
    }
}
