//! Reads a WordPerfect document into a [`Flow`], for the writers of other formats.
//!
//! WP's codes hold from where they stand; other formats say of every paragraph and run how it
//! looks. Margins set in the middle become indents; a page number code becomes a header or footer.

use std::rc::Rc;

use super::{attr, Block, Cell, CellLine, CharFormat, Field, Flow, HeaderSet, Inline, LineSpacing, PageLayout};
use super::{Paragraph, ParagraphFormat, Picture, PictureData, Row, Section, Tab, Table, TextBox, MAX_DEPTH};
use crate::codes::{
    wp_extended_char_to_unicode, AdvanceKind, Attribute, BorderLineStyle, BoxAnchor, ColumnDef, GraphicsBoxKind,
    HeaderFooterKind, HeaderFooterOccurrence, InlineNumberKind, NoteKind, PageNumberMethod, PageNumberPosition,
    RawVariableFunction, StyleMarkerKind, TabAction, TabAlign, TabSetDef, TableVertAlign, Token,
};
use crate::document::Document;
use crate::layout::Justification;
use crate::native_table::{CellCode, CellJustify, ColumnFormat, TableLook};
use crate::refs::RefCode;

const ONE_LINE: u32 = 0x1_0000;

/// A font name without the words for its face, and their attributes.
fn family_of(name: &str) -> (&str, u16) {
    let (mut family, mut face) = (name.trim_end(), 0);
    while let Some((head, last)) = family.rsplit_once(' ') {
        face |= match last.to_ascii_lowercase().as_str() {
            "regular" | "normal" => 0,
            "bold" => attr::BOLD,
            "italic" | "oblique" => attr::ITALIC,
            _ => break,
        };
        family = head.trim_end();
    }
    (family, face)
}

#[derive(Clone)]
struct State {
    /// How often each attribute is on, by its number.
    attributes: [u8; 32],
    font: Option<Rc<str>>,
    /// Bold and italic that belong to the font itself.
    face: u16,
    size: Option<u32>,
    color: Option<[u8; 3]>,
    highlight: Option<[u8; 3]>,
    hidden: bool,
    justify: Justification,
    /// Margins from the edges of the paper.
    left: i32,
    right: i32,
    /// Paragraph adjustments.
    format: crate::format_codes::ParagraphFormatSpec,
    line: u32,
    height: i32,
    tabs: Option<TabSetDef>,
    border: Option<crate::border_styles::BorderFill>,
}

/// What the page looks like from the next paragraph on.
#[derive(Clone, PartialEq, Default)]
struct PageState {
    width: i32,
    height: i32,
    top: i32,
    bottom: i32,
    header_gap: i32,
    footer_gap: i32,
    columns: Option<ColumnDef>,
    headers: [Option<(HeaderFooterOccurrence, u16)>; 4],
    number: Option<PageNumberPosition>,
    method: PageNumberMethod,
    first_page: Option<u16>,
    suppressed: bool,
}

struct Walk<'a> {
    doc: &'a Document,
    /// Font and size of the document.
    font: (Rc<str>, u32),
    state: State,
    page: PageState,
    /// Left and right margin of the sections as they are written.
    margins: (i32, i32),
    written: Option<PageState>,
    blocks: Vec<Block>,
    paragraph: Paragraph,
    /// Left and right indents of the paragraph by Indent codes, and the first line.
    indent: [i32; 3],
    /// Something that takes room stands in the paragraph.
    begun: bool,
    new_page: bool,
    advance: i32,
    in_style: bool,
    hidden_by_undo: u32,
    depth: usize,
    in_body: bool,
    table: Option<TableState>,
    outer: Vec<(Vec<Block>, Paragraph)>,
    link: bool,
    /// Bookmarks that go over text and have not ended.
    bookmarks: Vec<Rc<str>>,
    /// What stands up to this code is what WP last showed there.
    skip: Option<Skip>,
    outline: crate::outline::OutlineState,
    /// Text around a formatted page number, with a mark for each number.
    page_number_format: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Skip {
    Note,
    Number,
    FormattedPage,
    ParagraphNumber,
}

struct TableState {
    table: Table,
    formats: Vec<ColumnFormat>,
    look: TableLook,
    /// Cells of the last row covered from above, by column.
    column: usize,
    /// For each column the row and index of the cell that stands there.
    place: Vec<(usize, usize)>,
    state: State,
}

pub fn of_document(doc: &Document) -> Flow {
    let page = doc.page();
    let mut w = Walk::new(doc, 0, true);
    w.page = PageState {
        width: page.width.0,
        height: page.height.0,
        top: page.margin_top.0,
        bottom: page.margin_bottom.0,
        header_gap: 200,
        footer_gap: 200,
        ..PageState::default()
    };
    w.state.left = page.margin_left.0;
    w.state.right = page.margin_right.0;
    w.margins = (w.state.left, w.state.right);
    let tokens = doc.tokens();
    w.walk(tokens.iter());
    w.finish();
    let mut methods = [None, None];
    for t in doc.tokens().iter() {
        if let Token::RawVariable(f) = t {
            if let Some((kind, method)) = f.note_method() {
                methods[usize::from(kind == NoteKind::Endnote)] = Some(method);
            }
        }
    }
    Flow {
        summary: doc.document_summary().unwrap_or_default(),
        web: doc.web_colors().filter(|_| doc.is_web_page()).map(|c| (c, doc.web_title().1)),
        font: Some(w.font),
        blocks: w.blocks,
        widow: doc.tokens().iter().any(|t| matches!(t, Token::RawVariable(f) if f.widow_orphan() == Some(true))),
        note_methods: methods,
    }
}

fn attribute_bit(a: Attribute) -> u16 {
    match a {
        Attribute::Bold => attr::BOLD,
        Attribute::Italic => attr::ITALIC,
        Attribute::Underline => attr::UNDERLINE,
        Attribute::DoubleUnderline => attr::DOUBLE_UNDERLINE,
        Attribute::Strikeout => attr::STRIKEOUT,
        Attribute::Superscript => attr::SUPERSCRIPT,
        Attribute::Subscript => attr::SUBSCRIPT,
        Attribute::SmallCaps => attr::SMALL_CAPS,
        Attribute::Outline => attr::OUTLINE,
        Attribute::Shadow => attr::SHADOW,
        Attribute::Redline => attr::REDLINE,
        Attribute::ReverseVideo => attr::REVERSE,
        _ => 0,
    }
}

/// How much larger or smaller than normal, in percent: WP's usual ratios.
fn relative_size(a: Attribute) -> Option<u32> {
    Some(match a {
        Attribute::FinePrint => 60,
        Attribute::SmallPrint => 80,
        Attribute::Large => 120,
        Attribute::VeryLarge => 150,
        Attribute::ExtraLarge => 200,
        _ => return None,
    })
}

const ALL: [Attribute; 18] = [
    Attribute::ExtraLarge,
    Attribute::VeryLarge,
    Attribute::Large,
    Attribute::SmallPrint,
    Attribute::FinePrint,
    Attribute::Superscript,
    Attribute::Subscript,
    Attribute::Outline,
    Attribute::Italic,
    Attribute::Shadow,
    Attribute::Redline,
    Attribute::DoubleUnderline,
    Attribute::Bold,
    Attribute::Strikeout,
    Attribute::Underline,
    Attribute::SmallCaps,
    Attribute::Blink,
    Attribute::ReverseVideo,
];

impl Default for State {
    fn default() -> Self {
        Self {
            attributes: [0; 32],
            font: None,
            face: 0,
            size: None,
            color: None,
            highlight: None,
            hidden: false,
            justify: Justification::Left,
            left: 1200,
            right: 1200,
            format: Default::default(),
            line: ONE_LINE,
            height: 0,
            tabs: None,
            border: None,
        }
    }
}

impl<'a> Walk<'a> {
    fn new(doc: &'a Document, depth: usize, in_body: bool) -> Self {
        let font = doc.wpd_prefix().and_then(|p| p.initial_font()).unwrap_or_else(|| ("Times New Roman".into(), 600));
        Self {
            doc,
            font: (family_of(&font.0).0.into(), font.1),
            bookmarks: Vec::new(),
            state: State::default(),
            page: PageState::default(),
            margins: (1200, 1200),
            written: None,
            blocks: Vec::new(),
            paragraph: Paragraph::default(),
            indent: [0; 3],
            begun: false,
            new_page: false,
            advance: 0,
            in_style: false,
            hidden_by_undo: 0,
            depth,
            in_body,
            table: None,
            outer: Vec::new(),
            link: false,
            skip: None,
            outline: Default::default(),
            page_number_format: None,
        }
    }

    /// Text of a note, header, box or comment.
    fn part(&self, tokens: &[Token]) -> Vec<Block> {
        if self.depth >= MAX_DEPTH {
            return Vec::new();
        }
        let mut w = Walk::new(self.doc, self.depth + 1, false);
        // Such text has margins of an inch of its own; count its indents from the page's.
        w.margins = self.margins;
        (w.state.left, w.state.right) = self.margins;
        w.walk(tokens.iter());
        w.finish();
        w.blocks
    }

    fn part_of(&self, pid: u16) -> Vec<Block> {
        self.doc.subdocument_tokens(pid).map(|t| self.part(&t)).unwrap_or_default()
    }

    fn base_size(&self) -> u32 {
        self.state.size.unwrap_or(self.font.1)
    }

    fn format(&self) -> CharFormat {
        let s = &self.state;
        // What the whole document has needs no saying.
        let mut f = CharFormat {
            font: s.font.clone().filter(|f| *f != self.font.0),
            size: s.size.filter(|n| *n != self.font.1),
            attributes: s.face | if s.hidden { attr::HIDDEN } else { 0 },
            color: s.color,
            highlight: s.highlight,
        };
        for a in ALL {
            if s.attributes[a.to_wpd_code() as usize & 31] > 0 {
                f.attributes |= attribute_bit(a);
                if let Some(percent) = relative_size(a) {
                    f.size = Some(self.base_size() * percent / 100);
                }
            }
        }
        f
    }

    fn text(&mut self, c: char) {
        let f = self.format();
        self.begun = true;
        match self.paragraph.content.last_mut() {
            Some(Inline::Text(t, last)) if *last == f => t.push(c),
            _ => self.paragraph.content.push(Inline::Text(c.into(), f)),
        }
    }

    fn push(&mut self, i: Inline) {
        self.paragraph.content.push(i);
    }

    // ------------------------------------------------------------ paragraphs

    /// Where the next tab stop behind `at` is, both from the left edge of the paragraph.
    fn next_stop(&self, at: i32) -> i32 {
        let own = self.state.tabs.as_ref().and_then(|t| {
            self.stops(t).into_iter().map(|t| t.at - i32::from(self.state.format.left_adjust_wpu)).find(|&x| x > at + 40)
        });
        // An indent without room starts over at the margin of the paragraph.
        own.filter(|&x| x < self.width() || at == 0).unwrap_or_else(|| match self.state.tabs {
            Some(_) if at > 0 => self.next_stop(0),
            _ => (at.div_euclid(600) + 1) * 600,
        })
    }

    /// Tab stops from the left margin of the section.
    fn stops(&self, t: &TabSetDef) -> Vec<Tab> {
        // Relative stops count from the edge of the paragraph, others from that of the paper.
        let zero = if t.relative {
            i32::from(t.origin_wpu) - i32::from(self.state.format.left_adjust_wpu) - (self.state.left - self.margins.0)
        } else {
            self.margins.0
        };
        t.stops
            .iter()
            .map(|s| Tab { at: i32::from(s.pos_wpu) - zero, align: s.align, leader: s.dot_leader })
            .collect()
    }

    /// Everything set for the paragraph, taken when it ends.
    fn paragraph_format(&self) -> ParagraphFormat {
        let s = &self.state;
        let line_height = self.base_size() as i32 * 28 / 75;
        let gap = (i64::from(s.format.spacing_fp16) - i64::from(ONE_LINE)).max(0);
        let fill = s.border.and_then(|b| match (b.fill_colors, b.fill) {
            (Some([fore, _]), Some(_)) => Some(crate::native_graphics::tint([fore[0], fore[1], fore[2]], fore[3])),
            (_, Some(f)) => Some(f.average()),
            _ => None,
        });
        ParagraphFormat {
            justify: s.justify,
            left: s.left - self.margins.0 + i32::from(s.format.left_adjust_wpu) + self.indent[0],
            right: s.right - self.margins.1 + i32::from(s.format.right_adjust_wpu) + self.indent[1],
            first: i32::from(s.format.first_line_wpu) + self.indent[2],
            before: self.advance.max(0),
            after: (gap * i64::from(line_height) * i64::from(s.line) / i64::from(ONE_LINE) / i64::from(ONE_LINE)) as i32,
            line: if s.height > 0 { LineSpacing::Exactly(s.height) } else { LineSpacing::Lines(s.line) },
            tabs: s.tabs.as_ref().map(|t| self.own_stops(t)).unwrap_or_default(),
            page_break_before: self.new_page,
            keep_lines: false,
            keep_next: self.paragraph.format.keep_next,
            border: s.border.is_some_and(|b| b.border.is_some()),
            fill,
        }
    }

    /// Stops that are not the usual ones every half inch.
    fn own_stops(&self, t: &TabSetDef) -> Vec<Tab> {
        let mut stops = self.stops(t);
        while stops.last().is_some_and(|s| s.at % 600 == 0 && s.align == TabAlign::Left && !s.leader) {
            stops.pop();
        }
        // A tab goes at least a space to the right.
        let s = &self.state;
        let start = s.left - self.margins.0 + i32::from(s.format.left_adjust_wpu) + i32::from(s.format.first_line_wpu) + self.indent[0] + self.indent[2];
        stops.retain(|s| s.at != 0 && s.at >= start + 40);
        stops
    }

    fn end_paragraph(&mut self) {
        self.section();
        let mut p = std::mem::take(&mut self.paragraph);
        let extra = std::mem::take(&mut p.format.tabs);
        self.paragraph.format.keep_next = p.format.keep_next;
        let just = p.format.justify;
        p.format = self.paragraph_format();
        self.paragraph.format.keep_next = false;
        if just != Justification::Left {
            p.format.justify = just;
        }
        if !p.content.iter().any(|i| matches!(i, Inline::Tab)) {
            p.format.tabs.clear();
        }
        p.format.tabs.extend(extra);
        p.format.tabs.sort_by_key(|t| t.at);
        p.format.tabs.dedup_by_key(|t| t.at);
        if self.link {
            // A link ends with its paragraph and goes on in the next.
            p.content.push(Inline::LinkEnd);
            self.link = false;
        }
        self.blocks.push(Block::Paragraph(p));
        (self.indent, self.begun, self.new_page, self.advance) = ([0; 3], false, false, 0);
    }

    fn finish(&mut self) {
        if self.table.is_some() {
            self.end_table();
        }
        let empty = self.paragraph.content.is_empty() && !self.new_page;
        if !empty || self.blocks.iter().all(|b| matches!(b, Block::Section(_))) {
            self.end_paragraph();
        }
    }

    // -------------------------------------------------------------- sections

    fn section(&mut self) {
        if !self.in_body || self.table.is_some() || self.written.as_ref() == Some(&self.page) {
            return;
        }
        let first = self.written.is_none();
        let turned = self.written.as_ref().is_some_and(|w| (w.width, w.height) != (self.page.width, self.page.height));
        if first || self.new_page || turned {
            self.margins = (self.state.left, self.state.right);
        }
        let old = self.written.replace(self.page.clone()).unwrap_or_default();
        let p = self.page.clone();
        let mut headers = [HeaderSet::default(), HeaderSet::default()];
        for (i, slot) in p.headers.iter().enumerate() {
            let Some((pages, pid)) = *slot else { continue };
            let set = &mut headers[i / 2];
            let text = self.part_of(pid);
            let add = |to: &mut Option<Vec<Block>>, mut text: Vec<Block>| match to {
                Some(t) => t.append(&mut text),
                None => *to = Some(text),
            };
            match pages {
                HeaderFooterOccurrence::Odd => add(&mut set.odd, text),
                HeaderFooterOccurrence::Even => {
                    add(&mut set.even, text);
                    set.odd.get_or_insert_with(Vec::new);
                }
                HeaderFooterOccurrence::Every => {
                    if set.even.is_some() {
                        add(&mut set.even, text.clone());
                    }
                    add(&mut set.odd, text);
                }
                HeaderFooterOccurrence::Discontinue => {}
            }
        }
        if let Some(at) = p.number {
            let set = &mut headers[usize::from(!at.is_top())];
            use PageNumberPosition::*;
            let justify = match at {
                TopLeft | BottomLeft => Justification::Left,
                TopCenter | BottomCenter => Justification::Center,
                _ => Justification::Right,
            };
            let line = Paragraph {
                format: ParagraphFormat { justify, ..ParagraphFormat::default() },
                content: vec![Inline::Field(Field::PageNumber, CharFormat::default())],
                ..Paragraph::default()
            };
            // Left pages with headers of their own have the number too.
            if let Some(even) = &mut set.even {
                even.push(Block::Paragraph(line.clone()));
            }
            set.odd.get_or_insert_with(Vec::new).push(Block::Paragraph(line));
        }
        let [headers, footers] = headers;
        let page = PageLayout {
            width: p.width,
            height: p.height,
            left: self.margins.0,
            right: self.margins.1,
            top: p.top,
            bottom: p.bottom,
            header_gap: p.header_gap,
            footer_gap: p.footer_gap,
        };
        // An empty set in place of one that was there takes it away.
        let or_gone = |set: HeaderSet, was: bool| match set.is_empty() && was {
            true => HeaderSet { odd: Some(Vec::new()), ..HeaderSet::default() },
            false => set,
        };
        let was = |i: usize| old.headers[i].is_some() || old.headers[i + 1].is_some() || old.number.is_some();
        let (headers, footers) = (or_gone(headers, was(0)), or_gone(footers, was(2)));
        let new_page = !first && (self.new_page || (old.width, old.height) != (p.width, p.height));
        if new_page {
            self.new_page = false;
        }
        self.blocks.push(Block::Section(Box::new(Section {
            page: Some(page),
            columns: p.columns.clone(),
            new_page,
            headers,
            footers,
            first_page: p.first_page,
            page_method: (p.method != PageNumberMethod::Arabic || old.method != p.method).then_some(p.method),
            title_page: p.suppressed,
        })));
        // These hold for one page only.
        self.page.first_page = None;
        self.page.suppressed = false;
        self.written = Some(self.page.clone());
    }

    // ---------------------------------------------------------------- tokens

    fn walk<'t>(&mut self, tokens: impl Iterator<Item = &'t Token>) {
        for token in tokens {
            if let Token::RawFixed { code: 0xF1, payload } = token {
                // Text WP keeps for its own undo is between 0 and 1.
                match payload.first() {
                    Some(0) => self.hidden_by_undo += 1,
                    Some(1) => self.hidden_by_undo = self.hidden_by_undo.saturating_sub(1),
                    _ => {}
                }
                continue;
            }
            if self.hidden_by_undo > 0 {
                continue;
            }
            if let (Some(skip), Token::RawVariable(f)) = (self.skip, token) {
                let ends = match skip {
                    Skip::Note => f.note_off().is_some(),
                    Skip::Number => f.inline_number_off().is_some(),
                    Skip::FormattedPage => f.inline_number_off() == Some(InlineNumberKind::FormattedPage),
                    Skip::ParagraphNumber => f.is_para_number_display_off(),
                };
                if ends {
                    self.skip = None;
                    continue;
                }
            }
            if self.skip.is_some() {
                continue;
            }
            self.token(token);
        }
    }

    fn token(&mut self, token: &Token) {
        match &*token.typed() {
            Token::Char(c) => self.text(*c),
            Token::ExtendedChar { set, char_num } => {
                self.text(wp_extended_char_to_unicode(*set, *char_num).unwrap_or('□'));
            }
            Token::HardSpace => self.text('\u{A0}'),
            Token::SoftReturn => self.text(' '),
            Token::Tab => {
                self.begun = true;
                self.push(Inline::Tab);
            }
            Token::HardReturn => self.end_paragraph(),
            Token::HardPage => self.hard_page(),
            Token::AttrOn(a) => {
                let n = &mut self.state.attributes[a.to_wpd_code() as usize & 31];
                *n = n.saturating_add(1);
            }
            Token::AttrOff(a) => {
                let n = &mut self.state.attributes[a.to_wpd_code() as usize & 31];
                *n = n.saturating_sub(1);
            }
            Token::MarginLeft(v) => self.state.left = v.0,
            Token::MarginRight(v) => self.state.right = v.0,
            Token::MarginTop(v) => self.page.top = v.0,
            Token::MarginBottom(v) => self.page.bottom = v.0,
            Token::RawSingleByte(b) => match b {
                0x82 | 0x83 | 0x85 => self.push(Inline::SoftHyphen),
                0x84 => {
                    self.begun = true;
                    self.push(Inline::HardHyphen);
                }
                0xBD..=0xCC => self.end_paragraph(),
                _ => {}
            },
            Token::RawFixed { code: 0xFB, payload } => {
                if let [r, g, b, shade, ..] = payload[..] {
                    self.state.highlight = Some(crate::native_graphics::tint([r, g, b], shade));
                }
            }
            Token::RawFixed { code: 0xFC, .. } => self.state.highlight = None,
            Token::RawFixed { .. } => {}
            Token::RawVariable(f) => self.function(f),
        }
    }

    fn hard_page(&mut self) {
        // A break on a line of its own belongs to the next paragraph.
        if self.begun || !self.paragraph.content.is_empty() || self.new_page || self.blocks.is_empty() {
            self.end_paragraph();
        }
        self.new_page = true;
    }

    fn function(&mut self, f: &RawVariableFunction) {
        if let Some(a) = f.tab_action() {
            return self.tab(a);
        }
        match f.group {
            0xD0 => return self.end_of_line(f),
            0xD4 if f.is_table_def_on() => return self.start_table(f),
            0xDF => return self.graphic(f),
            _ => {}
        }
        if let Some((marker, pid)) = f.style_marker() {
            return self.style(marker, pid);
        }
        if let Some(c) = ColumnFormat::parse(f) {
            if let Some(t) = &mut self.table {
                t.table.side_margin.get_or_insert(c.margin_left_wpu.into());
                t.table.columns.push(c.width_wpu.into());
                t.formats.push(c);
            }
            return;
        }
        if self.outline.apply(f) {
            return;
        }
        let s = &mut self.state;
        if let Some(j) = f.justification_code().and_then(Justification::from_wpd_code) {
            // In the middle of a line it ends the line.
            if s.justify != j && self.begun && self.table.is_none() && !self.paragraph.content.is_empty() {
                self.end_paragraph();
            }
            self.state.justify = j;
        } else if let Some(n) = f.line_spacing_fp16() {
            s.line = n.max(0x4000);
        } else if let Some(h) = f.fixed_line_height() {
            s.height = h;
        } else if let Some(pid) = f.font_face_pid() {
            let packet = self.doc.wpd_prefix().and_then(|p| p.packet_by_id(pid));
            self.state.face = if packet.is_some_and(|p| p.data.get(16).is_some_and(|b| b & 1 != 0)) { attr::ITALIC } else { 0 };
            self.state.font = packet.and_then(|p| p.desired_font_name()).map(|n| {
                let (family, face) = family_of(&n);
                self.state.face |= face;
                family.into()
            });
        } else if let Some(size) = f.font_size_50pt() {
            s.size = Some(size);
        } else if let Some(rgb) = f.text_color_rgb() {
            s.color = Some(rgb).filter(|c| *c != [0; 3]);
        } else if let Some(t) = f.tab_set_def() {
            s.tabs = Some(t);
        } else if let Some(on) = f.hidden_text() {
            s.hidden = on;
        } else if (f.group, f.subgroup) == (0xD3, 0x0F) {
            let choice = crate::border_styles::BorderFill::of_pids(self.doc, pair(&f.prefix_ids()), Some(f));
            self.state.border = (choice.border.is_some() || choice.fill.is_some()).then_some(choice);
        } else if f.group == 0xD3 && (0x0A..=0x0D).contains(&f.subgroup) {
            s.format.apply(f);
        } else if let Some((AdvanceKind::Down, amount)) = f.advance_spec() {
            if !self.begun {
                self.advance += amount;
            }
        } else if let Some(n) = f.cond_eop_lines() {
            self.paragraph.format.keep_next = n > 1;
        } else if let Some((kind, pid)) = f.note_on() {
            let blocks = without_number(self.part_of(pid));
            self.push(Inline::Note { end: kind == NoteKind::Endnote, blocks });
            self.skip = Some(Skip::Note);
        } else if let Some(pid) = f.comment_pid() {
            let sub = self.doc.wpd_prefix().and_then(|p| p.resolve_comment_subdoc_pid(pid));
            if let Some(sub) = sub {
                let blocks = self.part_of(sub);
                self.push(Inline::Comment(blocks));
            }
        } else if let Some(pid) = f.page_number_format_pid() {
            self.page_number_format = self.doc.page_num_format_by_pid(pid).or(self.page_number_format.take());
        } else if let Some(kind) = f.inline_number_on() {
            self.number(kind);
        } else if let Some(level) = f.para_number_display_on() {
            self.outline.format_level(level).chars().for_each(|c| self.text(c));
            self.skip = Some(Skip::ParagraphNumber);
        } else if let Some(chars) = f.overstrike_chars() {
            chars.into_iter().for_each(|c| self.text(c));
        } else if let Some(pid) = f.bookmark_pid() {
            if let Some(b) = self.doc.wpd_prefix().and_then(|p| p.bookmark_by_pid(pid)).filter(|b| !b.is_quickmark) {
                let name: Rc<str> = b.name.as_str().into();
                match (b.is_selected_end, b.is_selected) {
                    // WP does not repeat the name at the end.
                    (true, _) => {
                        if let Some(name) = self.bookmarks.pop() {
                            self.push(Inline::BookmarkEnd(name));
                        }
                    }
                    (_, true) => {
                        self.bookmarks.push(name.clone());
                        self.push(Inline::BookmarkStart(name));
                    }
                    _ => {
                        self.push(Inline::BookmarkStart(name.clone()));
                        self.push(Inline::BookmarkEnd(name));
                    }
                }
            }
        } else if let Some(RefCode::LinkBegin(l)) = self.doc.ref_code(f) {
            let target = if l.bookmark.is_empty() { l.target } else { format!("{}#{}", l.target, l.bookmark) };
            if !self.link && !target.is_empty() {
                self.push(Inline::LinkStart(target.as_str().into()));
                self.link = true;
            }
        } else if (f.group, f.subgroup) == (0xD4, 0x36) {
            if std::mem::take(&mut self.link) {
                self.push(Inline::LinkEnd);
            }
        } else if self.in_body {
            self.page_code(f);
        }
    }

    fn page_code(&mut self, f: &RawVariableFunction) {
        if let Some((kind, pages, pid)) = f.header_footer_def() {
            let slot = match kind {
                HeaderFooterKind::HeaderA => 0,
                HeaderFooterKind::HeaderB => 1,
                HeaderFooterKind::FooterA => 2,
                HeaderFooterKind::FooterB => 3,
            };
            let on = pages != HeaderFooterOccurrence::Discontinue;
            self.page.headers[slot] = pid.filter(|&p| on && p > 0).map(|p| (pages, p));
        } else if let Some((w, h)) = f.paper_size_wpu() {
            (self.page.width, self.page.height) = (w, h);
        } else if let Some(v) = f.header_distance_wpu() {
            self.page.header_gap = v;
        } else if let Some(v) = f.footer_distance_wpu() {
            self.page.footer_gap = v;
        } else if let Some((at, _, _)) = f.page_number_position() {
            self.page.number = Some(at).filter(|a| *a != PageNumberPosition::None);
        } else if let Some(m) = f.page_number_method() {
            self.page.method = m;
        } else if let Some(n) = f.new_page_number() {
            self.page.first_page = Some(n.min(32_767) as u16);
        } else if let Some(mask) = f.suppress_mask() {
            self.page.suppressed = mask != 0;
        } else if let Some(spec) = f.delay_codes_spec() {
            // Codes for a later page: what differs on the first one is a title page.
            if let Some(codes) = self.doc.subdocument_tokens(spec.subdoc_pid) {
                let before = self.page.headers;
                for c in &codes {
                    if let Token::RawVariable(f) = c {
                        if f.header_footer_def().is_some() {
                            self.page_code(f);
                        }
                    }
                }
                self.page.suppressed |= spec.pages_to_delay == 1 && self.page.headers != before;
            }
        } else if let Some(def) = f.column_def_info() {
            if self.begun {
                self.end_paragraph();
            }
            self.page.columns = def;
        }
    }

    fn number(&mut self, kind: InlineNumberKind) {
        let f = self.format();
        match kind {
            InlineNumberKind::PageNumber => self.push(Inline::Field(Field::PageNumber, f)),
            InlineNumberKind::TotalPages => self.push(Inline::Field(Field::PageCount, f)),
            InlineNumberKind::FormattedPage => {
                // The cached text can hold a page number of its own, so it is not used.
                self.skip = Some(Skip::FormattedPage);
                for c in self.page_number_format.clone().unwrap_or_else(|| "\u{F920}".into()).chars() {
                    match c {
                        '\u{F920}' => self.push(Inline::Field(Field::PageNumber, f.clone())),
                        c if crate::wpd::FORMAT_TOTAL_PAGES.contains(&c) => self.push(Inline::Field(Field::PageCount, f.clone())),
                        // Chapters and volumes have no number in the other formats.
                        c if crate::wpd::FORMAT_PARTS.contains(&c) => {}
                        c => self.text(c),
                    }
                }
                self.begun = true;
                return;
            }
            InlineNumberKind::FootnoteNumber | InlineNumberKind::EndnoteNumber => {
                self.skip = Some(Skip::Number);
                return;
            }
            InlineNumberKind::Part(_) => return,
        }
        self.skip = Some(Skip::Number);
        self.begun = true;
    }

    fn style(&mut self, marker: StyleMarkerKind, pid: Option<u16>) {
        match marker {
            StyleMarkerKind::ParaBeginOn1 => {
                let name = pid.and_then(|p| self.doc.style_name_by_pid(p)).unwrap_or_default();
                let level = name.strip_prefix("Heading ").and_then(|n| n.trim().parse::<u8>().ok());
                self.paragraph.heading = level.filter(|n| (1..=9).contains(n));
                self.paragraph.style = (!name.is_empty()).then(|| name.as_str().into());
                self.in_style = true;
            }
            StyleMarkerKind::ParaEndOn => self.in_style = false,
            _ => {}
        }
    }

    fn tab(&mut self, a: TabAction) {
        let at_start = !self.begun;
        let wide = self.width();
        let stop = |at: i32, align, leader| Tab { at, align, leader };
        match a {
            TabAction::LeftIndent | TabAction::DoubleIndent => {
                let from = self.indent[0] + self.indent[2] + i32::from(self.state.format.first_line_wpu);
                if at_start {
                    let to = self.next_stop(from);
                    self.indent[0] = to;
                    self.indent[2] = -i32::from(self.state.format.first_line_wpu);
                    if a == TabAction::DoubleIndent {
                        self.indent[1] += to - from;
                    }
                } else {
                    // A number or word with the text hanging behind it.
                    let text = self.paragraph.content.iter().map(text_length).sum::<usize>() as i32;
                    let to = self.next_stop(from + text * self.base_size() as i32 * 24 / 50 / 6);
                    self.indent[2] = from - to - i32::from(self.state.format.first_line_wpu);
                    self.indent[0] = to;
                    self.push(Inline::Tab);
                }
                return;
            }
            TabAction::BackTab => {
                let to = self.indent[0] + self.indent[2];
                let back = to.rem_euclid(600);
                self.indent[2] -= if back == 0 { 600 } else { back };
                return;
            }
            TabAction::CenterOnMargins { .. } if at_start => {
                self.paragraph.format.justify = Justification::Center;
                return;
            }
            TabAction::FlushRight { dot_leader: false } if at_start => {
                self.paragraph.format.justify = Justification::Right;
                return;
            }
            TabAction::CenterOnMargins { dot_leader } => {
                self.paragraph.format.tabs.push(stop(wide / 2, TabAlign::Center, dot_leader));
            }
            TabAction::FlushRight { dot_leader } => {
                if self.paragraph.format.justify == Justification::Center {
                    // Centred and right text on one line: both by tab stops.
                    self.paragraph.format.justify = Justification::Left;
                    self.paragraph.format.tabs.push(stop(wide / 2, TabAlign::Center, false));
                    self.paragraph.content.insert(0, Inline::Tab);
                }
                self.paragraph.format.tabs.push(stop(wide, TabAlign::Right, dot_leader));
            }
            _ => {}
        }
        self.begun = true;
        self.push(Inline::Tab);
    }

    /// Width of the text, or of the cell.
    fn width(&self) -> i32 {
        match &self.table {
            Some(t) => t.table.columns.get(t.column).copied().unwrap_or(1200) - 200,
            None => (self.page.width.max(3000) - self.margins.0 - self.margins.1).max(600),
        }
    }

    fn end_of_line(&mut self, f: &RawVariableFunction) {
        if f.is_table_row() || f.is_table_cell() {
            self.cell(f);
        } else if f.is_table_off() {
            self.end_table();
        } else if f.is_hard_column() {
            if self.begun {
                self.push(Inline::ColumnBreak);
            } else {
                self.paragraph.content.push(Inline::ColumnBreak);
                self.begun = true;
            }
        } else if f.is_soft_eol() || f.is_soft_column() {
            if !f.is_soft_eol_without_space() {
                self.text(' ');
            }
        } else if f.is_hard_page() {
            self.hard_page();
        } else if f.is_hard_eol() {
            self.end_paragraph();
        }
    }

    // ---------------------------------------------------------------- tables

    fn start_table(&mut self, f: &RawVariableFunction) {
        if self.table.is_some() {
            return;
        }
        if self.begun || !self.paragraph.content.is_empty() {
            self.end_paragraph();
        }
        self.section();
        if self.new_page {
            self.end_paragraph();
        }
        self.outer.push((std::mem::take(&mut self.blocks), std::mem::take(&mut self.paragraph)));
        let nd = f.non_deletable_and_deletable().map(|(nd, _)| nd.to_vec()).unwrap_or_default();
        let at = nd.get(2..4).map_or(0, |b| i32::from(u16::from_le_bytes([b[0], b[1]])));
        let mut table = Table::default();
        match nd.get(1) {
            Some(2) => table.centered = true,
            Some(4) => table.indent = at - self.margins.0,
            _ => {}
        }
        self.table = Some(TableState {
            table,
            formats: Vec::new(),
            look: TableLook::parse(f, self.doc.wpd_prefix()),
            column: 0,
            place: Vec::new(),
            state: self.state.clone(),
        });
    }

    /// The text so far belongs to the cell that ends here.
    fn close_cell(&mut self) {
        if self.paragraph.content.is_empty() && !self.blocks.is_empty() && !self.begun {
            self.paragraph = Paragraph::default();
        } else {
            self.end_paragraph();
        }
        let blocks = std::mem::take(&mut self.blocks);
        let Some(t) = &mut self.table else { return };
        if let Some(c) = t.table.rows.last_mut().and_then(|r| r.cells.last_mut()).filter(|_| t.column > 0) {
            if c.blocks.is_empty() {
                c.blocks = blocks;
            }
        }
    }

    fn cell(&mut self, f: &RawVariableFunction) {
        if self.table.is_none() {
            return;
        }
        let first = self.table.as_ref().is_some_and(|t| t.table.rows.is_empty());
        if !first {
            self.close_cell();
        }
        let prefix = self.doc.wpd_prefix();
        let Some(t) = &mut self.table else { return };
        if f.is_table_row() {
            let header = crate::native_table::row_format(f).is_header;
            t.table.rows.push(Row { header, cells: Vec::new() });
            t.column = 0;
        }
        let row = t.table.rows.len().saturating_sub(1);
        let span = f.table_cell_meta().span;
        let width = usize::from(span.col_span.max(1));
        let column = t.column;
        t.column += width;
        t.place.resize(t.place.len().max(t.column), (0, 0));
        self.state = t.state.clone();
        if span.covered_from_above {
            let (above, n) = t.place[column];
            if let Some(c) = t.table.rows.get_mut(above).and_then(|r| r.cells.get_mut(n)) {
                c.rows = c.rows.max((row - above + 1).min(255) as u8);
            }
            // Text here is not shown; it goes to a cell that is thrown away.
            t.column = column + width;
            return;
        }
        let Some(r) = t.table.rows.last_mut() else { return };
        t.place[column..column + width].fill((row, r.cells.len()));
        let mut cell = Cell { columns: span.col_span.max(1), rows: span.row_span.max(1), ..Cell::default() };
        // Counted again from the cells below that are covered.
        cell.rows = 1;
        let format = t.formats.get(column);
        if let Some(c) = CellCode::parse(f) {
            let style = c.style(prefix, row, column);
            let line = |e: Option<crate::codes::BorderEdgeStyle>| {
                e.map(|e| match e.style {
                    BorderLineStyle::None => CellLine::None,
                    BorderLineStyle::Double => CellLine::Double,
                    BorderLineStyle::Thick | BorderLineStyle::ThinThick | BorderLineStyle::ThickThin => CellLine::Thick,
                    _ => CellLine::Single,
                })
            };
            cell.lines = [line(style.border_top), line(style.border_left), line(style.border_bottom), line(style.border_right)];
            if !t.look.has_default_line() {
                cell.lines.iter_mut().for_each(|l| *l = l.or(Some(CellLine::None)));
            }
            cell.fill = style.fill_rgb;
            cell.vertical = match style.vert_align {
                TableVertAlign::Top => 0,
                TableVertAlign::Center => 1,
                TableVertAlign::Bottom => 2,
            };
            let justify = style.justify.or(format.map(|f| f.justify)).unwrap_or(CellJustify::Left);
            if justify != CellJustify::Left {
                self.state.justify = justify.paragraph();
            }
            let attributes = if style.attributes.is_empty() { format.map(|f| f.attributes.clone()).unwrap_or_default() } else { style.attributes };
            for a in attributes {
                let n = &mut self.state.attributes[a.to_wpd_code() as usize & 31];
                *n = n.saturating_add(1);
            }
        }
        r.cells.push(cell);
    }

    fn end_table(&mut self) {
        self.close_cell();
        let Some(t) = self.table.take() else { return };
        self.state = t.state;
        if let Some((blocks, paragraph)) = self.outer.pop() {
            (self.blocks, self.paragraph) = (blocks, paragraph);
        }
        (self.indent, self.begun) = ([0; 3], false);
        self.blocks.push(Block::Table(t.table));
    }

    // -------------------------------------------------------------- graphics

    fn graphic(&mut self, f: &RawVariableFunction) {
        if let Some(l) = self.doc.wpd_prefix().and_then(|p| crate::native_graphics::LineSpec::read(f, p)) {
            if !l.vertical {
                self.push(Inline::Rule);
            }
            return;
        }
        let Some(b) = self.doc.wpd_prefix().and_then(|p| crate::native_graphics::BoxSpec::read(f, p)) else { return };
        let size = |(kind, v): (u8, u16)| if kind == 0 { i32::from(v) } else { 0 };
        let (width, height) = (size(b.width), size(b.height));
        let in_line = b.anchor() == BoxAnchor::Character;
        if b.kind() == GraphicsBoxKind::TextBox || b.text_pid != 0 {
            let blocks = self.part_of(b.text_pid);
            self.push(Inline::TextBox(TextBox { blocks, width, height, border: b.border.as_ref().is_some_and(|b| b.has_lines()) }));
        } else if let Some(g) = self.doc.graphics_packet(b.image_pid) {
            let natural = g.decoded().natural_size_wpu();
            let (width, height) = match (width, height) {
                (0, 0) => natural,
                (0, h) => ((i64::from(h) * i64::from(natural.0) / i64::from(natural.1.max(1))) as i32, h),
                (w, 0) => (w, (i64::from(w) * i64::from(natural.1) / i64::from(natural.0.max(1))) as i32),
                both => both,
            };
            self.push(Inline::Picture(Picture { data: PictureData::Graphic(g), width, height, in_line }));
        }
        if b.caption_pid != 0 {
            let caption = self.part_of(b.caption_pid);
            self.push(Inline::TextBox(TextBox { blocks: caption, width, height: 0, border: false }));
        }
        self.begun |= in_line;
    }
}

fn pair(ids: &[u16]) -> [u16; 2] {
    [ids.first().copied().unwrap_or(0), ids.get(1).copied().unwrap_or(0)]
}

fn text_length(i: &Inline) -> usize {
    match i {
        Inline::Text(t, _) => t.chars().count(),
        _ => 0,
    }
}

/// A note begins with its number, which the other formats make themselves.
fn without_number(mut blocks: Vec<Block>) -> Vec<Block> {
    if let Some(Block::Paragraph(p)) = blocks.first_mut() {
        while matches!(p.content.first(), Some(Inline::Tab)) {
            p.content.remove(0);
        }
        if let Some(Inline::Text(t, _)) = p.content.first_mut() {
            *t = t.trim_start_matches([' ', '\u{A0}']).to_string();
            if t.is_empty() {
                p.content.remove(0);
            }
        }
    }
    blocks
}
