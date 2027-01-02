//! Makes a WordPerfect document of a [`Flow`].
//!
//! The codes are those WP 8.1 itself writes when it opens such a file: indents are Left Margin
//! Adjust and First Line Indent, space in front of a paragraph is Advance Down, space behind it
//! Paragraph Spacing, and a different first page is a header with Delay Codes behind it.

use std::collections::BTreeMap;
use std::rc::Rc;

use super::{attr, Block, Cell, CellLine, CharFormat, Field, Flow, HeaderSet, Inline, LineSpacing, Marker};
use super::{PageLayout, Paragraph, Picture, PictureData, Section, Table, MAX_DEPTH};
use crate::border_styles::{BorderFill, BorderStyle, FillStyle};
use crate::codes::{
    AdvanceKind, Attribute, BorderEdgeStyle, BorderLineStyle, BoxAnchor, BoxHorizAlign, BoxVertAlign, BoxWrapType,
    GraphicsBoxDef, HeaderFooterKind, HeaderFooterOccurrence, HyperlinkDef, InlineNumberKind, NoteKind, PageNumberMethod,
    RawVariableFunction, TabAlign, TabSetDef, TabStop, TableCellSpan, TableVertAlign, Token,
};
use crate::document::Document;
use crate::format_codes::{
    line_height_code, paragraph_border_code, paragraph_format_codes, ParagraphBorderCode, ParagraphFormatSpec,
};
use crate::native_graphics::{new_box, NewContent};
use crate::native_table::{row_format, CellCode};
use crate::units::Wpu;
use crate::wpd::prefix::{BookmarkPacketData, StyleKind};
use crate::wpd::{StyleDefinition, WpdPrefix};

/// A prefix packet has a number of 16 bits; stop adding well before that.
const MAX_PACKETS: usize = 60_000;
const ONE_LINE: u32 = 0x1_0000;
/// What WP allows in a table.
const MAX_COLUMNS: usize = 64;
const MAX_ROWS: usize = 32_767;
/// The end of a link does not say where it goes.
const NO_LINK: HyperlinkDef = HyperlinkDef { target: String::new(), bookmark: String::new() };

/// Attributes of a [`CharFormat`] that WP has too.
const ATTRIBUTES: [(u16, Attribute); 12] = [
    (attr::BOLD, Attribute::Bold),
    (attr::ITALIC, Attribute::Italic),
    (attr::UNDERLINE, Attribute::Underline),
    (attr::DOUBLE_UNDERLINE, Attribute::DoubleUnderline),
    (attr::STRIKEOUT, Attribute::Strikeout),
    (attr::SUPERSCRIPT, Attribute::Superscript),
    (attr::SUBSCRIPT, Attribute::Subscript),
    (attr::SMALL_CAPS, Attribute::SmallCaps),
    (attr::OUTLINE, Attribute::Outline),
    (attr::SHADOW, Attribute::Shadow),
    (attr::REDLINE, Attribute::Redline),
    (attr::REVERSE, Attribute::ReverseVideo),
];

/// What the codes written so far have set.
#[derive(Debug, Clone, PartialEq)]
struct State {
    format: CharFormat,
    justify: u8,
    paragraph: ParagraphFormatSpec,
    line: u32,
    height: u16,
    /// Stops by the last Tab Set, and how far the edge they count from is beside the usual ones.
    tabs: Option<(i32, Vec<super::Tab>)>,
    border: Option<(bool, Option<[u8; 3]>)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            format: CharFormat::default(),
            justify: 0,
            paragraph: ParagraphFormatSpec::default(),
            line: ONE_LINE,
            height: 0,
            tabs: None,
            border: None,
        }
    }
}

struct Builder {
    doc: Document,
    font: Rc<str>,
    size: u32,
    /// Left margin of the page, which tab stops count from.
    left_margin: i32,
    text_width: i32,
    headings: BTreeMap<u8, (StyleDefinition, CharFormat)>,
    page: PageLayout,
    page_method: PageNumberMethod,
    /// Codes of the Document Style.
    initial: Vec<Token>,
}

/// Text being made: of the document, or of a note, header or cell.
struct Stream {
    out: Vec<Token>,
    state: State,
    depth: usize,
    in_body: bool,
    /// Names and packets of the bookmarks whose end is still to come.
    bookmarks: Vec<(String, u16)>,
}

pub fn document(flow: &Flow) -> Document {
    let mut doc = Document::new();
    let (font, size) = flow.font.clone().unwrap_or_else(|| ("Times New Roman".into(), 600));
    doc.set_initial_font(&font, size.clamp(50, 60_000) as u16);
    if flow.summary != Default::default() {
        doc.set_document_summary(&flow.summary);
    }
    let mut b = Builder {
        doc,
        font,
        size,
        left_margin: 1200,
        text_width: 7800,
        headings: BTreeMap::new(),
        page: PageLayout::default(),
        page_method: PageNumberMethod::Arabic,
        initial: Vec::new(),
    };
    let mut s = Stream { out: Vec::new(), state: State::default(), depth: 0, in_body: true, bookmarks: Vec::new() };
    if flow.widow {
        s.out.push(code(RawVariableFunction::widow_orphan_code(true)));
    }
    for (kind, method) in [NoteKind::Footnote, NoteKind::Endnote].into_iter().zip(flow.note_methods) {
        s.out.extend(method.filter(|m| *m != PageNumberMethod::Arabic).map(|m| code(RawVariableFunction::note_method_code(kind, m))));
    }
    b.blocks(&flow.blocks, &mut s);
    b.end_paragraph(&mut s);
    if !b.initial.is_empty() {
        let codes = b.initial.clone();
        b.doc.set_initial_codes(&codes);
    }
    b.doc.replace_body_tokens_preserving_prefix(s.out);
    b.doc.move_cursor_doc_start();
    b.doc
}

fn code(f: RawVariableFunction) -> Token {
    Token::RawVariable(f)
}

fn justification(j: crate::layout::Justification) -> u8 {
    use crate::layout::Justification::*;
    match j {
        Left => 0,
        Full => 1,
        Center => 2,
        Right => 3,
        All => 4,
    }
}

fn to_i16(v: i32) -> i16 {
    v.clamp(-32_000, 32_000) as i16
}

impl Builder {
    fn prefix(&mut self) -> &mut WpdPrefix {
        self.doc.ensure_wpd_prefix_mut()
    }

    fn has_room(&mut self) -> bool {
        self.prefix().packets.len() < MAX_PACKETS
    }

    fn blocks(&mut self, blocks: &[Block], s: &mut Stream) {
        for b in blocks {
            match b {
                Block::Paragraph(p) => self.paragraph(p, s),
                Block::Table(t) => self.table(t, s),
                Block::Section(sec) if s.in_body => self.section(sec, s),
                Block::Section(_) => {}
            }
        }
    }

    /// The text of a note, header, comment or cell, without the last line end.
    fn part(&mut self, blocks: &[Block], state: State, depth: usize) -> Vec<Token> {
        let mut s = Stream { out: Vec::new(), state, depth, in_body: false, bookmarks: Vec::new() };
        if matches!(blocks, [Block::Paragraph(p)] if p.content.is_empty() && p.marker.is_none()) {
            return s.out;
        }
        if depth <= MAX_DEPTH {
            self.blocks(blocks, &mut s);
            self.end_paragraph(&mut s);
        }
        s.out
    }

    /// The text of a note or header. WP lays it out with margins of an inch, whatever the page has,
    /// unless it sets its own.
    fn own_margins(&mut self, blocks: &[Block], depth: usize) -> Vec<Token> {
        let margins = [(self.page.left, Token::MarginLeft as fn(Wpu) -> Token), (self.page.right, Token::MarginRight)];
        let mut out: Vec<Token> = margins.into_iter().filter(|(v, _)| *v != 1200).map(|(v, make)| make(Wpu(v))).collect();
        out.extend(self.part(blocks, State::default(), depth));
        out
    }

    /// Nothing follows the last paragraph: take its Hard Return away and end what is still on.
    fn end_paragraph(&mut self, s: &mut Stream) {
        if matches!(s.out.last(), Some(Token::HardReturn)) {
            s.out.pop();
        }
        self.border(None, s);
    }

    // ------------------------------------------------------------ characters

    /// Codes that make `from` into `to`.
    fn character_codes(&mut self, from: &CharFormat, to: &CharFormat, out: &mut Vec<Token>) {
        let hidden = attr::HIDDEN;
        if from.has(hidden) && !to.has(hidden) {
            out.push(code(RawVariableFunction::hidden_text_code(false)));
        }
        let highlight = |c: u8, rgb: [u8; 3]| Token::RawFixed {
            code: c,
            payload: Box::new(vec![rgb[0], rgb[1], rgb[2], 100]),
        };
        if from.highlight != to.highlight {
            out.extend(from.highlight.map(|rgb| highlight(0xFC, rgb)));
        }
        for (bit, a) in ATTRIBUTES.iter().rev() {
            if from.has(*bit) && !to.has(*bit) {
                out.push(Token::AttrOff(*a));
            }
        }
        let (face, size) = (to.font.as_ref().unwrap_or(&self.font).clone(), to.size.unwrap_or(self.size));
        let (old_face, old_size) = (from.font.as_ref().unwrap_or(&self.font), from.size.unwrap_or(self.size));
        if face != *old_face {
            if self.has_room() {
                let pid = self.prefix().add_desired_font_packet(&face);
                out.push(code(RawVariableFunction::font_face(pid, size)));
            }
            if size != old_size {
                out.push(code(RawVariableFunction::font_size(size)));
            }
        } else if size != old_size {
            out.push(code(RawVariableFunction::font_size(size)));
        }
        if from.color != to.color {
            let [r, g, b] = to.color.unwrap_or_default();
            out.push(code(RawVariableFunction::text_color(r, g, b)));
        }
        for (bit, a) in ATTRIBUTES {
            if !from.has(bit) && to.has(bit) {
                out.push(Token::AttrOn(a));
            }
        }
        if from.highlight != to.highlight {
            out.extend(to.highlight.map(|rgb| highlight(0xFB, rgb)));
        }
        if to.has(hidden) && !from.has(hidden) {
            out.push(code(RawVariableFunction::hidden_text_code(true)));
        }
    }

    fn characters(&mut self, to: &CharFormat, s: &mut Stream) {
        if s.state.format != *to {
            let from = std::mem::replace(&mut s.state.format, to.clone());
            self.character_codes(&from, to, &mut s.out);
        }
    }

    /// Leave attributes and highlighting, but keep font, size and color as they are.
    fn plain(&mut self, s: &mut Stream) {
        let to = CharFormat { attributes: 0, highlight: None, ..s.state.format.clone() };
        self.characters(&to, s);
    }

    fn text(text: &str, caps: bool, out: &mut Vec<Token>) {
        for c in text.chars() {
            match c {
                '\u{A0}' | '\u{202F}' => out.push(Token::HardSpace),
                '\u{AD}' => out.push(Token::RawSingleByte(0x82)),
                '\u{2011}' => out.push(Token::RawSingleByte(0x84)),
                '\t' => out.push(Token::Tab),
                '\n' | '\u{B}' | '\u{2028}' => out.push(Token::HardReturn),
                // Spaces of other widths, and marks nobody sees.
                '\u{2000}'..='\u{200A}' | '\u{3000}' => out.push(Token::Char(' ')),
                '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{FEFF}' => {}
                '\u{2010}' => out.push(Token::Char('-')),
                c if c < ' ' => {}
                c if caps => out.extend(c.to_uppercase().map(Token::Char)),
                c => out.push(Token::Char(c)),
            }
        }
    }

    // ------------------------------------------------------------ paragraphs

    fn paragraph_state(&mut self, p: &Paragraph, s: &mut Stream) {
        let f = &p.format;
        let just = justification(f.justify);
        if s.state.justify != just {
            s.state.justify = just;
            s.out.push(code(RawVariableFunction::justification(just)));
        }
        // The size of the letters decides how high a line is.
        let size = p.content.iter().find_map(|i| match i {
            Inline::Text(_, c) | Inline::Field(_, c) => c.size,
            _ => None,
        });
        let single = (size.unwrap_or(self.size) as i32 * 28 / 75).max(40); // 1.12 times the size
        let (line, height) = match f.line {
            LineSpacing::Lines(n) => (n.clamp(0x4000, 0x20_0000), 0),
            LineSpacing::Exactly(h) => (ONE_LINE, h.clamp(12, 12_000) as u16),
            LineSpacing::AtLeast(h) if h > single * 5 / 4 => (ONE_LINE, h.clamp(12, 12_000) as u16),
            LineSpacing::AtLeast(_) => (ONE_LINE, 0),
        };
        if s.state.height != height {
            s.out.push(code(line_height_code(height, s.state.height)));
            s.state.height = height;
        }
        if s.state.line != line {
            s.state.line = line;
            s.out.push(code(RawVariableFunction::line_spacing(line)));
        }
        let gap = f.after.clamp(0, 12_000);
        let one = i64::from(if height > 0 { i32::from(height) } else { single }) * i64::from(line) / i64::from(ONE_LINE);
        let spacing = if gap == 0 { ONE_LINE } else { ONE_LINE + (i64::from(gap) * i64::from(ONE_LINE) / one.max(1)) as u32 };
        let new = ParagraphFormatSpec {
            first_line_wpu: to_i16(f.first),
            spacing_fp16: spacing,
            left_adjust_wpu: to_i16(f.left),
            right_adjust_wpu: to_i16(f.right),
        };
        s.out.extend(paragraph_format_codes(&new, &s.state.paragraph).into_iter().map(Token::RawVariable));
        s.state.paragraph = new;
        self.tabs(p, s);
        let border = (f.border || f.fill.is_some()).then_some((f.border, f.fill));
        self.border(border, s);
    }

    /// Word counts tab stops from the margin, WP (in a relative Tab Set) from the left edge of the
    /// paragraph, with its Left Margin Adjust.
    fn tabs(&mut self, p: &Paragraph, s: &mut Stream) {
        let needs = p.marker.is_some() || p.content.iter().any(|i| matches!(i, Inline::Tab | Inline::Indent));
        if !needs {
            return;
        }
        let left = i32::from(to_i16(p.format.left));
        let mut stops: Vec<super::Tab> = p.format.tabs.iter().map(|t| super::Tab { at: t.at - left, ..*t }).collect();
        // The text behind the number of a hanging paragraph starts at its left edge.
        if p.format.first < 0 && !stops.iter().any(|t| t.at == 0) {
            stops.push(super::Tab { at: 0, align: TabAlign::Left, leader: false });
        }
        stops.sort_by_key(|t| t.at);
        if s.state.tabs.as_ref().map_or(stops.is_empty() && left % 600 == 0, |t| *t == (left % 600, stops.clone())) {
            return;
        }
        let origin = self.left_margin.clamp(1, 0xFFFF);
        let stop = |at: i32, align, dot_leader| {
            let pos_wpu = u16::try_from(at + origin).ok().filter(|&p| p > 0)?;
            Some(TabStop { pos_wpu, align, dot_leader })
        };
        let mut list: Vec<TabStop> = stops.iter().filter_map(|t| stop(t.at, t.align, t.leader)).collect();
        // Behind the last stop the usual ones go on, every half inch from the margin.
        let last = stops.last().map_or(i32::MIN, |t| t.at);
        let usual = (-4..=36).map(|i| i * 600 - left % 600).filter(|&x| x > last);
        list.extend(usual.filter_map(|x| stop(x, TabAlign::Left, false)));
        let def = TabSetDef { relative: true, origin_wpu: origin as u16, stops: list };
        s.out.push(code(RawVariableFunction::tab_set(&def)));
        s.state.tabs = Some((left % 600, stops));
    }

    fn border(&mut self, wanted: Option<(bool, Option<[u8; 3]>)>, s: &mut Stream) {
        if s.state.border == wanted {
            return;
        }
        if s.state.border.is_some() {
            s.out.push(code(paragraph_border_code(0, 0, ParagraphBorderCode::Off)));
        }
        if let Some((border, fill)) = wanted {
            let choice = BorderFill {
                border: border.then(|| BorderStyle::by_name("Single")).flatten(),
                border_color: None,
                fill: fill.and_then(|_| FillStyle::by_name("100% Fill")),
                fill_colors: fill.map(|[r, g, b]| [[r, g, b, 100], [255, 255, 255, 100]]),
                spacing: Default::default(),
            };
            if choice.border.is_some() || choice.fill.is_some() {
                let on = choice.code(&mut self.doc, 0xD3, ParagraphBorderCode::On);
                s.out.push(code(on));
            }
        }
        s.state.border = wanted;
    }

    /// The codes around a heading, and the format its text starts with.
    fn heading(&mut self, level: u8, p: &Paragraph) -> Option<(StyleDefinition, CharFormat)> {
        let level = level.clamp(1, 9);
        if let Some(h) = self.headings.get(&level) {
            return Some(h.clone());
        }
        let first = p.content.iter().find_map(|i| match i {
            Inline::Text(_, c) => Some(c.clone()),
            _ => None,
        })?;
        let plain = CharFormat::default();
        let (mut on, mut off) = (Vec::new(), Vec::new());
        self.character_codes(&plain, &first, &mut on);
        self.character_codes(&first, &plain, &mut off);
        if let 1..=5 = level {
            let [mark, end] = crate::refs::toc_mark(level);
            on.push(mark);
            off.insert(0, end);
        }
        let name = format!("Heading {level}");
        let (pid, _) = self.prefix().add_style_data_packet(&name, StyleKind::Paragraph, &on, &[], &off, &[]);
        let style = self.doc.wpd_prefix()?.packet_by_id(pid)?.parse_style_data()?;
        self.headings.insert(level, (style, first));
        self.headings.get(&level).cloned()
    }

    /// Start a page: a Hard Page in the place of the Hard Return before it.
    fn new_page(s: &mut Stream) {
        if matches!(s.out.last(), Some(Token::HardReturn)) {
            s.out.pop();
        }
        s.out.push(Token::HardPage);
    }

    fn paragraph(&mut self, p: &Paragraph, s: &mut Stream) {
        if p.format.page_break_before && s.in_body && s.out.iter().any(Token::is_paragraph_end) {
            Self::new_page(s);
        }
        let mut content = p.content.as_slice();
        if let ([Inline::PageBreak, rest @ ..], true) = (content, s.in_body) {
            if !rest.is_empty() {
                Self::new_page(s);
                content = rest;
            }
        }
        self.paragraph_state(p, s);
        if p.format.keep_next && s.in_body {
            s.out.push(code(RawVariableFunction::cond_eop_code(3)));
        }
        if p.format.before > 0 {
            s.out.push(code(RawVariableFunction::advance_code(AdvanceKind::Down, p.format.before.min(12_000))));
        }
        let heading = p.heading.filter(|_| s.depth == 0).and_then(|level| {
            // The codes of the style say how its text looks; nothing else may be on around them.
            self.characters(&CharFormat::default(), s);
            self.heading(level, p)
        });
        if let Some((style, format)) = &heading {
            s.out.extend(RawVariableFunction::para_style_on_tokens(style));
            s.state.format = format.clone();
        }
        if let Some(Marker { text, format, .. }) = &p.marker {
            self.characters(format, s);
            Self::text(text, format.has(attr::CAPS), &mut s.out);
            self.plain(s);
            s.out.push(Token::Tab);
        }
        let last = content.len().wrapping_sub(1);
        let mut ended = false;
        let mut links = 0usize;
        for (i, item) in content.iter().enumerate() {
            match item {
                Inline::Text(t, f) => {
                    self.characters(f, s);
                    Self::text(t, f.has(attr::CAPS), &mut s.out);
                }
                Inline::Tab => s.out.push(Token::Tab),
                Inline::Indent => s.out.push(code(RawVariableFunction::hard_left_indent())),
                Inline::LineBreak => s.out.push(Token::HardReturn),
                Inline::PageBreak if s.in_body => {
                    self.plain(s);
                    s.out.push(Token::HardPage);
                    // The paragraph ends at the break.
                    ended = i == last && heading.is_none();
                }
                Inline::ColumnBreak if s.in_body => s.out.push(code(RawVariableFunction::hard_column())),
                Inline::PageBreak | Inline::ColumnBreak => s.out.push(Token::HardReturn),
                Inline::SoftHyphen => s.out.push(Token::RawSingleByte(0x82)),
                Inline::HardHyphen => s.out.push(Token::RawSingleByte(0x84)),
                Inline::Note { end, blocks } => self.note(*end, blocks, s),
                Inline::Comment(blocks) => self.comment(blocks, s),
                Inline::Field(field, f) => {
                    self.characters(f, s);
                    match field {
                        Field::PageNumber => s.out.extend(InlineNumberKind::PageNumber.tokens()),
                        Field::PageCount => s.out.extend(InlineNumberKind::TotalPages.tokens()),
                        Field::Date(t) => Self::text(t, false, &mut s.out),
                    }
                }
                Inline::Picture(picture) => self.picture(picture, s),
                Inline::TextBox(b) => self.text_box(b, s),
                Inline::Rule if self.has_room() => {
                    let line = crate::native_graphics::LineSpec::horizontal().write(self.prefix());
                    s.out.push(code(line));
                }
                Inline::Rule => {}
                Inline::BookmarkStart(name) => self.bookmark(name, false, s),
                Inline::BookmarkEnd(name) => self.bookmark(name, true, s),
                Inline::LinkStart(target) if links == 0 && self.has_room() => {
                    let (target, bookmark) = target.split_once('#').unwrap_or((target, ""));
                    let def = HyperlinkDef { target: target.into(), bookmark: bookmark.into() };
                    let [open, _] = self.prefix().hyperlink(&def);
                    self.plain(s);
                    s.out.extend(open);
                    links = 1;
                }
                Inline::LinkEnd if links > 0 => {
                    self.plain(s);
                    let [_, close] = self.prefix().hyperlink(&NO_LINK);
                    s.out.extend(close);
                    links = 0;
                }
                Inline::LinkStart(_) | Inline::LinkEnd => {}
            }
        }
        if links > 0 {
            self.plain(s);
            let [_, close] = self.prefix().hyperlink(&NO_LINK);
            s.out.extend(close);
        }
        if let Some((style, format)) = &heading {
            self.characters(format, s);
            s.out.extend(RawVariableFunction::para_style_off_tokens(style));
            s.state.format = CharFormat::default();
        } else {
            self.plain(s);
        }
        if !ended {
            s.out.push(Token::HardReturn);
        }
    }

    // ------------------------------------------------------- things in the text

    fn note(&mut self, end: bool, blocks: &[Block], s: &mut Stream) {
        if s.depth >= MAX_DEPTH || !self.has_room() {
            return;
        }
        let kind = if end { NoteKind::Endnote } else { NoteKind::Footnote };
        // The margins first, then the number, which would else stand at a margin of an inch.
        let number = if end { InlineNumberKind::EndnoteNumber } else { InlineNumberKind::FootnoteNumber };
        let mut body = self.own_margins(&[], s.depth + 1);
        body.push(Token::AttrOn(Attribute::Superscript));
        let [on, _, off] = number.tokens();
        body.extend([on, off, Token::AttrOff(Attribute::Superscript), Token::Char(' ')]);
        body.extend(self.part(blocks, State::default(), s.depth + 1));
        self.plain(s);
        let (_, codes) = Document::note_tokens(self.prefix(), kind, &body);
        s.out.extend(codes);
    }

    fn comment(&mut self, blocks: &[Block], s: &mut Stream) {
        if s.depth >= MAX_DEPTH || !self.has_room() {
            return;
        }
        let body = self.part(blocks, State::default(), s.depth + 1);
        let prefix = self.prefix();
        let text = prefix.add_subdocument_packet(&body);
        let pid = prefix.add_comment_ref_packet(text);
        s.out.push(code(RawVariableFunction::comment_ref(pid)));
    }

    fn bookmark(&mut self, name: &str, end: bool, s: &mut Stream) {
        if end {
            // The end names the packet of its start.
            if let Some(at) = s.bookmarks.iter().rposition(|b| b.0 == name) {
                let (_, pid) = s.bookmarks.remove(at);
                s.out.push(code(RawVariableFunction::bookmark_around(pid, true)));
            }
            return;
        }
        if !self.has_room() {
            return;
        }
        let whole = name.to_string();
        let name: String = name.chars().take(60).collect();
        let data = BookmarkPacketData { name, is_quickmark: false, is_selected: true, is_selected_end: false, generated: false };
        let pid = self.prefix().add_bookmark_packet(&data);
        s.bookmarks.push((whole, pid));
        s.out.push(code(RawVariableFunction::bookmark_around(pid, false)));
    }

    fn picture(&mut self, p: &Picture, s: &mut Stream) {
        if s.depth > 1 || !self.has_room() {
            return;
        }
        let PictureData::File(bytes) = &p.data else { return };
        let Ok(graphic) = crate::graphics::decode_graphic(bytes) else { return };
        let (own_width, own_height) = graphic.natural_size_wpu();
        drop(graphic);
        let (width, height) = match (p.width, p.height) {
            (w, h) if w > 0 && h > 0 => (w, h),
            _ => (own_width, own_height),
        };
        let most = self.text_width.max(1200);
        let (width, height) =
            if width > most { (most, (i64::from(height) * i64::from(most) / i64::from(width)) as i32) } else { (width, height) };
        let def = GraphicsBoxDef {
            anchor: if p.in_line { BoxAnchor::Character } else { BoxAnchor::Paragraph },
            vert_align: if p.in_line { BoxVertAlign::Bottom } else { BoxVertAlign::Top },
            horiz_align: if p.in_line { BoxHorizAlign::Left } else { BoxHorizAlign::Right },
            wrap: if p.in_line { BoxWrapType::NeitherSide } else { BoxWrapType::SquareBoth },
            width_wpu: width.max(12),
            height_wpu: height.clamp(12, 13_000),
            outside_space_wpu: if p.in_line { 0 } else { 120 },
            inside_pad_wpu: 0,
            border: BorderEdgeStyle::none(),
            ..GraphicsBoxDef::default()
        };
        if let Some((f, _)) = new_box(self.prefix(), &def, NewContent::Image(bytes), &[], (0, 0)) {
            s.out.push(code(f));
        }
    }

    fn text_box(&mut self, b: &super::TextBox, s: &mut Stream) {
        if s.depth > 1 || !self.has_room() {
            return;
        }
        let body = self.part(&b.blocks, State::default(), s.depth + 1);
        let edge = if b.border { BorderEdgeStyle::default() } else { BorderEdgeStyle::none() };
        let def = GraphicsBoxDef {
            kind: crate::codes::GraphicsBoxKind::TextBox,
            horiz_align: BoxHorizAlign::Right,
            width_wpu: if b.width > 0 { b.width.min(self.text_width.max(1200)) } else { 3000 },
            height_wpu: b.height.clamp(0, 13_000),
            border: edge,
            ..GraphicsBoxDef::default()
        };
        if let Some((f, _)) = new_box(self.prefix(), &def, NewContent::Text(&body), &[], (0, 0)) {
            s.out.push(code(f));
        }
    }

    // ---------------------------------------------------------------- tables

    fn table(&mut self, t: &Table, s: &mut Stream) {
        let (columns, rows) = (t.columns.len(), t.rows.len());
        if columns == 0 || rows == 0 || s.depth > 0 {
            // WP has no table in a table: its text stays, a paragraph for each cell.
            for c in t.rows.iter().flat_map(|r| &r.cells) {
                if s.depth <= MAX_DEPTH {
                    self.blocks(&c.blocks, s);
                }
            }
            return;
        }
        if t.columns.len() > MAX_COLUMNS || t.rows.len() > MAX_ROWS {
            self.table_as_text(t, s);
            return;
        }
        self.plain(s);
        // The cells start with what is set in front of the table.
        self.paragraph_state(&Paragraph::default(), s);
        let mut cells = vec![Vec::new(); columns * rows];
        let mut spans = vec![TableCellSpan::default(); columns * rows];
        // Which cell of the source stands where: rows covered from above have none.
        let mut covered = vec![0usize; columns];
        let mut looks: Vec<Vec<Option<&Cell>>> = Vec::with_capacity(rows);
        for (r, row) in t.rows.iter().take(rows).enumerate() {
            let mut look = Vec::new();
            let mut given = row.cells.iter();
            let mut c = 0;
            while c < columns {
                if covered[c] > 0 {
                    let from = looks.iter().rev().find_map(|l: &Vec<Option<&Cell>>| l.get(c).copied().flatten());
                    let width = from.map_or(1, |cell| usize::from(cell.columns)).clamp(1, columns - c);
                    for n in covered.iter_mut().skip(c).take(width) {
                        *n = n.saturating_sub(1);
                    }
                    look.extend(std::iter::repeat_n(None, width));
                    c += width;
                    continue;
                }
                let empty = || covered[c..].iter().take_while(|&&n| n == 0).count();
                let cell = given.next();
                // A row that is too short ends with one empty cell.
                let width = cell.map_or(columns, |x| usize::from(x.columns)).clamp(1, empty().max(1));
                let height = cell.map_or(1, |x| usize::from(x.rows)).clamp(1, rows - r);
                for n in covered.iter_mut().skip(c).take(width) {
                    *n = height - 1;
                }
                let at = r * columns + c;
                spans[at] = TableCellSpan { col_span: width as u8, row_span: height as u8, covered_from_above: false };
                if let Some(x) = cell {
                    cells[at] = self.part(&x.blocks, s.state.clone(), s.depth + 1);
                }
                look.push(cell);
                look.extend(std::iter::repeat_n(None, width - 1));
                c += width;
            }
            looks.push(look);
        }
        let widths = self.column_widths(t, columns);
        let mut stream = Document::table_tokens(self.prefix(), &widths, rows, &cells, Some(&spans));
        self.table_look(t, &looks, &mut stream);
        s.out.append(&mut stream);
    }

    /// A table WP has no room for: a line for every row, its cells with tabs between them.
    fn table_as_text(&mut self, t: &Table, s: &mut Stream) {
        for r in &t.rows {
            let mut line = Vec::new();
            for (i, c) in r.cells.iter().enumerate() {
                if i > 0 {
                    line.push(Inline::Tab);
                }
                line.push(Inline::Text(Block::plain_text(&c.blocks).trim_end().to_string(), CharFormat::default()));
            }
            self.paragraph(&Paragraph { content: line, ..Paragraph::default() }, s);
        }
    }

    fn column_widths(&self, t: &Table, columns: usize) -> Vec<i32> {
        let given: Vec<i32> = t.columns.iter().take(columns).map(|&w| w.clamp(0, 30_000)).collect();
        let sum: i64 = given.iter().map(|&w| i64::from(w)).sum();
        let most = i64::from((self.text_width + 600).max(1200));
        given
            .iter()
            .map(|&w| match (w, sum) {
                (0, _) => i64::from(self.text_width) / columns as i64,
                (w, sum) if sum > most => i64::from(w) * most / sum,
                (w, _) => w.into(),
            })
            .map(|w| (w as i32).max(120))
            .collect()
    }

    /// Lines, fills and repeated rows, on the codes of a table that has just been made.
    fn table_look(&mut self, t: &Table, looks: &[Vec<Option<&Cell>>], stream: &mut [Token]) {
        let position = if t.centered {
            Some(crate::native_table::TablePosition::Center)
        } else {
            (t.indent != 0).then(|| {
                let at = (self.left_margin + t.indent).clamp(0, 30_000) as u16;
                crate::native_table::TablePosition::Absolute(at)
            })
        };
        let (mut row, mut column) = (usize::MAX, 0);
        for token in stream.iter_mut() {
            let Token::RawVariable(f) = token else { continue };
            if f.is_table_def_on() {
                if position.is_some() {
                    let format = crate::native_table::TableFormat { position, ..Default::default() };
                    format.apply(f, self.doc.ensure_wpd_prefix_mut());
                }
                continue;
            }
            if f.is_table_col_def() {
                if let (Some(margin), Some(mut format)) = (t.side_margin, crate::native_table::ColumnFormat::parse(f)) {
                    format.margin_left_wpu = margin.clamp(0, 1200) as u16;
                    format.margin_right_wpu = format.margin_left_wpu;
                    format.apply(f);
                }
                continue;
            }
            if f.is_table_row() {
                row = row.wrapping_add(1);
                column = 0;
            } else if !f.is_table_cell() {
                continue;
            }
            let width = usize::from(f.table_cell_meta().span.col_span.max(1));
            let cell = looks.get(row).and_then(|l| l.get(column)).copied().flatten();
            let header = f.is_table_row() && t.rows.get(row).is_some_and(|r| r.header);
            if cell.is_some_and(|c| *c != Cell { blocks: c.blocks.clone(), columns: c.columns, rows: c.rows, ..Cell::default() })
                || header
            {
                if let Some(mut edit) = CellCode::parse(f) {
                    let prefix = self.doc.ensure_wpd_prefix_mut();
                    if header {
                        edit.set_row_format(&crate::native_table::RowFormat { is_header: true, ..row_format(f) });
                    }
                    if let Some(c) = cell {
                        let mut style = edit.style(Some(prefix), row, column);
                        let line = |l: Option<CellLine>| {
                            l.map(|l| match l {
                                CellLine::None => BorderEdgeStyle::none(),
                                other => BorderEdgeStyle {
                                    style: match other {
                                        CellLine::Double => BorderLineStyle::Double,
                                        CellLine::Thick => BorderLineStyle::Thick,
                                        _ => BorderLineStyle::Single,
                                    },
                                    ..BorderEdgeStyle::default()
                                },
                            })
                        };
                        style.border_top = line(c.lines[0]);
                        style.border_left = line(c.lines[1]);
                        style.border_bottom = line(c.lines[2]);
                        style.border_right = line(c.lines[3]);
                        style.fill_rgb = c.fill;
                        style.vert_align = match c.vertical {
                            1 => TableVertAlign::Center,
                            2 => TableVertAlign::Bottom,
                            _ => TableVertAlign::Top,
                        };
                        edit.set_style(&style, prefix, row, column);
                    }
                    *f = edit.to_code(f);
                }
            }
            column += width;
        }
    }

    // -------------------------------------------------------------- sections

    fn section(&mut self, sec: &Section, s: &mut Stream) {
        let begun = s.out.iter().any(|t| t.is_paragraph_end() || t.to_plain_text().is_some());
        self.plain(s);
        self.border(None, s);
        if begun && sec.new_page {
            Self::new_page(s);
        }
        if let Some(p) = &sec.page {
            let (w, h) = (p.width.clamp(1200, 60_000), p.height.clamp(1200, 60_000));
            let old = self.page;
            if (w, h) != (old.width, old.height) {
                s.out.push(code(RawVariableFunction::paper_size(w, h)));
            }
            let least = |v: i32, side: i32| v.clamp(0, (side / 2 - 300).max(0));
            let new = PageLayout {
                width: w,
                height: h,
                left: least(p.left, w),
                right: least(p.right, w),
                top: least(p.top, h),
                bottom: least(p.bottom, h),
                header_gap: p.header_gap.clamp(0, 6000),
                footer_gap: p.footer_gap.clamp(0, 6000),
            };
            let margins: [(i32, i32, fn(Wpu) -> Token); 4] = [
                (old.left, new.left, Token::MarginLeft),
                (old.right, new.right, Token::MarginRight),
                (old.top, new.top, Token::MarginTop),
                (old.bottom, new.bottom, Token::MarginBottom),
            ];
            let margins = margins.into_iter().filter(|(old, new, _)| old != new).map(|(_, new, make)| make(Wpu(new)));
            if begun || s.out.iter().any(|t| matches!(t, Token::HardPage)) {
                s.out.extend(margins);
            } else {
                // The Document Style holds the margins of notes and headers too.
                self.initial.extend(margins);
            }
            if old.header_gap != new.header_gap {
                s.out.push(code(RawVariableFunction::header_distance(Wpu(new.header_gap))));
            }
            if old.footer_gap != new.footer_gap {
                s.out.push(code(RawVariableFunction::footer_distance(Wpu(new.footer_gap))));
            }
            self.page = new;
            self.left_margin = new.left;
            self.text_width = w - new.left - new.right;
        }
        if let Some(m) = sec.page_method.filter(|m| *m != self.page_method) {
            self.page_method = m;
            s.out.push(code(RawVariableFunction::page_number_method_code(m)));
        }
        if let Some(n) = sec.first_page {
            s.out.push(code(RawVariableFunction::new_page_number_code(n)));
        }
        use HeaderFooterKind::*;
        self.headers(&sec.headers, [HeaderA, HeaderB], sec.title_page, s);
        self.headers(&sec.footers, [FooterA, FooterB], sec.title_page, s);
        let columns = |f: &Token| matches!(f, Token::RawVariable(f) if matches!(f.column_def_info(), Some(Some(_))));
        let was_on = s.out.iter().rev().find_map(|t| match t {
            Token::RawVariable(f) => f.column_def_info().map(|d| d.is_some()),
            _ => None,
        });
        match &sec.columns {
            Some(def) => s.out.push(code(RawVariableFunction::column_define(def))),
            None if was_on == Some(true) => s.out.push(code(RawVariableFunction::column_off())),
            None => {}
        }
        debug_assert!(sec.columns.is_none() || s.out.last().is_some_and(columns));
    }

    fn headers(&mut self, set: &HeaderSet, kinds: [HeaderFooterKind; 2], title_page: bool, s: &mut Stream) {
        if set.is_empty() {
            return;
        }
        use HeaderFooterOccurrence::{Even, Every, Odd};
        let texts = match &set.even {
            Some(even) => [(set.odd.as_ref(), Odd), (Some(even), Even)],
            None => [(set.odd.as_ref(), Every), (None, Even)],
        };
        let mut codes = Vec::new();
        for ((text, pages), kind) in texts.into_iter().zip(kinds) {
            if let Some(blocks) = text {
                codes.push(self.header(blocks, kind, pages));
            }
        }
        if title_page {
            // The first page has a text of its own, or none; the others begin a page later.
            if let Some(first) = &set.first {
                let on = self.header(first, kinds[0], Every);
                s.out.push(on);
            }
            if !codes.is_empty() && self.has_room() {
                let pid = self.prefix().add_subdocument_packet(&codes);
                s.out.push(code(RawVariableFunction::delay_codes_code(pid, 1)));
            }
        } else {
            s.out.append(&mut codes);
        }
    }

    fn header(&mut self, blocks: &[Block], kind: HeaderFooterKind, pages: HeaderFooterOccurrence) -> Token {
        let body = self.own_margins(blocks, 1);
        let empty = body.iter().all(|t| t.to_plain_text().is_none() && !matches!(t, Token::RawVariable(f) if f.inline_number_on().is_some() || f.group == 0xDF));
        if empty || !self.has_room() {
            return code(RawVariableFunction::header_footer(kind, HeaderFooterOccurrence::Discontinue, None));
        }
        let pid = self.prefix().add_subdocument_packet(&body);
        code(RawVariableFunction::header_footer(kind, pages, Some(pid)))
    }
}
