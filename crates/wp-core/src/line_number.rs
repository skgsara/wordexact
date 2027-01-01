//! Format > Line > Numbering: the codes Line Numbering (`0xD3 0x12`), Line Number Set
//! (`0xD8 0x09`) and Line Numbering Method (`0xD9 0x09`).
//!
//! Every byte below was read from files made in live WP 8.1 (docs/re/35-format-commands.md).

use crate::codes::{Attribute, PageNumberMethod, RawVariableFunction, Token};
use crate::document::Document;

const ON: u8 = 0x01;
const RESTART: u8 = 0x02;
const COUNT_BLANK: u8 = 0x04;
const ALL_COLUMNS: u8 = 0x08;
/// Only seen in the value WP gives as the one in force before the first code.
const NEVER_SET: u8 = 0x10;
const FROM_MARGIN: u8 = 0x80;

/// Font, colour and attributes of the numbers when they are not those of the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineNumberFont {
    /// Prefix packet of the face, 0 for the one of the document.
    pub face_pid: u16,
    pub size_50pt: u16,
    /// One bit for each attribute, by WP's number of it.
    pub attributes: u32,
    pub rgb: [u8; 3],
    pub shade_pct: u8,
}

impl LineNumberFont {
    pub fn has(&self, attribute: Attribute) -> bool {
        self.attributes & (1 << attribute.to_wpd_code()) != 0
    }
}

/// What the Line Numbering code says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineNumbering {
    pub on: bool,
    pub restart_each_page: bool,
    pub count_blank_lines: bool,
    /// Number the lines of every newspaper column, not of the first one only.
    pub all_columns: bool,
    /// `position_wpu` is counted to the left of the left margin, not from the edge of the page.
    pub from_margin: bool,
    /// Where the numbers end on the right.
    pub position_wpu: u16,
    /// The first number that is printed.
    pub first: u16,
    pub interval: u8,
    pub font: Option<LineNumberFont>,
}

impl Default for LineNumbering {
    /// The settings WP's dialog opens with.
    fn default() -> Self {
        Self {
            on: false,
            restart_each_page: true,
            count_blank_lines: true,
            all_columns: false,
            from_margin: false,
            position_wpu: 720,
            first: 1,
            interval: 1,
            font: None,
        }
    }
}

impl LineNumbering {
    /// The values of a code from its flags on: flags, position, first number, interval, whether
    /// it has a font of its own, size, attributes, colour and shade.
    fn read(v: &[u8], face_pid: u16) -> Option<Self> {
        let word = |i: usize| Some(u16::from_le_bytes([*v.get(i)?, *v.get(i + 1)?]));
        let flags = *v.first()?;
        let own_font = v.get(6).is_some_and(|b| *b != 0) && v.len() >= 18;
        Some(Self {
            on: flags & ON != 0,
            restart_each_page: flags & RESTART != 0,
            count_blank_lines: flags & COUNT_BLANK != 0,
            all_columns: flags & ALL_COLUMNS != 0,
            from_margin: flags & FROM_MARGIN != 0,
            position_wpu: word(1)?,
            first: word(3)?,
            interval: (*v.get(5)?).max(1),
            font: own_font.then(|| LineNumberFont {
                face_pid,
                size_50pt: u16::from_le_bytes([v[8], v[9]]),
                attributes: u32::from_le_bytes([v[10], v[11], v[12], v[13]]),
                rgb: [v[14], v[15], v[16]],
                shade_pct: v[17],
            }),
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        let bit = |on: bool, bit: u8| if on { bit } else { 0 };
        out.push(
            bit(self.on, ON)
                | bit(self.restart_each_page, RESTART)
                | bit(self.count_blank_lines, COUNT_BLANK)
                | bit(self.all_columns, ALL_COLUMNS)
                | bit(self.from_margin, FROM_MARGIN),
        );
        out.extend(self.position_wpu.to_le_bytes());
        out.extend(self.first.to_le_bytes());
        out.extend([self.interval, u8::from(self.font.is_some()), 0]);
        match &self.font {
            Some(f) => {
                out.extend(f.size_50pt.to_le_bytes());
                out.extend(f.attributes.to_le_bytes());
                out.extend(f.rgb);
                out.push(f.shade_pct);
            }
            None => out.extend([0x58, 0x02, 0, 0, 0, 0, 0, 0, 0, 100]),
        }
    }
}

/// The Line Numbering code for `new`, with the settings in force before it (`None`: no code yet).
pub fn line_numbering_code(new: &LineNumbering, old: Option<&LineNumbering>) -> RawVariableFunction {
    let pid = |l: &LineNumbering| l.font.as_ref().map_or(0, |f| f.face_pid).to_le_bytes();
    let size = |l: &LineNumbering| l.font.as_ref().map_or(600, |f| f.size_50pt).to_le_bytes();
    let mut body = vec![0x80, 1];
    body.extend(pid(new));
    body.extend([25, 0, 0, 0, 0, 0, 0]);
    body.extend(size(new));
    new.write(&mut body);
    match old {
        Some(old) => {
            body.extend(pid(old));
            body.push(0);
            body.extend(size(old));
            old.write(&mut body);
        }
        None => {
            body.extend([0; 5]);
            body.extend([NEVER_SET | RESTART | COUNT_BLANK, 0xD0, 0x02, 1, 0, 1, 0]);
            body.extend([0; 10]);
            body.push(100);
        }
    }
    RawVariableFunction::new(0xD3, 0x12, body)
}

/// The code that gives the next line the number `new`; `old` is the last number set before.
pub fn line_number_set_code(new: u16, old: u16) -> RawVariableFunction {
    let ([a, b], [c, d]) = (new.to_le_bytes(), old.to_le_bytes());
    RawVariableFunction::new(0xD8, 0x09, vec![0, 4, 0, 1, 0, a, b, 1, c, d])
}

pub fn line_number_method_code(method: PageNumberMethod) -> RawVariableFunction {
    RawVariableFunction::new(0xD9, 0x09, vec![0, 2, 0, 0, method.to_wpd_code(), 1, 0])
}

impl RawVariableFunction {
    pub fn line_numbering(&self) -> Option<LineNumbering> {
        if (self.group, self.subgroup) != (0xD3, 0x12) {
            return None;
        }
        let (data, _) = self.non_deletable_and_deletable()?;
        LineNumbering::read(data.get(7..)?, self.prefix_ids().first().copied().unwrap_or(0))
    }

    /// The number a Line Number Set code gives the next line.
    pub fn line_number_set(&self) -> Option<u16> {
        if (self.group, self.subgroup) != (0xD8, 0x09) {
            return None;
        }
        match self.non_deletable_and_deletable()?.0 {
            [1, 0, lo, hi, ..] => Some(u16::from_le_bytes([*lo, *hi])),
            _ => None,
        }
    }

    pub fn line_number_method(&self) -> Option<PageNumberMethod> {
        if (self.group, self.subgroup) != (0xD9, 0x09) {
            return None;
        }
        match self.non_deletable_and_deletable()?.0 {
            [0, method, ..] => PageNumberMethod::from_wpd_code(*method),
            _ => None,
        }
    }

    /// Line Number Increase (`0xDB 0x09`) and Decrease (`0xDC 0x09`).
    pub fn line_number_step(&self) -> Option<i32> {
        match (self.group, self.subgroup) {
            (0xDB, 0x09) => Some(1),
            (0xDC, 0x09) => Some(-1),
            _ => None,
        }
    }
}

impl Document {
    fn last_code<T>(&self, read: impl Fn(&RawVariableFunction) -> Option<T>) -> Option<T> {
        let end = self.cursor().min(self.tokens().len());
        (0..end).rev().find_map(|i| match &self.tokens()[i] {
            Token::RawVariable(rv) => read(rv),
            _ => None,
        })
    }

    /// The line numbering in force at the cursor.
    pub fn line_numbering_at_cursor(&self) -> Option<LineNumbering> {
        self.last_code(RawVariableFunction::line_numbering)
    }

    pub fn line_number_method_at_cursor(&self) -> PageNumberMethod {
        self.last_code(RawVariableFunction::line_number_method).unwrap_or_default()
    }

    pub fn line_number_set_at_cursor(&self) -> u16 {
        self.last_code(RawVariableFunction::line_number_set).unwrap_or(1)
    }

    /// Format > Line > Numbering, from the paragraph of the cursor on.
    pub fn set_line_numbering(&mut self, new: &LineNumbering) {
        let old = self.line_numbering_at_cursor();
        if old.as_ref() != Some(new) {
            self.insert_at_paragraph_start(vec![line_numbering_code(new, old.as_ref())]);
        }
    }

    pub fn set_line_number_method(&mut self, method: PageNumberMethod) {
        if method != self.line_number_method_at_cursor() {
            self.insert_at_paragraph_start(vec![line_number_method_code(method)]);
        }
    }

    /// The line of the cursor's paragraph start gets the number `number`.
    pub fn set_line_number(&mut self, number: u16) {
        let old = self.line_number_set_at_cursor();
        self.insert_at_paragraph_start(vec![line_number_set_code(number, old)]);
    }

    /// The prefix packet for a face a code names, made if the document has none yet.
    pub fn font_packet_for(&mut self, family: &str) -> u16 {
        self.wpd_prefix_for_edit().add_desired_font_packet(family)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(rv: &RawVariableFunction) -> String {
        rv.body.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
    }

    /// Codes of files WP 8.1 made, without the group, size and end bytes around them.
    #[test]
    fn the_codes_are_written_as_wp_writes_them() {
        let on = LineNumbering { on: true, ..LineNumbering::default() };
        assert_eq!(
            bytes(&line_numbering_code(&on, None)),
            "80 01 00 00 19 00 00 00 00 00 00 58 02 07 D0 02 01 00 01 00 00 58 02 00 00 00 00 00 00 00 64 \
             00 00 00 00 00 16 D0 02 01 00 01 00 00 00 00 00 00 00 00 00 00 00 64"
        );
        let off = LineNumbering { on: false, ..on.clone() };
        assert_eq!(
            bytes(&line_numbering_code(&off, Some(&on))),
            "80 01 00 00 19 00 00 00 00 00 00 58 02 06 D0 02 01 00 01 00 00 58 02 00 00 00 00 00 00 00 64 \
             00 00 00 58 02 07 D0 02 01 00 01 00 00 58 02 00 00 00 00 00 00 00 64"
        );
        let red = LineNumbering {
            from_margin: true,
            font: Some(LineNumberFont {
                face_pid: 4,
                size_50pt: 27,
                attributes: 1 << Attribute::Bold.to_wpd_code(),
                rgb: [255, 0, 0],
                shade_pct: 100,
            }),
            ..on.clone()
        };
        // WP puts a number of its own into the first four bytes of the data.
        assert_eq!(
            bytes(&line_numbering_code(&red, None)),
            "80 01 04 00 19 00 00 00 00 00 00 1B 00 87 D0 02 01 00 01 01 00 1B 00 00 10 00 00 FF 00 00 64 \
             00 00 00 00 00 16 D0 02 01 00 01 00 00 00 00 00 00 00 00 00 00 00 64"
        );
        assert_eq!(bytes(&line_number_set_code(7, 1)), "00 04 00 01 00 07 00 01 01 00");
        assert_eq!(bytes(&line_number_method_code(PageNumberMethod::LowerRoman)), "00 02 00 00 03 01 00");
        for l in [on, off, red, LineNumbering { all_columns: true, first: 3, interval: 5, ..LineNumbering::default() }] {
            assert_eq!(line_numbering_code(&l, None).line_numbering(), Some(l));
        }
        assert_eq!(line_number_set_code(7, 1).line_number_set(), Some(7));
        let roman = PageNumberMethod::LowerRoman;
        assert_eq!(line_number_method_code(roman).line_number_method(), Some(roman));
    }

    #[test]
    fn the_codes_go_to_the_start_of_the_paragraph_once() {
        let mut doc = Document::new();
        doc.insert_str("one\ntwo words");
        let on = LineNumbering { on: true, ..LineNumbering::default() };
        doc.set_line_numbering(&on);
        doc.set_line_numbering(&on);
        doc.set_line_number(7);
        doc.set_line_number_method(PageNumberMethod::LowerRoman);
        doc.set_line_number_method(PageNumberMethod::LowerRoman);
        let codes = "one[HRt][Ln Num: On][Ln Num Set][Ln Num Meth]two words";
        assert_eq!(doc.reveal_codes_string(), codes);
        let again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
        assert!(again.reveal_codes_string().ends_with(codes), "{}", again.reveal_codes_string());
        doc.set_line_numbering(&LineNumbering::default());
        assert!(doc.reveal_codes_string().contains("[Ln Num: Off]two"));
    }
}
