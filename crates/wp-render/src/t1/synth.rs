//! Synthetic styles (note 29, section 5): the bold smear of the screen. The italic shear is
//! part of the scale (`hints::Scale`), because it changes the size-dependent decisions.

use super::Bitmap;

/// Bold on screen: smear the glyph to the right by 0..m pixels inside a bitmap B wide, then
/// combine that bitmap at x - 1 and at x.
///
/// W = bitmap width, B = 8 * ceil(W / 8), m = max(1, floor(B / 20)). Ink that passes the right
/// border of B is lost. The result is B + 1 wide and starts one pixel further left.
pub fn smear_bold(src: &Bitmap) -> Bitmap {
    if src.width == 0 || src.height == 0 {
        return src.clone();
    }
    let b = src.width.div_ceil(8) * 8;
    let m = (b / 20).max(1);
    let mut out = Bitmap::blank(src.left - 1, src.top, b + 1, src.height);
    for row in 0..src.height {
        for col in 0..src.width {
            if !src.get(col, row) {
                continue;
            }
            for d in 0..=m {
                let x = col + d;
                if x < b {
                    out.set(x, row);
                    out.set(x + 1, row);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_pixel_becomes_m_plus_two_pixels() {
        let mut g = Bitmap::blank(3, 5, 5, 1);
        g.set(1, 0);
        let bold = smear_bold(&g);
        // B = 8, m = 1: columns 1..=2 smeared, drawn at x-1 and x: 3 pixels, from one further left.
        assert_eq!((bold.left, bold.top, bold.width), (2, 5, 9));
        let ink: Vec<u32> = (0..bold.width).filter(|&c| bold.get(c, 0)).collect();
        assert_eq!(ink, vec![1, 2, 3]);
    }

    #[test]
    fn ink_beyond_the_padded_width_is_lost() {
        let mut g = Bitmap::blank(0, 1, 8, 1);
        g.set(7, 0);
        let bold = smear_bold(&g);
        let ink: Vec<u32> = (0..bold.width).filter(|&c| bold.get(c, 0)).collect();
        assert_eq!(ink, vec![7, 8]);
    }
}
