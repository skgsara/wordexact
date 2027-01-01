//! Writes WordPerfect 5.1, 5.0 and 4.2.
//!
//! The codes are those WP 8.1 writes when it saves in these formats, read from its files. Not
//! written: pictures, lines, comments, bookmarks and links (their text stays), borders and fills
//! of paragraphs, and in 5.0 and 4.2 tables, which become text with tabs.

use std::rc::Rc;

use super::{attr, Block, Cell, CellLine, CharFormat, Field, Flow, HeaderSet, Inline, LineSpacing, Paragraph, Section, Table};
use crate::codes::{ColumnDef, PageNumberMethod, TabAlign};
use crate::document::Document;
use crate::layout::Justification;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Version {
    Wp42,
    Wp50,
    Wp51,
}

/// Largest text of one header or note: its length is a word.
const MAX_PART: usize = 60_000;

struct Out {
    version: Version,
    bytes: Vec<u8>,
    fonts: Vec<(Rc<str>, u32)>,
    font: (Rc<str>, u32),
    usual: (Rc<str>, u32),
    state: State,
    /// Margins of the page and its size.
    page: super::PageLayout,
    columns: bool,
    in_part: bool,
    /// Headers and footers as they stand now.
    headers: [Vec<u8>; 4],
}

#[derive(Clone)]
struct State {
    chars: CharFormat,
    justify: u8,
    left: i32,
    right: i32,
    /// 8.8 lines.
    line: u16,
    tabs: Vec<super::Tab>,
    /// The left margin they were set with.
    tabs_from: i32,
}

impl State {
    fn new() -> Self {
        Self { chars: CharFormat::default(), justify: 0, left: 1200, right: 1200, line: 0x100, tabs: Vec::new(), tabs_from: 1200 }
    }
}

pub fn write(doc: &Document, version: Version) -> Vec<u8> {
    write_flow(&super::flow::of_document(doc), version)
}

pub fn write_flow(flow: &Flow, version: Version) -> Vec<u8> {
    let usual: (Rc<str>, u32) = flow.font.clone().unwrap_or_else(|| ("Times New Roman".into(), 600));
    let mut o = Out {
        version,
        bytes: Vec::new(),
        fonts: vec![usual.clone()],
        font: usual.clone(),
        usual,
        state: State::new(),
        page: super::PageLayout::default(),
        columns: false,
        in_part: false,
        headers: Default::default(),
    };
    // WP 5.x starts with full justification.
    o.justify_code(0);
    if flow.widow {
        o.bytes.push(0x8A);
    }
    o.blocks(&flow.blocks);
    if matches!(o.bytes.last(), Some(0x0A)) {
        o.bytes.pop();
    }
    match version {
        Version::Wp42 => o.bytes,
        _ => o.with_prefix(),
    }
}

/// `code sub size ... size sub code`; the size counts itself and the end.
fn function(code: u8, sub: u8, body: &[u8]) -> Vec<u8> {
    let size = (body.len() as u16 + 4).to_le_bytes();
    let mut out = vec![code, sub, size[0], size[1]];
    out.extend_from_slice(body);
    out.extend([size[0], size[1], sub, code]);
    out
}

fn words(w: &[i32]) -> Vec<u8> {
    w.iter().flat_map(|v| (v.clamp(&-32_768, &65_535).to_owned() as u16).to_le_bytes()).collect()
}

/// Kinds of letters a font code describes: average width in percent of the size, 12 bytes of
/// heights and family, and 22 bytes of the list entry, as WP 8.1 fills them in.
type Look = (u32, [u8; 12], [u8; 22]);

fn look(font: &str) -> Look {
    let low = font.to_ascii_lowercase();
    if low.contains("courier") || low.contains("mono") {
        return (
            60,
            [0xFE, 0x15, 0x36, 0x10, 0x58, 0x07, 0, 0, 0, 0x04, 0x11, 0x40],
            [0x3C, 0, 0xA6, 0x18, 0xF4, 0x10, 4, 6, 0, 0, 1, 0x39, 0x10, 0, 0x70, 0x60, 0, 0x2B, 5, 0, 0, 0x14],
        );
    }
    if ["arial", "helvet", "sans", "univers", "swiss", "verdana"].iter().any(|n| low.contains(n)) {
        return (
            45,
            [0xE4, 0x1B, 0x32, 0x14, 0xBC, 0x07, 0, 0, 0, 0, 0x10, 0x50],
            [0x2C, 0, 0x0C, 0x1C, 0x6E, 0x14, 0x16, 8, 0, 0, 0x16, 0x41, 0x10, 0, 0x70, 0x60, 0, 0x17, 8, 0, 0, 0x14],
        );
    }
    (
        39,
        [0xF4, 0x1A, 0x5C, 0x12, 0x1A, 0x09, 0, 0, 0, 0x10, 0x20, 0x50],
        [0x29, 0, 0xEA, 0x1A, 0x62, 0x11, 0x34, 8, 0, 0, 0x11, 9, 0x10, 0, 0x70, 0x60, 0, 0x1B, 1, 0, 0, 0x14],
    )
}

/// Size, average width and the 12 bytes, as they stand in the code and in the list.
fn measures(font: &str, size: u32) -> Vec<u8> {
    let (percent, heights, _) = look(font);
    let mut out = words(&[size as i32, (size / 3 * percent / 100) as i32]);
    out.extend(heights);
    out
}

impl Out {
    fn old(&self) -> bool {
        self.version == Version::Wp42
    }

    /// The prefix: the default margins as initial codes, and the list of fonts.
    fn with_prefix(self) -> Vec<u8> {
        let mut initial = function(0xD0, 0x01, &words(&[1200, 1200, 1200, 1200]));
        initial.extend(function(0xD0, 0x05, &words(&[1200, 1200, 1200, 1200])));
        let mut list = 171u16.to_le_bytes().to_vec();
        for (i, (font, size)) in self.fonts.iter().enumerate() {
            let mut e = measures(font, *size);
            e.extend(words(&[0, i as i32, 1, 1]));
            e.extend(words(&[*size as i32]));
            e.push(0x50);
            e.extend(look(font).2);
            let name: Vec<u16> = font.encode_utf16().take(57).collect();
            e.extend(words(&[(name.len() as i32 + 1) * 2]));
            e.extend(name.iter().flat_map(|u| u.to_le_bytes()));
            // The next entry starts with the size of this one.
            e.resize(169, 0);
            e.extend(words(&[*size as i32]));
            list.extend(e);
        }
        let head = 16u32;
        let data = head + 60;
        let packets = [(3u16, &initial), (48, &list)];
        let mut out = b"\xFFWPC\0\0\0\0\x01\x0A\0\0\0\0\0\0".to_vec();
        out[11] = u8::from(self.version == Version::Wp51);
        out.extend([0xFB, 0xFF, 5, 0, 50, 0, 0, 0, 0, 0]);
        let mut at = data;
        for (kind, p) in packets {
            out.extend(kind.to_le_bytes());
            out.extend((p.len() as u32).to_le_bytes());
            out.extend(at.to_le_bytes());
            at += p.len() as u32;
        }
        for _ in packets.len()..5 {
            out.extend([0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0]);
        }
        for (_, p) in packets {
            out.extend_from_slice(p);
        }
        let start = (out.len() as u32).to_le_bytes();
        out[4..8].copy_from_slice(&start);
        out.extend(self.bytes);
        out
    }

    fn blocks(&mut self, blocks: &[Block]) {
        for b in blocks {
            match b {
                Block::Paragraph(p) => self.paragraph(p, true),
                Block::Table(t) => self.table(t),
                Block::Section(s) => self.section(s),
            }
        }
    }

    // ------------------------------------------------------------ characters

    fn letter(&mut self, c: char) {
        match c {
            ' '..='~' => self.bytes.push(c as u8),
            '\u{A0}' => self.bytes.push(0xA0),
            '\u{2011}' => self.bytes.push(0xA9),
            '\u{AD}' => self.bytes.push(0xAC),
            '\u{2010}' => self.bytes.push(b'-'),
            '\t' => self.tab(),
            '\n' => self.bytes.push(0x0A),
            c if c < ' ' => {}
            c if self.old() => {
                // Latin 1, as WP 8.1 writes it here; what it lacks is written out.
                match c {
                    '\u{A1}'..='\u{FF}' => self.bytes.extend([0xE1, c as u32 as u8, 0xE1]),
                    '\u{2022}' => self.bytes.extend([0xE1, 7, 0xE1]),
                    _ => super::text::ascii(c).chars().for_each(|c| self.bytes.push(c as u8)),
                }
            }
            c => match crate::wp_charsets::unicode_to_wp_extended_char(c) {
                Some((set, n)) => {
                    let (set, n) = crate::wp5_import::wp5_character(set, n);
                    self.bytes.extend([0xC0, n, set, 0xC0]);
                }
                None => super::text::ascii(c).chars().for_each(|c| self.bytes.push(c as u8)),
            },
        }
    }

    fn characters(&mut self, to: &CharFormat) {
        let from = self.state.chars.clone();
        if from == *to {
            return;
        }
        if self.old() {
            // On and off, by attribute; superscript holds for one letter and is set there.
            const CODES: [(u16, u8, u8); 5] = [
                (attr::BOLD, 0x9D, 0x9C),
                (attr::ITALIC, 0xB2, 0xB3),
                (attr::UNDERLINE | attr::DOUBLE_UNDERLINE, 0x94, 0x95),
                (attr::STRIKEOUT, 0x92, 0x93),
                (attr::REDLINE, 0x90, 0x91),
            ];
            for (bits, on, off) in CODES {
                match (from.attributes & bits != 0, to.attributes & bits != 0) {
                    (false, true) => self.bytes.push(on),
                    (true, false) => self.bytes.push(off),
                    _ => {}
                }
            }
            self.state.chars = to.clone();
            return;
        }
        const CODES: [(u16, u8); 11] = [
            (attr::SUPERSCRIPT, 5),
            (attr::SUBSCRIPT, 6),
            (attr::OUTLINE, 7),
            (attr::ITALIC, 8),
            (attr::SHADOW, 9),
            (attr::REDLINE, 10),
            (attr::DOUBLE_UNDERLINE, 11),
            (attr::BOLD, 12),
            (attr::STRIKEOUT, 13),
            (attr::UNDERLINE, 14),
            (attr::SMALL_CAPS, 15),
        ];
        for (bit, n) in CODES {
            if from.has(bit) && !to.has(bit) {
                self.bytes.extend([0xC4, n, 0xC4]);
            }
        }
        let font = (to.font.clone().unwrap_or_else(|| self.usual.0.clone()), to.size.unwrap_or(self.usual.1));
        if font != self.font {
            self.font_code(font);
        }
        if from.color != to.color {
            let (a, b) = (from.color.unwrap_or_default(), to.color.unwrap_or_default());
            let code = function(0xD1, 0x00, &[a[0], a[1], a[2], b[0], b[1], b[2]]);
            self.bytes.extend(code);
        }
        for (bit, n) in CODES {
            if !from.has(bit) && to.has(bit) {
                self.bytes.extend([0xC3, n, 0xC3]);
            }
        }
        self.state.chars = to.clone();
    }

    fn font_code(&mut self, font: (Rc<str>, u32)) {
        let at = self.fonts.iter().position(|f| *f == font).unwrap_or_else(|| {
            self.fonts.push(font.clone());
            self.fonts.len() - 1
        });
        let mut body = vec![0];
        body.extend(measures(&font.0, font.1));
        body.extend(words(&[0, at as i32]));
        body.extend([1, 0, 1, 0, 0, 0, 0]);
        if self.version == Version::Wp51 {
            body.extend(words(&[font.1 as i32]));
            body.push(0x50);
        }
        let code = function(0xD1, 0x01, &body);
        self.bytes.extend(code);
        self.font = font;
    }

    fn tab(&mut self) {
        match self.version {
            Version::Wp42 => self.bytes.push(0x09),
            Version::Wp50 => self.bytes.extend([0xC1, 0x02, 0x0A, 0, 0, 0, 0, 0, 0xC1]),
            Version::Wp51 => self.bytes.extend([0xC1, 0x02, 0, 0, 0, 0, 0, 0, 0xC1]),
        }
    }

    // ------------------------------------------------------------ paragraphs

    fn justify_code(&mut self, n: u8) {
        match self.version {
            Version::Wp51 => {
                let code = function(0xD0, 0x06, &[1, n]);
                self.bytes.extend(code);
            }
            // Only on and off.
            _ => self.bytes.push(if n == 1 { 0x81 } else { 0x82 }),
        }
        self.state.justify = n;
    }

    fn margins(&mut self, left: i32, right: i32) {
        let (left, right) = (left.clamp(0, 20_000), right.clamp(0, 20_000));
        if (left, right) == (self.state.left, self.state.right) {
            return;
        }
        if self.old() {
            // Columns of ten to an inch.
            let column = |left: i32, right: i32| ((left / 120) as u8, (84 - right / 120).clamp(1, 250) as u8);
            let (a, b) = (column(self.state.left, self.state.right), column(left, right));
            self.bytes.extend([0xC0, a.0, a.1, b.0, b.1, 0xC0]);
        } else {
            let code = function(0xD0, 0x01, &words(&[self.state.left, self.state.right, left, right]));
            self.bytes.extend(code);
        }
        (self.state.left, self.state.right) = (left, right);
    }

    fn advance(&mut self, kind: u8, amount: i32) {
        if self.old() || amount == 0 {
            return;
        }
        let mut body = vec![kind, 0, 0];
        body.extend(words(&[amount]));
        let code = function(0xD3, 0x06, &body);
        self.bytes.extend(code);
    }

    fn tabs(&mut self, p: &Paragraph) {
        if !p.content.iter().any(|i| matches!(i, Inline::Tab | Inline::Indent)) && p.marker.is_none() {
            return;
        }
        let mut stops = p.format.tabs.clone();
        if p.format.first < 0 && !stops.iter().any(|t| t.at == p.format.left) {
            stops.push(super::Tab { at: p.format.left, align: TabAlign::Left, leader: false });
        }
        stops.sort_by_key(|t| t.at);
        // 5.1 counts the stops from the left margin: new ones with a new margin.
        let moved = self.version == Version::Wp51 && self.state.left != self.state.tabs_from;
        if stops == self.state.tabs && !(moved && !stops.is_empty()) {
            return;
        }
        let last = stops.last().map_or(0, |t| t.at);
        let usual = (1..=36).map(|i| i * 600).filter(|&x| x > last);
        let mut all = stops.clone();
        all.extend(usual.map(|at| super::Tab { at, align: TabAlign::Left, leader: false }));
        let edge = self.page.left;
        all.retain(|t| (1..0xFFFF).contains(&(t.at + edge)));
        all.truncate(40);
        if self.old() {
            // Two tables, the old one and the new one: a bit for each of 160 columns, then their kinds.
            let mut body = vec![0u8; 104];
            for t in &all {
                let c = ((t.at + edge) / 120) as usize;
                if c < 160 {
                    body[52 + c / 8] |= 0x80 >> (c % 8);
                }
            }
            self.bytes.push(0xF1);
            self.bytes.extend(body);
            self.bytes.push(0xF1);
        } else {
            let mut body = vec![0xFF; 80];
            body.extend([0; 20]);
            let mut places = vec![0xFF; 80];
            let mut kinds = [0u8; 20];
            for (i, t) in all.iter().enumerate() {
                places[2 * i..2 * i + 2].copy_from_slice(&((t.at + edge) as u16).to_le_bytes());
                let kind = match t.align {
                    TabAlign::Left => 0,
                    TabAlign::Center => 1,
                    TabAlign::Right => 2,
                    TabAlign::Decimal => 3,
                } | if t.leader { 4 } else { 0 };
                kinds[i / 2] |= if i % 2 == 0 { kind << 4 } else { kind };
            }
            body.extend(places);
            body.extend(kinds);
            if self.version == Version::Wp51 {
                // The margin before and now; WP takes the stops from it.
                body.extend(words(&[self.state.tabs_from, self.state.left]));
            }
            let code = function(0xD0, 0x04, &body);
            self.bytes.extend(code);
        }
        self.state.tabs = stops;
        self.state.tabs_from = self.state.left;
    }

    fn paragraph(&mut self, p: &Paragraph, ends: bool) {
        let f = &p.format;
        if f.page_break_before && !self.in_part && !self.bytes.is_empty() {
            if self.bytes.last() == Some(&0x0A) {
                self.bytes.pop();
            }
            self.bytes.push(0x0C);
        }
        let justify = match f.justify {
            Justification::Left => 0,
            Justification::Full | Justification::All => 1,
            Justification::Center => 2,
            Justification::Right => 3,
        };
        // 5.0 and 4.2 have a code for each centred line instead.
        let by_line = self.version != Version::Wp51 && justify >= 2;
        if !by_line && self.state.justify != justify {
            self.justify_code(justify);
        }
        let line = match f.line {
            LineSpacing::Lines(n) => (n / 256).clamp(0x40, 0x4000) as u16,
            _ => 0x100,
        };
        if line != self.state.line {
            if self.old() {
                let half = |n: u16| ((n + 0x40) / 0x80).clamp(1, 250) as u8;
                self.bytes.extend([0xC1, half(self.state.line), half(line), 0xC1]);
            } else {
                let code = function(0xD0, 0x02, &words(&[self.state.line.into(), line.into()]));
                self.bytes.extend(code);
            }
            self.state.line = line;
        }
        let (left, right) = if self.in_part { (1200, 1200) } else { (self.page.left, self.page.right) };
        self.margins(left + f.left, right + f.right);
        self.tabs(p);
        self.advance(0x00, f.before);
        self.advance(0x82, f.first);
        if by_line {
            self.aligned_line(justify == 2);
        }
        if let Some(m) = &p.marker {
            self.characters(&m.format);
            m.text.chars().for_each(|c| self.letter(c));
            self.characters(&CharFormat::default());
            self.tab();
        }
        self.inlines(&p.content, by_line.then_some(justify == 2));
        self.characters(&CharFormat::default());
        if by_line {
            self.bytes.push(if self.old() && justify == 3 { 0x84 } else { 0x83 });
        }
        // Space behind the paragraph: an empty stretch in front of the next one.
        if ends {
            self.bytes.push(0x0A);
            self.advance(0x00, f.after);
        }
    }

    /// The next line is centred, or ends at the right margin.
    fn aligned_line(&mut self, centre: bool) {
        let middle = (self.page.width - self.state.right + self.state.left) / 2;
        let at = if centre { middle } else { self.page.width - self.state.right };
        if self.old() {
            let at = (at / 120).clamp(1, 250) as u8;
            self.bytes.extend(if centre { [0xC3, 0, at, 0, 0xC3] } else { [0xC4, 0x0A, at, 0, 0xC4] });
        } else {
            let p = words(&[at]);
            self.bytes.extend([0xC1, if centre { 0xE0 } else { 0x60 }, 0, 0, p[0], p[1], 0, 0, 0xC1]);
        }
    }

    fn inlines(&mut self, content: &[Inline], aligned: Option<bool>) {
        for i in content {
            match i {
                Inline::Text(t, f) => {
                    if f.has(attr::HIDDEN) {
                        continue;
                    }
                    self.characters(f);
                    for c in t.chars() {
                        if self.old() && f.attributes & (attr::SUPERSCRIPT | attr::SUBSCRIPT) != 0 {
                            self.bytes.push(if f.has(attr::SUPERSCRIPT) { 0xBC } else { 0xBD });
                        }
                        if f.has(attr::CAPS) {
                            c.to_uppercase().for_each(|c| self.letter(c));
                        } else {
                            self.letter(c);
                        }
                    }
                }
                Inline::Tab | Inline::Indent => self.tab(),
                Inline::LineBreak => {
                    self.bytes.push(0x0A);
                    if let Some(centre) = aligned {
                        self.aligned_line(centre);
                    }
                }
                Inline::PageBreak | Inline::ColumnBreak if !self.in_part => self.bytes.push(0x0C),
                Inline::PageBreak | Inline::ColumnBreak => self.bytes.push(0x0A),
                Inline::SoftHyphen => self.bytes.push(0xAC),
                Inline::HardHyphen => self.bytes.push(0xA9),
                Inline::Field(Field::PageNumber, f) => {
                    self.characters(f);
                    self.bytes.push(0x02);
                }
                Inline::Field(Field::Date(t), f) => {
                    self.characters(f);
                    t.chars().for_each(|c| self.letter(c));
                }
                Inline::Field(Field::PageCount, _) => {}
                Inline::Note { end, blocks } if !self.in_part => self.note(*end, blocks),
                Inline::TextBox(b) => {
                    let text = Block::plain_text(&b.blocks);
                    text.trim_end().chars().for_each(|c| self.letter(c));
                }
                _ => {}
            }
        }
    }

    /// Text of a header or note, with its own codes.
    fn part(&mut self, blocks: &[Block], number: &[u8]) -> Vec<u8> {
        let outer = std::mem::take(&mut self.bytes);
        let state = std::mem::replace(&mut self.state, State::new());
        let font = std::mem::replace(&mut self.font, self.usual.clone());
        let was = std::mem::replace(&mut self.in_part, true);
        self.bytes.extend_from_slice(number);
        for (i, b) in blocks.iter().enumerate() {
            match b {
                Block::Paragraph(p) => self.paragraph(p, i + 1 < blocks.len()),
                Block::Table(t) => self.table_text(t),
                Block::Section(_) => {}
            }
            if self.bytes.len() > MAX_PART {
                break;
            }
        }
        (self.state, self.font, self.in_part) = (state, font, was);
        let mut text = std::mem::replace(&mut self.bytes, outer);
        text.truncate(MAX_PART + 4000);
        text
    }

    fn note(&mut self, end: bool, blocks: &[Block]) {
        self.characters(&CharFormat::default());
        let number: &[u8] = if self.old() { &[0x8D, b' '] } else { &[0xC3, 5, 0xC3, 0x8D, 0xC4, 5, 0xC4, b' '] };
        let text = self.part(blocks, number);
        if self.old() {
            self.bytes.extend([0xE2, if end { 2 } else { 0 }, 0, 0, 0, 1, 0, 0xFF, 10, 74]);
            self.bytes.extend(text.iter().filter(|&&b| b != 0xE2));
            self.bytes.push(0xE2);
            return;
        }
        let mut body = if end { vec![0; 7] } else { vec![0, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0] };
        body.extend(text);
        let code = function(0xD6, u8::from(end), &body);
        self.bytes.extend(code);
    }

    // -------------------------------------------------------------- sections

    fn section(&mut self, s: &Section) {
        if self.in_part {
            return;
        }
        if s.new_page && !self.bytes.is_empty() {
            if self.bytes.last() == Some(&0x0A) {
                self.bytes.pop();
            }
            self.bytes.push(0x0C);
        }
        if std::mem::take(&mut self.columns) {
            self.bytes.push(0x88);
        }
        if let Some(p) = s.page {
            let old = self.page;
            self.page = p;
            if !self.old() {
                let size = (p.width, p.height);
                if size != (old.width, old.height) {
                    // The old form and the new one, each with more about its place in the printer.
                    let mut body = vec![0u8; 243];
                    body[..4].copy_from_slice(&words(&[old.height, old.width]));
                    body[95..99].copy_from_slice(&words(&[size.1, size.0]));
                    (body[189], body[190], body[218]) = (1, 0xFF, 4);
                    let code = function(0xD0, 0x0B, &body);
                    self.bytes.extend(code);
                }
                if (p.top, p.bottom) != (old.top, old.bottom) {
                    let code = function(0xD0, 0x05, &words(&[old.top, old.bottom, p.top, p.bottom]));
                    self.bytes.extend(code);
                }
            }
        }
        for (set, sub) in [(&s.headers, 0u8), (&s.footers, 2)] {
            self.header(set, sub);
        }
        if let Some(n) = s.first_page {
            if self.old() {
                self.bytes.extend([0xC8, 0, 0, n.to_le_bytes()[1], n.to_le_bytes()[0], 0xC8]);
            } else {
                // Roman numbers have the upper bit.
                let roman = matches!(s.page_method, Some(PageNumberMethod::LowerRoman | PageNumberMethod::UpperRoman));
                let n = i32::from(n.min(0x7FFF)) | if roman { 0x8000 } else { 0 };
                let code = function(0xD2, 0x00, &words(&[1, n]));
                self.bytes.extend(code);
            }
        }
        if let Some(c) = s.columns.as_ref().filter(|_| !self.old()) {
            self.columns_code(c);
        }
    }

    fn header(&mut self, set: &HeaderSet, sub: u8) {
        let all = [(&set.odd, 0, if set.even.is_some() { 2u8 } else { 1 }), (&set.even, 1, 3)];
        for (blocks, more, when) in all {
            let Some(blocks) = blocks else { continue };
            let text = self.part(blocks, &[]);
            let now = &mut self.headers[usize::from(sub + more)];
            if *now == text {
                continue;
            }
            now.clone_from(&text);
            if self.old() {
                let kind = sub + more | if text.is_empty() { 0 } else { when << 2 };
                self.bytes.extend([0xD1, kind, 0, 0xFF, 0xFF, 10, 74]);
                self.bytes.extend(text.iter().filter(|&&b| b != 0xD1));
                self.bytes.extend([0xFF, kind & 4, kind, 0xD1]);
                continue;
            }
            let mut body = vec![0u8; 18];
            if !blocks.is_empty() {
                body[7] = when;
                body[8] = 0xC8;
                body.extend(text);
            }
            let code = function(0xD5, sub + more, &body);
            self.bytes.extend(code);
        }
    }

    fn columns_code(&mut self, c: &ColumnDef) {
        let places = c.resolve_columns(self.page.left, self.page.right, self.page.width);
        let mut body = vec![0u8; 97];
        body.push(places.len().min(24) as u8);
        for (x, w) in places.iter().take(24) {
            body.extend(words(&[*x, x + w]));
        }
        body.resize(194, 0);
        let code = function(0xD2, 0x01, &body);
        self.bytes.extend(code);
        self.bytes.push(0x87);
        self.columns = true;
    }

    // ---------------------------------------------------------------- tables

    fn table_text(&mut self, t: &Table) {
        for r in &t.rows {
            for (i, c) in r.cells.iter().enumerate() {
                if i > 0 {
                    self.tab();
                }
                let n = c.blocks.len();
                for (k, b) in c.blocks.iter().enumerate() {
                    if let Block::Paragraph(p) = b {
                        self.inlines(&p.content, None);
                        self.characters(&CharFormat::default());
                        if k + 1 < n {
                            self.bytes.push(0x0A);
                        }
                    }
                }
            }
            self.bytes.push(0x0A);
        }
    }

    fn table(&mut self, t: &Table) {
        let n = t.columns.len();
        if !self.in_part {
            self.margins(self.page.left, self.page.right);
        }
        if self.version != Version::Wp51 || n == 0 || n > 32 || self.in_part {
            self.table_text(t);
            return;
        }
        let edge = self.page.left + t.indent;
        // Twice the same: the table before the change and after it.
        let mut half = vec![if t.centered { 0x12 } else { 0x0A }, n as u8, 0, 0, 0];
        half.extend(words(&[edge, 100, 100, 100, 48]));
        half.extend([0; 8]);
        half.extend(words(&t.columns));
        half.extend(vec![0; 2 * n]);
        half.extend(vec![0x20; n]);
        let mut body = vec![0];
        body.extend_from_slice(&half);
        body.push(0);
        body.extend_from_slice(&half);
        body.push(0);
        let code = function(0xD2, 0x0B, &body);
        self.bytes.extend(code);
        let mut covered: Vec<(u8, u8)> = vec![(0, 1); n];
        for (y, r) in t.rows.iter().enumerate() {
            // What stands in each column of the row: a cell, or one from above.
            let mut places: Vec<(usize, usize, Option<&Cell>)> = Vec::new();
            let (mut c, mut cells) = (0, r.cells.iter());
            while c < n {
                let (above, width) = covered[c];
                let cell = if above > 0 { None } else { cells.next() };
                let span = if above > 0 { width } else { cell.map_or(1, |x| x.columns.max(1)) };
                let to = (c + usize::from(span)).min(n);
                if above > 0 {
                    covered[c].0 -= 1;
                } else if let Some(x) = cell.filter(|x| x.rows > 1) {
                    covered[c] = (x.rows - 1, span);
                }
                places.push((c, to, cell));
                c = to;
            }
            let last = y + 1 == t.rows.len();
            let mut lines = vec![0u16; n];
            for &(c, to, cell) in &places {
                let kind = |side: usize| match cell.and_then(|x| x.lines[side]) {
                    None => 1,
                    Some(CellLine::None) => 0,
                    Some(CellLine::Single) => 1,
                    Some(CellLine::Double) => 2,
                    Some(CellLine::Thick) => 5,
                };
                for (k, l) in lines[c..to].iter_mut().enumerate() {
                    // Top, left, bottom and right, three bits each. Right and bottom are of the
                    // cells beyond, but for the last ones.
                    if cell.is_some() {
                        *l |= kind(0);
                    }
                    if k == 0 {
                        *l |= kind(1) << 3;
                    }
                    if last {
                        *l |= kind(2) << 8;
                    }
                    if c + k + 1 == n {
                        *l |= kind(3) << 11;
                    }
                    if cell.is_some_and(|x| x.fill.is_some()) {
                        *l |= 0x4000;
                    }
                }
            }
            let mut row = vec![0x03, 0, 0, 0x80 | (2 * n) as u8];
            row.extend(lines.iter().flat_map(|l| l.to_le_bytes()));
            let mut body = row.clone();
            body.extend(row);
            body.extend([0, 0]);
            let code = function(0xDC, 0x01, &body);
            self.bytes.extend(code);
            for (c, to, cell) in places {
                let (mut columns, mut rows) = ((to - c) as u8, 1);
                match cell {
                    Some(x) => rows = x.rows.clamp(1, 0x7F),
                    None => columns |= 0x80,
                }
                let code = function(0xDC, 0x00, &[0, c as u8, columns, rows, 0, 0, 0, 0, 0, 0, 0]);
                self.bytes.extend(code);
                let Some(x) = cell else { continue };
                let state = self.state.clone();
                let page = self.page;
                (self.page.left, self.page.right) = (self.state.left, self.state.right);
                for (k, b) in x.blocks.iter().enumerate() {
                    if let Block::Paragraph(p) = b {
                        // Indents of cells would be margins of the page here.
                        let mut p = p.clone();
                        (p.format.left, p.format.right) = (0, 0);
                        p.format.page_break_before = false;
                        self.paragraph(&p, k + 1 < x.blocks.len());
                    }
                }
                self.page = page;
                // Codes of a cell end with it.
                let chars = self.state.chars.clone();
                self.state = State { chars, ..state };
            }
        }
        let code = function(0xDC, 0x02, &[0; 11]);
        self.bytes.extend(code);
    }
}
