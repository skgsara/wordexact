//! WordStar 3 to 7.
//!
//! Text with control characters for the attributes, lines of commands that begin with a dot, and
//! from version 5 on "symmetrical sequences" between two bytes 0x1D. There is no WordStar here to
//! compare with: this follows the published description of the format, and was tried only with
//! files made from that description.

use super::{attr, Block, CharFormat, Field, Flow, HeaderSet, Inline, LineSpacing, PageLayout, Paragraph, Section, MAX_TEXT};
use crate::layout::Justification;

/// Whether the bytes look like a WordStar document: the header of version 5 and later, or a word
/// processing file with soft line ends and words whose last letter has the upper bit.
pub fn is_wordstar(b: &[u8]) -> bool {
    if b.len() > 128 && b.starts_with(&[0x1D, 0x7D, 0, 0]) && b[127] == 0x1D {
        return true;
    }
    let head = &b[..b.len().min(8192)];
    let soft = head.windows(2).filter(|w| w == b"\x8D\x0A").count();
    let marked = head.windows(2).filter(|w| (0xE1..=0xFA).contains(&w[0]) && matches!(w[1], b' ' | 0xA0 | 0x8D | 0x0D)).count();
    let other = head.iter().filter(|&&c| matches!(c, 0 | 0xC0..=0xE0 | 0xFB..=0xFF)).count();
    soft >= 2 && marked >= 2 && other * 50 < head.len()
}

struct Reader {
    flow: Flow,
    section: Section,
    page: PageLayout,
    /// Something of the section is not written out yet.
    changed: bool,
    now: Paragraph,
    chars: CharFormat,
    text: String,
    /// Ends at the margin although the line was ended by the program.
    joined: bool,
    size: usize,
}

pub fn read(b: &[u8]) -> Flow {
    let mut r = Reader {
        flow: Flow { font: Some(("Courier New".into(), 600)), ..Flow::default() },
        section: Section::default(),
        page: PageLayout::default(),
        changed: false,
        now: Paragraph::default(),
        chars: CharFormat::default(),
        text: String::new(),
        joined: false,
        size: 0,
    };
    r.read(b);
    r.paragraph();
    r.flow
}

impl Reader {
    fn read(&mut self, b: &[u8]) {
        let mut i = 0;
        let mut line_start = true;
        while i < b.len() && self.size < MAX_TEXT {
            let c = b[i];
            if line_start && c == b'.' && b.get(i + 1).is_some_and(|x| x.is_ascii_alphabetic() || *x == b'.') {
                let end = b[i..].iter().position(|&x| x == 0x0A).map_or(b.len(), |n| i + n + 1);
                let line: Vec<u8> = b[i..end].iter().map(|x| x & 0x7F).filter(|x| *x >= b' ').collect();
                self.command(&String::from_utf8_lossy(&line));
                i = end;
                continue;
            }
            line_start = false;
            i += 1;
            match c {
                0x1A => break,
                // A letter of the PC's set.
                0x1B if b.get(i + 1) == Some(&0x1C) => {
                    self.letter(match b[i] {
                        x @ 0x20..=0x7E => char::from(x),
                        x @ 0x80..=0xFF => super::codepage::letter(437, x),
                        _ => ' ',
                    });
                    i += 2;
                }
                0x1D => i = self.sequence(b, i),
                0x0D => {
                    // The user ended the line.
                    self.paragraph();
                    i += usize::from(b.get(i) == Some(&0x0A));
                    line_start = true;
                }
                0x8D => {
                    if b.get(i).map(|x| x & 0x7F) == Some(0x0A) {
                        i += 1;
                    }
                    if !self.text.is_empty() && !self.text.ends_with([' ', '-']) {
                        self.letter(' ');
                    }
                    self.joined = true;
                    line_start = true;
                }
                0x0A | 0x8A => line_start = true,
                0x0C | 0x8C => {
                    self.paragraph();
                    self.now.format.page_break_before = true;
                }
                0x09 | 0x89 => {
                    self.run();
                    self.now.content.push(Inline::Tab);
                }
                0x02 | 0x04 => self.toggle(attr::BOLD),
                0x13 => self.toggle(attr::UNDERLINE),
                0x14 => self.toggle(attr::SUPERSCRIPT),
                0x16 => self.toggle(attr::SUBSCRIPT),
                0x18 => self.toggle(attr::STRIKEOUT),
                0x19 => self.toggle(attr::ITALIC),
                0x0F => self.letter('\u{A0}'),
                // Hyphens the program may use, and one it did use.
                0x1E => self.mark(Inline::SoftHyphen),
                0x1F => {
                    if b.get(i).is_some_and(|x| matches!(x, 0x8D | 0x0D)) {
                        // The word goes on in the next line.
                        self.mark(Inline::SoftHyphen);
                        i += 1;
                        i += usize::from(b.get(i).is_some_and(|x| x & 0x7F == 0x0A));
                        line_start = true;
                    } else {
                        self.letter('-');
                    }
                }
                // A blank the program put in to fill the line.
                0xA0 => {
                    if self.joined && !self.text.ends_with(' ') && !self.text.is_empty() {
                        self.letter(' ');
                    }
                }
                _ => {
                    // The upper bit marks the last letter of a word.
                    let c = c & 0x7F;
                    if c >= b' ' && c < 0x7F {
                        self.joined = true;
                        self.letter(char::from(c));
                    }
                }
            }
        }
    }

    /// `1D size(2) type data size(2) 1D`; the size counts from behind itself to the end.
    fn sequence(&mut self, b: &[u8], i: usize) -> usize {
        let Some(&[a, z, kind]) = b.get(i..i + 3).and_then(|s| <&[u8; 3]>::try_from(s).ok()) else { return b.len() };
        let size = usize::from(u16::from_le_bytes([a, z]));
        let end = i + 2 + size;
        if size < 4 || b.get(end - 1) != Some(&0x1D) {
            return i;
        }
        let data = &b[i + 3..end - 3];
        match kind {
            0x03 | 0x04 => {
                // The note's own numbers come first, its text behind the last zero of them.
                let from = data.iter().take(24).rposition(|&x| x == 0).map_or(0, |n| n + 1);
                let mut note = Reader {
                    flow: Flow::default(),
                    section: Section::default(),
                    page: self.page,
                    changed: false,
                    now: Paragraph::default(),
                    chars: CharFormat::default(),
                    text: String::new(),
                    joined: false,
                    size: self.size,
                };
                let plain: Vec<u8> = data[from..].iter().copied().filter(|&x| x != 0x1D).collect();
                note.read(&plain);
                note.paragraph();
                let blocks: Vec<Block> = note.flow.blocks.into_iter().filter(|b| matches!(b, Block::Paragraph(_))).collect();
                self.mark(Inline::Note { end: kind == 4, blocks });
            }
            0x09 => self.mark(Inline::Tab),
            _ => {}
        }
        end
    }

    fn toggle(&mut self, bit: u16) {
        self.run();
        let on = !self.chars.has(bit);
        self.chars.set(bit, on);
    }

    fn letter(&mut self, c: char) {
        self.text.push(c);
        self.size += 1;
    }

    fn mark(&mut self, i: Inline) {
        self.run();
        self.now.content.push(i);
    }

    fn run(&mut self) {
        if !self.text.is_empty() {
            let text = std::mem::take(&mut self.text);
            self.now.content.push(Inline::Text(text, self.chars.clone()));
        }
    }

    fn paragraph(&mut self) {
        self.run();
        if std::mem::take(&mut self.changed) {
            let mut s = std::mem::take(&mut self.section);
            s.page = Some(self.page);
            self.flow.blocks.push(Block::Section(Box::new(s)));
        }
        let format = self.now.format.clone();
        let done = std::mem::take(&mut self.now);
        self.flow.blocks.push(Block::Paragraph(done));
        self.now.format = super::ParagraphFormat { page_break_before: false, ..format };
        self.joined = false;
        self.size += 1;
    }

    fn command(&mut self, line: &str) {
        let (name, rest) = (line.get(1..3).unwrap_or("").to_ascii_lowercase(), line.get(3..).unwrap_or("").trim());
        // A length in letters of ten to the inch, or with its unit.
        let number = |lines: bool| -> Option<i32> {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            let (whole, part) = digits.split_once('.').unwrap_or((&digits, ""));
            let whole: i32 = whole.parse().ok().or((!part.is_empty()).then_some(0))?;
            let part: i32 = format!("{part:0<2}").get(..2)?.parse().ok()?;
            let hundredths = whole.min(1000) * 100 + part;
            let unit = rest[digits.len()..].trim_start();
            let wpu = match unit.as_bytes().first() {
                Some(b'"' | b'i' | b'I') => 1200,
                Some(b'c' | b'C') => 472,
                Some(b'p' | b'P') => 17,
                _ if lines => 200,
                _ => 120,
            };
            Some(hundredths * wpu / 100)
        };
        let on = !rest.to_ascii_lowercase().starts_with("off") && !rest.starts_with('0');
        match name.as_str() {
            "pa" => {
                self.end_line();
                self.now.format.page_break_before = true;
            }
            "lm" => self.now.format.left = number(false).map_or(0, |n| if rest.contains('"') { n } else { n - 120 }).max(0),
            "pm" => self.now.format.first = number(false).map_or(0, |n| n - 120 - self.now.format.left),
            "rm" => {
                if let Some(n) = number(false) {
                    self.now.format.right = (self.page.width - self.page.left - self.page.right - n).max(0);
                }
            }
            "oj" => self.now.format.justify = if on { Justification::Full } else { Justification::Left },
            "oc" => self.now.format.justify = if on { Justification::Center } else { Justification::Left },
            "ls" => {
                let n = rest.chars().next().and_then(|c| c.to_digit(10)).unwrap_or(1).clamp(1, 9);
                self.now.format.line = LineSpacing::Lines(n << 16);
            }
            "pl" | "mt" | "mb" | "po" => {
                if let Some(n) = number(name != "po") {
                    let p = &mut self.page;
                    match name.as_str() {
                        "pl" if n >= 2400 => p.height = n.min(40_000),
                        "mt" if n < p.height / 2 => p.top = n,
                        "mb" if n < p.height / 2 => p.bottom = n,
                        "po" if n < p.width / 2 => p.left = n,
                        _ => {}
                    }
                    self.changed = true;
                }
            }
            "he" | "h1" | "fo" | "f1" => {
                let mut p = Paragraph::default();
                for (i, part) in rest.split('#').enumerate() {
                    if i > 0 {
                        p.content.push(Inline::Field(Field::PageNumber, CharFormat::default()));
                    }
                    p.content.push(Inline::Text(part.into(), CharFormat::default()));
                }
                let blocks = if rest.is_empty() { Vec::new() } else { vec![Block::Paragraph(p)] };
                let set = HeaderSet { odd: Some(blocks), ..HeaderSet::default() };
                if name.starts_with('h') {
                    self.section.headers = set;
                } else {
                    self.section.footers = set;
                }
                self.changed = true;
            }
            "pn" => {
                self.section.first_page = rest.parse().ok().filter(|n| *n > 0);
                self.changed = true;
            }
            _ => {}
        }
    }

    /// Text in front of a command that had no end of its own.
    fn end_line(&mut self) {
        if !self.text.is_empty() || !self.now.content.is_empty() {
            self.paragraph();
        }
    }
}
