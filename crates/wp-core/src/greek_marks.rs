//! Greek letters with breathings, accents, dieresis and the small iota below: which letter and marks each is made
//! of, and the marks as strokes of wordexact's own. Used where no installed font has the letter.

/// The marks on a Greek letter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Marks {
    /// 1 smooth, 2 rough.
    pub breathing: u8,
    /// 1 acute, 2 grave, 3 circumflex.
    pub accent: u8,
    pub dieresis: bool,
    pub iota: bool,
}

/// Letters with marks that do not stand in a regular block: the letter, breathing, accent, dieresis, iota.
const OTHERS: &[(char, char, u8, u8, bool, bool)] = &[
    ('Ά', 'Α', 0, 1, false, false), ('Έ', 'Ε', 0, 1, false, false), ('Ή', 'Η', 0, 1, false, false),
    ('Ί', 'Ι', 0, 1, false, false), ('Ό', 'Ο', 0, 1, false, false), ('Ύ', 'Υ', 0, 1, false, false),
    ('Ώ', 'Ω', 0, 1, false, false), ('ΐ', 'ι', 0, 1, true, false), ('Ϊ', 'Ι', 0, 0, true, false),
    ('Ϋ', 'Υ', 0, 0, true, false), ('ά', 'α', 0, 1, false, false), ('έ', 'ε', 0, 1, false, false),
    ('ή', 'η', 0, 1, false, false), ('ί', 'ι', 0, 1, false, false), ('ΰ', 'υ', 0, 1, true, false),
    ('ϊ', 'ι', 0, 0, true, false), ('ϋ', 'υ', 0, 0, true, false), ('ό', 'ο', 0, 1, false, false),
    ('ύ', 'υ', 0, 1, false, false), ('ώ', 'ω', 0, 1, false, false), ('ᾲ', 'α', 0, 2, false, true),
    ('ᾳ', 'α', 0, 0, false, true), ('ᾴ', 'α', 0, 1, false, true), ('ᾶ', 'α', 0, 3, false, false),
    ('ᾷ', 'α', 0, 3, false, true), ('ῂ', 'η', 0, 2, false, true), ('ῃ', 'η', 0, 0, false, true),
    ('ῄ', 'η', 0, 1, false, true), ('ῆ', 'η', 0, 3, false, false), ('ῇ', 'η', 0, 3, false, true),
    ('ῒ', 'ι', 0, 2, true, false), ('ΐ', 'ι', 0, 1, true, false), ('ῖ', 'ι', 0, 3, false, false),
    ('ῗ', 'ι', 0, 3, true, false), ('ῢ', 'υ', 0, 2, true, false), ('ΰ', 'υ', 0, 1, true, false),
    ('ῤ', 'ρ', 1, 0, false, false), ('ῥ', 'ρ', 2, 0, false, false), ('ῦ', 'υ', 0, 3, false, false),
    ('ῧ', 'υ', 0, 3, true, false), ('ῲ', 'ω', 0, 2, false, true), ('ῳ', 'ω', 0, 0, false, true),
    ('ῴ', 'ω', 0, 1, false, true), ('ῶ', 'ω', 0, 3, false, false), ('ῷ', 'ω', 0, 3, false, true),
];

/// Take a Greek letter apart. `None` for letters without marks.
pub fn decompose(ch: char) -> Option<(char, Marks)> {
    if let Some(&(_, base, breathing, accent, dieresis, iota)) = OTHERS.iter().find(|o| o.0 == ch) {
        return Some((base, Marks { breathing, accent, dieresis, iota }));
    }
    let code = ch as u32;
    // In the rows of eight: smooth, rough, each with grave, acute, circumflex.
    let row = |low: u32, letters: &str| letters.chars().nth(((code - low) / 8) as usize);
    let breathing = (code % 2) as u8 + 1;
    let accent = [0, 2, 1, 3][((code % 8) / 2) as usize];
    match code {
        0x1F00..=0x1F6F => Some((row(0x1F00, "αΑεΕηΗιΙοΟυΥωΩ")?, Marks { breathing, accent, ..Marks::default() })),
        0x1F70..=0x1F7D => {
            let base = "αεηιουω".chars().nth(((code - 0x1F70) / 2) as usize)?;
            Some((base, Marks { accent: if code % 2 == 0 { 2 } else { 1 }, ..Marks::default() }))
        }
        0x1F80..=0x1FAF => Some((row(0x1F80, "αΑηΗωΩ")?, Marks { breathing, accent, iota: true, ..Marks::default() })),
        _ => None,
    }
}

/// Capitals as strokes, for when they carry marks; the plain ones come from the font.
const CAPITALS: &[(char, &str)] = &[
    ('Α', "20,0 330,680 640,0;130,230 530,230"),
    ('Ε', "90,0 90,660;90,660 510,660;90,345 410,345;90,0 530,0"),
    ('Η', "90,0 90,660;600,0 600,660;90,340 600,340"),
    ('Ι', "140,0 140,660;60,0 220,0;60,660 220,660"),
    ('Ο', "o 360,330 310,340"),
    ('Υ', "30,660 310,310 590,660;310,310 310,0"),
];

/// The capital and the middle of its top, or the middle of a small letter.
pub(crate) fn capital(ch: char) -> Option<&'static str> {
    CAPITALS.iter().find(|c| c.0 == ch).map(|c| c.1)
}

/// Middle of a small letter.
fn middle(base: char) -> i32 {
    match base {
        'α' => 230,
        'ε' => 240,
        'η' => 220,
        'ι' => 130,
        'ο' => 240,
        'υ' => 250,
        'ω' => 310,
        _ => 270,
    }
}

/// The strokes of the marks over, before and below a letter, in the notation of `stroke_signs`.
pub(crate) fn strokes(base: char, marks: Marks) -> String {
    let is_capital = base.is_uppercase();
    let mut out: Vec<String> = Vec::new();
    // Before a capital, over a small letter.
    let (x, y) = if is_capital { (-60, 490) } else { (middle(base), 540) };
    let both = marks.breathing > 0 && (marks.accent == 1 || marks.accent == 2);
    let (bx, ax) = if both { (x - 65, x + 65) } else { (x, x) };
    let lift = if marks.breathing > 0 && marks.accent == 3 { 130 } else { 0 };
    match marks.breathing {
        1 => out.push(format!("{},{} {},{} {},{} {},{}", bx - 25, y + 130, bx + 25, y + 125, bx + 25, y + 75, bx - 15, y + 15)),
        2 => out.push(format!("{},{} {},{} {},{} {},{}", bx + 25, y + 130, bx - 25, y + 125, bx - 25, y + 75, bx + 15, y + 15)),
        _ => {}
    }
    match marks.accent {
        1 => out.push(format!("{},{} {},{}", ax - 25, y + 20, ax + 45, y + 150)),
        2 => out.push(format!("{},{} {},{}", ax + 25, y + 20, ax - 45, y + 150)),
        3 => out.push(format!(
            "{},{} {},{} {},{} {},{}", x - 120, y + 40 + lift, x - 55, y + 110 + lift, x + 55, y + 110 + lift, x + 120, y + 40 + lift
        )),
        _ => {}
    }
    if marks.dieresis {
        let (x, y) = if is_capital { (if base == 'Ι' { 140 } else { 310 }, 780) } else { (x, y + 60) };
        out.push(format!(".{},{}", x - 105, y));
        out.push(format!(".{},{}", x + 105, y));
    }
    if marks.iota {
        let x = if is_capital { 330 } else { middle(base) + 20 };
        out.push(format!("{x},-90 {x},-180 {},-210", x + 50));
    }
    out.join(";")
}

/// The marks that stand alone in WP's set 8, over a place of 300 thousandths.
pub(crate) fn alone(ch: char) -> Option<String> {
    let m = |breathing, accent, dieresis| Some(Marks { breathing, accent, dieresis, iota: false });
    let marks = match ch {
        '΄' => m(0, 1, false),
        '΅' => m(0, 1, true),
        '῭' => m(0, 2, true),
        '῀' => m(0, 3, false),
        '᾿' => m(1, 0, false),
        '῾' => m(2, 0, false),
        '῎' => m(1, 1, false),
        '῞' => m(2, 1, false),
        '῍' => m(1, 2, false),
        '῝' => m(2, 2, false),
        '῏' => m(1, 3, false),
        '῟' => m(2, 3, false),
        'ʹ' => return Some("90,520 170,700".into()),
        '͵' => return Some("90,-170 170,10".into()),
        'ͺ' => return Some("130,-90 130,-180 180,-210".into()),
        '\u{37E}' => return Some(".110,420;110,70 60,-110".into()),
        '\u{387}' => return Some(".110,300".into()),
        _ => None,
    };
    marks.map(|m| strokes('ι', m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_come_apart() {
        let m = |breathing, accent, dieresis, iota| Marks { breathing, accent, dieresis, iota };
        for (ch, base, marks) in [
            ('ἀ', 'α', m(1, 0, false, false)), ('ἅ', 'α', m(2, 1, false, false)), ('ᾂ', 'α', m(1, 2, false, true)),
            ('ὗ', 'υ', m(2, 3, false, false)), ('Ὦ', 'Ω', m(1, 3, false, false)), ('ὴ', 'η', m(0, 2, false, false)),
            ('ΰ', 'υ', m(0, 1, true, false)), ('ᾧ', 'ω', m(2, 3, false, true)),
        ] {
            assert_eq!(decompose(ch), Some((base, marks)), "{ch}");
            assert!(!strokes(base, marks).is_empty());
        }
        assert_eq!(decompose('α'), None);
    }
}
