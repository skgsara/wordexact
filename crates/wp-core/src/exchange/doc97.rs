//! Microsoft Word 97-2003 (`.doc`, [MS-DOC]) and Word 6/95, which has the same structure with
//! shorter numbers and codes.
//!
//! Read: text, character and paragraph formats with their styles, numbered lists, tables, notes,
//! comments, headers and footers, sections with columns, page numbers, links, bookmarks, pictures
//! in the text, tracked changes (as Redline and Strikeout). Not read: drawings, OLE objects beyond
//! their picture, form fields, the codes of fields that are not named above (their result stays).

use std::collections::BTreeMap;
use std::rc::Rc;

use super::numbering::{symbol, Counters, Kind, Level};
use super::ole::Ole;
use super::{attr, Block, Cell, CellLine, CharFormat, Field, Flow, HeaderSet, Inline, LineSpacing, Marker};
use super::{from_twips as wpu, PageLayout, Paragraph, ParagraphFormat, Picture, PictureData, Row, Section, Tab, Table, TextBox, MAX_DEPTH};
use crate::codes::{ColumnDef, ColumnType, ColumnWidthSpec, PageNumberMethod, TabAlign};
use crate::layout::Justification;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocError {
    NotWord,
    Encrypted,
    /// Word 2 and older have another structure.
    TooOld,
    Damaged,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o.checked_add(2)?)?.try_into().ok()?))
}

fn i16_at(b: &[u8], o: usize) -> Option<i32> {
    Some(i32::from(u16_at(b, o)? as i16))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?))
}

fn index(b: &[u8], o: usize) -> Option<usize> {
    usize::try_from(u32_at(b, o)?).ok()
}

// Streams and tables (indexes of `fcLcb` pairs).
const STYLES: usize = 1;
const FOOTNOTE_MARKS: usize = 2;
const FOOTNOTE_TEXTS: usize = 3;
const COMMENT_MARKS: usize = 4;
const COMMENT_TEXTS: usize = 5;
const SECTIONS: usize = 6;
const HEADERS: usize = 11;
const CHARACTER_PAGES: usize = 12;
const PARAGRAPH_PAGES: usize = 13;
const FONTS: usize = 15;
const BOOKMARK_NAMES: usize = 21;
const BOOKMARK_STARTS: usize = 22;
const BOOKMARK_ENDS: usize = 23;
const DOCUMENT: usize = 31;
const PIECES: usize = 33;
const SHAPES: usize = 40;
const ENDNOTE_MARKS: usize = 46;
const ENDNOTE_TEXTS: usize = 47;
const DRAWINGS: usize = 50;
const BOX_TEXTS: usize = 56;
const LISTS: usize = 73;
const LIST_USES: usize = 74;

struct File {
    main: Vec<u8>,
    table: Vec<u8>,
    data: Vec<u8>,
    /// Word 97 or later.
    v8: bool,
}

/// A run of characters or paragraphs with the same properties, by place in the file.
#[derive(Clone)]
struct Run {
    from: u32,
    to: u32,
    style: u16,
    /// Where in `main` or `data` the properties are.
    props: std::ops::Range<usize>,
}

struct Piece {
    first: u32,
    last: u32,
    at: u32,
    wide: bool,
    /// Further properties of a fast-saved file.
    prm: Option<std::ops::Range<usize>>,
}

#[derive(Debug, Clone, Default)]
struct Style {
    base: u16,
    is_paragraph: bool,
    name: String,
    paragraph: Vec<u8>,
    character: Vec<u8>,
}

/// Everything a paragraph can be told by its properties.
#[derive(Debug, Clone)]
struct Para {
    format: ParagraphFormat,
    style: u16,
    list: u16,
    level: u8,
    in_table: bool,
    row_end: bool,
    depth: u32,
    inner_cell: bool,
    inner_row_end: bool,
    outline: u8,
    /// Number of the old kind: list level and how it is written.
    old_list: Option<(u8, Level)>,
}

impl Default for Para {
    fn default() -> Self {
        Self {
            format: ParagraphFormat::default(),
            style: 0,
            list: 0,
            level: 0,
            in_table: false,
            row_end: false,
            depth: 0,
            inner_cell: false,
            inner_row_end: false,
            outline: 9,
            old_list: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Chars {
    format: CharFormat,
    special: bool,
    picture: Option<u32>,
    symbol: Option<(u16, u16)>,
    /// Hidden by the program: field codes and the like.
    data: bool,
}

/// Row of a table as its end mark describes it.
#[derive(Debug, Clone, Default)]
pub struct RowInfo {
    /// Left edges of the cells and the right edge of the last, from the margin.
    pub edges: Vec<i32>,
    pub cells: Vec<CellInfo>,
    pub header: bool,
    pub centered: bool,
    /// Space beside the text of a cell.
    pub gap: i32,
    /// Lines around the table, between rows and between columns.
    pub lines: [Option<CellLine>; 6],
}

#[derive(Debug, Clone, Default)]
pub struct CellInfo {
    pub joined_left: bool,
    pub joined_up: bool,
    pub vertical: u8,
    pub lines: [Option<CellLine>; 4],
    pub fill: Option<[u8; 3]>,
}

struct ListLevels {
    levels: Vec<Level>,
}

struct Word {
    f: File,
    text: Vec<u16>,
    /// Place in the file of each character.
    place: Vec<u32>,
    prm: Vec<(u32, u32, std::ops::Range<usize>)>,
    characters: Vec<Run>,
    paragraphs: Vec<Run>,
    styles: Vec<Style>,
    fonts: Vec<Rc<str>>,
    lists: BTreeMap<u32, ListLevels>,
    /// (list, levels that differ) by number.
    list_uses: Vec<(u32, BTreeMap<usize, Level>)>,
    /// Lengths of the parts: text, footnotes, headers, macros, comments, endnotes, boxes, header boxes.
    parts: [u32; 8],
    counters: std::cell::RefCell<Counters>,
    blips: Vec<(u32, u32)>,
    emitted: std::cell::Cell<usize>,
    cells: std::cell::Cell<usize>,
    /// Pictures by their place: many marks can name the same one.
    pictures: std::cell::RefCell<BTreeMap<u32, Option<Picture>>>,
}

/// Properties one after the other: code of Word 97, operand.
struct Props<'a> {
    b: &'a [u8],
    v8: bool,
}

impl<'a> Iterator for Props<'a> {
    type Item = (u16, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        if self.v8 {
            let op = u16_at(self.b, 0)?;
            let rest = &self.b[2..];
            let (skip, len) = match op >> 13 {
                0 | 1 => (0, 1),
                2 | 4 | 5 => (0, 2),
                3 => (0, 4),
                7 => (0, 3),
                // Table definitions have a length of two bytes, one more than what follows.
                _ if matches!(op, 0xD608 | 0xD606) => (2, usize::from(u16_at(rest, 0)?).saturating_sub(1)),
                _ if op == 0xC615 && rest.first() == Some(&255) => {
                    let gone = usize::from(*rest.get(1)?);
                    let new = usize::from(*rest.get(2 + 4 * gone)?);
                    (1, 2 + 4 * gone + 3 * new)
                }
                _ => (1, usize::from(*rest.first()?)),
            };
            let operand = rest.get(skip..skip + len)?;
            self.b = &rest[skip + len..];
            return Some((op, operand));
        }
        let op = *self.b.first()?;
        let rest = &self.b[1..];
        let (skip, len) = match op {
            0 => (0, 0),
            2 | 16..=19 | 21 | 22 | 26..=28 | 30..=36 | 38..=43 | 45..=49 => (0, 2),
            20 | 70 | 192 | 194 | 196 | 200 => (0, 4),
            3 | 12 | 15 | 52 | 68 | 74 | 81 | 82 | 103 | 105 | 106 | 108 | 133 | 188 | 191 => {
                (1, usize::from(*rest.first()?))
            }
            23 if rest.first() == Some(&255) => {
                let gone = usize::from(*rest.get(1)?);
                let new = usize::from(*rest.get(2 + 4 * gone)?);
                (1, 2 + 4 * gone + 3 * new)
            }
            23 => (1, usize::from(*rest.first()?)),
            69 | 72 | 80 | 93 | 96 | 97 | 99 | 101 | 107 | 109 | 110 => (0, 2),
            73 | 95 | 136 | 137 => (0, 3),
            83 => (0, 0),
            140 | 141 | 144 | 145 | 148 | 149 | 154..=157 | 160 | 161 | 164..=171 => (0, 2),
            182..=184 | 189 | 195 | 197 | 198 => (0, 2),
            187 => (0, 12),
            190 => (2, usize::from(u16_at(rest, 0)?).saturating_sub(1)),
            193 | 199 => (0, 5),
            _ => (0, 1),
        };
        let operand = rest.get(skip..skip + len)?;
        self.b = &rest[skip + len..];
        let op = match op {
            2 => 0x4600,
            5 => 0x2403,
            7 => 0x2405,
            8 => 0x2406,
            9 => 0x2407,
            12 => 0xC63E,
            13 => 0x0001, // level of an old list
            15 => 0xC60D,
            16 => 0x840E,
            17 => 0x840F,
            19 => 0x8411,
            20 => 0x6412,
            21 => 0xA413,
            22 => 0xA414,
            23 => 0xC615,
            24 => 0x2416,
            25 => 0x2417,
            38 => 0x6424,
            47 => 0x442D,
            65 => 0x0800,
            66 => 0x0801,
            68 => 0x6A03,
            71 => 0x0806,
            74 => 0x6A09,
            75 => 0x080A,
            80 => 0x4A30,
            83 => 0x2A33,
            85 => 0x0835,
            86 => 0x0836,
            87 => 0x0837,
            88 => 0x0838,
            89 => 0x0839,
            90 => 0x083A,
            91 => 0x083B,
            92 => 0x083C,
            93 => 0x4A4F,
            94 => 0x2A3E,
            98 => 0x2A42,
            99 => 0x4A43,
            101 => 0x4845,
            104 => 0x2A48,
            117 => 0x0855,
            136 => 0xF203,
            137 => 0xF204,
            138 => 0x3005,
            142 => 0x3009,
            143 => 0x300A,
            144 => 0x500B,
            145 => 0x900C,
            147 => 0x300E,
            150 => 0x3011,
            156 => 0xB017,
            157 => 0xB018,
            161 => 0x501C,
            162 => 0x301D,
            164 => 0xB01F,
            165 => 0xB020,
            166 => 0xB021,
            167 => 0xB022,
            168 => 0x9023,
            169 => 0x9024,
            170 => 0xB025,
            182 => 0x5400,
            184 => 0x9602,
            186 => 0x3404,
            187 => 0xD605,
            190 => 0xD608,
            191 => 0xD609,
            _ => 0,
        };
        Some((op, operand))
    }
}

/// Word's 16 colors; 0 is automatic.
fn palette(n: u8) -> Option<[u8; 3]> {
    Some(match n {
        1 => [0, 0, 0],
        2 => [0, 0, 255],
        3 => [0, 255, 255],
        4 => [0, 255, 0],
        5 => [255, 0, 255],
        6 => [255, 0, 0],
        7 => [255, 255, 0],
        8 => [255, 255, 255],
        9 => [0, 0, 128],
        10 => [0, 128, 128],
        11 => [0, 128, 0],
        12 => [128, 0, 128],
        13 => [128, 0, 0],
        14 => [128, 128, 0],
        15 => [128, 128, 128],
        16 => [192, 192, 192],
        _ => return None,
    })
}

/// A color of four bytes; the fourth says "automatic".
fn color(b: &[u8]) -> Option<[u8; 3]> {
    match b {
        [r, g, b, 0, ..] => Some([*r, *g, *b]),
        _ => None,
    }
}

/// Percent of black a shading pattern of Word stands for.
fn pattern_percent(pattern: u16) -> u32 {
    match pattern {
        0 => 0,
        1 => 100,
        2 => 5,
        3 => 10,
        4 => 20,
        5 => 25,
        6 => 30,
        7 => 40,
        8 => 50,
        9 => 60,
        10 => 70,
        11 => 75,
        12 => 80,
        13 => 90,
        14..=25 => 30,
        _ => 0,
    }
}

fn mix(pattern: u16, fore: Option<[u8; 3]>, back: Option<[u8; 3]>) -> Option<[u8; 3]> {
    let percent = pattern_percent(pattern);
    if percent == 0 {
        return back;
    }
    let (f, b) = (fore.unwrap_or([0; 3]), back.unwrap_or([255; 3]));
    let part = |i: usize| ((u32::from(f[i]) * percent + u32::from(b[i]) * (100 - percent)) / 100) as u8;
    Some([part(0), part(1), part(2)])
}

/// Shading in 16 bits: fore color, back color, pattern.
fn old_shading(v: u16) -> Option<[u8; 3]> {
    mix(v >> 10, palette((v & 31) as u8), palette((v >> 5 & 31) as u8))
}

/// Shading in 10 bytes.
fn new_shading(b: &[u8]) -> Option<[u8; 3]> {
    mix(u16_at(b, 8)?, color(b.get(..4)?), color(b.get(4..8)?))
}

/// A border of four bytes (Word 97) or two (Word 6).
fn old_line(b: &[u8]) -> Option<CellLine> {
    if b.len() >= 4 {
        return match (b[0], b[1]) {
            (_, 255) => None,
            (_, 0) => Some(CellLine::None),
            (_, 3) => Some(CellLine::Double),
            (w, _) if w >= 12 => Some(CellLine::Thick),
            _ => Some(CellLine::Single),
        };
    }
    let v = u16_at(b, 0)?;
    Some(match (v & 7, v >> 3 & 3) {
        (_, 0) | (0, _) => CellLine::None,
        (_, 3) => CellLine::Double,
        (w, _) if w >= 2 && v >> 3 & 3 == 2 || w >= 3 => CellLine::Thick,
        _ => CellLine::Single,
    })
}

impl Chars {
    /// Apply properties; `style` is what the paragraph's style says, for "the opposite of it".
    fn apply(&mut self, props: Props, style: &CharFormat, word: &Word) {
        for (op, v) in props {
            let byte = v.first().copied().unwrap_or(0);
            let toggles = match op {
                0x0835 => attr::BOLD,
                0x0836 => attr::ITALIC,
                0x0837 | 0x2A53 | 0x0800 => attr::STRIKEOUT,
                0x0838 => attr::OUTLINE,
                0x0839 => attr::SHADOW,
                0x083A => attr::SMALL_CAPS,
                0x083B => attr::CAPS,
                0x083C => attr::HIDDEN,
                0x0801 => attr::REDLINE,
                _ => 0,
            };
            if toggles != 0 {
                let on = match byte {
                    0 => false,
                    1 => true,
                    128 => style.has(toggles),
                    129 => !style.has(toggles),
                    _ => continue,
                };
                self.format.set(toggles, on);
                continue;
            }
            match op {
                0x2A3E => {
                    self.format.set(attr::UNDERLINE, !matches!(byte, 0 | 3));
                    self.format.set(attr::DOUBLE_UNDERLINE, byte == 3);
                }
                0x4A43 => self.format.size = half_points(u16_at(v, 0).map_or(byte.into(), u32::from)),
                0x4A4F => self.format.font = u16_at(v, 0).and_then(|n| word.fonts.get(usize::from(n))).cloned(),
                0x2A42 => self.format.color = palette(byte).filter(|c| *c != [0; 3]),
                0x6870 => self.format.color = color(v).filter(|c| *c != [0; 3]),
                0x2A0C => self.format.highlight = palette(byte),
                0xCA71 => self.format.highlight = new_shading(v).filter(|c| *c != [255; 3]),
                0x4866 => self.format.highlight = old_shading(u16_at(v, 0).unwrap_or(0)).filter(|c| *c != [255; 3]),
                0x2A48 => {
                    self.format.set(attr::SUPERSCRIPT, byte == 1);
                    self.format.set(attr::SUBSCRIPT, byte == 2);
                }
                // Raised or lowered by half points: shown as the nearest attribute.
                0x4845 => {
                    let n = i16_at(v, 0).unwrap_or(0);
                    self.format.set(attr::SUPERSCRIPT, n > 2);
                    self.format.set(attr::SUBSCRIPT, n < -2);
                }
                0x4A30 => {
                    if let Some(n) = u16_at(v, 0).filter(|&n| n != 10) {
                        word.style_characters(n, &mut self.format, 0);
                    }
                }
                0x2A33 => self.format = style.clone(),
                0x0855 => self.special = byte != 0,
                0x0806 => self.data = byte != 0,
                0x6A03 => self.picture = u32_at(v, 0),
                0x6A09 if v.len() >= 3 => {
                    let letter = if v.len() >= 4 { u16_at(v, 2) } else { v.get(2).map(|&b| b.into()) };
                    self.symbol = u16_at(v, 0).zip(letter);
                }
                _ => {}
            }
        }
    }
}

fn half_points(n: u32) -> Option<u32> {
    (2..=3276).contains(&n).then(|| n * 25)
}

impl Para {
    fn apply(&mut self, props: Props, word: &Word) {
        for (op, v) in props {
            let byte = v.first().copied().unwrap_or(0);
            let on = byte != 0;
            let length = i16_at(v, 0).unwrap_or(0);
            let f = &mut self.format;
            match op {
                0x2403 | 0x2461 => {
                    f.justify = match byte {
                        1 => Justification::Center,
                        2 => Justification::Right,
                        3 => Justification::Full,
                        4 => Justification::All,
                        _ => Justification::Left,
                    }
                }
                0x2405 => f.keep_lines = on,
                0x2406 => f.keep_next = on,
                0x2407 => f.page_break_before = on,
                0x840E | 0x845D => f.right = wpu(length),
                0x840F | 0x845E => f.left = wpu(length),
                0x8411 | 0x8460 => f.first = wpu(length),
                0xA413 => f.before = wpu(length.max(0)),
                0xA414 => f.after = wpu(length.max(0)),
                0x6412 => {
                    let times = i16_at(v, 2).unwrap_or(0) != 0;
                    f.line = match length {
                        0 => LineSpacing::Lines(0x1_0000),
                        n if times => LineSpacing::Lines((n.unsigned_abs() * 0x1_0000 / 240).max(0x4000)),
                        n if n < 0 => LineSpacing::Exactly(wpu(-n)),
                        n => LineSpacing::AtLeast(wpu(n)),
                    }
                }
                0xC60D | 0xC615 => change_tabs(&mut f.tabs, v, op == 0xC615),
                0x2416 => self.in_table = on,
                0x2417 => self.row_end = on,
                0x6649 => self.depth = u32_at(v, 0).unwrap_or(0),
                0x244B => self.inner_cell = on,
                0x244C => self.inner_row_end = on,
                0x260A => self.level = byte,
                0x460B => self.list = u16_at(v, 0).unwrap_or(0),
                0x2640 => self.outline = byte,
                0x6424..=0x6427 => f.border = matches!(old_line(v), Some(l) if l != CellLine::None),
                0xC64E..=0xC651 => f.border = v.len() >= 8 && !matches!(v[5], 0 | 255),
                0x442D => f.fill = old_shading(length as u16),
                0xC64D => f.fill = new_shading(v),
                // A list of the old kind (Word 6): a number or bullet with text around it.
                0xC63E => {
                    if let Some(level) = word.old_list(v) {
                        self.old_list = Some((10, level));
                    }
                }
                0x0001 => match (byte, &mut self.old_list) {
                    (0, l) => *l = None,
                    (n, Some((level, _))) => *level = n,
                    _ => {}
                },
                _ => {}
            }
        }
    }
}

/// Tab stops taken away and added.
fn change_tabs(tabs: &mut Vec<Tab>, v: &[u8], with_ranges: bool) {
    let gone = usize::from(v.first().copied().unwrap_or(0));
    let size = if with_ranges { 4 } else { 2 };
    for k in 0..gone {
        let Some(at) = i16_at(v, 1 + 2 * k) else { return };
        let near = if with_ranges { i16_at(v, 1 + 2 * gone + 2 * k).unwrap_or(0).max(25) } else { 25 };
        tabs.retain(|t| (t.at - wpu(at)).abs() > wpu(near));
    }
    let start = 1 + size * gone;
    let new = usize::from(v.get(start).copied().unwrap_or(0));
    for k in 0..new {
        let (Some(at), Some(&kind)) = (i16_at(v, start + 1 + 2 * k), v.get(start + 1 + 2 * new + k)) else { return };
        let align = match kind & 7 {
            0 => TabAlign::Left,
            1 => TabAlign::Center,
            2 => TabAlign::Right,
            3 => TabAlign::Decimal,
            _ => continue,
        };
        let at = wpu(at);
        tabs.retain(|t| t.at != at);
        tabs.push(Tab { at, align, leader: kind >> 3 & 7 != 0 });
    }
    tabs.sort_by_key(|t| t.at);
    tabs.truncate(64);
}

impl File {
    fn open(bytes: &[u8]) -> Result<Self, DocError> {
        // Word 6 files exist without the container.
        let (main, ole) = match Ole::open(bytes) {
            Some(ole) => (ole.stream("WordDocument").ok_or(DocError::NotWord)?, Some(ole)),
            None => (bytes.to_vec(), None),
        };
        let v8 = match u16_at(&main, 0) {
            Some(0xA5EC) => true,
            Some(0xA5DC) => false,
            Some(0xA59B | 0xA59C | 0xA5DB) => return Err(DocError::TooOld),
            _ => return Err(DocError::NotWord),
        };
        let flags = u16_at(&main, 10).ok_or(DocError::Damaged)?;
        if flags & 0x0100 != 0 {
            return Err(DocError::Encrypted);
        }
        let stream = |name: &str| ole.as_ref().and_then(|o| o.stream(name));
        let table = match (v8, flags & 0x0200 != 0) {
            (false, _) => None,
            (_, true) => stream("1Table").or_else(|| stream("0Table")),
            (_, false) => stream("0Table").or_else(|| stream("1Table")),
        };
        if v8 && table.is_none() {
            return Err(DocError::Damaged);
        }
        Ok(Self { main, table: table.unwrap_or_default(), data: stream("Data").unwrap_or_default(), v8 })
    }

    /// The table number `n`; empty if the file has none.
    fn table(&self, n: usize) -> &[u8] {
        self.table_at(n).map_or(&[], |r| &self.tables()[r])
    }

    fn tables(&self) -> &[u8] {
        if self.v8 { &self.table } else { &self.main }
    }

    fn table_at(&self, n: usize) -> Option<std::ops::Range<usize>> {
        let at = if self.v8 {
            if n >= usize::from(u16_at(&self.main, 152)?) {
                return None;
            }
            154 + 8 * n
        } else if n <= PIECES {
            0x58 + 8 * n
        } else {
            // Word 6 has the two tables of endnotes at places of their own.
            match n {
                ENDNOTE_MARKS => 0x1D2,
                ENDNOTE_TEXTS => 0x1DA,
                _ => return None,
            }
        };
        let (start, len) = (index(&self.main, at)?, index(&self.main, at + 4)?);
        let end = start.checked_add(len)?.min(self.tables().len());
        (start < end).then_some(start..end)
    }

    /// The places of a table of places with `size` bytes of data each, and where the data starts.
    fn places(b: &[u8], size: usize) -> (Vec<u32>, usize) {
        let n = b.len().saturating_sub(4) / (4 + size);
        ((0..=n).filter_map(|i| u32_at(b, 4 * i)).collect(), 4 * (n + 1))
    }

    /// Runs of properties from the 512-byte pages that `n` lists.
    fn runs(&self, n: usize, paragraphs: bool) -> Vec<Run> {
        let b = self.table(n);
        let (places, data) = Self::places(b, if self.v8 { 4 } else { 2 });
        let mut pages: Vec<usize> = (0..places.len().saturating_sub(1))
            .filter_map(|i| if self.v8 { index(b, data + 4 * i) } else { u16_at(b, data + 2 * i).map(usize::from) })
            .collect();
        if !self.v8 {
            // The table may name only the first pages; the others follow in a row.
            let (first, count) = if paragraphs { (0x184, 0x188) } else { (0x182, 0x186) };
            let (first, count) = (u16_at(&self.main, first), u16_at(&self.main, count));
            if let (Some(first), Some(count)) = (first, count) {
                let have = pages.len();
                if usize::from(count) > have && first > 0 {
                    pages = (0..usize::from(count)).map(|i| usize::from(first) + i).collect();
                }
            }
        }
        let mut out = Vec::new();
        for page in pages.into_iter().take(self.main.len() / 512 + 1) {
            let Some(start) = page.checked_mul(512).filter(|s| s.checked_add(512).is_some_and(|end| end <= self.main.len())) else { continue };
            let p = &self.main[start..start + 512];
            let count = usize::from(p[511]);
            let entry = match (paragraphs, self.v8) {
                (false, _) => 1,
                (true, true) => 13,
                (true, false) => 7,
            };
            for i in 0..count {
                let (Some(from), Some(to)) = (u32_at(p, 4 * i), u32_at(p, 4 * i + 4)) else { break };
                let Some(&word) = p.get(4 * (count + 1) + entry * i) else { break };
                let at = usize::from(word) * 2;
                let mut run = Run { from, to, style: 0, props: 0..0 };
                if at > 0 && from < to {
                    let mut len = usize::from(p[at]);
                    let mut body = at + 1;
                    if paragraphs {
                        len = if len == 0 {
                            body += 1;
                            usize::from(p.get(at + 1).copied().unwrap_or(0)) * 2
                        } else {
                            len * 2 - 1
                        };
                        run.style = u16_at(p, body).unwrap_or(0);
                        body += 2;
                        len = len.saturating_sub(2);
                    }
                    let end = (body + len).min(511);
                    run.props = start + body.min(end)..start + end;
                }
                out.push(run);
            }
        }
        out.sort_by_key(|r| r.from);
        out
    }
}

fn run_at(runs: &[Run], place: u32) -> Option<&Run> {
    let i = runs.partition_point(|r| r.from <= place);
    runs.get(i.checked_sub(1)?).filter(|r| place < r.to)
}

impl Word {
    fn open(bytes: &[u8]) -> Result<Self, DocError> {
        let f = File::open(bytes)?;
        let parts_at = if f.v8 { 0x4C } else { 0x34 };
        let mut parts = [0u32; 8];
        for (i, p) in parts.iter_mut().enumerate() {
            *p = u32_at(&f.main, parts_at + 4 * i).ok_or(DocError::Damaged)?.min(super::MAX_TEXT as u32);
        }
        let pieces = Self::pieces(&f, parts.iter().map(|&p| u64::from(p)).sum())?;
        let (mut text, mut place, mut prm) = (Vec::new(), Vec::new(), Vec::new());
        for p in &pieces {
            if text.len() > super::MAX_TEXT {
                break;
            }
            let count = p.last.saturating_sub(p.first) as usize;
            let size = if p.wide { 2 } else { 1 };
            let start = p.at as usize;
            let Some(b) = f.main.get(start..) else { continue };
            let count = count.min(b.len() / size);
            // A hole between pieces would shift everything behind it.
            text.resize((p.first as usize).min(super::MAX_TEXT), 0);
            place.resize(text.len(), 0);
            if p.wide {
                text.extend(b.chunks_exact(2).take(count).map(|c| u16::from_le_bytes([c[0], c[1]])));
            } else {
                text.extend(b[..count].iter().map(|&b| match b {
                    0x80..=0x9F => crate::convert::cp1252_to_char(b) as u16,
                    b => b.into(),
                }));
            }
            place.extend((0..count).map(|i| p.at + (i * size) as u32));
            if let Some(r) = &p.prm {
                prm.push((p.first, p.last, r.clone()));
            }
        }
        let (characters, paragraphs) = (f.runs(CHARACTER_PAGES, false), f.runs(PARAGRAPH_PAGES, true));
        let mut w = Self {
            f,
            text,
            place,
            prm,
            characters,
            paragraphs,
            styles: Vec::new(),
            fonts: Vec::new(),
            lists: BTreeMap::new(),
            list_uses: Vec::new(),
            parts,
            counters: Default::default(),
            blips: Vec::new(),
            emitted: Default::default(),
            cells: Default::default(),
            pictures: Default::default(),
        };
        w.fonts = w.read_fonts();
        w.styles = w.read_styles();
        w.read_lists();
        w.read_blips();
        Ok(w)
    }

    fn pieces(f: &File, all: u64) -> Result<Vec<Piece>, DocError> {
        let Some(at) = f.table_at(PIECES) else {
            // Word 6, saved in one go.
            let (from, to) = (u32_at(&f.main, 24), u32_at(&f.main, 28));
            let (Some(from), Some(to)) = (from, to) else { return Err(DocError::Damaged) };
            let last = to.saturating_sub(from).min(u32::try_from(all + 1).unwrap_or(u32::MAX));
            return Ok(vec![Piece { first: 0, last, at: from, wide: false, prm: None }]);
        };
        let (base, b) = (at.start, &f.tables()[at]);
        let mut extra = Vec::new();
        let mut i = 0;
        while b.get(i) == Some(&1) {
            let len = usize::from(u16_at(b, i + 1).ok_or(DocError::Damaged)?);
            extra.push(i + 3..(i + 3 + len).min(b.len()));
            i += 3 + len;
        }
        if b.get(i) != Some(&2) {
            return Err(DocError::Damaged);
        }
        let len = index(b, i + 1).ok_or(DocError::Damaged)?;
        let list = b.get(i + 5..).ok_or(DocError::Damaged)?;
        let list = &list[..len.min(list.len())];
        let (places, data) = File::places(list, 8);
        let mut out = Vec::new();
        for (k, w) in places.windows(2).enumerate() {
            let (Some(at), Some(prm)) = (u32_at(list, data + 8 * k + 2), u16_at(list, data + 8 * k + 6)) else { break };
            if w[1] <= w[0] {
                continue;
            }
            let (at, wide) = match (f.v8, at & 0x4000_0000 != 0) {
                (true, true) => ((at & 0x3FFF_FFFF) / 2, false),
                (true, false) => (at, true),
                (false, _) => (at, false),
            };
            // An odd number names a list of properties; an even one is a single property, mostly of no weight.
            let prm = (prm & 1 != 0).then(|| extra.get(usize::from(prm >> 1)).cloned()).flatten();
            let prm = prm.filter(|_| f.v8).map(|r| base + r.start..base + r.end);
            out.push(Piece { first: w[0], last: w[1], at, wide, prm });
        }
        Ok(out)
    }

    fn props<'a>(&self, b: &'a [u8]) -> Props<'a> {
        Props { b, v8: self.f.v8 }
    }

    // ------------------------------------------------------- styles and fonts

    fn read_fonts(&self) -> Vec<Rc<str>> {
        let b = self.f.table(FONTS);
        let mut out: Vec<Rc<str>> = Vec::new();
        let mut at = if self.f.v8 { 4 } else { 2 };
        while let Some(&len) = b.get(at) {
            let Some(font) = b.get(at + 1..(at + 1 + usize::from(len)).min(b.len())) else { break };
            let name = if self.f.v8 {
                let units: Vec<u16> = font.get(39..).unwrap_or(&[]).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
                String::from_utf16_lossy(&units[..end])
            } else {
                let name = font.get(5..).unwrap_or(&[]);
                name.iter().take_while(|&&c| c != 0).map(|&c| crate::convert::cp1252_to_char(c)).collect()
            };
            out.push(if name.is_empty() { "Times New Roman".into() } else { name.as_str().into() });
            at += 1 + usize::from(len);
            if len == 0 || out.len() > 4000 {
                break;
            }
        }
        out
    }

    fn read_styles(&self) -> Vec<Style> {
        let b = self.f.table(STYLES);
        let mut out = Vec::new();
        let (Some(head), Some(count), Some(base)) = (u16_at(b, 0), u16_at(b, 2), u16_at(b, 4)) else { return out };
        let mut at = 2 + usize::from(head);
        for _ in 0..count.min(4095) {
            let Some(len) = u16_at(b, at).map(usize::from) else { break };
            at += 2;
            let Some(s) = b.get(at..(at + len).min(b.len())) else { break };
            at += len;
            if !self.f.v8 && len & 1 == 1 {
                at += 1;
            }
            out.push(self.read_style(s, base.into()).unwrap_or_default());
        }
        out
    }

    fn read_style(&self, s: &[u8], base: usize) -> Option<Style> {
        let (kind, count) = (u16_at(s, 2)?, u16_at(s, 4)? & 15);
        let mut style = Style { base: kind >> 4, is_paragraph: kind & 15 == 1, ..Style::default() };
        let mut at = if self.f.v8 {
            let n = usize::from(u16_at(s, base)?);
            let name = s.get(base + 2..base + 2 + 2 * n)?;
            style.name = String::from_utf16_lossy(&name.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>());
            base + 2 + 2 * n + 2
        } else {
            let n = usize::from(*s.get(base)?);
            style.name = s.get(base + 1..base + 1 + n)?.iter().map(|&c| crate::convert::cp1252_to_char(c)).collect();
            base + 1 + n + 1
        };
        for k in 0..count {
            at += at & 1;
            let Some(len) = u16_at(s, at).map(usize::from) else { break };
            let body = s.get(at + 2..(at + 2 + len).min(s.len()))?;
            at += 2 + len;
            match (style.is_paragraph, k) {
                (true, 0) => style.paragraph = body.get(2..).unwrap_or(&[]).to_vec(),
                (true, 1) | (false, 0) if kind & 15 <= 2 => style.character = body.to_vec(),
                _ => {}
            }
        }
        Some(style)
    }

    /// The styles from the plainest down to `n`.
    fn style_line(&self, n: u16) -> Vec<&Style> {
        let mut out = Vec::new();
        let mut at = n;
        while let Some(s) = self.styles.get(usize::from(at)) {
            out.push(s);
            if s.base == 0x0FFF || s.base == at || out.len() > 20 {
                break;
            }
            at = s.base;
        }
        out.reverse();
        out
    }

    fn style_characters(&self, n: u16, format: &mut CharFormat, depth: usize) {
        if depth > 2 {
            return;
        }
        for s in self.style_line(n) {
            let before = format.clone();
            let mut c = Chars { format: format.clone(), ..Chars::default() };
            // In a style, "the opposite" is that of the style it is based on.
            let props: Vec<_> = self.props(&s.character).filter(|(op, _)| *op != 0x4A30).collect();
            for (op, v) in props {
                c.apply_one(op, v, &before, self);
            }
            *format = c.format;
        }
    }

    fn paragraph(&self, run: Option<&Run>) -> Para {
        let mut p = Para { style: run.map_or(0, |r| r.style), ..Para::default() };
        for s in self.style_line(p.style) {
            p.apply(self.props(&s.paragraph), self);
        }
        if let Some(r) = run {
            p.apply(self.props(&self.f.main[r.props.clone()]), self);
        }
        p
    }

    fn characters(&self, style: &CharFormat, at: usize) -> Chars {
        let mut c = Chars { format: style.clone(), ..Chars::default() };
        if let Some(r) = self.place.get(at).and_then(|&p| run_at(&self.characters, p)) {
            c.apply(self.props(&self.f.main[r.props.clone()]), style, self);
        }
        let cp = at as u32;
        let piece = self.prm.partition_point(|(from, _, _)| *from <= cp).checked_sub(1).map(|i| &self.prm[i]);
        if let Some((_, _, r)) = piece.filter(|p| cp < p.1) {
            c.apply(self.props(&self.f.tables()[r.clone()]), style, self);
        }
        c
    }

    // ------------------------------------------------------------------ lists

    /// One level of a list, and how many bytes it takes.
    fn read_level(&self, b: &[u8]) -> Option<(Level, usize)> {
        let (characters, paragraphs) = (usize::from(*b.get(24)?), usize::from(*b.get(25)?));
        let p = b.get(28..28 + paragraphs)?;
        let c = b.get(28 + paragraphs..28 + paragraphs + characters)?;
        let text = 28 + paragraphs + characters;
        let n = usize::from(u16_at(b, text)?);
        let units: Vec<u16> = b.get(text + 2..text + 2 + 2 * n)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let kind = Kind::from_nfc(b[4]);
        let mut chars = Chars::default();
        chars.apply(self.props(c), &CharFormat::default(), self);
        let font = chars.format.font.clone().unwrap_or_else(|| "".into());
        let template = units
            .iter()
            .take(super::MAX_NUMBER)
            .map(|&u| match u {
                0..=8 => char::from(u as u8 + 1),
                u => {
                    let c = char::from_u32(u.into()).unwrap_or('•');
                    if kind == Kind::Bullet { symbol(&font, c) } else { c }
                }
            })
            .collect();
        if kind == Kind::Bullet {
            // The letter is now one of any font.
            chars.format.font = None;
        }
        let mut para = Para { format: ParagraphFormat { left: i32::MIN, first: i32::MIN, ..Default::default() }, ..Para::default() };
        para.apply(self.props(p), self);
        let given = |v: i32| (v != i32::MIN).then_some(v);
        let level = Level {
            start: u32_at(b, 0)?.min(32_767),
            kind,
            template,
            format: chars.format,
            left: given(para.format.left),
            first: given(para.format.first),
            no_tab: b[15] != 0,
        };
        Some((level, text + 2 + 2 * n))
    }

    fn read_lists(&mut self) {
        let Some(at) = self.f.table_at(LISTS).filter(|_| self.f.v8) else { return };
        let b = self.f.table[at.start..].to_vec();
        let count = usize::from(u16_at(&b, 0).unwrap_or(0));
        // The levels of all lists follow the table, which does not count them in its length.
        let mut level_at = 2 + 28 * count;
        for k in 0..count {
            let (Some(id), Some(&flags)) = (u32_at(&b, 2 + 28 * k), b.get(2 + 28 * k + 26)) else { break };
            let mut levels = Vec::new();
            for _ in 0..if flags & 1 != 0 { 1 } else { 9 } {
                let Some((level, len)) = b.get(level_at..).and_then(|b| self.read_level(b)) else { break };
                level_at += len;
                levels.push(level);
            }
            self.lists.insert(id, ListLevels { levels });
        }
        let Some(at) = self.f.table_at(LIST_USES) else { return };
        let b = self.f.table[at.start..].to_vec();
        let count = index(&b, 0).unwrap_or(0).min(65_535).min(b.len() / 16);
        let mut more = 4 + 16 * count;
        for k in 0..count {
            let (Some(id), Some(&changed)) = (u32_at(&b, 4 + 16 * k), b.get(4 + 16 * k + 12)) else { break };
            let mut levels = BTreeMap::new();
            if more < b.len() {
                more += 4;
            }
            for _ in 0..changed {
                let (Some(start), Some(flags)) = (u32_at(&b, more), u32_at(&b, more + 4)) else { break };
                more += 8;
                let n = (flags & 15) as usize;
                let old = self.lists.get(&id).and_then(|l| l.levels.get(n)).cloned().unwrap_or_default();
                let mut level = Level { start: if flags & 0x10 != 0 { start } else { old.start }, ..old };
                if flags & 0x20 != 0 {
                    let Some((own, len)) = b.get(more..).and_then(|b| self.read_level(b)) else { break };
                    more += len;
                    level = own;
                }
                levels.insert(n, level);
            }
            self.list_uses.push((id, levels));
        }
    }

    /// A number or bullet as Word 6 describes it in the paragraph itself.
    fn old_list(&self, v: &[u8]) -> Option<Level> {
        let (nfc, before, after) = (*v.first()?, usize::from(*v.get(1)?), usize::from(*v.get(2)?));
        let start = u16_at(v, 10)?;
        let text: Vec<char> = if self.f.v8 {
            v.get(20..)?.chunks_exact(2).map(|c| char::from_u32(u16::from_le_bytes([c[0], c[1]]).into()).unwrap_or(' ')).collect()
        } else {
            v.get(20..)?.iter().map(|&b| crate::convert::cp1252_to_char(b)).collect()
        };
        let font = u16_at(v, 6).and_then(|n| self.fonts.get(usize::from(n))).cloned().unwrap_or_else(|| "".into());
        let part = |r: std::ops::Range<usize>| text.get(r.start.min(text.len())..r.end.min(text.len())).unwrap_or(&[]).iter();
        let end = before.saturating_add(after);
        Some(Level {
            start: start.into(),
            kind: Kind::from_nfc(nfc),
            template: part(0..before).map(|&c| symbol(&font, c)).chain(['\u{1}']).chain(part(before..end.max(before)).copied()).collect(),
            ..Level::default()
        })
    }

    /// The marker of a paragraph, which is counted by this.
    fn marker(&self, p: &mut Para, style: &CharFormat) -> Option<Marker> {
        if let Some((kind, level)) = &p.old_list {
            let bullet = *kind == 11;
            let mut level = level.clone();
            if bullet {
                level.kind = Kind::None;
            }
            let n = if (1..=9).contains(kind) { usize::from(*kind) - 1 } else { 0 };
            let levels: Vec<Level> = vec![level.clone(); n + 1];
            let text = self.counters.borrow_mut().next(u32::MAX, n, &levels);
            return Some(Marker { text, format: style.clone(), level: n as u8, bullet });
        }
        let (id, changed) = self.list_uses.get(usize::from(p.list).checked_sub(1)?)?;
        let n = usize::from(p.level.min(8));
        let mut levels = self.lists.get(id)?.levels.clone();
        for (&n, l) in changed {
            if let Some(slot) = levels.get_mut(n) {
                *slot = l.clone();
            }
        }
        let level = levels.get(n)?.clone();
        let text = self.counters.borrow_mut().next(*id, n, &levels);
        if text.is_empty() {
            return None;
        }
        let mut format = CharFormat { attributes: level.format.attributes, ..style.clone() };
        format.font = level.format.font.clone().or(format.font);
        format.size = level.format.size.or(format.size);
        format.color = level.format.color.or(format.color);
        Some(Marker { text, format, level: n as u8, bullet: level.kind == Kind::Bullet })
    }

    /// Indents of the list level, below those of the paragraph itself.
    fn list_indents(&self, run: Option<&Run>) -> Para {
        let mut p = self.paragraph(run);
        let Some((id, changed)) = usize::from(p.list).checked_sub(1).and_then(|n| self.list_uses.get(n)) else { return p };
        let n = usize::from(p.level.min(8));
        let level = changed.get(&n).or_else(|| self.lists.get(id).and_then(|l| l.levels.get(n)));
        let Some(level) = level else { return p };
        let own = run.map(|r| self.props(&self.f.main[r.props.clone()]).map(|(op, _)| op).collect::<Vec<_>>());
        let has = |ops: [u16; 2]| own.as_ref().is_some_and(|o| o.iter().any(|x| ops.contains(x)));
        if let Some(left) = level.left.filter(|_| !has([0x840F, 0x845E])) {
            p.format.left = left;
        }
        if let Some(first) = level.first.filter(|_| !has([0x8411, 0x8460])) {
            p.format.first = first;
        }
        p
    }

    // ------------------------------------------------------------------- text

    /// Blocks of the characters `[from, to)`.
    fn blocks(&self, from: usize, to: usize, depth: usize, shapes: &Shapes) -> Vec<Block> {
        let mut out = Vec::new();
        let to = to.min(self.text.len());
        if depth > MAX_DEPTH || self.emitted.get() > super::MAX_TEXT {
            return out;
        }
        let mut table: Option<TableBuilder> = None;
        let mut row: Vec<Vec<Block>> = Vec::new();
        let mut cell: Vec<Block> = Vec::new();
        // An open field can go over paragraphs.
        let mut fields: Vec<OpenField> = Vec::new();
        let mut at = from;
        while at < to && self.emitted.get() <= super::MAX_TEXT {
            let end = (at..to).find(|&i| matches!(self.text[i], 0x0D | 0x07 | 0x0C)).unwrap_or(to);
            let mark = self.text.get(end).copied().filter(|_| end < to);
            let run = self.place.get(end.min(self.text.len() - 1)).and_then(|&p| run_at(&self.paragraphs, p));
            let mut para = self.list_indents(run);
            if para.in_table && para.row_end && mark == Some(0x07) {
                // The end of a row: its properties describe the cells.
                let full = self.cells.get() > super::MAX_CELLS;
                let info = if full { RowInfo::default() } else { self.row_info(run) };
                self.cells.set(self.cells.get() + info.cells.len());
                table.get_or_insert_with(TableBuilder::default).add(std::mem::take(&mut row), info);
                cell.clear();
                at = end + 1;
                continue;
            }
            if !para.in_table {
                if let Some(t) = table.take() {
                    row.clear();
                    cell.clear();
                    out.push(Block::Table(t.finish()));
                }
            }
            let p = self.one_paragraph(at, end, &mut para, depth, shapes, &mut fields);
            self.emitted.set(self.emitted.get() + end - at + super::PARAGRAPH_WEIGHT);
            let page_break = mark == Some(0x0C);
            if para.in_table {
                table.get_or_insert_with(TableBuilder::default);
                cell.push(Block::Paragraph(p));
                if mark == Some(0x07) {
                    row.push(std::mem::take(&mut cell));
                }
            } else {
                let mut p = p;
                if page_break {
                    p.content.push(Inline::PageBreak);
                }
                out.push(Block::Paragraph(p));
            }
            at = end + 1;
        }
        if let Some(t) = table {
            out.push(Block::Table(t.finish()));
        }
        out
    }

    fn one_paragraph(
        &self,
        from: usize,
        to: usize,
        para: &mut Para,
        depth: usize,
        shapes: &Shapes,
        fields: &mut Vec<OpenField>,
    ) -> Paragraph {
        let mut style = CharFormat::default();
        self.style_characters(para.style, &mut style, 0);
        let mark = self.characters(&style, to.min(self.text.len().saturating_sub(1))).format;
        let marker = self.marker(para, &mark);
        let name = self.styles.get(usize::from(para.style)).map(|s| s.name.as_str()).unwrap_or("");
        let heading = heading_level(name).or((para.outline < 9).then(|| para.outline + 1)).filter(|_| para.style != 0);
        let mut line = Line { out: Vec::new(), fields };
        let mut i = from;
        let mut run_end = from;
        let mut chars = Chars::default();
        while i < to {
            if i >= run_end {
                chars = self.characters(&style, i);
                // Properties hold to the end of the run and of the piece; places grow by 1 or 2 inside both.
                let place = self.place[i];
                let last = run_at(&self.characters, place).map_or(u32::MAX, |r| r.to);
                let step = self.place.get(i + 1).map_or(1, |&p| p.wrapping_sub(place));
                run_end = i + 1;
                while run_end < to
                    && matches!(step, 1 | 2)
                    && self.place[run_end] == self.place[run_end - 1].wrapping_add(step)
                    && self.place[run_end] < last
                {
                    run_end += 1;
                }
            }
            shapes.bookmarks_at(i, &mut line);
            let c = self.text[i];
            self.one_character(c, i, &chars, &mut line, depth, shapes);
            i += 1;
        }
        shapes.bookmarks_at(to, &mut line);
        if let Some(Inline::Tab) = line.out.first().filter(|_| marker.is_some() && para.old_list.is_some()) {
            line.out.remove(0);
        }
        Paragraph {
            format: para.format.clone(),
            heading,
            style: (para.style != 0 && !name.is_empty()).then(|| name.into()),
            marker,
            content: line.out,
        }
    }

    fn one_character(&self, c: u16, at: usize, chars: &Chars, line: &mut Line, depth: usize, shapes: &Shapes) {
        let f = &chars.format;
        if let (Some((font, letter)), true) = (chars.symbol, chars.special || c == 0x28) {
            let name = self.fonts.get(usize::from(font)).cloned().unwrap_or_else(|| "Symbol".into());
            let letter = symbol(&name, char::from_u32(letter.into()).unwrap_or('•'));
            return line.letter(letter, f);
        }
        match c {
            0x13 if chars.special => line.fields.push(OpenField::default()),
            0x14 if chars.special => line.field_result(),
            0x15 if chars.special => line.field_end(f),
            0x01 if chars.special => {
                if let Some(p) = chars.picture.filter(|_| !chars.data).and_then(|at| self.picture(at)) {
                    line.push(Inline::Picture(p));
                }
            }
            0x02 if chars.special => {
                let cp = at as u32;
                for (marks, end) in [(&shapes.footnotes, false), (&shapes.endnotes, true)] {
                    if let Some((from, to)) = text_at(marks, cp) {
                        let blocks = self.blocks(from, to, depth + 1, &Shapes::default());
                        line.push(Inline::Note { end, blocks: without_note_number(blocks) });
                    }
                }
            }
            0x05 if chars.special => {
                if let Some((from, to)) = text_at(&shapes.comments, at as u32) {
                    line.push(Inline::Comment(self.blocks(from, to, depth + 1, &Shapes::default())));
                }
            }
            0x08 if chars.special || !self.f.v8 => {
                let first = shapes.drawings.partition_point(|s| s.at < at as u32);
                if let Some(shape) = shapes.drawings.get(first).filter(|s| s.at == at as u32) {
                    if let Some(p) = shape.picture.and_then(|n| self.blip(n)) {
                        line.push(Inline::Picture(Picture {
                            data: p,
                            width: shape.width,
                            height: shape.height,
                            in_line: false,
                        }));
                    } else if let Some((from, to)) = shape.text {
                        let blocks = self.blocks(from, to, depth + 1, &Shapes::default());
                        line.push(Inline::TextBox(TextBox { blocks, width: shape.width, height: 0, border: true }));
                    }
                }
            }
            0x09 => line.push(Inline::Tab),
            0x0B => line.push(Inline::LineBreak),
            0x0E => line.push(Inline::ColumnBreak),
            0x1E => line.push(Inline::HardHyphen),
            0x1F => line.push(Inline::SoftHyphen),
            0..=0x1F => {}
            0xD800..=0xDBFF => {
                let low = self.text.get(at + 1).copied().unwrap_or(0);
                if let Some(Ok(c)) = char::decode_utf16([c, low]).next() {
                    line.letter(c, f);
                }
            }
            0xDC00..=0xDFFF => {}
            0xF020..=0xF0FF => {
                let font = f.font.clone().unwrap_or_else(|| "Symbol".into());
                line.letter(symbol(&font, char::from_u32(c.into()).unwrap_or('•')), f);
            }
            _ => {
                let c = char::from_u32(c.into()).unwrap_or('\u{FFFD}');
                match &f.font {
                    Some(font) if font.starts_with("Symbol") || font.starts_with("Wingdings") => {
                        line.letter(symbol(font, c), f);
                    }
                    _ => line.letter(c, f),
                }
            }
        }
    }

    // ----------------------------------------------------------------- tables

    fn row_info(&self, run: Option<&Run>) -> RowInfo {
        let mut info = RowInfo::default();
        let Some(r) = run else { return info };
        for (op, v) in self.props(&self.f.main[r.props.clone()]) {
            self.row_property(&mut info, op, v);
        }
        info
    }

    fn row_property(&self, info: &mut RowInfo, op: u16, v: &[u8]) {
        match op {
            0x3404 => info.header = v.first().is_some_and(|&b| b != 0),
            0x5400 | 0x548A => info.centered = u16_at(v, 0) == Some(1),
            0x9602 => info.gap = wpu(i16_at(v, 0).unwrap_or(0)),
            0x9601 => {
                // The text of the first cell starts at this place, not its edge.
                let shift = wpu(i16_at(v, 0).unwrap_or(0)) - info.edges.first().copied().unwrap_or(0) - info.gap;
                info.edges.iter_mut().for_each(|e| *e += shift);
            }
            0xD605 => {
                let size = if self.f.v8 { 4 } else { 2 };
                for (slot, b) in info.lines.iter_mut().zip(v.chunks_exact(size)) {
                    *slot = old_line(b);
                }
            }
            0xD613 => {
                for (slot, b) in info.lines.iter_mut().zip(v.chunks_exact(8)) {
                    *slot = old_line(&[b[4], b[5], 0, 0]);
                }
            }
            0xD608 => {
                let n = usize::from(v.first().copied().unwrap_or(0)).min(64);
                info.edges = (0..=n).filter_map(|i| i16_at(v, 1 + 2 * i)).map(wpu).collect();
                let (size, line) = if self.f.v8 { (20, 4) } else { (10, 2) };
                let start = 1 + 2 * (n + 1);
                info.cells = (0..n)
                    .map(|i| {
                        let Some(c) = v.get(start + size * i..start + size * (i + 1)) else { return CellInfo::default() };
                        let bits = u16_at(c, 0).unwrap_or(0);
                        let first = if self.f.v8 { 4 } else { 2 };
                        let edge = |k: usize| old_line(&c[first + line * k..first + line * (k + 1)]);
                        CellInfo {
                            joined_left: bits & 3 == 2,
                            joined_up: self.f.v8 && bits >> 5 & 3 == 1,
                            vertical: if self.f.v8 { (bits >> 7 & 3) as u8 } else { 0 },
                            lines: [edge(0), edge(1), edge(2), edge(3)],
                            fill: None,
                        }
                    })
                    .collect();
            }
            0xD609 => {
                for (c, b) in info.cells.iter_mut().zip(v.chunks_exact(2)) {
                    c.fill = u16_at(b, 0).and_then(old_shading);
                }
            }
            // Colors of later versions, for cells 1 to 22, 23 to 44 and on.
            0xD612 | 0xD616 | 0xD60C => {
                let skip = match op {
                    0xD612 => 0,
                    0xD616 => 22,
                    _ => 44,
                };
                for (c, b) in info.cells.iter_mut().skip(skip).zip(v.chunks_exact(10)) {
                    c.fill = new_shading(b);
                }
            }
            // Lines of a range of cells: first, last, which sides, line.
            0xD620 | 0xD62F if v.len() >= 7 => {
                let line = if op == 0xD620 { old_line(&v[3..]) } else { v.get(7..9).and_then(|b| old_line(&[b[0], b[1], 0, 0])) };
                let range = usize::from(v[0])..usize::from(v[1]).min(info.cells.len());
                for c in info.cells.get_mut(range).unwrap_or(&mut []) {
                    for side in 0..4 {
                        if v[2] & 1 << side != 0 {
                            c.lines[side] = line;
                        }
                    }
                }
            }
            0xD62B if v.len() >= 2 => {
                if let Some(c) = info.cells.get_mut(usize::from(v[0])) {
                    c.joined_up = v[1] == 1;
                }
            }
            0xD62C if v.len() >= 3 => {
                let range = usize::from(v[0])..usize::from(v[1]).min(info.cells.len());
                for c in info.cells.get_mut(range).unwrap_or(&mut []) {
                    c.vertical = v[2];
                }
            }
            _ => {}
        }
    }

    // --------------------------------------------------------------- pictures

    fn picture(&self, at: u32) -> Option<Picture> {
        if let Some(p) = self.pictures.borrow().get(&at) {
            return p.clone();
        }
        let p = self.read_picture(at);
        self.pictures.borrow_mut().insert(at, p.clone());
        p
    }

    fn read_picture(&self, at: u32) -> Option<Picture> {
        let b = if self.f.v8 { &self.f.data } else { &self.f.main };
        let b = b.get(at as usize..)?;
        let (len, head) = (index(b, 0)?, usize::from(u16_at(b, 4)?));
        let b = &b[..len.min(b.len())];
        let kind = u16_at(b, 6)?;
        let scaled = |goal: usize, scale: usize| {
            let size = i32::from(u16_at(b, goal).unwrap_or(0));
            let scale = i32::from(u16_at(b, scale).unwrap_or(1000)).clamp(1, 10_000);
            wpu(size.saturating_mul(scale) / 1000)
        };
        let (width, height) = (scaled(0x1C, 0x20), scaled(0x1E, 0x22));
        let mut body = b.get(head..)?;
        if kind == 0x66 {
            body = body.get(1 + usize::from(*body.first()?)..)?;
        }
        let data = if kind >= 0x64 { find_blip(body, 0)? } else { metafile(body)? };
        Some(Picture { data, width, height, in_line: true })
    }

    /// Where the pictures of floating shapes are: in the main stream, listed in the drawing data.
    fn read_blips(&mut self) {
        let b = self.f.table(DRAWINGS);
        let mut blips = Vec::new();
        records(b, 0, &mut |kind, _, body| {
            if kind == 0xF007 {
                blips.push((u32_at(body, 20).unwrap_or(0), u32_at(body, 28).unwrap_or(u32::MAX)));
            }
        });
        self.blips = blips;
    }

    fn blip(&self, n: u32) -> Option<PictureData> {
        let &(size, at) = self.blips.get(usize::try_from(n).ok()?.checked_sub(1)?)?;
        let b = self.f.main.get(at as usize..)?;
        find_blip(&b[..(size as usize).min(b.len())], 0)
    }

    /// The shapes beside the text, with their picture or text.
    fn drawings(&self) -> Vec<Shape> {
        let mut pictures = BTreeMap::new();
        let mut last = 0u32;
        records(self.f.table(DRAWINGS), 0, &mut |kind, instance, body| match kind {
            0xF00A => last = u32_at(body, 0).unwrap_or(0),
            0xF00B => {
                for k in 0..usize::from(instance) {
                    let (Some(id), Some(v)) = (u16_at(body, 6 * k), u32_at(body, 6 * k + 2)) else { break };
                    if id & 0x3FFF == 260 {
                        pictures.insert(last, v);
                    }
                }
            }
            _ => {}
        });
        // Texts of boxes, with the number of their shape.
        let start = self.part_start(6);
        let b = self.f.table(BOX_TEXTS);
        let (places, data) = File::places(b, 22);
        let texts: BTreeMap<u32, (usize, usize)> = places
            .windows(2)
            .enumerate()
            .filter_map(|(i, w)| Some((u32_at(b, data + 22 * i + 14)?, (after(start, w[0]), after(start, w[1])))))
            .collect();
        let b = self.f.table(SHAPES);
        let (places, data) = File::places(b, 26);
        let mut shapes: Vec<Shape> = places
            .iter()
            .enumerate()
            .filter_map(|(i, &at)| {
                let o = data + 26 * i;
                let id = u32_at(b, o)?;
                let side = |k: usize| u32_at(b, o + 4 + 4 * k).map(|v| v as i32);
                let (left, top, right, bottom) = (side(0)?, side(1)?, side(2)?, side(3)?);
                Some(Shape {
                    at,
                    picture: pictures.get(&id).copied(),
                    text: texts.get(&id).copied().filter(|(a, b)| a < b),
                    width: wpu(right.saturating_sub(left)).max(0),
                    height: wpu(bottom.saturating_sub(top)).max(0),
                })
            })
            .collect();
        shapes.sort_by_key(|s| s.at);
        shapes
    }

    // ------------------------------------------------------------------ parts

    fn part_start(&self, n: usize) -> usize {
        self.parts[..n].iter().map(|&p| p as usize).sum()
    }

    /// Marks in the text with the text that belongs to each.
    fn notes(&self, marks: usize, size: usize, texts: usize, part: usize) -> Vec<(u32, usize, usize)> {
        let b = self.f.table(marks);
        let (places, _) = File::places(b, size);
        let (ends, _) = File::places(self.f.table(texts), 0);
        let start = self.part_start(part);
        let mut marks: Vec<_> = places
            .iter()
            .take(places.len().saturating_sub(1))
            .zip(ends.windows(2))
            .map(|(&at, w)| (at, after(start, w[0]), after(start, w[1])))
            .collect();
        marks.sort_by_key(|m| m.0);
        marks
    }

    fn bookmarks(&self) -> Vec<(u32, bool, Rc<str>)> {
        let b = self.f.table(BOOKMARK_NAMES);
        let mut names: Vec<String> = Vec::new();
        if self.f.v8 {
            let mut at = 6;
            while let Some(n) = u16_at(b, at).map(usize::from) {
                let Some(s) = b.get(at + 2..at + 2 + 2 * n) else { break };
                names.push(String::from_utf16_lossy(&s.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()));
                at += 2 + 2 * n;
            }
        } else {
            let mut at = 2;
            while let Some(&n) = b.get(at) {
                let Some(s) = b.get(at + 1..at + 1 + usize::from(n)) else { break };
                names.push(s.iter().map(|&c| crate::convert::cp1252_to_char(c)).collect());
                at += 1 + usize::from(n);
            }
        }
        let starts = self.f.table(BOOKMARK_STARTS);
        let (places, data) = File::places(starts, 4);
        let (ends, _) = File::places(self.f.table(BOOKMARK_ENDS), 0);
        let mut out = Vec::new();
        for (i, name) in names.iter().enumerate() {
            // Names that start with an underline are Word's own.
            let (Some(&from), Some(end)) = (places.get(i), u16_at(starts, data + 4 * i)) else { break };
            if let Some(&to) = ends.get(usize::from(end)).filter(|_| !name.starts_with('_')) {
                let name: Rc<str> = name.as_str().into();
                out.push((from, false, name.clone()));
                out.push((to, true, name));
            }
        }
        out.sort_by_key(|b| b.0);
        out
    }

    // --------------------------------------------------------------- sections

    fn flow(&self) -> Flow {
        let body = self.parts[0] as usize;
        let shapes = Shapes {
            footnotes: self.notes(FOOTNOTE_MARKS, 2, FOOTNOTE_TEXTS, 1),
            endnotes: self.notes(ENDNOTE_MARKS, 2, ENDNOTE_TEXTS, 5),
            comments: self.notes(COMMENT_MARKS, if self.f.v8 { 30 } else { 20 }, COMMENT_TEXTS, 4),
            drawings: self.drawings(),
            bookmarks: self.bookmarks(),
        };
        let b = self.f.table(SECTIONS);
        let (places, data) = File::places(b, 12);
        let (headers, _) = File::places(self.f.table(HEADERS), 0);
        let start = self.part_start(2);
        let document = self.f.table(DOCUMENT);
        let both_sides = document.first().is_some_and(|b| b & 1 != 0);
        let mut blocks = Vec::new();
        let count = places.len().saturating_sub(1).max(1);
        let mut heights = [0; 2];
        for n in 0..count {
            let (from, to) = match (places.get(n), places.get(n + 1)) {
                (Some(&a), Some(&b)) => (a as usize, (b as usize).min(body)),
                _ => (0, body),
            };
            let props = index(b, data + 12 * n + 2)
                .filter(|_| places.len() > 1)
                .and_then(|at| {
                    let len = usize::from(u16_at(&self.f.main, at)?);
                    self.f.main.get(at + 2..(at + 2 + len).min(self.f.main.len()))
                })
                .unwrap_or(&[]);
            let mut section = self.section(props, n == 0);
            let story = |k: usize| -> Option<Vec<Block>> {
                let i = 6 + 6 * n + k;
                let (a, b) = (*headers.get(i)? as usize, *headers.get(i + 1)? as usize);
                // Each ends with a paragraph end that is not part of it.
                (a < b).then(|| self.blocks(start.saturating_add(a), start.saturating_add(b - 1), 1, &Shapes::default()))
            };
            let set = |even: usize, odd: usize, first: usize| HeaderSet {
                odd: story(odd),
                even: if both_sides { story(even) } else { None },
                first: if section.title_page { story(first) } else { None },
            };
            let (h, f) = (set(0, 1, 4), set(2, 3, 5));
            (section.headers, section.footers) = (h, f);
            fit_headers(&mut section, &mut heights);
            blocks.push(Block::Section(Box::new(section)));
            let to = if n + 1 == count { body } else { to };
            let mut text = self.blocks(from.min(to), to, 0, &shapes);
            // The mark at the end of a section is a page break only as far as the next one says so.
            if n + 1 < count {
                if let Some(Block::Paragraph(p)) = text.last_mut() {
                    if p.content.last() == Some(&Inline::PageBreak) {
                        p.content.pop();
                    }
                }
            }
            blocks.append(&mut text);
        }
        let widow = document.first().is_some_and(|b| b & 2 != 0);
        let mut style = CharFormat::default();
        self.style_characters(0, &mut style, 0);
        let font = (style.font.unwrap_or_else(|| "Times New Roman".into()), style.size.unwrap_or(500));
        let methods = u16_at(document, 54).unwrap_or(0);
        let method = |shift: u32| note_method((methods >> shift & 15) as u8);
        let note_methods = [method(2), method(6)];
        let mut flow = Flow { font: Some(font), blocks, widow, note_methods, ..Flow::default() };
        flow.balance_columns();
        flow
    }

    fn section(&self, props: &[u8], first: bool) -> Section {
        let mut page = PageLayout { width: 10_200, height: 13_200, left: 1500, right: 1500, top: 1200, bottom: 1200, header_gap: 600, footer_gap: 600 };
        let mut s = Section { new_page: !first, ..Section::default() };
        let (mut columns, mut even, mut gap, mut kind) = (1u16, true, 600, 2u8);
        let (mut widths, mut gaps) = (BTreeMap::new(), BTreeMap::new());
        let (mut restart, mut number, mut gutter) = (false, 1u32, 0);
        for (op, v) in self.props(props) {
            let byte = v.first().copied().unwrap_or(0);
            let length = wpu(i16_at(v, 0).unwrap_or(0));
            let size = wpu(i32::from(u16_at(v, 0).unwrap_or(0)));
            match op {
                0x3009 => kind = byte,
                0x300A => s.title_page = byte != 0,
                0x500B => columns = u16_at(v, 0).unwrap_or(0).saturating_add(1),
                0x900C => gap = size,
                0x3005 => even = byte != 0,
                0xF203 => drop(widths.insert(byte, wpu(i32::from(u16_at(v, 1).unwrap_or(0))))),
                0xF204 => drop(gaps.insert(byte, wpu(i32::from(u16_at(v, 1).unwrap_or(0))))),
                0x300E => {
                    s.page_method = Some(match byte {
                        1 => PageNumberMethod::UpperRoman,
                        2 => PageNumberMethod::LowerRoman,
                        3 => PageNumberMethod::UpperAlpha,
                        4 => PageNumberMethod::LowerAlpha,
                        _ => PageNumberMethod::Arabic,
                    })
                }
                0x3011 => restart = byte != 0,
                0x501C => number = u16_at(v, 0).unwrap_or(1).into(),
                0x7044 => number = u32_at(v, 0).unwrap_or(1),
                0xB01F => page.width = size,
                0xB020 => page.height = size,
                0xB021 => page.left = length,
                0xB022 => page.right = length,
                0x9023 => page.top = length.abs(),
                0x9024 => page.bottom = length.abs(),
                0xB025 => gutter = length,
                // Kept here until the headers are known.
                0xB017 => page.header_gap = length,
                0xB018 => page.footer_gap = length,
                _ => {}
            }
        }
        page.left += gutter;
        s.page = Some(page);
        s.new_page = !first && !matches!(kind, 0 | 1);
        s.first_page = restart.then(|| number.min(32_767) as u16);
        if (2..=24).contains(&columns) {
            let n = columns as u8;
            s.columns = Some(if even || widths.is_empty() {
                ColumnDef::equal(ColumnType::Newspaper, n, gap, 0x1_0000)
            } else {
                let mut specs = Vec::new();
                for i in 0..n {
                    specs.push(ColumnWidthSpec::FixedWpu(widths.get(&i).copied().unwrap_or(1200).max(120)));
                    if i + 1 < n {
                        specs.push(ColumnWidthSpec::FixedWpu(gaps.get(&i).copied().unwrap_or(gap)));
                    }
                }
                ColumnDef { col_type: ColumnType::Newspaper, row_spacing_fp16: 0x1_0000, num_cols: n, specs }
            });
        }
        s
    }
}

/// A place in a part of the text that starts at `start`. Damaged files name any.
fn after(start: usize, place: u32) -> usize {
    start.saturating_add(place as usize)
}

/// From where to where the text goes that belongs to the mark at `at`.
fn text_at(marks: &[(u32, usize, usize)], at: u32) -> Option<(usize, usize)> {
    marks.get(marks.partition_point(|m| m.0 < at)).filter(|m| m.0 == at).map(|m| (m.1, m.2))
}

fn note_method(nfc: u8) -> Option<PageNumberMethod> {
    match nfc {
        1 => Some(PageNumberMethod::UpperRoman),
        2 => Some(PageNumberMethod::LowerRoman),
        3 => Some(PageNumberMethod::UpperAlpha),
        4 => Some(PageNumberMethod::LowerAlpha),
        _ => None,
    }
}

impl Chars {
    fn apply_one(&mut self, op: u16, v: &[u8], style: &CharFormat, word: &Word) {
        // The operand again with its code, in the form of Word 97.
        let mut b = op.to_le_bytes().to_vec();
        if op >> 13 == 6 {
            b.push(v.len().min(255) as u8);
        }
        b.extend_from_slice(v);
        // Word 6 has two sizes that differ: a picture's place and a symbol.
        self.apply(Props { b: &b, v8: true }, style, word);
    }
}

/// Word measures the text from the edge of the paper and lets the header start at a distance of
/// its own; WP starts with the header and puts a space between it and the text.
///
/// `heights` are those of header and footer in the section before, which hold where a section has none.
pub fn fit_headers(s: &mut Section, heights: &mut [i32; 2]) {
    for (set, height) in [&s.headers, &s.footers].into_iter().zip(heights.iter_mut()) {
        if let Some(text) = set.odd.as_ref().or(set.first.as_ref()).or(set.even.as_ref()) {
            let text_lines = Block::plain_text(text);
            let shows = !text_lines.trim().is_empty() || has_field(text);
            *height = if shows { text_lines.lines().count().clamp(1, 100) as i32 * 232 } else { 0 };
        }
    }
    let Some(p) = &mut s.page else { return };
    for (margin, gap, height) in [(&mut p.top, &mut p.header_gap, heights[0]), (&mut p.bottom, &mut p.footer_gap, heights[1])] {
        let edge = (*gap).clamp(300, 6000);
        *gap = 200;
        if height > 0 {
            *gap = (*margin - edge - height).max(0);
            *margin = edge;
        }
    }
}

fn has_field(blocks: &[Block]) -> bool {
    blocks.iter().any(|b| match b {
        Block::Paragraph(p) => p.content.iter().any(|i| matches!(i, Inline::Field(..) | Inline::Picture(_))),
        Block::Table(_) => true,
        Block::Section(_) => false,
    })
}

/// 1 to 9 for the headings of Word, in the languages it stores under their English name too.
pub fn heading_level(name: &str) -> Option<u8> {
    let rest = name.strip_prefix("heading ").or_else(|| name.strip_prefix("Heading "))?;
    rest.trim().parse().ok().filter(|n| (1..=9).contains(n))
}

/// A note begins with its own number and a space; WP makes them itself.
pub fn without_note_number(mut blocks: Vec<Block>) -> Vec<Block> {
    if let Some(Block::Paragraph(p)) = blocks.first_mut() {
        // The number hangs out in Word; in WP it stands in the text.
        if p.format.first < 0 {
            p.format.left = (p.format.left + p.format.first).max(0);
            p.format.first = 0;
        }
        while let Some(Inline::Tab) = p.content.first() {
            p.content.remove(0);
        }
        if let Some(Inline::Text(t, _)) = p.content.first_mut() {
            *t = t.trim_start_matches([' ', '\u{A0}', '\t']).to_string();
            if t.is_empty() {
                p.content.remove(0);
            }
        }
    }
    blocks
}

/// What belongs to marks in the text of the document.
#[derive(Default)]
struct Shapes {
    footnotes: Vec<(u32, usize, usize)>,
    endnotes: Vec<(u32, usize, usize)>,
    comments: Vec<(u32, usize, usize)>,
    drawings: Vec<Shape>,
    bookmarks: Vec<(u32, bool, Rc<str>)>,
}

impl Shapes {
    fn bookmarks_at(&self, at: usize, line: &mut Line) {
        let first = self.bookmarks.partition_point(|b| (b.0 as usize) < at);
        for (_, end, name) in self.bookmarks[first..].iter().take_while(|b| b.0 as usize == at) {
            line.out.push(if *end { Inline::BookmarkEnd(name.clone()) } else { Inline::BookmarkStart(name.clone()) });
        }
    }
}

struct Shape {
    at: u32,
    picture: Option<u32>,
    text: Option<(usize, usize)>,
    width: i32,
    height: i32,
}

#[derive(Debug, Clone, Default)]
pub struct OpenField {
    pub code: String,
    pub in_result: bool,
    /// Takes the place of the result.
    pub replaced: bool,
    pub is_link: bool,
}

/// The content of a paragraph with the fields that are open in it.
struct Line<'a> {
    out: Vec<Inline>,
    fields: &'a mut Vec<OpenField>,
}

impl Line<'_> {
    fn hidden(&self) -> bool {
        self.fields.iter().any(|f| !f.in_result || f.replaced)
    }

    fn push(&mut self, i: Inline) {
        if !self.hidden() {
            self.out.push(i);
        }
    }

    fn letter(&mut self, c: char, f: &CharFormat) {
        if let Some(open) = self.fields.last_mut().filter(|f| !f.in_result) {
            if open.code.len() < 4000 {
                open.code.push(c);
            }
            return;
        }
        if self.hidden() {
            return;
        }
        match self.out.last_mut() {
            Some(Inline::Text(t, last)) if last == f => t.push(c),
            _ => self.out.push(Inline::Text(c.into(), f.clone())),
        }
    }

    fn field_result(&mut self) {
        let Some(mut open) = self.fields.pop() else { return };
        if let Some(target) = link_target(&open.code) {
            open.is_link = true;
            self.push(Inline::LinkStart(target));
        }
        open.in_result = true;
        // Page numbers are put in when the field ends, with the format that the result has.
        open.replaced = field_kind(&open.code).is_some();
        self.fields.push(open);
    }

    fn field_end(&mut self, f: &CharFormat) {
        let Some(open) = self.fields.pop() else { return };
        if open.is_link {
            self.push(Inline::LinkEnd);
        } else if let Some(kind) = field_kind(&open.code) {
            self.push(Inline::Field(kind, f.clone()));
        }
    }
}

/// The fields WP has codes for.
pub fn field_kind(code: &str) -> Option<Field> {
    match code.split_whitespace().next()?.to_ascii_uppercase().as_str() {
        "PAGE" => Some(Field::PageNumber),
        "NUMPAGES" => Some(Field::PageCount),
        _ => None,
    }
}

/// Target of a `HYPERLINK "address" \l "place"` field.
pub fn link_target(code: &str) -> Option<Rc<str>> {
    let rest = code.trim_start();
    if !rest.get(..9)?.eq_ignore_ascii_case("HYPERLINK") {
        return None;
    }
    let mut parts = Vec::new();
    let (mut word, mut quoted) = (String::new(), false);
    for c in rest[9..].chars().chain([' ']) {
        match c {
            '"' | '“' | '”' => quoted = !quoted,
            ' ' if !quoted => {
                if !word.is_empty() {
                    parts.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    let (mut address, mut place) = (String::new(), String::new());
    let mut parts = parts.into_iter();
    while let Some(p) = parts.next() {
        match p.as_str() {
            "\\l" => place = parts.next().unwrap_or_default(),
            "\\o" | "\\t" => drop(parts.next()),
            p if p.starts_with('\\') && p.len() == 2 => {}
            p if address.is_empty() => address = p.replace("\\\\", "\\"),
            _ => {}
        }
    }
    let target = if place.is_empty() { address } else { format!("{address}#{place}") };
    (!target.is_empty()).then(|| target.as_str().into())
}

// ------------------------------------------------------------------ pictures

/// Walk through the records of a drawing ([MS-ODRAW]): kind, instance, content.
fn records(b: &[u8], depth: usize, each: &mut dyn FnMut(u16, u16, &[u8])) {
    let mut at = 0;
    // The container of a document has a byte between the drawings.
    while at + 8 <= b.len() && depth < 12 {
        let (head, kind) = (u16_at(b, at).unwrap_or(0), u16_at(b, at + 2).unwrap_or(0));
        if !(0xF000..=0xF1FF).contains(&kind) {
            at += 1;
            continue;
        }
        let len = index(b, at + 4).unwrap_or(0);
        let end = (at + 8).saturating_add(len).min(b.len());
        let body = &b[at + 8..end];
        each(kind, head >> 4, body);
        if head & 15 == 15 {
            records(body, depth + 1, each);
        }
        at = end;
    }
}

fn find_blip(b: &[u8], depth: usize) -> Option<PictureData> {
    let mut found = None;
    let mut at = 0;
    while at + 8 <= b.len() && found.is_none() && depth < 12 {
        let (head, kind, len) = (u16_at(b, at)?, u16_at(b, at + 2)?, index(b, at + 4)?);
        let end = (at + 8).saturating_add(len).min(b.len());
        let body = &b[at + 8..end];
        found = match kind {
            0xF007 => body.get(36 + usize::from(body.get(33).copied().unwrap_or(0))..).and_then(|b| find_blip(b, depth + 1)),
            0xF01A..=0xF02A => blip_data(kind, head >> 4, body),
            _ if head & 15 == 15 => find_blip(body, depth + 1),
            _ => None,
        };
        at = end;
    }
    found
}

fn blip_data(kind: u16, instance: u16, b: &[u8]) -> Option<PictureData> {
    // A second identifier is there when the last bit of the instance is set (for most kinds).
    let ids = if instance & 1 == 1 { 32 } else { 16 };
    match kind {
        0xF01D | 0xF01E | 0xF01F | 0xF029 | 0xF02A => {
            let image = b.get(ids + 1..)?;
            if kind != 0xF01F {
                return Some(PictureData::File(image.into()));
            }
            dib(image)
        }
        0xF01A | 0xF01B => {
            let head = b.get(ids..)?;
            let packed = *head.get(32)? == 0;
            let body = head.get(34..)?;
            if !packed {
                return metafile(body);
            }
            let mut out = Vec::new();
            use std::io::Read;
            let _ = flate2::read::ZlibDecoder::new(body).take(64 << 20).read_to_end(&mut out);
            metafile(&out)
        }
        _ => None,
    }
}

/// A bitmap without the file header in front of it.
pub fn dib(b: &[u8]) -> Option<PictureData> {
    let head = index(b, 0)?;
    let (bits, compression) = (u16_at(b, 14)?, u32_at(b, 16)?);
    let used = index(b, 32)?;
    let colors = if bits <= 8 { if used == 0 { 1usize << bits } else { used.min(256) } } else { 0 };
    let masks = if compression == 3 && head == 40 { 12 } else { 0 };
    let start = 14usize.checked_add(head)?.checked_add(4 * colors + masks)?;
    let mut out = b"BM".to_vec();
    out.extend((b.len() as u32 + 14).to_le_bytes());
    out.extend([0; 4]);
    out.extend(u32::try_from(start).ok()?.to_le_bytes());
    out.extend_from_slice(b);
    Some(PictureData::File(out.into()))
}

pub fn metafile(b: &[u8]) -> Option<PictureData> {
    crate::graphics::decode_graphic(b).ok().map(|_| PictureData::File(b.into()))
}

// -------------------------------------------------------------------- tables

/// Rows with their own edges, put on one set of columns.
#[derive(Default)]
pub struct TableBuilder {
    rows: Vec<(Vec<Vec<Block>>, RowInfo)>,
}

impl TableBuilder {
    pub fn add(&mut self, cells: Vec<Vec<Block>>, info: RowInfo) {
        self.rows.push((cells, info));
    }

    pub fn finish(self) -> Table {
        // Edges nearer than 1/50 inch are the same.
        let mut edges: Vec<i32> = self.rows.iter().flat_map(|(_, i)| i.edges.iter().copied()).collect();
        edges.sort_unstable();
        edges.dedup_by(|b, a| *b - *a < 24);
        if edges.len() < 2 {
            // No row end said how the cells lie: columns of equal width.
            let n = self.rows.iter().map(|(c, _)| c.len()).max().unwrap_or(0).max(1) as i32;
            edges = (0..=n).map(|i| i * 7800 / n).collect();
        }
        let column = |x: i32| edges.partition_point(|&e| e < x - 23).min(edges.len() - 1);
        let first = self.rows.first().map(|(_, i)| i.clone()).unwrap_or_default();
        let mut table = Table {
            columns: edges.windows(2).map(|w| w[1] - w[0]).collect(),
            rows: Vec::new(),
            // Word lets the lines stand out by the space beside the text; WP does not.
            indent: if (-1..=first.gap + 24).contains(&-edges[0]) { 0 } else { edges[0] },
            centered: first.centered,
            side_margin: (first.gap > 0).then_some(first.gap),
        };
        let last_row = self.rows.len().saturating_sub(1);
        // For every column, where the cell is that goes on downwards: row and index in it.
        let mut open: Vec<Option<(usize, usize)>> = vec![None; table.columns.len()];
        for (r, (cells, info)) in self.rows.into_iter().enumerate() {
            let mut row = Row { header: info.header, cells: Vec::new() };
            let count = cells.len().max(info.cells.len());
            let mut cells = cells.into_iter();
            for k in 0..count {
                let blocks = cells.next().unwrap_or_default();
                let look = info.cells.get(k).cloned().unwrap_or_default();
                let (from, to) = match (info.edges.get(k), info.edges.get(k + 1)) {
                    (Some(&a), Some(&b)) => (column(a), column(b)),
                    _ => (k.min(table.columns.len()), (k + 1).min(table.columns.len())),
                };
                // The text of a cell without room belongs to the one in front of it.
                let more = |c: &mut Cell, mut blocks: Vec<Block>| {
                    if Block::plain_text(&blocks).trim_end().is_empty() {
                        return;
                    }
                    c.blocks.append(&mut blocks);
                };
                if to <= from && !row.cells.is_empty() {
                    row.cells.iter_mut().last().into_iter().for_each(|c| more(c, blocks.clone()));
                    continue;
                }
                let (from, to) = if to <= from { (0, 1) } else { (from, to) };
                if look.joined_left {
                    if let Some(c) = row.cells.last_mut() {
                        c.columns = c.columns.saturating_add((to - from) as u8);
                        more(c, blocks);
                        continue;
                    }
                }
                if look.joined_up {
                    // Edges out of order can name a cell of this same row, which is not placed yet.
                    if let Some((above, n)) = open[from].filter(|o| o.0 < r) {
                        let c: &mut Cell = &mut table.rows[above].cells[n];
                        c.rows = c.rows.max((r - above + 1).min(255) as u8);
                        continue;
                    }
                }
                for slot in &mut open[from..to] {
                    *slot = Some((r, row.cells.len()));
                }
                // The table has lines for its outside and its inside; a cell may have its own.
                let outside = [r == 0, from == 0, r == last_row, to + 1 == edges.len()];
                let mut lines = look.lines;
                for (side, line) in lines.iter_mut().enumerate() {
                    let of_table = match (side, outside[side]) {
                        (side, true) => info.lines[side],
                        (0 | 2, false) => info.lines[4],
                        (_, false) => info.lines[5],
                    };
                    *line = match *line {
                        None | Some(CellLine::None) => of_table.or(Some(CellLine::None)),
                        line => line,
                    };
                    if *line == Some(CellLine::Single) {
                        *line = None;
                    }
                }
                row.cells.push(Cell {
                    columns: (to - from).min(255) as u8,
                    rows: 1,
                    blocks,
                    fill: look.fill,
                    lines,
                    vertical: look.vertical,
                });
            }
            table.rows.push(row);
        }
        table
    }
}

/// Read a Word file.
pub fn read(bytes: &[u8]) -> Result<Flow, DocError> {
    let word = Word::open(bytes)?;
    let mut flow = word.flow();
    if let Some(ole) = Ole::open(bytes) {
        if let Some(s) = ole.stream("\u{5}SummaryInformation") {
            summary(&s, &mut flow.summary);
        }
    }
    Ok(flow)
}

/// Title, subject, author, keywords and comments of the property stream ([MS-OLEPS]).
fn summary(b: &[u8], out: &mut crate::wpd::DocumentSummary) {
    let Some(at) = index(b, 44) else { return };
    let Some(set) = b.get(at..) else { return };
    let count = index(set, 4).unwrap_or(0).min(100);
    let entry = |id: u32| (0..count).find(|k| u32_at(set, 8 + 8 * k) == Some(id)).and_then(|k| index(set, 12 + 8 * k)).filter(|at| *at < set.len());
    let utf8 = entry(1).and_then(|at| u16_at(set, at + 4)) == Some(65001);
    let text = |id: u32| -> String {
        let Some(at) = entry(id) else { return String::new() };
        let Some(len) = index(set, at + 4) else { return String::new() };
        let Some(s) = set.get(at + 8..) else { return String::new() };
        match u32_at(set, at) {
            Some(30) => {
                let s: Vec<u8> = s.iter().take(len).copied().take_while(|&b| b != 0).collect();
                if utf8 {
                    String::from_utf8_lossy(&s).into_owned()
                } else {
                    s.iter().map(|&b| crate::convert::cp1252_to_char(b)).collect()
                }
            }
            Some(31) => {
                let units: Vec<u16> = s.chunks_exact(2).take(len).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
                String::from_utf16_lossy(&units)
            }
            _ => String::new(),
        }
    };
    (out.descriptive_name, out.subject, out.author) = (text(2), text(3), text(4));
    (out.keywords, out.abstract_text) = (text(5), text(6));
}
