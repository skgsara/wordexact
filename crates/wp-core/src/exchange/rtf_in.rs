//! Reads RTF.
//!
//! Numbers of list items are taken from the text that every writer puts beside them for readers
//! without lists. Styles give names only, since RTF repeats their formats in the text.

use std::collections::BTreeMap;
use std::rc::Rc;

use super::codepage;
use super::doc97::{
    dib, field_kind, fit_headers, heading_level, link_target, metafile, without_note_number, CellInfo, OpenField,
    RowInfo, TableBuilder,
};
use super::numbering::symbol;
use super::{attr, from_twips as wpu, Block, CellLine, CharFormat, Flow, Inline, LineSpacing, Marker, Paragraph};
use super::{ParagraphFormat, Picture, PictureData, Section, Tab, TextBox, MAX_DEPTH, MAX_TEXT};
use crate::codes::{ColumnDef, ColumnType, ColumnWidthSpec, PageNumberMethod, TabAlign};
use crate::layout::Justification;

/// Groups deeper than this are read as if they were not there.
const MAX_GROUPS: usize = 2000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dest {
    /// Text of the document, a header, a note or a box.
    Text,
    Fonts,
    Colors,
    Styles,
    Info(u8),
    FieldCode,
    Picture,
    /// The number of a list item.
    Number,
    BookmarkStart,
    BookmarkEnd,
    /// Name or value of a shape's property.
    Skip,
}

/// What the end of a group ends besides its formats.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ends {
    Nothing,
    Footnote(bool),
    Comment,
    Header(u8),
    TextBox,
    FieldCode,
    Field,
    Link,
    Picture,
    Number,
    BookmarkStart,
    BookmarkEnd,
}

#[derive(Clone)]
struct State {
    chars: CharFormat,
    /// Character set of the font in force.
    page: u32,
    symbol_font: bool,
    para: ParagraphFormat,
    style: u32,
    in_table: bool,
    dest: Dest,
    ends: Ends,
    unicode_skip: u32,
    /// The next tab stop is aligned so, and has a leader.
    stop: (TabAlign, bool),
    /// Border that the next width and kind belong to.
    border: Border,
}

#[derive(Clone, Copy, PartialEq)]
enum Border {
    None,
    Paragraph,
    Cell(usize),
    Row(usize),
}

/// A text under construction.
#[derive(Default)]
struct Text {
    blocks: Vec<Block>,
    line: Vec<Inline>,
    marker: Option<Marker>,
    table: Option<TableBuilder>,
    row: Vec<Vec<Block>>,
    cell: Vec<Block>,
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    stack: Vec<State>,
    too_deep: usize,
    st: State,
    texts: Vec<Text>,
    fonts: BTreeMap<i32, (Rc<str>, u32, bool)>,
    font: (i32, String, u32),
    colors: Vec<Option<[u8; 3]>>,
    color: ([u8; 3], bool),
    styles: BTreeMap<u32, String>,
    style: (u32, String),
    page: u32,
    default_font: i32,
    flow: Flow,
    info: [String; 5],
    fields: Vec<OpenField>,
    word: String,
    picture: (Vec<u8>, &'static str, [i32; 6], Option<u8>),
    section: Section,
    usual_page: super::PageLayout,
    columns: (u8, i32, BTreeMap<u8, (i32, i32)>, u8),
    shape: (i32, i32, bool),
    row: RowInfo,
    cell: CellInfo,
    facing: bool,
    heights: [i32; 2],
    letters: usize,
    /// Of all tables.
    cells: usize,
    /// High half of a letter of two units.
    half: Option<u16>,
    to_skip: u32,
}

pub fn read(bytes: &[u8]) -> Option<Flow> {
    let start = bytes.iter().position(|b| !b.is_ascii_whitespace() && !matches!(b, 0xEF | 0xBB | 0xBF))?;
    if !bytes[start..].starts_with(b"{\\rtf") {
        return None;
    }
    let st = State {
        chars: CharFormat::default(),
        page: 0,
        symbol_font: false,
        para: ParagraphFormat::default(),
        style: 0,
        in_table: false,
        dest: Dest::Text,
        ends: Ends::Nothing,
        unicode_skip: 1,
        stop: (TabAlign::Left, false),
        border: Border::None,
    };
    let page = super::PageLayout { left: 1500, right: 1500, header_gap: 600, footer_gap: 600, ..Default::default() };
    let mut r = Reader {
        b: &bytes[start..],
        at: 0,
        stack: Vec::new(),
        too_deep: 0,
        st,
        texts: vec![Text::default()],
        fonts: BTreeMap::new(),
        font: (0, String::new(), 0),
        colors: Vec::new(),
        color: ([0; 3], false),
        styles: BTreeMap::new(),
        style: (0, String::new()),
        page: 1252,
        default_font: 0,
        flow: Flow { widow: false, ..Flow::default() },
        info: Default::default(),
        fields: Vec::new(),
        word: String::new(),
        picture: (Vec::new(), "", [0; 6], None),
        section: Section::default(),
        usual_page: page,
        columns: (1, 600, BTreeMap::new(), 1),
        shape: (0, 0, true),
        row: RowInfo::default(),
        cell: CellInfo::default(),
        facing: false,
        heights: [0; 2],
        letters: 0,
        cells: 0,
        half: None,
        to_skip: 0,
    };
    r.run();
    Some(r.finish())
}

fn length(n: i32) -> i32 {
    wpu(n)
}

impl Reader<'_> {
    fn run(&mut self) {
        while let Some(&b) = self.b.get(self.at) {
            if self.letters > MAX_TEXT {
                break;
            }
            self.at += 1;
            match b {
                b'{' => {
                    if self.stack.len() >= MAX_GROUPS {
                        self.too_deep += 1;
                    } else {
                        self.stack.push(self.st.clone());
                        self.st.ends = Ends::Nothing;
                    }
                }
                b'}' => {
                    if self.too_deep > 0 {
                        self.too_deep -= 1;
                        continue;
                    }
                    self.end_group();
                    match self.stack.pop() {
                        Some(s) => self.st = s,
                        None => break,
                    }
                    if self.stack.is_empty() {
                        break;
                    }
                }
                b'\\' => self.control(),
                b'\r' | b'\n' | 0 => {}
                b => self.byte(b),
            }
        }
        while !self.stack.is_empty() {
            self.end_group();
            self.st = match self.stack.pop() {
                Some(s) => s,
                None => break,
            };
        }
    }

    fn control(&mut self) {
        let Some(&b) = self.b.get(self.at) else { return };
        if !b.is_ascii_alphabetic() {
            self.at += 1;
            match b {
                b'\'' => {
                    let hex = self.b.get(self.at..self.at + 2).and_then(|h| std::str::from_utf8(h).ok());
                    self.at = (self.at + 2).min(self.b.len());
                    if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                        self.byte(v);
                    }
                }
                b'~' => self.letter('\u{A0}'),
                b'-' => self.inline(Inline::SoftHyphen),
                b'_' => self.inline(Inline::HardHyphen),
                b'*' => {
                    // An unknown word behind this hides its group.
                    let rest = &self.b[self.at..];
                    let word = rest.iter().position(|&c| c == b'\\').map(|i| &rest[i + 1..]).unwrap_or(&[]);
                    let n = word.iter().position(|c| !c.is_ascii_alphabetic()).unwrap_or(word.len());
                    const KNOWN: [&[u8]; 8] =
                        [b"fldinst", b"bkmkstart", b"bkmkend", b"shpinst", b"shppict", b"annotation", b"footnote", b"cs"];
                    if !KNOWN.contains(&&word[..n]) {
                        self.st.dest = Dest::Skip;
                    }
                }
                b'\\' | b'{' | b'}' => self.letter(b as char),
                b'\r' | b'\n' => self.end_paragraph(),
                b'\t' => self.inline(Inline::Tab),
                _ => {}
            }
            return;
        }
        let start = self.at;
        while self.b.get(self.at).is_some_and(u8::is_ascii_alphabetic) && self.at - start < 40 {
            self.at += 1;
        }
        let name = std::str::from_utf8(&self.b[start..self.at]).unwrap_or("");
        let digits = self.at;
        if self.b.get(self.at) == Some(&b'-') {
            self.at += 1;
        }
        while self.b.get(self.at).is_some_and(u8::is_ascii_digit) && self.at - digits < 12 {
            self.at += 1;
        }
        let number = std::str::from_utf8(&self.b[digits..self.at]).ok().and_then(|d| d.parse::<i64>().ok());
        let number = number.map(|n| n.clamp(-0x7FFF_FFFF, 0x7FFF_FFFF) as i32);
        if self.b.get(self.at) == Some(&b' ') {
            self.at += 1;
        }
        let name = name.to_string();
        if name == "bin" {
            let n = number.unwrap_or(0).max(0) as usize;
            let end = self.at.saturating_add(n).min(self.b.len());
            if self.st.dest == Dest::Picture && self.picture.0.len() < 64 << 20 {
                self.picture.0.extend_from_slice(&self.b[self.at..end]);
            }
            self.at = end;
            return;
        }
        if self.to_skip > 0 && name != "u" {
            self.to_skip -= 1;
            return;
        }
        self.word(&name, number);
    }

    // ------------------------------------------------------------------ text

    fn byte(&mut self, b: u8) {
        if self.to_skip > 0 {
            self.to_skip -= 1;
            return;
        }
        if self.st.dest == Dest::Picture {
            let v = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => return,
            };
            match self.picture.3.take() {
                Some(high) if self.picture.0.len() < 64 << 20 => self.picture.0.push(high << 4 | v),
                _ => self.picture.3 = Some(v),
            }
            return;
        }
        if b == b'\t' {
            return self.inline(Inline::Tab);
        }
        if self.st.symbol_font && self.st.dest == Dest::Text {
            let font = self.st.chars.font.clone().unwrap_or_else(|| "Symbol".into());
            return self.letter(symbol(&font, b as char));
        }
        let page = if self.st.page != 0 { self.st.page } else { self.page };
        self.letter(codepage::letter(page, b));
    }

    fn hidden(&self) -> bool {
        self.fields.iter().any(|f| f.in_result && f.replaced)
    }

    fn letter(&mut self, c: char) {
        match self.st.dest {
            Dest::Text => {
                if self.hidden() {
                    return;
                }
                self.letters += 1;
                let Some(t) = self.texts.last_mut() else { return };
                match t.line.last_mut() {
                    Some(Inline::Text(s, f)) if *f == self.st.chars => s.push(c),
                    _ => t.line.push(Inline::Text(c.into(), self.st.chars.clone())),
                }
            }
            Dest::Fonts => {
                if c == ';' {
                    let name = std::mem::take(&mut self.font.1);
                    let name = name.trim();
                    let name: Rc<str> = if name.is_empty() { "Times New Roman".into() } else { name.into() };
                    self.fonts.insert(self.font.0, (name.clone(), self.font.2, self.font.2 == 2 || &*name == "Symbol"));
                    self.font.2 = 0;
                } else if self.font.1.len() < 200 {
                    self.font.1.push(c);
                }
            }
            Dest::Colors => {
                if c == ';' && self.colors.len() < 4096 {
                    let (rgb, given) = std::mem::take(&mut self.color);
                    self.colors.push(given.then_some(rgb));
                }
            }
            Dest::Styles => {
                if c == ';' {
                    let (n, name) = std::mem::take(&mut self.style);
                    self.styles.insert(n, name.trim().to_string());
                } else if self.style.1.len() < 200 {
                    self.style.1.push(c);
                }
            }
            Dest::Info(n) => {
                if self.info[usize::from(n)].len() < 10_000 {
                    self.info[usize::from(n)].push(c);
                }
            }
            Dest::FieldCode => {
                if let Some(f) = self.fields.last_mut().filter(|f| f.code.len() < 4000) {
                    f.code.push(c);
                }
            }
            Dest::Number | Dest::BookmarkStart | Dest::BookmarkEnd => {
                if self.word.len() < 1000 {
                    self.word.push(c);
                }
            }
            Dest::Picture | Dest::Skip => {}
        }
    }

    fn inline(&mut self, i: Inline) {
        match self.st.dest {
            Dest::Text if !self.hidden() => {
                if let Some(t) = self.texts.last_mut() {
                    t.line.push(i);
                }
            }
            Dest::Number if i == Inline::Tab => self.word.push('\t'),
            Dest::FieldCode if matches!(i, Inline::HardHyphen) => self.letter('-'),
            _ => {}
        }
    }

    fn end_paragraph(&mut self) {
        if self.st.dest != Dest::Text {
            return;
        }
        let (format, style, in_table) = (self.st.para.clone(), self.st.style, self.st.in_table);
        self.letters += super::PARAGRAPH_WEIGHT;
        let name = self.styles.get(&style).cloned().unwrap_or_default();
        let Some(t) = self.texts.last_mut() else { return };
        let p = Paragraph {
            format,
            heading: heading_level(&name),
            style: (style != 0 && !name.is_empty()).then(|| name.as_str().into()),
            marker: t.marker.take(),
            content: std::mem::take(&mut t.line),
        };
        if in_table || !t.row.is_empty() {
            t.cell.push(Block::Paragraph(p));
        } else {
            Self::end_table(t);
            t.blocks.push(Block::Paragraph(p));
        }
    }

    fn end_table(t: &mut Text) {
        if let Some(table) = t.table.take() {
            t.blocks.push(Block::Table(table.finish()));
        }
        // Text that was left without the end of its row.
        for mut c in std::mem::take(&mut t.row) {
            t.blocks.append(&mut c);
        }
        t.blocks.append(&mut t.cell);
    }

    fn end_cell(&mut self) {
        self.st.in_table = true;
        self.end_paragraph();
        if let Some(t) = self.texts.last_mut() {
            let cell = std::mem::take(&mut t.cell);
            t.row.push(cell);
        }
    }

    fn end_row(&mut self) {
        // A row of a few letters repeats all cells of the definition before it.
        let info = if self.cells > super::MAX_CELLS { RowInfo::default() } else { self.row.clone() };
        self.cells += info.cells.len();
        if let Some(t) = self.texts.last_mut() {
            let cells = std::mem::take(&mut t.row);
            t.cell.clear();
            if !cells.is_empty() {
                t.table.get_or_insert_with(TableBuilder::default).add(cells, info);
            }
        }
    }

    // ---------------------------------------------------------------- groups

    fn end_group(&mut self) {
        match std::mem::replace(&mut self.st.ends, Ends::Nothing) {
            Ends::Nothing => {}
            Ends::Footnote(end) => {
                let blocks = without_note_number(self.end_text());
                self.st.dest = Dest::Text;
                self.inline(Inline::Note { end, blocks });
            }
            Ends::Comment => {
                let blocks = self.end_text();
                self.st.dest = Dest::Text;
                self.inline(Inline::Comment(blocks));
            }
            Ends::Header(n) => {
                let blocks = self.end_text();
                let set = if n < 3 { &mut self.section.headers } else { &mut self.section.footers };
                match n % 3 {
                    0 => set.odd = Some(blocks),
                    1 => set.even = Some(blocks),
                    _ => set.first = Some(blocks),
                }
            }
            Ends::TextBox => {
                let blocks = self.end_text();
                self.st.dest = Dest::Text;
                let (width, height, border) = self.shape;
                self.inline(Inline::TextBox(TextBox { blocks, width, height, border }));
            }
            Ends::FieldCode => {
                if let Some(f) = self.fields.last_mut() {
                    f.in_result = true;
                    f.replaced = field_kind(&f.code).is_some();
                }
            }
            Ends::Field => {
                if let Some(f) = self.fields.pop() {
                    if let Some(k) = field_kind(&f.code) {
                        self.st.dest = Dest::Text;
                        let format = self.st.chars.clone();
                        self.inline(Inline::Field(k, format));
                    }
                }
            }
            Ends::Link => self.inline(Inline::LinkEnd),
            Ends::Picture => self.end_picture(),
            Ends::Number => {
                let text = std::mem::take(&mut self.word);
                let text = text.trim_matches(['\t', ' ']).to_string();
                let format = CharFormat { font: self.st.chars.font.clone().filter(|_| !self.st.symbol_font), ..self.st.chars.clone() };
                let bullet = text.chars().all(|c| !c.is_alphanumeric());
                if let Some(t) = self.texts.last_mut().filter(|_| !text.is_empty()) {
                    t.marker = Some(Marker { text, format, level: 0, bullet });
                }
            }
            Ends::BookmarkStart | Ends::BookmarkEnd => {
                let start = self.st.dest == Dest::BookmarkStart;
                let name = std::mem::take(&mut self.word);
                let name: Rc<str> = name.trim().into();
                self.st.dest = Dest::Text;
                if !name.starts_with('_') && !name.is_empty() {
                    self.inline(if start { Inline::BookmarkStart(name) } else { Inline::BookmarkEnd(name) });
                }
            }
        }
    }

    fn begin_text(&mut self, ends: Ends) {
        if self.texts.len() > MAX_DEPTH {
            self.st.dest = Dest::Skip;
            return;
        }
        self.texts.push(Text::default());
        self.st.ends = ends;
        self.st.dest = Dest::Text;
        self.st.in_table = false;
        self.st.para = ParagraphFormat::default();
    }

    fn end_text(&mut self) -> Vec<Block> {
        if self.texts.last().is_some_and(|t| !t.line.is_empty()) {
            self.st.dest = Dest::Text;
            self.end_paragraph();
        }
        if self.texts.len() < 2 {
            return Vec::new();
        }
        let Some(mut t) = self.texts.pop() else { return Vec::new() };
        Self::end_table(&mut t);
        t.blocks
    }

    fn end_picture(&mut self) {
        let (bytes, kind, size, _) = std::mem::replace(&mut self.picture, (Vec::new(), "", [0; 6], None));
        let [w, h, goal_w, goal_h, scale_x, scale_y] = size;
        let side = |own: i32, goal: i32, scale: i32| {
            let twips = if goal > 0 { goal } else if kind == "wmf" { own.saturating_mul(72) / 127 } else { own.saturating_mul(15) };
            length((i64::from(twips) * i64::from(if scale > 0 { scale } else { 100 }) / 100).min(200_000) as i32)
        };
        let data = match kind {
            "wmf" => metafile(&bytes),
            "dib" => dib(&bytes),
            _ if bytes.len() > 8 => Some(PictureData::File(bytes.into())),
            _ => None,
        };
        self.st.dest = Dest::Text;
        if let Some(data) = data {
            let p = Picture { data, width: side(w, goal_w, scale_x), height: side(h, goal_h, scale_y), in_line: true };
            self.inline(Inline::Picture(p));
        }
    }

    // ----------------------------------------------------------------- words

    fn word(&mut self, name: &str, n: Option<i32>) {
        let on = n != Some(0);
        let v = n.unwrap_or(0);
        if name == "u" {
            return self.unicode(v);
        }
        // Groups of their own, whatever they stand in.
        match name {
            "fonttbl" => self.st.dest = Dest::Fonts,
            "colortbl" => self.st.dest = Dest::Colors,
            "stylesheet" => self.st.dest = Dest::Styles,
            "info" | "listtable" | "listoverridetable" | "rsidtbl" | "generator" | "pnseclvl" | "nonshppict" | "themedata"
            | "datastore" | "latentstyles" | "xmlnstbl" | "fldtype" | "objdata" | "filetbl" | "revtbl" | "shprslt" | "sp"
            | "atnid" | "atnauthor" | "template" | "operator" | "ftnsep" | "ftnsepc" | "aftnsep" | "aftnsepc" | "ftncn"
            | "aftncn" | "pgptbl" | "falt" | "panose" | "fname" | "private" | "tc" | "xe" | "rxe" | "txe" | "creatim"
            | "revtim" | "printim" | "buptim" | "company" | "manager" | "category" => self.st.dest = Dest::Skip,
            _ => {}
        }
        if self.st.dest == Dest::Skip || name == "sp" {
            // The title and its like stand in a group that is skipped.
            let k = ["title", "subject", "author", "keywords", "doccomm"].iter().position(|t| *t == name);
            if let Some(k) = k.filter(|_| self.stack.len() == 3) {
                self.st.dest = Dest::Info(k as u8);
            }
            return;
        }
        match self.st.dest {
            Dest::Fonts => match name {
                "f" => self.font = (v, String::new(), 0),
                "fcharset" => self.font.2 = if v == 2 { 2 } else { codepage::of_charset(v) },
                "cpg" => self.font.2 = v.max(0) as u32,
                _ => {}
            },
            Dest::Colors => {
                let slot = ["red", "green", "blue"].iter().position(|c| *c == name);
                if let Some(i) = slot {
                    self.color.0[i] = v.clamp(0, 255) as u8;
                    self.color.1 = true;
                }
            }
            Dest::Styles => match name {
                "s" => self.style = (v.max(0) as u32, String::new()),
                "cs" | "ds" | "ts" => {
                    self.st.dest = Dest::Skip;
                }
                _ => {}
            },
            Dest::Picture => match name {
                "pngblip" => self.picture.1 = "png",
                "jpegblip" => self.picture.1 = "jpeg",
                "wmetafile" => self.picture.1 = "wmf",
                "dibitmap" => self.picture.1 = "dib",
                "emfblip" | "macpict" | "pmmetafile" | "wbitmap" => self.picture.1 = "other",
                "picw" => self.picture.2[0] = v,
                "pich" => self.picture.2[1] = v,
                "picwgoal" => self.picture.2[2] = v,
                "pichgoal" => self.picture.2[3] = v,
                "picscalex" => self.picture.2[4] = v,
                "picscaley" => self.picture.2[5] = v,
                _ => {}
            },
            _ => {
                if !self.character_word(name, on, v)
                    && !self.paragraph_word(name, on, v)
                    && !self.table_word(name, v)
                    && !self.page_word(name, v)
                {
                    self.other_word(name, v);
                }
            }
        }
    }

    fn unicode(&mut self, v: i32) {
        let unit = (v & 0xFFFF) as u16;
        self.to_skip = self.st.unicode_skip;
        match (self.half.take(), unit) {
            (_, 0xD800..=0xDBFF) => self.half = Some(unit),
            (Some(high), 0xDC00..=0xDFFF) => {
                if let Some(Ok(c)) = char::decode_utf16([high, unit]).next() {
                    self.letter(c);
                }
            }
            (_, 0xF020..=0xF0FF) => {
                let font = self.st.chars.font.clone().unwrap_or_else(|| "Symbol".into());
                self.letter(symbol(&font, char::from_u32(unit.into()).unwrap_or('•')));
            }
            _ => self.letter(char::from_u32(unit.into()).unwrap_or('\u{FFFD}')),
        }
    }

    fn character_word(&mut self, name: &str, on: bool, v: i32) -> bool {
        let f = &mut self.st.chars;
        let bit = match name {
            "b" => attr::BOLD,
            "i" => attr::ITALIC,
            "strike" | "striked" | "deleted" => attr::STRIKEOUT,
            "outl" => attr::OUTLINE,
            "shad" => attr::SHADOW,
            "scaps" => attr::SMALL_CAPS,
            "caps" => attr::CAPS,
            "v" => attr::HIDDEN,
            "revised" => attr::REDLINE,
            _ => 0,
        };
        if bit != 0 {
            f.set(bit, on);
            return true;
        }
        match name {
            "plain" => {
                *f = CharFormat::default();
                self.st.page = 0;
                self.st.symbol_font = false;
            }
            "ul" | "uld" | "ulw" | "uldash" | "uldashd" | "uldashdd" | "ulth" | "ulwave" => {
                f.set(attr::UNDERLINE, on);
                f.set(attr::DOUBLE_UNDERLINE, false);
            }
            "uldb" => {
                f.set(attr::DOUBLE_UNDERLINE, on);
                f.set(attr::UNDERLINE, false);
            }
            "ulnone" => {
                f.set(attr::UNDERLINE, false);
                f.set(attr::DOUBLE_UNDERLINE, false);
            }
            "super" | "up" => {
                f.set(attr::SUPERSCRIPT, on);
                f.set(attr::SUBSCRIPT, false);
            }
            "sub" | "dn" => {
                f.set(attr::SUBSCRIPT, on);
                f.set(attr::SUPERSCRIPT, false);
            }
            "nosupersub" => {
                f.set(attr::SUPERSCRIPT, false);
                f.set(attr::SUBSCRIPT, false);
            }
            "fs" => f.size = (2..=3276).contains(&v).then(|| v as u32 * 25),
            "f" => {
                let font = self.fonts.get(&v).cloned();
                f.font = font.as_ref().filter(|_| v != self.default_font).map(|f| f.0.clone());
                self.st.symbol_font = font.as_ref().is_some_and(|f| f.2);
                self.st.page = font.map_or(0, |f| f.1).max(0);
                if self.st.page == 2 {
                    self.st.page = 0;
                }
            }
            "cf" => f.color = self.colors.get(v.max(0) as usize).copied().flatten().filter(|c| *c != [0; 3]),
            "highlight" | "cb" | "chcbpat" => {
                let c = self.colors.get(v.max(0) as usize).copied().flatten();
                f.highlight = c.filter(|c| *c != [255; 3] && v > 0);
            }
            _ => return false,
        }
        true
    }

    fn paragraph_word(&mut self, name: &str, on: bool, v: i32) -> bool {
        let p = &mut self.st.para;
        match name {
            "pard" => {
                *p = ParagraphFormat::default();
                (self.st.in_table, self.st.style) = (false, 0);
                self.st.stop = (TabAlign::Left, false);
            }
            "s" => self.st.style = v.max(0) as u32,
            "intbl" => self.st.in_table = true,
            "ql" => p.justify = Justification::Left,
            "qc" => p.justify = Justification::Center,
            "qr" => p.justify = Justification::Right,
            "qj" => p.justify = Justification::Full,
            "qd" => p.justify = Justification::All,
            "li" | "lin" => p.left = length(v),
            "ri" | "rin" => p.right = length(v),
            "fi" => p.first = length(v),
            "sb" => p.before = length(v.max(0)),
            "sa" => p.after = length(v.max(0)),
            "sl" => {
                p.line = match v {
                    0 => LineSpacing::Lines(0x1_0000),
                    v if v < 0 => LineSpacing::Exactly(length(-v)),
                    v => LineSpacing::AtLeast(length(v)),
                }
            }
            "slmult" if v == 1 => {
                if let LineSpacing::AtLeast(h) | LineSpacing::Exactly(h) = p.line {
                    let twips = super::to_twips(h).clamp(60, 7680) as u32;
                    p.line = LineSpacing::Lines(twips * 0x1_0000 / 240);
                }
            }
            "slmult" => {}
            "keepn" => p.keep_next = on,
            "keep" => p.keep_lines = on,
            "pagebb" => p.page_break_before = on,
            "tqc" => self.st.stop.0 = TabAlign::Center,
            "tqr" => self.st.stop.0 = TabAlign::Right,
            "tqdec" => self.st.stop.0 = TabAlign::Decimal,
            "tldot" | "tlhyph" | "tlul" | "tlth" | "tleq" => self.st.stop.1 = true,
            "tx" | "tb" => {
                let (align, leader) = std::mem::replace(&mut self.st.stop, (TabAlign::Left, false));
                let at = length(v);
                if name == "tx" && p.tabs.len() < 64 {
                    p.tabs.retain(|t| t.at != at);
                    p.tabs.push(Tab { at, align, leader });
                }
            }
            "brdrt" | "brdrb" | "brdrl" | "brdrr" | "box" => self.st.border = Border::Paragraph,
            "cbpat" => p.fill = self.colors.get(v.max(0) as usize).copied().flatten().filter(|_| v > 0),
            "shading" if p.fill.is_none() && v > 0 => {
                let g = (255 - 255 * v.min(10_000) / 10_000) as u8;
                p.fill = Some([g; 3]);
            }
            "par" => self.end_paragraph(),
            "nestcell" | "nestrow" => self.end_paragraph(),
            _ => return false,
        }
        true
    }

    fn table_word(&mut self, name: &str, v: i32) -> bool {
        let sides = |last: Option<char>| last.and_then(|c| "tlbr".find(c)).unwrap_or(0);
        match name {
            "trowd" => {
                self.row = RowInfo { edges: vec![0], ..RowInfo::default() };
                self.cell = CellInfo::default();
            }
            "trgaph" => self.row.gap = length(v),
            "trleft" => {
                if let Some(e) = self.row.edges.first_mut() {
                    *e = length(v);
                }
            }
            "trqc" => self.row.centered = true,
            "trhdr" => self.row.header = true,
            "trbrdrt" | "trbrdrl" | "trbrdrb" | "trbrdrr" => self.st.border = Border::Row(sides(name.chars().last())),
            "trbrdrh" => self.st.border = Border::Row(4),
            "trbrdrv" => self.st.border = Border::Row(5),
            "clbrdrt" | "clbrdrl" | "clbrdrb" | "clbrdrr" => self.st.border = Border::Cell(sides(name.chars().last())),
            "clmrg" => self.cell.joined_left = true,
            "clvmrg" => self.cell.joined_up = true,
            "clvertalc" => self.cell.vertical = 1,
            "clvertalb" => self.cell.vertical = 2,
            "clcbpat" => self.cell.fill = self.colors.get(v.max(0) as usize).copied().flatten().filter(|_| v > 0),
            "clshdng" if self.cell.fill.is_none() && v > 0 => {
                self.cell.fill = Some([(255 - 255 * v.min(10_000) / 10_000) as u8; 3]);
            }
            "cellx" => {
                if self.row.cells.len() < 64 {
                    self.row.edges.push(length(v));
                    self.row.cells.push(std::mem::take(&mut self.cell));
                }
                self.st.border = Border::None;
            }
            "cell" => self.end_cell(),
            "row" => self.end_row(),
            _ if name.starts_with("brdr") && self.st.border != Border::None => {
                let line = match name {
                    "brdrnone" | "brdrnil" => CellLine::None,
                    "brdrdb" | "brdrtriple" => CellLine::Double,
                    "brdrth" => CellLine::Thick,
                    "brdrw" if v >= 30 => CellLine::Thick,
                    "brdrw" | "brdrcf" => return true,
                    _ => CellLine::Single,
                };
                match self.st.border {
                    Border::Paragraph => self.st.para.border = line != CellLine::None,
                    Border::Cell(i) => self.cell.lines[i] = Some(line),
                    Border::Row(i) => self.row.lines[i] = Some(line),
                    Border::None => {}
                }
            }
            _ => return false,
        }
        true
    }

    fn page_word(&mut self, name: &str, v: i32) -> bool {
        let n = length(v);
        let page = self.section.page.get_or_insert(self.usual_page);
        match name {
            "paperw" => self.usual_page.width = n,
            "paperh" => self.usual_page.height = n,
            "margl" => self.usual_page.left = n,
            "margr" => self.usual_page.right = n,
            "margt" => self.usual_page.top = n.abs(),
            "margb" => self.usual_page.bottom = n.abs(),
            "headery" => page.header_gap = n,
            "footery" => page.footer_gap = n,
            "pgwsxn" => page.width = n,
            "pghsxn" => page.height = n,
            "marglsxn" => page.left = n,
            "margrsxn" => page.right = n,
            "margtsxn" => page.top = n.abs(),
            "margbsxn" => page.bottom = n.abs(),
            "sectd" => {
                let (h, f) = (std::mem::take(&mut self.section.headers), std::mem::take(&mut self.section.footers));
                self.section = Section { headers: h, footers: f, page: Some(self.usual_page), new_page: true, ..Section::default() };
                self.columns = (1, 600, BTreeMap::new(), 1);
            }
            "sbknone" | "sbkcol" => self.section.new_page = false,
            "sbkpage" | "sbkeven" | "sbkodd" => self.section.new_page = true,
            "titlepg" => self.section.title_page = true,
            "pgnrestart" => {
                self.section.first_page.get_or_insert(1);
            }
            "pgnstarts" => self.section.first_page = Some(v.clamp(0, 32_767) as u16),
            "pgndec" => self.section.page_method = Some(PageNumberMethod::Arabic),
            "pgnucrm" => self.section.page_method = Some(PageNumberMethod::UpperRoman),
            "pgnlcrm" => self.section.page_method = Some(PageNumberMethod::LowerRoman),
            "pgnucltr" => self.section.page_method = Some(PageNumberMethod::UpperAlpha),
            "pgnlcltr" => self.section.page_method = Some(PageNumberMethod::LowerAlpha),
            "cols" => self.columns.0 = v.clamp(1, 24) as u8,
            "colsx" => self.columns.1 = n,
            "colno" => self.columns.3 = v.clamp(1, 24) as u8,
            "colw" => self.columns.2.entry(self.columns.3).or_default().0 = n,
            "colsr" => self.columns.2.entry(self.columns.3).or_default().1 = n,
            "sect" => self.end_section(),
            "facingp" => self.facing = true,
            "header" | "headerr" => self.begin_text(Ends::Header(0)),
            "headerl" => self.begin_text(Ends::Header(1)),
            "headerf" => self.begin_text(Ends::Header(2)),
            "footer" | "footerr" => self.begin_text(Ends::Header(3)),
            "footerl" => self.begin_text(Ends::Header(4)),
            "footerf" => self.begin_text(Ends::Header(5)),
            _ => return false,
        }
        true
    }

    fn other_word(&mut self, name: &str, v: i32) {
        match name {
            "ansicpg" => self.page = v.max(0) as u32,
            "mac" => self.page = 10_000,
            "pc" => self.page = 437,
            "pca" => self.page = 850,
            "deff" => self.default_font = v,
            "uc" => self.st.unicode_skip = v.clamp(0, 20) as u32,
            "widowctrl" => self.flow.widow = true,
            "tab" => self.inline(Inline::Tab),
            "line" | "softline" => self.inline(Inline::LineBreak),
            "page" => self.inline(Inline::PageBreak),
            "column" => self.inline(Inline::ColumnBreak),
            "lquote" => self.letter('\u{2018}'),
            "rquote" => self.letter('\u{2019}'),
            "ldblquote" => self.letter('\u{201C}'),
            "rdblquote" => self.letter('\u{201D}'),
            "endash" => self.letter('\u{2013}'),
            "emdash" => self.letter('\u{2014}'),
            "bullet" => self.letter('\u{2022}'),
            "enspace" | "emspace" | "qmspace" => self.letter(' '),
            "chpgn" => {
                let f = self.st.chars.clone();
                self.inline(Inline::Field(super::Field::PageNumber, f));
            }
            "footnote" => self.begin_text(Ends::Footnote(false)),
            "ftnalt" => {
                if self.st.ends == Ends::Footnote(false) {
                    self.st.ends = Ends::Footnote(true);
                }
            }
            "annotation" => self.begin_text(Ends::Comment),
            "field" => {
                if self.fields.len() < 50 {
                    self.fields.push(OpenField::default());
                    self.st.ends = Ends::Field;
                }
            }
            "fldinst" if !self.fields.is_empty() => {
                self.st.dest = Dest::FieldCode;
                self.st.ends = Ends::FieldCode;
            }
            "fldrslt" => {
                let target = self.fields.last().and_then(|f| link_target(&f.code));
                if let Some(t) = target {
                    self.inline(Inline::LinkStart(t));
                    self.st.ends = Ends::Link;
                }
            }
            "pict" => {
                self.picture = (Vec::new(), "", [0; 6], None);
                self.st.dest = Dest::Picture;
                self.st.ends = Ends::Picture;
            }
            "listtext" | "pntext" => {
                self.word.clear();
                self.st.dest = Dest::Number;
                self.st.ends = Ends::Number;
            }
            "bkmkstart" | "bkmkend" => {
                self.word.clear();
                let start = name == "bkmkstart";
                self.st.dest = if start { Dest::BookmarkStart } else { Dest::BookmarkEnd };
                self.st.ends = if start { Ends::BookmarkStart } else { Ends::BookmarkEnd };
            }
            "shp" => self.shape = (0, 0, true),
            "shpleft" => self.shape.0 = -length(v),
            "shpright" => self.shape.0 += length(v),
            "shptop" => self.shape.1 = -length(v),
            "shpbottom" => self.shape.1 += length(v),
            "shptxt" => self.begin_text(Ends::TextBox),
            "ftnnar" | "ftnnalc" | "ftnnauc" | "ftnnrlc" | "ftnnruc" => self.flow.note_methods[0] = note_method(&name[4..]),
            "aftnnar" | "aftnnalc" | "aftnnauc" | "aftnnrlc" | "aftnnruc" => self.flow.note_methods[1] = note_method(&name[5..]),
            _ => {}
        }
    }

    // -------------------------------------------------------------- sections

    /// The section that ends here goes in front of its text.
    fn end_section(&mut self) {
        if self.texts.len() != 1 {
            return;
        }
        if self.texts.last().is_some_and(|t| !t.line.is_empty() || t.marker.is_some()) {
            self.end_paragraph();
        }
        self.place_section();
    }

    fn place_section(&mut self) {
        let mut s = std::mem::take(&mut self.section);
        let first = !self.flow.blocks.iter().any(|b| matches!(b, Block::Section(_)));
        s.page.get_or_insert(self.usual_page);
        s.new_page &= !first;
        if !self.facing {
            (s.headers.even, s.footers.even) = (None, None);
        }
        if !s.title_page {
            (s.headers.first, s.footers.first) = (None, None);
        }
        let (n, gap, widths, _) = std::mem::replace(&mut self.columns, (1, 600, BTreeMap::new(), 1));
        if n > 1 {
            s.columns = Some(if widths.len() >= usize::from(n) {
                let mut specs = Vec::new();
                for i in 1..=n {
                    let (w, right) = widths.get(&i).copied().unwrap_or((1200, gap));
                    specs.push(ColumnWidthSpec::FixedWpu(w.max(120)));
                    if i < n {
                        specs.push(ColumnWidthSpec::FixedWpu(right));
                    }
                }
                ColumnDef { col_type: ColumnType::Newspaper, row_spacing_fp16: 0x1_0000, num_cols: n, specs }
            } else {
                ColumnDef::equal(ColumnType::Newspaper, n, gap, 0x1_0000)
            });
        }
        fit_headers(&mut s, &mut self.heights);
        self.flow.blocks.push(Block::Section(Box::new(s)));
        if let Some(t) = self.texts.first_mut() {
            Self::end_table(t);
            self.flow.blocks.append(&mut t.blocks);
        }
    }

    fn finish(mut self) -> Flow {
        while self.texts.len() > 1 {
            self.end_text();
        }
        self.st.dest = Dest::Text;
        if self.texts.last().is_some_and(|t| !t.line.is_empty() || !t.cell.is_empty()) {
            self.end_paragraph();
        }
        let more = self.texts.first().is_some_and(|t| !t.blocks.is_empty() || t.table.is_some() || !t.row.is_empty());
        if more || self.flow.blocks.is_empty() {
            self.place_section();
        }
        let mut flow = self.flow;
        let font = self.fonts.get(&self.default_font).map_or_else(|| "Times New Roman".into(), |f| f.0.clone());
        // 12 pt is what RTF means without a size; most of the text decides what the document has.
        let mut sizes: BTreeMap<u32, usize> = BTreeMap::new();
        let mut count = |f: &CharFormat, n: usize| *sizes.entry(f.size.unwrap_or(600)).or_default() += n;
        for b in &flow.blocks {
            if let Block::Paragraph(p) = b {
                for i in &p.content {
                    if let Inline::Text(t, f) = i {
                        count(f, t.len());
                    }
                }
            }
        }
        let size = sizes.into_iter().max_by_key(|s| s.1).map_or(600, |s| s.0);
        flow.font = Some((font, size));
        if size != 600 {
            fill_sizes(&mut flow.blocks, 600);
        }
        let [title, subject, author, keywords, comment] = self.info.map(|s| s.trim().to_string());
        let s = &mut flow.summary;
        (s.descriptive_name, s.subject, s.author, s.keywords, s.abstract_text) = (title, subject, author, keywords, comment);
        flow.balance_columns();
        flow
    }
}

/// Give text without a size the one it has in RTF, where the document's is another.
fn fill_sizes(blocks: &mut [Block], size: u32) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                for i in &mut p.content {
                    match i {
                        Inline::Text(_, f) | Inline::Field(_, f) => drop(f.size.get_or_insert(size)),
                        Inline::Note { blocks, .. } | Inline::Comment(blocks) => fill_sizes(blocks, size),
                        Inline::TextBox(b) => fill_sizes(&mut b.blocks, size),
                        _ => {}
                    }
                }
            }
            Block::Table(t) => t.rows.iter_mut().flat_map(|r| &mut r.cells).for_each(|c| fill_sizes(&mut c.blocks, size)),
            Block::Section(s) => {
                for set in [&mut s.headers, &mut s.footers] {
                    for t in [&mut set.odd, &mut set.even, &mut set.first].into_iter().flatten() {
                        fill_sizes(t, size);
                    }
                }
            }
        }
    }
}

fn note_method(name: &str) -> Option<PageNumberMethod> {
    Some(match name {
        "alc" => PageNumberMethod::LowerAlpha,
        "auc" => PageNumberMethod::UpperAlpha,
        "rlc" => PageNumberMethod::LowerRoman,
        "ruc" => PageNumberMethod::UpperRoman,
        _ => PageNumberMethod::Arabic,
    })
}
