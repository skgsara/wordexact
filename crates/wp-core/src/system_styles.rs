//! WP 8.1's own styles, by the names and numbers of its macro commands `StyleOn` and
//! `StyleSystemOn`, and how a style begins at the cursor. The contents were read from files that
//! live WP wrote, one for each style (docs/re/10-macros-and-preferences.md).

use crate::codes::{Attribute, RawVariableFunction, Token};
use crate::document::Document;
use crate::wpd::{StyleKind, WpdPrefix, PACKET_STYLE_DATA};

/// The names from number 16 on, in small letters and without `Style`.
const NAMES: &[&str] = &[
    "footnotenumberindocument", "endnotenumberindocument", "figurenumber", "tableboxnumber", "textboxnumber",
    "userboxnumber", "equationnumber", "hypertext", "toc1", "toc2", "toc3", "toc4", "toc5", "index1", "index2", "list",
    "toa", "doc", "boxtext", "caption", "footnote", "endnote", "comment", "headera", "headerb", "footera", "footerb",
    "watermarka", "watermarkb", "paragraphoutln", "outline", "legaloutln", "bulletsoutln", "headingsoutln", "legal_2outln",
    "numbersoutln", "level1", "level2", "level3", "level4", "level5", "level6", "level7", "level8", "legal1", "legal2",
    "legal3", "legal4", "legal5", "legal6", "legal7", "legal8", "heading1", "heading2", "heading3", "heading4", "heading5",
    "heading6", "heading7", "heading8",
];

/// The number of one of WP's styles by its name in macros, with or without `Style` and `!`.
pub(crate) fn number_of(name: &str) -> Option<u8> {
    let name = name.trim_end_matches('!').to_ascii_lowercase();
    let name = name.strip_suffix("style").unwrap_or(&name);
    if let Ok(n) = name.parse::<u8>() {
        return (16..=75).contains(&n).then_some(n);
    }
    NAMES.iter().position(|n| *n == name).map(|i| i as u8 + 16)
}

fn code(group: u8, sub: u8, body: &[u8]) -> Token {
    Token::RawVariable(RawVariableFunction::new(group, sub, body.to_vec()))
}

fn letters(text: &str) -> impl Iterator<Item = Token> + '_ {
    text.chars().map(Token::Char)
}

/// A number that WP shows: its first code, the sign that stands there, and its end.
fn shown(sub: u8, level: u8, sign: char) -> [Token; 3] {
    [code(0xDA, sub, &[0x03, 0x01, 0x00, level]), Token::Char(sign), code(0xDA, sub + 1, &[0x03, 0x00, 0x00])]
}

/// An open style that holds WP's style for the whole document, as those of notes and headers do.
fn over_document() -> Vec<Token> {
    vec![
        code(0xDD, 0x0A, &[0x83, 0x01, 0x03, 0x00, 0x03, 0x00, 0x02, 0x00, 0x21]),
        code(0xDD, 0x0B, &[0x03, 0x01, 0x00, 0x00, 0x04]),
    ]
}

struct Contents {
    kind: StyleKind,
    flags: u8,
    hash: u16,
    first: Vec<Token>,
    second: Vec<Token>,
}

fn contents(number: u8) -> Option<Contents> {
    let open = |flags, hash, first, second| Some(Contents { kind: StyleKind::Open, flags, hash, first, second });
    let raised = |sub: u8| {
        let mut out = shown(sub, 0, '0').to_vec();
        out.push(Token::AttrOff(Attribute::Superscript));
        out
    };
    let boxed = |front: &str, behind: &str| {
        let mut out: Vec<Token> = letters(front).chain(shown(0x02, 0, '1')).chain(letters(behind)).collect();
        out.push(Token::AttrOff(Attribute::Bold));
        out
    };
    let bold = || vec![Token::AttrOn(Attribute::Bold)];
    let above = || vec![Token::AttrOn(Attribute::Superscript)];
    let indent = || Token::RawVariable(RawVariableFunction::hard_left_indent());
    match number {
        16 => open(0x13, 0xC323, above(), raised(0x0E)),
        17 => open(0x13, 0xD324, above(), raised(0x10)),
        18 => open(0x13, 0xFEB1, bold(), boxed("Figure ", "")),
        19 => open(0x13, 0x50FC, bold(), boxed("Table ", "")),
        20 | 21 => open(0x13, 0x2401, bold(), boxed("", "")),
        22 => open(0x13, 0x906E, bold(), boxed("(", ")")),
        33 => open(0x12, 0x0002, Vec::new(), Vec::new()),
        34 | 35 | 38..=42 => open(0x33, 0x15AF, over_document(), Vec::new()),
        36 => {
            let tab = code(0xE0, 0x10, &[0x00, 0x00, 0x00]);
            open(0x33, 0xDDFA, over_document(), [vec![tab], above(), raised(0x0E)].concat())
        }
        37 => open(0x33, 0xE0A7, over_document(), shown(0x10, 0, '0').into_iter().chain(letters(".")).collect()),
        43 | 44 => {
            let shade = Token::RawVariable(RawVariableFunction::text_shading(25));
            open(0x33, 0x510F, [over_document(), vec![shade]].concat(), Vec::new())
        }
        // `Legal 1` to `8`, and `Heading 6` to `8` with the numbers of the same levels.
        60..=67 | 73..=75 => {
            let level = if number < 70 { number - 60 } else { number - 68 };
            const HASHES: [u16; 8] = [0xB4B3, 0xBCF3, 0xB8F3, 0x4777, 0x4FD7, 0x4BF7, 0xAD73, 0xB5B3];
            let (front, behind) = match level {
                0..=2 => ("", "."),
                3..=5 => ("(", ")"),
                _ => ("", ")"),
            };
            let sign = if matches!(level, 1 | 4 | 7) { 'a' } else { '0' };
            let indents = if number < 70 { 0 } else { usize::from(number - 72) };
            let mut second: Vec<Token> = (0..indents).map(|_| indent()).collect();
            second.push(code(0xD4, 0x32, &[0x03, 0x04, 0x00, 0x20, 0x65, level, 0x01]));
            second.extend(letters(front).chain(shown(0x0C, level, sign)).chain(letters(behind)));
            second.push(code(0xD4, 0x33, &[0x03, 0x00, 0x00]));
            second.push(indent());
            let (flags, hash) = match number {
                73 => (0x5F, 0x997A),
                74 => (0x5F, 0x1A21),
                75 => (0x5F, 0x8873),
                _ => (0x1F, HASHES[usize::from(level)]),
            };
            Some(Contents { kind: StyleKind::Paragraph, flags, hash, first: Vec::new(), second })
        }
        _ => None,
    }
}

fn add(prefix: &mut WpdPrefix, number: u8) -> Option<u16> {
    let id = 0x80 + u32::from(number);
    let known = prefix.packets.iter().find(|p| p.parse_style_data().is_some_and(|d| d.system_id == Some(id)));
    if let Some(p) = known {
        return Some(p.id);
    }
    if (23..=32).contains(&number) {
        return Some(prefix.ensure_ref_style(id).pid);
    }
    let style = contents(number)?;
    let [first, second] = [&style.first, &style.second].map(|t| crate::wpd::encode_document_area(t));
    let mut data = vec![1, 0, 0, 0, 4, 0];
    for n in [40, first.len() as u32, second.len() as u32, 0, 0] {
        data.extend_from_slice(&n.to_le_bytes());
    }
    data.extend_from_slice(&[style.kind as u8, style.flags]);
    data.extend_from_slice(&style.hash.to_le_bytes());
    data.extend_from_slice(&[0x24, 0]);
    data.extend_from_slice(&id.to_le_bytes());
    data.extend_from_slice(&id.to_le_bytes());
    data.extend(first);
    data.extend(second);
    Some(prefix.append_packet(0x0B, PACKET_STYLE_DATA, 1, data))
}

impl Document {
    /// Switch on one of WP's own styles at the cursor, by its number. `false` for the seven outlines, which
    /// are no styles of text.
    pub(crate) fn turn_system_style_on(&mut self, number: u8, block: Option<(usize, usize)>) -> bool {
        let pid = match number {
            52..=59 => {
                self.insert_paragraph_number(number - 51);
                return true;
            }
            68..=72 => Some(self.ensure_builtin_heading_style(number - 67)),
            _ => {
                let pid = add(self.ensure_wpd_prefix_mut(), number);
                self.note_prefix_mutated();
                pid
            }
        };
        pid.is_some_and(|pid| self.turn_style_on(pid, block))
    }

    /// The packet of the system style `number`, added if the document has none.
    pub(crate) fn system_style_packet(&mut self, number: u8) -> Option<u16> {
        if let 68..=72 = number {
            return Some(self.ensure_builtin_heading_style(number - 67));
        }
        let pid = add(self.ensure_wpd_prefix_mut(), number);
        self.note_prefix_mutated();
        pid
    }

    /// What a new header, footer or watermark holds in live WP 8.1: its style around the style of the document.
    /// `which`: header A and B, footer A and B, watermark A and B.
    pub(crate) fn header_start(&mut self, which: u8) -> Vec<Token> {
        self.style_start(39 + which)
    }

    /// The codes of the system style `number` around the text of a part.
    pub(crate) fn style_start(&mut self, number: u8) -> Vec<Token> {
        let pid = add(self.ensure_wpd_prefix_mut(), number);
        self.note_prefix_mutated();
        let style = pid.and_then(|pid| self.wpd_prefix()?.packet_by_id(pid)?.parse_style_data());
        let Some(style) = style else { return Vec::new() };
        let number = style.system_id.map_or(0xFF, |id| id.saturating_sub(0x80) as u8);
        let begin = RawVariableFunction::style_open_on(style.pid, style.hash, number);
        let nested = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_open_style_on() || v.is_open_style_off());
        let inside = style.on_part1.into_iter().chain(style.on_part2).filter(|t| !nested(t));
        let end = RawVariableFunction::style_open_off();
        [Token::RawVariable(begin)].into_iter().chain(inside).chain([Token::RawVariable(end)]).collect()
    }

    /// A style from the cursor on, or over a block: a paragraph style for the paragraph, an open one
    /// for all that follows, and the codes of a character style on both sides of the cursor, so that
    /// what is typed next has it.
    pub(crate) fn turn_style_on(&mut self, pid: u16, block: Option<(usize, usize)>) -> bool {
        let at = self.cursor();
        let (lo, hi) = block.unwrap_or((at, at));
        let style = self.wpd_prefix().and_then(|p| p.packet_by_id(pid)).and_then(|p| p.parse_style_data());
        let Some(style) = style else { return false };
        if style.kind != StyleKind::Character || lo != hi {
            return self.apply_style_to_range(pid, lo, hi);
        }
        let marked = |on, first: Vec<Token>, second: Vec<Token>, off| [vec![Token::RawVariable(on)], first, second, vec![Token::RawVariable(off)]].concat();
        let begin = marked(
            RawVariableFunction::style_char_begin_on(pid, style.hash),
            style.on_part1,
            style.on_part2,
            RawVariableFunction::style_char_begin_off(),
        );
        let end = marked(
            RawVariableFunction::style_char_end_on(pid, style.hash),
            style.off_part1,
            style.off_part2,
            RawVariableFunction::style_char_end_off(),
        );
        self.insert_tokens(&begin);
        let inside = self.cursor();
        self.insert_tokens(&end);
        self.set_cursor(inside);
        true
    }
}
