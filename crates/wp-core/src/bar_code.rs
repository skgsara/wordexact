//! Insert > Other > Bar Code: a POSTNET bar code in the text, as WP 8.1 stores and draws it
//! (`0xD4 0x30`, docs/re/38-graphics.md).

use crate::codes::{RawVariableFunction, Token};
use crate::document::Document;
use crate::graphics::{SharedGraphic, VectorGraphic, VectorPrimitive};

/// Measured in WP's print: width of a bar, from one bar to the next, height of a long and a short one.
const BAR_WPU: i32 = 20;
const PITCH_WPU: i32 = 56;
pub const HEIGHT_WPU: i32 = 152;
const SHORT_WPU: i32 = 60;

/// Long bars of the digits 0 to 9, two of five each.
const LONG: [[u8; 2]; 10] = [[0, 1], [3, 4], [2, 4], [2, 3], [1, 4], [1, 3], [1, 2], [0, 4], [0, 3], [0, 2]];

/// The digits of a ZIP code as it may be typed: 5, 9 or 11 of them, with dashes and spaces.
pub fn zip_digits(text: &str) -> Option<String> {
    if !text.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | ' ')) {
        return None;
    }
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    matches!(digits.len(), 5 | 9 | 11).then_some(digits)
}

/// Whether each bar is a long one: frame bar, the digits, their check digit, frame bar.
fn bars(digits: &str) -> Vec<bool> {
    let mut numbers: Vec<u8> = digits.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect();
    let sum: u32 = numbers.iter().map(|&n| u32::from(n)).sum();
    numbers.push(((10 - sum % 10) % 10) as u8);
    let mut out = vec![true];
    for n in numbers {
        out.extend((0..5).map(|i| LONG[usize::from(n)].contains(&i)));
    }
    out.push(true);
    out
}

pub fn width_wpu(digits: &str) -> i32 {
    (bars(digits).len() as i32 - 1) * PITCH_WPU + BAR_WPU
}

/// The code of a bar code with at most 11 digits.
pub(crate) fn bar_code(digits: &str) -> RawVariableFunction {
    let digits: String = digits.chars().filter(char::is_ascii_digit).take(11).collect();
    let mut nd = vec![0x00, digits.len() as u8 + 5, 0x00];
    nd.extend((width_wpu(&digits) as u16).to_le_bytes());
    nd.extend((HEIGHT_WPU as u16).to_le_bytes());
    nd.extend(digits.bytes());
    nd.push(0);
    let mut body = vec![0x00, nd.len() as u8, 0x00];
    body.extend(nd);
    // What WP leaves behind the digits.
    body.extend([0xDD, 0x0A]);
    RawVariableFunction::new(0xD4, 0x30, body)
}

/// The digits of a bar code.
pub fn digits(rv: &RawVariableFunction) -> Option<String> {
    if (rv.group, rv.subgroup) != (0xD4, 0x30) {
        return None;
    }
    let (nd, _) = rv.non_deletable_and_deletable()?;
    let digits = nd.get(7..)?.iter().take_while(|b| b.is_ascii_digit()).take(11);
    Some(digits.map(|&b| char::from(b)).collect())
}

pub(crate) fn picture(digits: &str) -> SharedGraphic {
    let rect = |(i, long): (usize, bool)| {
        let h = if long { HEIGHT_WPU } else { SHORT_WPU };
        VectorPrimitive::Rect {
            x: i as i32 * PITCH_WPU, y: HEIGHT_WPU - h, w: BAR_WPU, h, radius_wpu: 0, fill_rgb: Some([0; 3]),
            stroke_rgb: None, stroke_wpu: 1,
        }
    };
    VectorGraphic {
        width_wpu: width_wpu(digits),
        height_wpu: HEIGHT_WPU,
        bg_rgb: None,
        primitives: bars(digits).into_iter().enumerate().map(rect).collect(),
        meta_json: None,
    }
    .into()
}

impl Document {
    /// Insert a bar code. `false`, and nothing changes, if `zip` is no ZIP code of 5, 9 or 11 digits.
    pub fn insert_bar_code(&mut self, zip: &str) -> bool {
        let Some(digits) = zip_digits(zip) else { return false };
        self.insert_token(Token::RawVariable(bar_code(&digits)));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Codes that WP 8.1 wrote for the macro command `BarcodePOSTNET`.
    #[test]
    fn bar_codes_are_wps_own() {
        for (zip, width) in [("84057", 0x06DC), ("12345-6789", 0x0B3C), ("12345678901", 0x0D6C)] {
            let digits = zip_digits(zip).unwrap();
            assert_eq!(width_wpu(&digits), width, "{zip}");
            let code = bar_code(&digits);
            assert_eq!(super::digits(&code).as_deref(), Some(&*digits));
        }
        let body = [0, 0x0D, 0, 0, 0x0A, 0, 0xDC, 6, 0x98, 0, 0x38, 0x34, 0x30, 0x35, 0x37, 0, 0xDD, 0x0A];
        assert_eq!(bar_code("84057").body, body);
        assert_eq!(zip_digits("1234"), None);
        assert_eq!(zip_digits("1234a5"), None);
    }

    /// The long bars of 123456789 and its check digit 5 in WP's PostScript.
    #[test]
    fn bars_stand_where_wp_prints_them() {
        let long = bars("123456789");
        let first: Vec<usize> = (0..18).filter(|&i| long[i]).collect();
        assert_eq!(first, [0, 4, 5, 8, 10, 13, 14, 17]);
        assert_eq!(long.len(), 52);
    }
}
