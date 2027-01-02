//! The characters WP 8.1 takes from symbol fonts of its own, whatever the font of the text: box drawing, signs,
//! Greek, Cyrillic and others of its sets 1 to 10 (note 29, section 9.17).

use std::collections::HashMap;
use std::sync::OnceLock;

/// `width`: 1/1000 em. `is_full`: drawn at the size of the text, where the characters of sets 1, 2, 9 and 10 and
/// those of the text's own font outside ASCII have 85 % of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Symbol {
    pub set: u8,
    pub number: u8,
    pub width: i32,
    pub is_full: bool,
}

/// Measured widths of the characters that are equally wide with every font of the text.
const WIDTHS: &str = include_str!("../assets/metrics/symbols.txt");

fn parse(text: &str) -> HashMap<(u8, u8), i32> {
    let mut out = HashMap::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let mut words = line.split_ascii_whitespace();
        let Some((set, first)) = words.next().and_then(|w| w.split_once(',')) else { continue };
        let (Ok(set), Ok(first)) = (set.parse::<u8>(), first.parse::<u8>()) else { continue };
        for (i, width) in words.enumerate() {
            if let (Ok(width), Ok(number)) = (width.parse(), u8::try_from(usize::from(first) + i)) {
                out.insert((set, number), width);
            }
        }
    }
    out
}

/// What is known of `ch`, if WP takes it from a symbol font.
pub(crate) fn symbol(ch: char) -> Option<Symbol> {
    static ALL: OnceLock<HashMap<char, Symbol>> = OnceLock::new();
    if ch.is_ascii() {
        return None;
    }
    ALL.get_or_init(|| {
        let mut all = HashMap::new();
        for ((set, number), width) in parse(WIDTHS) {
            let Some(ch) = wp_core::wp_extended_char_to_unicode(set, number) else { continue };
            // The em dash has one width too, but is drawn from the font.
            // Some signs are in two sets with two widths, and a letter does not tell which was meant. The black
            // diamond is that of set 5, which real files have more often than that of set 6.
            let meant = if ch == '◆' { Some((5, 117)) } else { wp_core::unicode_to_wp_extended_char(ch) };
            if ch == '—' || meant != Some((set, number)) {
                continue;
            }
            let is_full = (3..=8).contains(&set);
            all.insert(ch, Symbol { set, number, width, is_full });
        }
        all
    })
    .get(&ch)
    .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greek_and_signs_have_the_widths_of_wp() {
        let of = |ch| symbol(ch).map(|s| (s.set, s.number, s.width, s.is_full));
        assert_eq!(of('α'), Some((8, 1, 712, true)));
        assert_eq!(of('◆'), Some((5, 117, 788, true)));
        assert_eq!(of('┌').map(|s| (s.0, s.2, s.3)), Some((3, 600, true)));
        assert_eq!(of('Б').map(|s| (s.0, s.2, s.3)), Some((10, 636, false)));
        // Of the font itself, and so as wide as that makes them.
        assert_eq!((of('é'), of('“'), of('a')), (None, None, None));
    }
}
