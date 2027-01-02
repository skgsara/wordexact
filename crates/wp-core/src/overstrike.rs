//! Overstrike codes (`D4 29`, Format > Typesetting > Overstrike): characters printed over each other, with
//! attributes. Read from codes that live WP 8.1 wrote for each entry of the dialog's list: an attribute
//! that is switched on is the character `66 + number` of set FC, and `76 + number` switches it off, with
//! the numbers of the codes F2 and F3.

use crate::codes::{Attribute, RawVariableFunction};

const ATTRIBUTE_SET: u8 = 0xFC;
const ON: u8 = 0x66;
const OFF: u8 = 0x76;

/// One thing in an overstrike code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverstrikePart {
    Char(char),
    On(Attribute),
    Off(Attribute),
}

use OverstrikePart::{Char, Off, On};

/// The attributes in the order of WP's list, with its names.
pub const OVERSTRIKE_ATTRIBUTES: [(&str, Attribute); 16] = [
    ("Bold", Attribute::Bold),
    ("Underline", Attribute::Underline),
    ("Double Underline", Attribute::DoubleUnderline),
    ("Italics", Attribute::Italic),
    ("Outline", Attribute::Outline),
    ("Shadow", Attribute::Shadow),
    ("Small Cap", Attribute::SmallCaps),
    ("Redline", Attribute::Redline),
    ("Strikeout", Attribute::Strikeout),
    ("Fine", Attribute::FinePrint),
    ("Small", Attribute::SmallPrint),
    ("Large", Attribute::Large),
    ("Very Large", Attribute::VeryLarge),
    ("Extra Large", Attribute::ExtraLarge),
    ("Superscript", Attribute::Superscript),
    ("Subscript", Attribute::Subscript),
];

/// Parts as the dialog shows them: `a[Bold On]/[Bold Off]`.
pub fn overstrike_text(parts: &[OverstrikePart]) -> String {
    let name = |a: &Attribute| OVERSTRIKE_ATTRIBUTES.iter().find(|x| x.1 == *a).map_or("", |x| x.0);
    parts
        .iter()
        .map(|p| match p {
            Char(c) => c.to_string(),
            On(a) => format!("[{} On]", name(a)),
            Off(a) => format!("[{} Off]", name(a)),
        })
        .collect()
}

/// What the dialog's field says. Brackets with anything else in them are characters.
pub fn overstrike_parts(text: &str) -> Vec<OverstrikePart> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let mark = rest.strip_prefix('[').and_then(|r| r.split_once(']')).and_then(|(word, after)| {
            OVERSTRIKE_ATTRIBUTES.iter().find_map(|(name, a)| match word.strip_prefix(name)? {
                " On" => Some((On(*a), after)),
                " Off" => Some((Off(*a), after)),
                _ => None,
            })
        });
        match mark {
            Some((part, after)) => {
                out.push(part);
                rest = after;
            }
            None => {
                if !c.is_control() {
                    out.push(Char(c));
                }
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out.truncate(64);
    out
}

/// A part as WP stores it: number and character set.
pub(crate) fn stored(part: OverstrikePart) -> [u8; 2] {
    match part {
        On(a) => [ON + a.to_wpd_code(), ATTRIBUTE_SET],
        Off(a) => [OFF + a.to_wpd_code(), ATTRIBUTE_SET],
        Char(c) if (' '..='~').contains(&c) => [c as u8, 0],
        Char(c) => crate::wp_charsets::unicode_to_wp_extended_char(c).map_or([b'?', 0], |(set, number)| [number, set]),
    }
}

fn read([number, set]: [u8; 2]) -> OverstrikePart {
    let attribute = |first: u8| number.checked_sub(first).filter(|n| *n < 16).and_then(Attribute::from_wpd_code);
    match set {
        0 => Char(char::from(number)),
        ATTRIBUTE_SET => match (attribute(ON), attribute(OFF)) {
            (Some(a), _) => On(a),
            (_, Some(a)) => Off(a),
            _ => Char('?'),
        },
        _ => Char(crate::wp_charsets::wp_extended_char_to_unicode(set, number).unwrap_or('?')),
    }
}

impl RawVariableFunction {
    /// The characters and attributes of an Overstrike code.
    pub fn overstrike_parts(&self) -> Option<Vec<OverstrikePart>> {
        if (self.group, self.subgroup) != (0xD4, 0x29) {
            return None;
        }
        let (nd, _) = self.non_deletable_and_deletable()?;
        Some(nd.chunks_exact(2).map(|p| [p[0], p[1]]).take_while(|p| *p != [0, 0]).map(read).collect())
    }

    /// The characters of an Overstrike code.
    pub fn overstrike_chars(&self) -> Option<Vec<char>> {
        Some(self.overstrike_parts()?.into_iter().filter_map(|p| if let Char(c) = p { Some(c) } else { None }).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_are_stored_as_wp_stores_them() {
        let code = RawVariableFunction::overstrike(&overstrike_parts("a[Bold On]/[Bold Off]"));
        let (nd, _) = code.non_deletable_and_deletable().unwrap();
        assert_eq!(nd, [0x61, 0, 0x72, 0xFC, 0x2F, 0, 0x82, 0xFC, 0, 0]);
        assert_eq!(overstrike_text(&code.overstrike_parts().unwrap()), "a[Bold On]/[Bold Off]");
        assert_eq!(code.overstrike_chars(), Some(vec!['a', '/']));
        // From the list of live WP 8.1: Underline 74, Double Underline 71, Italics 6E, Outline 6D, Shadow 6F,
        // Small Cap 75, Redline 70.
        for (name, number) in
            [("Underline", 0x74), ("Double Underline", 0x71), ("Italics", 0x6E), ("Outline", 0x6D), ("Shadow", 0x6F), ("Small Cap", 0x75), ("Redline", 0x70)]
        {
            let a = OVERSTRIKE_ATTRIBUTES.iter().find(|x| x.0 == name).unwrap().1;
            assert_eq!((stored(On(a)), stored(Off(a))), ([number, 0xFC], [number + 16, 0xFC]), "{name}");
        }
        assert_eq!(overstrike_parts("[x]").len(), 3);
    }
}
