//! Documents of other programs: one model between their formats and WP's codes.
//!
//! Every reader (`doc97`, `docx_in`, `rtf_in`, `html_in`, `wordstar`) makes a [`Flow`], and
//! [`build::document`] turns it into codes. Every writer (`docx_out`, `rtf_out`, `html_out`) gets
//! its [`Flow`] from [`flow::of_document`]. What WP 8.1 itself does with such files is in
//! `docs/re/41-file-menu.md`.
//!
//! Lengths are in WPU (1/1200 inch). Readers take damaged files: they bound what they allocate
//! and how deep they go, and leave out what they cannot read.

pub mod build;
pub mod codepage;
pub mod doc97;
pub mod docx_in;
pub mod docx_out;
pub mod flow;
pub mod html_in;
pub mod html_out;
pub mod numbering;
pub mod ole;
pub mod picture_out;
pub mod rtf_in;
pub mod rtf_out;
pub mod text;
pub mod wordstar;
pub mod wp5_out;
pub mod xml;
pub mod zip;

use std::rc::Rc;

use crate::codes::{ColumnDef, PageNumberMethod, TabAlign};
use crate::graphics::SharedGraphic;
use crate::layout::Justification;
use crate::wpd::DocumentSummary;

/// Nested tables, notes and text boxes deeper than this are left out.
pub const MAX_DEPTH: usize = 8;
/// Largest text a reader makes of one file, in characters. A bomb of a few kilobytes must not fill the memory.
pub const MAX_TEXT: usize = 40_000_000;
/// What a paragraph counts towards [`MAX_TEXT`], with text or without: it takes as much memory as this.
pub const PARAGRAPH_WEIGHT: usize = 20;
/// Cells of all tables of one file. A row of three letters can have 64 of them.
pub const MAX_CELLS: usize = 1_000_000;
/// Longest pattern for the number of a list item.
pub const MAX_NUMBER: usize = 100;

/// 1/1440 inch, the unit of Word and RTF, to WPU and back, so that a length comes back as it was.
pub fn from_twips(t: i32) -> i32 {
    (t.clamp(-200_000, 200_000) * 5 + 3).div_euclid(6)
}

pub fn to_twips(wpu: i32) -> i32 {
    (wpu.clamp(-200_000, 200_000) * 6 + 2).div_euclid(5)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FontKind {
    Serif,
    Sans,
    Fixed,
}

/// The kind of a font, by its name.
pub fn font_kind(name: &str) -> FontKind {
    let low = name.to_ascii_lowercase();
    let has = |names: &[&str]| names.iter().any(|n| low.contains(n));
    if has(&["courier", "mono", "typewriter", "consolas", "line printer"]) {
        FontKind::Fixed
    } else if has(&["arial", "helvet", "sans", "univers", "swiss", "verdana", "calibri", "tahoma", "futura", "frutiger", "gothic", "humanst"]) {
        FontKind::Sans
    } else {
        FontKind::Serif
    }
}

/// A whole document.
#[derive(Debug, Clone, Default)]
pub struct Flow {
    pub summary: DocumentSummary,
    /// Font and size of text that says nothing else.
    pub font: Option<(Rc<str>, u32)>,
    pub blocks: Vec<Block>,
    /// Widow and orphan control of the document.
    pub widow: bool,
    /// How footnotes and endnotes are numbered, if not 1, 2, 3.
    pub note_methods: [Option<PageNumberMethod>; 2],
    /// Colors and base address of a document that is a page of the Web.
    pub web: Option<(crate::web_page::WebColors, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
    /// What holds from here on.
    Section(Box<Section>),
}

/// Page layout from here to the next `Section`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Section {
    pub page: Option<PageLayout>,
    /// Columns side by side; `None` is one column.
    pub columns: Option<ColumnDef>,
    /// The section starts on a page of its own.
    pub new_page: bool,
    pub headers: HeaderSet,
    pub footers: HeaderSet,
    /// First page number of the section, if numbering starts again.
    pub first_page: Option<u16>,
    pub page_method: Option<PageNumberMethod>,
    /// The first page has the headers of `first` (or none).
    pub title_page: bool,
}

/// Header or footer texts. `None` means "as in the section before".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeaderSet {
    pub odd: Option<Vec<Block>>,
    /// Only where left and right pages differ.
    pub even: Option<Vec<Block>>,
    pub first: Option<Vec<Block>>,
}

impl HeaderSet {
    pub fn is_empty(&self) -> bool {
        self.odd.is_none() && self.even.is_none() && self.first.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageLayout {
    pub width: i32,
    pub height: i32,
    pub left: i32,
    pub right: i32,
    /// To the text, or to the header if there is one.
    pub top: i32,
    pub bottom: i32,
    /// Space between header or footer and text.
    pub header_gap: i32,
    pub footer_gap: i32,
}

impl Default for PageLayout {
    fn default() -> Self {
        Self {
            width: 10_200,
            height: 13_200,
            left: 1200,
            right: 1200,
            top: 1200,
            bottom: 1200,
            header_gap: 200,
            footer_gap: 200,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paragraph {
    pub format: ParagraphFormat,
    /// 1 to 9 for a heading.
    pub heading: Option<u8>,
    /// Name of a style other than the plain one, as the program calls it.
    pub style: Option<Rc<str>>,
    /// Marker of a list item, already counted, and where its text begins.
    pub marker: Option<Marker>,
    pub content: Vec<Inline>,
}

/// The number or bullet in front of a list item.
#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub text: String,
    pub format: CharFormat,
    /// 0 to 8.
    pub level: u8,
    pub bullet: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphFormat {
    pub justify: Justification,
    pub left: i32,
    pub right: i32,
    /// Of the first line, in addition to `left`.
    pub first: i32,
    pub before: i32,
    pub after: i32,
    pub line: LineSpacing,
    pub tabs: Vec<Tab>,
    pub page_break_before: bool,
    pub keep_lines: bool,
    pub keep_next: bool,
    pub border: bool,
    pub fill: Option<[u8; 3]>,
}

impl Default for ParagraphFormat {
    fn default() -> Self {
        Self {
            justify: Justification::Left,
            left: 0,
            right: 0,
            first: 0,
            before: 0,
            after: 0,
            line: LineSpacing::Lines(0x1_0000),
            tabs: Vec::new(),
            page_break_before: false,
            keep_lines: false,
            keep_next: false,
            border: false,
            fill: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineSpacing {
    /// Times the height of a line, 16.16.
    Lines(u32),
    /// At least so many WPU.
    AtLeast(i32),
    /// Exactly so many WPU.
    Exactly(i32),
}

/// A tab stop, measured from the left margin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tab {
    pub at: i32,
    pub align: TabAlign,
    pub leader: bool,
}

/// Bits of [`CharFormat::attributes`].
pub mod attr {
    pub const BOLD: u16 = 1;
    pub const ITALIC: u16 = 2;
    pub const UNDERLINE: u16 = 4;
    pub const DOUBLE_UNDERLINE: u16 = 8;
    pub const STRIKEOUT: u16 = 16;
    pub const SUPERSCRIPT: u16 = 32;
    pub const SUBSCRIPT: u16 = 64;
    pub const SMALL_CAPS: u16 = 128;
    pub const OUTLINE: u16 = 256;
    pub const SHADOW: u16 = 512;
    pub const HIDDEN: u16 = 1024;
    pub const REDLINE: u16 = 2048;
    /// WP has no such attribute: the text becomes capitals.
    pub const CAPS: u16 = 4096;
    pub const REVERSE: u16 = 8192;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CharFormat {
    /// `None`: the font of the document.
    pub font: Option<Rc<str>>,
    /// In 1/50 pt; `None`: the size of the document.
    pub size: Option<u32>,
    pub attributes: u16,
    pub color: Option<[u8; 3]>,
    pub highlight: Option<[u8; 3]>,
}

impl CharFormat {
    pub fn set(&mut self, bit: u16, on: bool) {
        if on {
            self.attributes |= bit;
        } else {
            self.attributes &= !bit;
        }
    }

    pub fn has(&self, bit: u16) -> bool {
        self.attributes & bit != 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Inline {
    Text(String, CharFormat),
    Tab,
    /// An indent of the rest of the paragraph to the next tab stop.
    Indent,
    LineBreak,
    PageBreak,
    ColumnBreak,
    SoftHyphen,
    HardHyphen,
    Note { end: bool, blocks: Vec<Block> },
    Comment(Vec<Block>),
    Field(Field, CharFormat),
    Picture(Picture),
    TextBox(TextBox),
    /// A line from margin to margin.
    Rule,
    BookmarkStart(Rc<str>),
    BookmarkEnd(Rc<str>),
    LinkStart(Rc<str>),
    LinkEnd,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Field {
    PageNumber,
    PageCount,
    /// A date code, with the text it shows now.
    Date(String),
}

#[derive(Debug, Clone)]
pub struct Picture {
    /// The file as the document holds it, or the decoded graphic.
    pub data: PictureData,
    /// As shown; 0 if the document does not say.
    pub width: i32,
    pub height: i32,
    /// In the line of text like a letter; otherwise beside it.
    pub in_line: bool,
}

/// Text in a frame of its own beside the paragraph.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextBox {
    pub blocks: Vec<Block>,
    /// 0 if not known.
    pub width: i32,
    pub height: i32,
    pub border: bool,
}

#[derive(Debug, Clone)]
pub enum PictureData {
    File(Rc<[u8]>),
    Graphic(SharedGraphic),
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        (self.width, self.height, self.in_line) == (other.width, other.height, other.in_line)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    /// Width of each column.
    pub columns: Vec<i32>,
    pub rows: Vec<Row>,
    /// Distance of the left edge from the left margin.
    pub indent: i32,
    pub centered: bool,
    /// Space between the lines and the text of a cell, left and right.
    pub side_margin: Option<i32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    /// Repeated at the top of every page.
    pub header: bool,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// How many columns and rows the cell covers, at least 1.
    pub columns: u8,
    pub rows: u8,
    pub blocks: Vec<Block>,
    pub fill: Option<[u8; 3]>,
    /// Top, left, bottom, right; `None` is the line of the table.
    pub lines: [Option<CellLine>; 4],
    /// 0 top, 1 middle, 2 bottom.
    pub vertical: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellLine {
    None,
    Single,
    Double,
    Thick,
}

impl Default for Cell {
    fn default() -> Self {
        Self { columns: 1, rows: 1, blocks: Vec::new(), fill: None, lines: [None; 4], vertical: 0 }
    }
}

impl Flow {
    /// Columns in front of a section that goes on on the same page are of equal length.
    pub fn balance_columns(&mut self) {
        let mut follows = false;
        for b in self.blocks.iter_mut().rev() {
            if let Block::Section(s) = b {
                if let Some(c) = s.columns.as_mut().filter(|_| follows) {
                    c.col_type = crate::codes::ColumnType::BalancedNewspaper;
                }
                follows = !s.new_page;
            }
        }
    }
}

impl Block {
    /// Text without formats, a line for every paragraph.
    pub fn plain_text(blocks: &[Block]) -> String {
        let mut out = String::new();
        for b in blocks {
            match b {
                Block::Paragraph(p) => {
                    for i in &p.content {
                        match i {
                            Inline::Text(t, _) | Inline::Field(Field::Date(t), _) => out.push_str(t),
                            Inline::Tab | Inline::Indent => out.push('\t'),
                            Inline::LineBreak | Inline::PageBreak | Inline::ColumnBreak => out.push('\n'),
                            _ => {}
                        }
                    }
                    out.push('\n');
                }
                Block::Table(t) => {
                    for c in t.rows.iter().flat_map(|r| &r.cells) {
                        out.push_str(&Block::plain_text(&c.blocks));
                    }
                }
                Block::Section(_) => {}
            }
        }
        out
    }
}
