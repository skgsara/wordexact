//! Format > Paragraph > Drop Cap: the Dropcap Definition code (`0xD3 0x17`).
//!
//! The layout of the code was read from files and recorded macros of live WP 8.1
//! (docs/re/35-format-commands.md).

use crate::border_styles::BorderFill;
use crate::codes::{Attribute, RawVariableFunction, Token};
use crate::document::Document;

const DIACRITIC: u8 = 0x04;
const NO_WRAP: u8 = 0x08;
const DESCENDER: u8 = 0x10;
const USE_COLOR: u8 = 0x40;
const MOST_LINES: u8 = 99;

/// A Dropcap Definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropCap {
    /// How many letters are large; spaces between them are not counted. 0 for the first word.
    pub characters: u8,
    /// Attributes of the letters and which attributes the code decides, one bit for each.
    pub attributes: u16,
    pub attribute_mask: u16,
    /// Colour and shade in percent, `None` for the colour of the text.
    pub color: Option<([u8; 3], u8)>,
    /// Height in lines of text.
    pub lines: u8,
    /// Lines the other text is moved down.
    pub text_down: u8,
    /// How far the letters stand in the margin, in 1/65535 of their width.
    pub into_margin: u16,
    /// Only the first line stands beside the letters.
    pub no_wrap: bool,
    pub allow_descender: bool,
    pub allow_diacritic: bool,
    /// Prefix packets of font, border and fill, 0 for none.
    pub font_pid: u16,
    pub border_pid: u16,
    pub fill_pid: u16,
}

impl Default for DropCap {
    /// What WP's menu command inserts: one letter three lines high, in the text.
    fn default() -> Self {
        Self {
            characters: 1,
            attributes: 0,
            attribute_mask: 0,
            color: None,
            lines: 3,
            text_down: 0,
            into_margin: 0,
            no_wrap: false,
            allow_descender: false,
            allow_diacritic: false,
            font_pid: 0,
            border_pid: 0,
            fill_pid: 0,
        }
    }
}

impl DropCap {
    /// The styles of WP's palette: height, lines down and percent into the margin.
    pub const STYLES: [(u8, u8, u8); 14] = [
        (4, 0, 0),
        (4, 0, 50),
        (4, 0, 100),
        (4, 1, 0),
        (4, 2, 0),
        (3, 0, 0),
        (3, 0, 50),
        (3, 0, 100),
        (3, 1, 50),
        (3, 2, 50),
        (2, 0, 0),
        (2, 0, 50),
        (2, 0, 100),
        (2, 1, 0),
    ];

    pub fn margin_percent(&self) -> u8 {
        ((u32::from(self.into_margin) * 100 + 0x7FFF) / 0xFFFF) as u8
    }

    pub fn set_margin_percent(&mut self, percent: u8) {
        self.into_margin = (u32::from(percent.min(100)) * 0x1_0000 / 100).min(0xFFFF) as u16;
    }

    /// Take the border and fill of `looks`. Styles that are not in WP's lists, and so have no name
    /// here, stay unless others were chosen.
    pub fn set_looks(&mut self, doc: &mut Document, looks: &BorderFill) {
        let old = BorderFill::of_pids(doc, [self.border_pid, self.fill_pid], None);
        let (border, fill) = looks.packets(doc);
        if looks.border != old.border {
            self.border_pid = border;
        }
        if looks.fill != old.fill {
            self.fill_pid = fill;
        }
    }

    /// Turn an attribute of the letters on or off, whatever the text has.
    pub fn set_attribute(&mut self, attribute: Attribute, on: bool) {
        let Some(bit) = 1u16.checked_shl(attribute.to_wpd_code().into()) else { return };
        self.attribute_mask |= bit;
        self.attributes = if on { self.attributes | bit } else { self.attributes & !bit };
    }
}

impl RawVariableFunction {
    pub fn drop_cap(&self) -> Option<DropCap> {
        if (self.group, self.subgroup) != (0xD3, 0x17) {
            return None;
        }
        let (data, _) = self.non_deletable_and_deletable()?;
        let word = |i: usize| data.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        let flags = *data.get(25)?;
        let pids = self.prefix_ids();
        let pid = |i: usize| pids.get(i).copied().unwrap_or(0);
        Some(DropCap {
            characters: data[0],
            attributes: word(1)?,
            attribute_mask: word(3)?,
            color: (flags & USE_COLOR != 0).then(|| ([data[9], data[10], data[11]], data[12])),
            lines: data[15].clamp(1, MOST_LINES),
            text_down: data[19].min(MOST_LINES),
            into_margin: word(23)?,
            no_wrap: flags & NO_WRAP != 0,
            allow_descender: flags & DESCENDER != 0,
            allow_diacritic: flags & DIACRITIC != 0,
            font_pid: pid(0),
            border_pid: pid(1),
            fill_pid: pid(2),
        })
    }

    pub fn drop_cap_code(cap: &DropCap) -> Self {
        let mut body = vec![0x80, 3];
        for pid in [cap.font_pid, cap.border_pid, cap.fill_pid] {
            body.extend(pid.to_le_bytes());
        }
        body.extend([30, 0, cap.characters]);
        body.extend(cap.attributes.to_le_bytes());
        body.extend(cap.attribute_mask.to_le_bytes());
        body.extend([0; 4]);
        let (rgb, shade) = cap.color.unwrap_or(([0; 3], 100));
        body.extend(rgb);
        body.extend([shade, 0, 0, cap.lines, 0, 0, 0, cap.text_down, 0, 0, 0]);
        body.extend(cap.into_margin.to_le_bytes());
        let bit = |on: bool, bit: u8| if on { bit } else { 0 };
        body.push(
            bit(cap.no_wrap, NO_WRAP)
                | bit(cap.allow_descender, DESCENDER)
                | bit(cap.allow_diacritic, DIACRITIC)
                | bit(cap.color.is_some(), USE_COLOR),
        );
        body.extend([2, 0, 0, 0]);
        Self::new(0xD3, 0x17, body)
    }
}

impl Document {
    /// The Dropcap Definition of the cursor's paragraph and its place.
    pub fn drop_cap_at_cursor(&self) -> Option<(usize, DropCap)> {
        let tokens = self.tokens();
        let cursor = self.cursor().min(tokens.len());
        let start = (0..cursor).rev().find(|&i| tokens[i].is_paragraph_end()).map_or(0, |i| i + 1);
        let codes = (start..tokens.len()).take_while(|&i| i < cursor || !tokens[i].is_paragraph_end());
        codes.filter_map(|i| match &tokens[i] {
            Token::RawVariable(rv) => rv.drop_cap().map(|cap| (i, cap)),
            _ => None,
        })
        .last()
    }

    /// Give the cursor's paragraph this drop cap, in place of the one it has; `None` takes it away.
    pub fn set_drop_cap(&mut self, cap: Option<&DropCap>) {
        match (self.drop_cap_at_cursor(), cap) {
            (Some((_, old)), Some(new)) if old == *new => {}
            (Some((at, _)), Some(new)) => {
                self.replace_code(at, Token::RawVariable(RawVariableFunction::drop_cap_code(new)));
            }
            (Some((at, _)), None) => {
                let cursor = self.cursor();
                self.delete_range(at, at + 1);
                self.set_cursor(if cursor > at { cursor - 1 } else { cursor });
            }
            (None, Some(new)) => self.insert_at_paragraph_start(vec![RawVariableFunction::drop_cap_code(new)]),
            (None, None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Codes of files WP 8.1 made.
    #[test]
    fn the_code_is_written_as_wp_writes_it() {
        let bytes = |cap: &DropCap| -> String {
            RawVariableFunction::drop_cap_code(cap).body.iter().map(|b| format!("{b:02X} ")).collect()
        };
        assert_eq!(
            bytes(&DropCap::default()),
            "80 03 00 00 00 00 00 00 1E 00 01 00 00 00 00 00 00 00 00 00 00 00 64 00 00 03 00 00 00 00 00 00 \
             00 00 00 00 02 00 00 00 "
        );
        let mut cap = DropCap {
            characters: 3,
            lines: 4,
            text_down: 2,
            no_wrap: true,
            allow_descender: true,
            allow_diacritic: true,
            font_pid: 1,
            border_pid: 12,
            fill_pid: 11,
            ..DropCap::default()
        };
        cap.set_margin_percent(50);
        cap.set_attribute(Attribute::Bold, true);
        assert_eq!(
            bytes(&cap),
            "80 03 01 00 0C 00 0B 00 1E 00 03 00 10 00 10 00 00 00 00 00 00 00 64 00 00 04 00 00 00 02 00 00 \
             00 00 80 1C 02 00 00 00 "
        );
        assert_eq!(cap.margin_percent(), 50);
        cap.set_margin_percent(100);
        cap.color = Some(([255, 0, 0], 100));
        let code = RawVariableFunction::drop_cap_code(&cap);
        assert_eq!((code.body[19..24].to_vec(), code.body[35]), (vec![255, 0, 0, 100, 0], 0x5C));
        assert_eq!(code.drop_cap(), Some(cap));
    }

    #[test]
    fn a_paragraph_has_one_drop_cap() {
        let mut doc = Document::new();
        doc.insert_str("one\ntwo words");
        doc.set_drop_cap(Some(&DropCap::default()));
        doc.set_drop_cap(Some(&DropCap { lines: 2, ..DropCap::default() }));
        assert_eq!(doc.reveal_codes_string(), "one[HRt][Dropcap Definition]two words");
        assert_eq!(doc.drop_cap_at_cursor().unwrap().1.lines, 2);
        doc.set_drop_cap(None);
        assert_eq!(doc.reveal_codes_string(), "one[HRt]two words");
        assert_eq!(doc.cursor(), doc.tokens().len());
    }
}
