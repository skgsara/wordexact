//! Numbers of list items as Word counts them, and letters of its symbol fonts.

use std::collections::BTreeMap;

use super::CharFormat;

pub const LEVELS: usize = 9;

/// How one level of a list is numbered.
#[derive(Debug, Clone, Default)]
pub struct Level {
    pub start: u32,
    pub kind: Kind,
    /// The characters `\u{1}` to `\u{9}` stand for the number of that level.
    pub template: String,
    pub format: CharFormat,
    /// Indents that the level gives its paragraphs, in WPU.
    pub left: Option<i32>,
    pub first: Option<i32>,
    /// Nothing but the text follows the number.
    pub no_tab: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Decimal,
    UpperRoman,
    LowerRoman,
    UpperLetter,
    LowerLetter,
    DecimalZero,
    Ordinal,
    Bullet,
    None,
}

impl Kind {
    /// Word's number for a number format (`nfc`).
    pub fn from_nfc(n: u8) -> Self {
        match n {
            1 => Self::UpperRoman,
            2 => Self::LowerRoman,
            3 => Self::UpperLetter,
            4 => Self::LowerLetter,
            5 => Self::Ordinal,
            22 => Self::DecimalZero,
            23 => Self::Bullet,
            255 => Self::None,
            _ => Self::Decimal,
        }
    }

    /// The names of `w:numFmt`.
    pub fn from_name(s: &str) -> Self {
        match s {
            "upperRoman" => Self::UpperRoman,
            "lowerRoman" => Self::LowerRoman,
            "upperLetter" => Self::UpperLetter,
            "lowerLetter" => Self::LowerLetter,
            "decimalZero" => Self::DecimalZero,
            "ordinal" => Self::Ordinal,
            "bullet" => Self::Bullet,
            "none" => Self::None,
            _ => Self::Decimal,
        }
    }

    pub fn write(self, n: u32) -> String {
        use crate::codes::PageNumberMethod as M;
        match self {
            Self::Decimal => n.to_string(),
            Self::DecimalZero => format!("{n:02}"),
            Self::Ordinal => {
                let end = match (n % 100, n % 10) {
                    (11..=13, _) => "th",
                    (_, 1) => "st",
                    (_, 2) => "nd",
                    (_, 3) => "rd",
                    _ => "th",
                };
                format!("{n}{end}")
            }
            Self::UpperRoman => M::UpperRoman.format_number(n.min(3999)),
            Self::LowerRoman => M::LowerRoman.format_number(n.min(3999)),
            // Word goes on with AA, BB; that is what WP does too.
            Self::UpperLetter | Self::LowerLetter => {
                let letter = char::from(b'A' + (n.max(1) - 1).rem_euclid(26) as u8);
                let many = ((n.max(1) - 1) / 26 + 1).min(20) as usize;
                let s: String = std::iter::repeat_n(letter, many).collect();
                if self == Self::LowerLetter { s.to_lowercase() } else { s }
            }
            Self::Bullet | Self::None => String::new(),
        }
    }
}

/// Counts the items of every list of a document.
#[derive(Debug, Default)]
pub struct Counters(BTreeMap<u32, [Option<u32>; LEVELS]>);

impl Counters {
    /// The next item of `list` at `level`: what stands in front of it.
    pub fn next(&mut self, list: u32, level: usize, levels: &[Level]) -> String {
        let level = level.min(LEVELS - 1);
        let counts = self.0.entry(list).or_insert([None; LEVELS]);
        let start = |l: usize| levels.get(l).map_or(1, |x| x.start);
        counts[level] = Some(counts[level].map_or(start(level), |n| n.saturating_add(1)));
        for c in counts.iter_mut().skip(level + 1) {
            *c = None;
        }
        let Some(this) = levels.get(level) else { return String::new() };
        let mut out = String::new();
        for c in this.template.chars() {
            match c as u32 {
                n @ 1..=9 => {
                    let l = n as usize - 1;
                    // A level above that has no item yet counts as its first.
                    let value = *counts[l].get_or_insert(start(l));
                    out.push_str(&levels.get(l).map_or(Kind::Decimal, |x| x.kind).write(value));
                }
                _ => out.push(c),
            }
        }
        out
    }
}

/// A letter of a symbol font (code `0x20..=0xFF`, or the same at `0xF000`) as Unicode.
pub fn symbol(font: &str, c: char) -> char {
    let code = match c as u32 {
        n @ 0xF020..=0xF0FF => n - 0xF000,
        n @ 0x20..=0xFF => n,
        _ => return c,
    };
    let font = font.to_ascii_lowercase();
    if font.contains("wingding") || font.contains("webding") || font.contains("dingbat") {
        return match code {
            0x6C | 0x9F => '•',
            0x6E | 0xA7 => '▪',
            0x6F | 0x71 | 0xA8 => '□',
            0x6D | 0xA1 => '○',
            0x75 | 0x76 => '◆',
            0xD8 => '►',
            0xE0 | 0xE8 => '→',
            0xDF => '←',
            0xFC | 0xFE => '✓',
            0xFB | 0xFD => '✗',
            0x4A => '☺',
            0x4C => '☹',
            0x28 => '☎',
            _ => '•',
        };
    }
    if font != "symbol" && !font.starts_with("symbol ") && !font.starts_with("standard symbol") {
        // Bullets that say no font, and letters that are what they are.
        return if c as u32 >= 0xF000 { symbol("symbol", char::from(code as u8)) } else { c };
    }
    const UPPER: &str = "≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_‾αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼";
    const HIGH: &str = "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…⏐⎯↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊〈®©™∑";
    match code {
        0x22 => '∀',
        0x24 => '∃',
        0x27 => '∋',
        0x2A => '∗',
        0x2D => '−',
        0x40..=0x7E => UPPER.chars().nth(code as usize - 0x40).unwrap_or(c),
        0xA0..=0xE5 => HIGH.chars().nth(code as usize - 0xA0).unwrap_or('•'),
        0xF1 => '〉',
        0xF2 => '∫',
        0x20..=0x3F => char::from(code as u8),
        _ => '•',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_are_counted_by_level() {
        let level = |kind, template: &str| Level { start: 1, kind, template: template.into(), ..Level::default() };
        let levels = [level(Kind::Decimal, "\u{1}."), level(Kind::LowerLetter, "\u{1}.\u{2})")];
        let mut c = Counters::default();
        let got: Vec<String> = [0, 1, 1, 0, 1].iter().map(|&l| c.next(7, l, &levels)).collect();
        assert_eq!(got, ["1.", "1.a)", "1.b)", "2.", "2.a)"]);
        assert_eq!(Kind::UpperLetter.write(28), "BB");
        assert_eq!(Kind::Ordinal.write(112), "112th");
    }

    #[test]
    fn symbols() {
        assert_eq!(symbol("Symbol", '\u{F0B7}'), '•');
        assert_eq!(symbol("Symbol", 'a'), 'α');
        assert_eq!(symbol("Symbol", 'z'), 'ζ');
        assert_eq!(symbol("Symbol", '\u{F0AE}'), '→');
        assert_eq!(symbol("Symbol", '\u{F0E5}'), '∑');
        assert_eq!(symbol("Arial", 'a'), 'a');
    }
}
