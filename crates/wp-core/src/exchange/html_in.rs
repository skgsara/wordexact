//! Reads HTML: what a browser shows as text, with the formats of elements, of `style` attributes
//! and of simple rules in `style` elements. No scripts, nothing from the network; pictures only
//! when they are in the file itself or beside it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;

use super::numbering::Kind;
use super::{attr, xml, Block, Cell, CellLine, CharFormat, Flow, Inline, LineSpacing, Marker, Paragraph};
use super::{PageLayout, ParagraphFormat, Picture, PictureData, Row, Section, Table, MAX_TEXT};
use crate::layout::Justification;

const MAX_OPEN: usize = 400;
const MAX_RULES: usize = 5000;
/// Largest picture file read from beside the page.
const MAX_PICTURE: u64 = 64 << 20;

#[derive(Clone)]
struct Style {
    chars: CharFormat,
    justify: Justification,
    left: i32,
    right: i32,
    first: i32,
    line: LineSpacing,
    fill: Option<[u8; 3]>,
    keep_blanks: bool,
    hidden: bool,
    /// In 1/50 pt, for lengths in `em`.
    size: u32,
}

/// Formats an element has for itself, not for those in it.
#[derive(Default, Clone)]
struct Own {
    top: Option<i32>,
    bottom: Option<i32>,
    border: Option<bool>,
    fill: Option<[u8; 3]>,
    page_break: bool,
    page_break_after: bool,
    width: Option<Width>,
    height: Option<i32>,
    lines: [Option<CellLine>; 4],
    vertical: u8,
    block: Option<bool>,
}

#[derive(Clone, Copy)]
enum Width {
    Length(i32),
    Percent(i32),
}

struct Open {
    name: String,
    before: Style,
    own: Own,
    /// What the end of the element does.
    ends: Ends,
}

#[derive(PartialEq)]
enum Ends {
    Nothing,
    Block,
    Link,
    List,
    Item,
    Table,
    Row,
    Cell,
    Notes,
    Note(String),
    Header,
    Tab,
    Title,
}

struct List {
    ordered: bool,
    number: u32,
    kind: Kind,
}

struct TableState {
    rows: Vec<Row>,
    /// Widths that the page gives, by column.
    widths: BTreeMap<usize, Width>,
    /// Columns still covered from above in the rows that follow.
    covered: Vec<u32>,
    column: usize,
    head: bool,
    lines: bool,
    padding: Option<i32>,
    own: Own,
    centered: bool,
    left: i32,
    outer: Frame,
}

/// The text that is being made.
#[derive(Default)]
struct Frame {
    blocks: Vec<Block>,
    line: Vec<Inline>,
    marker: Option<Marker>,
}

struct Reader<'a> {
    src: &'a str,
    at: usize,
    st: Style,
    open: Vec<Open>,
    frame: Frame,
    outer: Vec<Frame>,
    /// Space that belongs below the paragraph before.
    gap: i32,
    /// The next paragraph starts a page; the block around it has these formats.
    page_break: bool,
    block: Vec<(Own, Option<u8>)>,
    lists: Vec<List>,
    tables: Vec<TableState>,
    rules: Vec<(Option<String>, Option<String>, String)>,
    targets: BTreeSet<String>,
    /// Notes whose text is in the page.
    note_texts: BTreeSet<String>,
    notes: BTreeMap<String, Vec<Block>>,
    note_marks: Vec<(String, bool)>,
    in_notes: usize,
    title: String,
    page: PageLayout,
    header: Option<Vec<Block>>,
    flow: Flow,
    folder: Option<&'a Path>,
    letters: usize,
}

pub fn read(bytes: &[u8], path: Option<&Path>) -> Flow {
    let src = crate::convert::decode_text_bytes(&in_utf8(bytes));
    let st = Style {
        chars: CharFormat::default(),
        justify: Justification::Left,
        left: 0,
        right: 0,
        first: 0,
        line: LineSpacing::Lines(0x1_0000),
        fill: None,
        keep_blanks: false,
        hidden: false,
        size: 600,
    };
    let mut r = Reader {
        src: &src,
        at: 0,
        st,
        open: Vec::new(),
        frame: Frame::default(),
        outer: Vec::new(),
        gap: 0,
        page_break: false,
        block: Vec::new(),
        lists: Vec::new(),
        tables: Vec::new(),
        rules: Vec::new(),
        targets: link_targets(&src),
        note_texts: note_texts(&src),
        notes: BTreeMap::new(),
        note_marks: Vec::new(),
        in_notes: 0,
        title: String::new(),
        page: PageLayout::default(),
        header: None,
        flow: Flow::default(),
        folder: path.and_then(Path::parent),
        letters: 0,
    };
    r.run();
    r.finish()
}

/// Pages of other character sets say so near their beginning.
fn in_utf8(bytes: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    if std::str::from_utf8(bytes).is_ok() || bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return bytes.into();
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_ascii_lowercase();
    let page = head.split("charset=").nth(1).map(|s| s.trim_start_matches(['"', '\'']));
    let page = match page {
        Some(s) if s.starts_with("windows-125") => s[8..].chars().take(4).collect::<String>().parse().unwrap_or(1252),
        Some(s) if s.starts_with("macintosh") => 10_000,
        _ => 1252,
    };
    bytes.iter().map(|&b| super::codepage::letter(page, b)).collect::<String>().into_bytes().into()
}

/// Notes with a text: places with a name that is one of a note.
fn note_texts(src: &str) -> BTreeSet<String> {
    let names = src.match_indices(" id=").filter_map(|(i, _)| {
        let rest = src[i + 4..].trim_start_matches(['"', '\'']);
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len());
        note_number(&rest[..end])
    });
    names.map(|n| n.1).collect()
}

/// The places in the page that links go to.
fn link_targets(src: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (i, _) in src.match_indices("=\"#").chain(src.match_indices("='#")).chain(src.match_indices("=#")) {
        let rest = src[i + 1..].trim_start_matches(['"', '\'', '#']);
        let end = rest.find(['"', '\'', '>', ' ', '<']).unwrap_or(rest.len());
        out.insert(unescape(&rest[..end]));
        if out.len() > 100_000 {
            break;
        }
    }
    out
}

impl<'a> Reader<'a> {
    fn run(&mut self) {
        let b = self.src.as_bytes();
        while self.at < b.len() && self.letters < MAX_TEXT {
            let rest = &self.src[self.at..];
            let next = b.get(self.at + 1).copied().unwrap_or(b' ');
            if b[self.at] != b'<' || !(next.is_ascii_alphabetic() || matches!(next, b'/' | b'!' | b'?')) {
                let from = usize::from(b[self.at] == b'<');
                let end = b[self.at + from..].iter().position(|&c| c == b'<').map_or(b.len(), |i| self.at + from + i);
                let text = &self.src[self.at..end];
                self.at = end;
                self.text(text);
                continue;
            }
            if let Some(r) = rest.strip_prefix("<!--") {
                self.at += 4 + r.find("-->").map_or(r.len(), |i| i + 3);
                continue;
            }
            let Some(end) = tag_end(&b[self.at..]) else {
                // No end: the rest is text, as the older reader had it.
                self.at = b.len();
                self.text(rest);
                break;
            };
            let tag = &self.src[self.at + 1..self.at + end];
            self.at += end + 1;
            if matches!(next, b'!' | b'?') {
                continue;
            }
            if let Some(name) = tag.strip_prefix('/') {
                let name = name.trim().to_ascii_lowercase();
                self.close(&name);
                continue;
            }
            let stop = tag.find(|c: char| c.is_ascii_whitespace() || c == '/').unwrap_or(tag.len());
            let name = tag[..stop].to_ascii_lowercase();
            let attributes = attributes(&tag[stop..]);
            if matches!(name.as_str(), "script" | "style" | "template" | "noscript" | "svg" | "math" | "object" | "select" | "textarea") {
                if tag.ends_with('/') {
                    continue;
                }
                let src = self.src;
                let content = &src[self.at..];
                let end = end_tag(content, &name);
                if name == "style" {
                    self.read_rules(&content[..end]);
                }
                if matches!(name.as_str(), "math" | "textarea") {
                    self.text(&without_tags(&content[..end]));
                }
                self.at += end + content[end..].find('>').map_or(content.len() - end, |i| i + 1);
                continue;
            }
            self.element(&name, &attributes);
        }
    }

    // ------------------------------------------------------------------ text

    fn text(&mut self, raw: &str) {
        let text = unescape(raw);
        if self.open.last().is_some_and(|o| o.ends == Ends::Title) {
            self.title.push_str(&text);
            return;
        }
        if self.st.hidden {
            return;
        }
        let f = self.st.chars.clone();
        for c in text.chars() {
            self.letters += 1;
            match c {
                '\n' if self.st.keep_blanks => self.frame.line.push(Inline::LineBreak),
                '\t' if self.st.keep_blanks => self.frame.line.push(Inline::Tab),
                '\r' => {}
                ' ' | '\n' | '\t' | '\u{C}' if !self.st.keep_blanks => {
                    // One blank for several, none at the start of a line.
                    let after_blank = match self.frame.line.iter().rev().find(|i| !matches!(i, Inline::BookmarkStart(_) | Inline::BookmarkEnd(_))) {
                        None | Some(Inline::LineBreak | Inline::PageBreak | Inline::Tab) => true,
                        Some(Inline::Text(t, _)) => t.ends_with(' '),
                        _ => false,
                    };
                    if !after_blank {
                        self.letter(' ', &f);
                    }
                }
                '\u{AD}' => self.frame.line.push(Inline::SoftHyphen),
                '\u{2011}' => self.frame.line.push(Inline::HardHyphen),
                c if c < ' ' => {}
                c => self.letter(c, &f),
            }
        }
    }

    fn letter(&mut self, c: char, f: &CharFormat) {
        match self.frame.line.last_mut() {
            Some(Inline::Text(t, last)) if last == f => t.push(c),
            _ => self.frame.line.push(Inline::Text(c.into(), f.clone())),
        }
    }

    // ---------------------------------------------------------------- blocks

    /// End the paragraph, if there is one. The number of a list item waits for text.
    fn flush(&mut self) {
        self.end_line(false);
    }

    fn end_line(&mut self, end_of_item: bool) {
        let mut line = std::mem::take(&mut self.frame.line);
        // A blank at the end does not count, nor a break behind text.
        if let Some(Inline::Text(t, _)) = line.last_mut() {
            let keep = t.trim_end_matches(' ').len();
            t.truncate(keep);
            if t.is_empty() {
                line.pop();
            }
        }
        if line.is_empty() && !end_of_item {
            return;
        }
        let marker = self.frame.marker.take();
        if line.is_empty() && marker.is_none() {
            return;
        }
        if matches!(line.last(), Some(Inline::LineBreak)) {
            line.pop();
        }
        let (own, heading) = self.block.last().cloned().unwrap_or_default();
        let format = ParagraphFormat {
            justify: self.st.justify,
            left: self.st.left,
            right: self.st.right,
            first: if marker.is_some() { -300 } else { self.st.first },
            before: std::mem::take(&mut self.gap),
            after: 0,
            line: self.st.line,
            page_break_before: std::mem::take(&mut self.page_break),
            border: own.border.unwrap_or(false),
            fill: own.fill.or(self.st.fill),
            ..ParagraphFormat::default()
        };
        self.frame.blocks.push(Block::Paragraph(Paragraph { format, heading, style: None, marker, content: line }));
    }

    /// Space between blocks: the larger one counts.
    fn space(&mut self, v: i32) {
        self.gap = self.gap.max(v);
    }

    fn element(&mut self, name: &str, attributes: &[(String, String)]) {
        if self.open.len() >= MAX_OPEN {
            // Pages with many FONT elements that never end: forget the oldest that only has a format.
            match self.open.iter().position(|o| o.ends == Ends::Nothing) {
                Some(i) => drop(self.open.remove(i)),
                None => return,
            }
        }
        // Elements that end one before them without saying so.
        match name {
            "li" => self.close_up_to(&["li"], &["ul", "ol", "menu", "dir"]),
            "dt" | "dd" => self.close_up_to(&["dt", "dd"], &["dl"]),
            "tr" => self.close_up_to(&["tr"], &["table"]),
            "td" | "th" => self.close_up_to(&["td", "th"], &["table"]),
            "thead" | "tbody" | "tfoot" => self.close_up_to(&["thead", "tbody", "tfoot"], &["table"]),
            _ => {}
        }
        if is_block(name) && self.open.last().is_some_and(|o| o.name == "p") {
            self.close("p");
        }
        let get = |n: &str| attributes.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        let class = get("class").unwrap_or("").to_string();
        let before = self.st.clone();
        let mut own = Own::default();
        self.by_element(name, &mut own);
        self.by_attributes(name, &get, &mut own);
        let classes: Vec<&str> = class.split_whitespace().collect();
        let rules: Vec<String> = self
            .rules
            .iter()
            .filter(|(n, c, _)| n.as_deref().is_none_or(|n| n == name) && c.as_deref().is_none_or(|c| classes.contains(&c)))
            .map(|r| r.2.clone())
            .collect();
        for css in rules.iter().map(String::as_str).chain(get("style")) {
            self.css(css, &mut own, name);
        }
        if let Some(id) = get("id").or(get("name").filter(|_| name == "a")) {
            if self.targets.contains(id) && self.in_notes == 0 && !id.starts_with("fnref") && !id.starts_with("enref") {
                let id: Rc<str> = id.into();
                self.frame.line.push(Inline::BookmarkStart(id.clone()));
                self.frame.line.push(Inline::BookmarkEnd(id));
            }
        }
        let mut ends = Ends::Nothing;
        match name {
            "br" => {
                if get("style").is_some_and(|s| s.contains("break-after")) {
                    self.frame.line.push(Inline::PageBreak);
                } else {
                    // A line that is empty but for its break stays.
                    self.frame.line.push(Inline::LineBreak);
                }
                self.st = before;
                return;
            }
            "hr" => {
                self.flush();
                if classes.contains(&"page-break") {
                    self.page_break = true;
                } else {
                    self.frame.line.push(Inline::Rule);
                    self.flush();
                }
                self.st = before;
                return;
            }
            "img" => {
                self.picture(get("src").unwrap_or(""), &get, &own);
                self.st = before;
                return;
            }
            "meta" => {
                let content = get("content").unwrap_or("").trim().to_string();
                let s = &mut self.flow.summary;
                match get("name").unwrap_or("").to_ascii_lowercase().as_str() {
                    "author" => s.author = content,
                    "keywords" => s.keywords = content,
                    "description" => s.abstract_text = content,
                    "subject" => s.subject = content,
                    _ => {}
                }
                self.st = before;
                return;
            }
            "col" => {
                if let (Some(t), Some(w)) = (self.tables.last_mut(), own.width) {
                    let n = get("span").and_then(|s| s.parse().ok()).unwrap_or(1usize).clamp(1, 64);
                    for _ in 0..n {
                        let at = t.widths.len();
                        t.widths.insert(at, w);
                    }
                } else if let Some(t) = self.tables.last_mut() {
                    let at = t.widths.len();
                    t.widths.insert(at, Width::Length(0));
                }
                self.st = before;
                return;
            }
            "input" | "link" | "base" | "area" | "wbr" | "param" | "source" | "track" | "embed" => {
                self.st = before;
                return;
            }
            "title" => ends = Ends::Title,
            "a" => {
                let target = get("href").unwrap_or("").trim();
                let note = target.strip_prefix('#').and_then(note_number);
                let inside = self.in_notes > 0 || self.open.iter().any(|o| matches!(o.ends, Ends::Note(_)));
                if let Some((end, id)) = note.filter(|_| !inside && self.has_note(target)) {
                    self.note_marks.push((id, end));
                    self.frame.line.push(Inline::Note { end, blocks: Vec::new() });
                    self.st.hidden = true;
                } else if note_of_link(target) && inside {
                    self.st.hidden = true;
                } else if !target.is_empty() && !target.to_ascii_lowercase().starts_with("javascript:") {
                    let target = target.replace("%20", " ");
                    self.frame.line.push(Inline::LinkStart(target.as_str().into()));
                    ends = Ends::Link;
                }
            }
            "ul" | "ol" | "menu" | "dir" => {
                self.flush();
                let kind = match get("type") {
                    Some("a") => Kind::LowerLetter,
                    Some("A") => Kind::UpperLetter,
                    Some("i") => Kind::LowerRoman,
                    Some("I") => Kind::UpperRoman,
                    _ => Kind::Decimal,
                };
                let start = get("start").and_then(|s| s.parse::<u32>().ok()).unwrap_or(1).clamp(1, 100_000);
                self.lists.push(List { ordered: name == "ol", number: start - 1, kind });
                if self.st.left == before.left {
                    self.st.left = self.st.left.saturating_add(600);
                }
                if self.lists.len() == 1 {
                    self.space(own.top.unwrap_or(0));
                }
                ends = Ends::List;
            }
            "li" => {
                self.flush();
                let depth = self.lists.len();
                if let Some(l) = self.lists.last_mut() {
                    l.number = get("value").and_then(|v| v.parse().ok()).unwrap_or(l.number.saturating_add(1));
                    let text = if l.ordered { format!("{}.", l.kind.write(l.number)) } else { ["•", "o"][(depth - 1) % 2].to_string() };
                    self.frame.marker =
                        Some(Marker { text, format: self.st.chars.clone(), level: (depth - 1).min(8) as u8, bullet: !l.ordered });
                }
                ends = Ends::Item;
            }
            "table" => {
                self.flush();
                self.start_table(&get, own.clone(), &before);
                ends = Ends::Table;
            }
            "tr" if !self.tables.is_empty() => {
                self.start_row();
                ends = Ends::Row;
            }
            "td" | "th" if !self.tables.is_empty() => {
                if self.tables.last().is_some_and(|t| t.rows.is_empty()) {
                    self.start_row();
                }
                self.start_cell(name == "th", &get, &own);
                ends = Ends::Cell;
            }
            "section" if classes.contains(&"notes") => {
                self.flush();
                self.in_notes += 1;
                ends = Ends::Notes;
            }
            "div" if get("id").is_some_and(|id| self.in_notes > 0 || self.is_noted(id)) => {
                self.flush();
                self.outer.push(std::mem::take(&mut self.frame));
                ends = Ends::Note(get("id").and_then(note_number).map(|n| n.1).unwrap_or_default());
            }
            "header" if self.frame.blocks.is_empty() && self.outer.is_empty() && self.header.is_none() => {
                self.flush();
                self.outer.push(std::mem::take(&mut self.frame));
                ends = Ends::Header;
            }
            "span" if own.width.is_some() && own.block == Some(false) => ends = Ends::Tab,
            _ if is_block(name) || own.block == Some(true) => {
                self.flush();
                self.space(own.top.unwrap_or(0));
                self.page_break |= own.page_break;
                let level = name.strip_prefix('h').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=6).contains(n));
                let level = level.or_else(|| self.block.last().and_then(|b| b.1));
                let outer = self.block.last().map(|b| b.0.clone()).unwrap_or_default();
                let own = Own { border: own.border.or(outer.border), fill: own.fill.or(outer.fill), ..own.clone() };
                self.block.push((own, level));
                ends = Ends::Block;
            }
            _ => {}
        }
        self.open.push(Open { name: name.to_string(), before, own, ends });
    }

    /// Is there text for the note that `target` goes to?
    fn has_note(&self, target: &str) -> bool {
        let note = target.strip_prefix('#').and_then(note_number);
        note.is_some_and(|(_, id)| self.note_texts.contains(&id))
    }

    /// Does a mark in the text go to this note?
    fn is_noted(&self, id: &str) -> bool {
        note_number(id).is_some_and(|(_, id)| self.note_marks.iter().any(|m| m.0 == id))
    }

    fn close_up_to(&mut self, names: &[&str], stop: &[&str]) {
        let found = self.open.iter().rposition(|o| names.contains(&o.name.as_str()));
        let wall = self.open.iter().rposition(|o| stop.contains(&o.name.as_str()));
        if let Some(i) = found.filter(|&i| wall.is_none_or(|w| w < i)) {
            while self.open.len() > i {
                self.pop();
            }
        }
    }

    fn close(&mut self, name: &str) {
        let Some(i) = self.open.iter().rposition(|o| o.name == name) else {
            if name == "p" {
                self.flush();
            }
            return;
        };
        // An end in a cell does not reach what is around the table.
        let wall = self.open.iter().rposition(|o| matches!(o.ends, Ends::Cell | Ends::Note(_)));
        if wall.is_some_and(|w| w > i) && !matches!(name, "table" | "tr" | "section" | "thead" | "tbody" | "tfoot") {
            return;
        }
        while self.open.len() > i {
            self.pop();
        }
    }

    fn pop(&mut self) {
        let Some(o) = self.open.pop() else { return };
        match o.ends {
            Ends::Nothing | Ends::Title => {}
            Ends::Block => {
                self.flush();
                self.block.pop();
                self.space(o.own.bottom.unwrap_or(0));
                self.page_break |= o.own.page_break_after;
            }
            Ends::Link => self.frame.line.push(Inline::LinkEnd),
            Ends::Tab => self.frame.line.push(Inline::Tab),
            Ends::List => {
                self.flush();
                self.lists.pop();
                if self.lists.is_empty() {
                    self.space(o.own.bottom.unwrap_or(0));
                }
            }
            Ends::Item => self.end_line(true),
            Ends::Cell => self.end_cell(),
            Ends::Row => {}
            Ends::Table => self.end_table(),
            Ends::Notes => self.in_notes -= 1,
            Ends::Note(id) => {
                self.flush();
                let blocks = std::mem::replace(&mut self.frame, self.outer.pop().unwrap_or_default()).blocks;
                self.notes.insert(id, without_blank(blocks));
                self.gap = 0;
            }
            Ends::Header => {
                self.flush();
                let blocks = std::mem::replace(&mut self.frame, self.outer.pop().unwrap_or_default()).blocks;
                self.header = Some(blocks);
                self.gap = 0;
            }
        }
        self.st = o.before;
    }

    // --------------------------------------------------------------- formats

    fn by_element(&mut self, name: &str, own: &mut Own) {
        let em = self.st.size as i32 * 24 / 50; // in WPU
        let f = &mut self.st.chars;
        match name {
            "b" | "strong" => f.set(attr::BOLD, true),
            "th" => {
                f.set(attr::BOLD, true);
                self.st.justify = Justification::Center;
            }
            "i" | "em" | "cite" | "var" | "dfn" | "address" => f.set(attr::ITALIC, true),
            "u" => f.set(attr::UNDERLINE, true),
            "ins" => f.set(attr::REDLINE, true),
            "s" | "strike" | "del" => f.set(attr::STRIKEOUT, true),
            "sup" => f.set(attr::SUPERSCRIPT, true),
            "sub" => f.set(attr::SUBSCRIPT, true),
            "tt" | "code" | "kbd" | "samp" | "pre" | "xmp" => {
                f.font = Some("Courier New".into());
                if matches!(name, "pre" | "xmp") {
                    self.st.keep_blanks = true;
                    (own.top, own.bottom) = (Some(em), Some(em));
                }
            }
            "mark" => f.highlight = Some([255, 255, 0]),
            "big" => self.set_size(self.st.size * 6 / 5),
            "small" => self.set_size(self.st.size * 5 / 6),
            "center" => self.st.justify = Justification::Center,
            "blockquote" => {
                self.st.left = self.st.left.saturating_add(600);
                self.st.right = self.st.right.saturating_add(600);
                (own.top, own.bottom) = (Some(em), Some(em));
            }
            "dd" => self.st.left = self.st.left.saturating_add(600),
            "p" | "dl" | "ul" | "ol" => (own.top, own.bottom) = (Some(em), Some(em)),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                f.set(attr::BOLD, true);
                let percent = [200, 150, 117, 100, 83, 67][usize::from(name.as_bytes()[1] - b'1')];
                self.set_size(600 * percent / 100);
                let gap = self.st.size as i32 * 24 / 50 * 2 / 3;
                (own.top, own.bottom) = (Some(gap), Some(gap));
            }
            "nobr" => {}
            _ => {}
        }
    }

    fn set_size(&mut self, size: u32) {
        let size = size.clamp(100, 60_000);
        self.st.size = size;
        self.st.chars.size = (size != 600).then_some(size);
    }

    fn by_attributes<'b>(&mut self, name: &str, get: &impl Fn(&str) -> Option<&'b str>, own: &mut Own) {
        if let Some(a) = get("align").filter(|_| name != "table" && name != "img") {
            self.align(a);
        }
        if let Some(v) = get("valign") {
            own.vertical = vertical(v);
        }
        if let Some(c) = get("bgcolor").filter(|_| name != "body").and_then(color) {
            own.fill = Some(c);
        }
        if name == "font" {
            if let Some(face) = get("face").and_then(|f| f.split(',').next()).map(|f| f.trim().trim_matches(['"', '\''])).filter(|f| !f.is_empty()) {
                self.st.chars.font = Some(face.into());
            }
            if let Some(c) = get("color").and_then(color) {
                self.st.chars.color = Some(c).filter(|c| *c != [0; 3]);
            }
            if let Some(n) = get("size") {
                let step = match (n.strip_prefix('+'), n.strip_prefix('-')) {
                    (Some(n), _) => 3 + n.trim().parse::<i32>().unwrap_or(0),
                    (_, Some(n)) => 3 - n.trim().parse::<i32>().unwrap_or(0),
                    _ => n.trim().parse().unwrap_or(3),
                };
                self.set_size([375, 500, 600, 675, 900, 1200, 1800][(step.clamp(1, 7) - 1) as usize]);
            }
        }
        let size = |v: &str| {
            let v = v.trim();
            match v.strip_suffix('%') {
                Some(p) => p.trim().parse::<i32>().ok().map(|p| Width::Percent(p.clamp(0, 100))),
                None => v.trim_end_matches("px").parse::<i32>().ok().map(|n| Width::Length(n.clamp(0, 5000) * 25 / 2)),
            }
        };
        own.width = get("width").and_then(size);
        if let Some(Width::Length(h)) = get("height").and_then(size) {
            own.height = Some(h);
        }
    }

    fn align(&mut self, v: &str) {
        self.st.justify = match v.trim().to_ascii_lowercase().as_str() {
            "center" | "middle" | "-webkit-center" => Justification::Center,
            "right" | "end" => Justification::Right,
            "justify" => Justification::Full,
            "left" | "start" => Justification::Left,
            _ => return,
        }
    }

    fn length(&self, v: &str) -> Option<i32> {
        let v = v.trim();
        let split = v.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(v.len());
        let n: f64 = v[..split].parse().ok().filter(|n: &f64| n.is_finite())?;
        let wpu = match v[split..].to_ascii_lowercase().as_str() {
            "in" => n * 1200.0,
            "cm" => n * 1200.0 / 2.54,
            "mm" => n * 120.0 / 2.54,
            "pt" => n * 1200.0 / 72.0,
            "pc" => n * 200.0,
            "px" => n * 12.5,
            "em" => n * f64::from(self.st.size) / 3.0,
            "rem" => n * 200.0,
            "ex" => n * f64::from(self.st.size) / 6.0,
            "" if n == 0.0 => 0.0,
            _ => return None,
        };
        Some(wpu.clamp(-100_000.0, 100_000.0).round() as i32)
    }

    fn css(&mut self, css: &str, own: &mut Own, name: &str) {
        for d in css.split(';') {
            let Some((key, v)) = d.split_once(':') else { continue };
            let (key, v) = (key.trim().to_ascii_lowercase(), v.trim().trim_end_matches("!important").trim());
            let low = v.to_ascii_lowercase();
            match key.as_str() {
                "text-align" => self.align(v),
                "font-weight" => {
                    let bold = matches!(low.as_str(), "bold" | "bolder") || low.parse::<u32>().is_ok_and(|n| n >= 600);
                    self.st.chars.set(attr::BOLD, bold);
                }
                "font-style" => self.st.chars.set(attr::ITALIC, matches!(low.as_str(), "italic" | "oblique")),
                "font-variant" | "font-variant-caps" => self.st.chars.set(attr::SMALL_CAPS, low.contains("small-caps")),
                "text-transform" => self.st.chars.set(attr::CAPS, low == "uppercase"),
                "text-decoration" | "text-decoration-line" => {
                    let under = low.contains("underline");
                    self.st.chars.set(attr::DOUBLE_UNDERLINE, under && low.contains("double"));
                    self.st.chars.set(attr::UNDERLINE, under && !low.contains("double"));
                    self.st.chars.set(attr::STRIKEOUT, low.contains("line-through"));
                }
                "text-shadow" => self.st.chars.set(attr::SHADOW, low != "none"),
                "-webkit-text-stroke" => self.st.chars.set(attr::OUTLINE, !low.starts_with('0') || low.starts_with("0.")),
                "vertical-align" if matches!(name, "td" | "th") => own.vertical = vertical(v),
                "vertical-align" => {
                    self.st.chars.set(attr::SUPERSCRIPT, low == "super");
                    self.st.chars.set(attr::SUBSCRIPT, low == "sub");
                }
                "color" => {
                    if low != "transparent" {
                        self.st.chars.color = color(v).filter(|c| *c != [0; 3]);
                    }
                }
                "background" | "background-color" => {
                    let c = low.split_whitespace().find_map(color).filter(|c| *c != [255; 3]);
                    if is_block(name) || matches!(name, "td" | "th") {
                        own.fill = c;
                    } else if !matches!(name, "body" | "html" | "table" | "tr") {
                        self.st.chars.highlight = c;
                    }
                }
                "font-family" => {
                    let face = v.split(',').next().unwrap_or("").trim().trim_matches(['"', '\'']);
                    let face = match face.to_ascii_lowercase().as_str() {
                        "" | "inherit" | "initial" => continue,
                        "serif" => "Times New Roman",
                        "sans-serif" => "Arial",
                        "monospace" => "Courier New",
                        _ => face,
                    };
                    if name == "body" {
                        self.flow.font = Some((face.into(), 600));
                    } else {
                        self.st.chars.font = Some(face.into()).filter(|f| self.flow.font.as_ref().is_none_or(|b| b.0 != *f));
                    }
                }
                "font-size" => {
                    let size = match low.as_str() {
                        "xx-small" => 350,
                        "x-small" => 450,
                        "small" => 500,
                        "medium" => 600,
                        "large" => 675,
                        "x-large" => 900,
                        "xx-large" => 1200,
                        "larger" => self.st.size * 6 / 5,
                        "smaller" => self.st.size * 5 / 6,
                        _ => match low.strip_suffix('%').and_then(|p| p.trim().parse::<f64>().ok()) {
                            Some(p) if p.is_finite() => (f64::from(self.st.size) * p.clamp(1.0, 1000.0) / 100.0) as u32,
                            _ => match (low.strip_suffix("pt").and_then(|n| n.trim().parse::<f64>().ok()), self.length(v)) {
                                (Some(n), _) if n.is_finite() => (n.clamp(0.0, 1200.0) * 50.0).round() as u32,
                                (_, Some(w)) if w > 0 => w as u32 * 3,
                                _ => continue,
                            },
                        },
                    };
                    self.set_size(size);
                }
                "margin" => {
                    let v: Vec<Option<i32>> = low.split_whitespace().map(|p| self.length(p)).collect();
                    let side = |i: usize| v.get(i).copied().flatten();
                    let (top, right) = (side(0), side(1).or(side(0).filter(|_| v.len() < 2)));
                    own.top = top.or(own.top);
                    own.bottom = (if v.len() > 2 { side(2) } else { top }).or(own.bottom);
                    if name != "body" {
                        self.st.right = self.st.right.saturating_add(right.unwrap_or(0));
                        self.st.left = self.st.left.saturating_add((if v.len() > 3 { side(3) } else { right }).unwrap_or(0));
                    }
                }
                "margin-top" => own.top = self.length(v).or(own.top),
                "margin-bottom" => own.bottom = self.length(v).or(own.bottom),
                "margin-left" if name != "body" => self.st.left = self.st.left.saturating_add(self.length(v).unwrap_or(0)),
                "margin-right" if name != "body" => self.st.right = self.st.right.saturating_add(self.length(v).unwrap_or(0)),
                "text-indent" => self.st.first = self.length(v).unwrap_or(0),
                "line-height" => {
                    let times = low.strip_suffix('%').and_then(|p| p.trim().parse::<f64>().ok()).map(|p| p / 100.0).or(low.parse().ok());
                    match times.filter(|t| t.is_finite()) {
                        // Browsers give a line 1.16 times the size of its letters.
                        Some(t) => {
                            let t = (t.clamp(0.25, 20.0) / 1.16 * 100.0).round() / 100.0;
                            let t = if (0.85..=1.06).contains(&t) { 1.0 } else { t };
                            self.st.line = LineSpacing::Lines((t * 65_536.0) as u32);
                        }
                        None => {
                            if let Some(h) = self.length(v).filter(|h| *h > 0) {
                                self.st.line = LineSpacing::Exactly(h);
                            }
                        }
                    }
                }
                "white-space" => self.st.keep_blanks = low.starts_with("pre"),
                "display" => match low.as_str() {
                    "none" => self.st.hidden = true,
                    "block" => own.block = Some(true),
                    "inline-block" => own.block = Some(false),
                    _ => {}
                },
                "visibility" => self.st.hidden |= low == "hidden",
                "page-break-before" | "break-before" => own.page_break = matches!(low.as_str(), "always" | "page" | "left" | "right"),
                "page-break-after" | "break-after" => own.page_break_after = matches!(low.as_str(), "always" | "page"),
                "width" | "min-width" => {
                    own.width = match low.strip_suffix('%').and_then(|p| p.trim().parse::<f64>().ok()) {
                        Some(p) => Some(Width::Percent(p.clamp(0.0, 100.0) as i32)),
                        None => self.length(v).map(Width::Length),
                    }
                }
                "height" => own.height = self.length(v),
                "border" => {
                    let l = css_line(&low);
                    own.border = Some(l != CellLine::None);
                    own.lines = [Some(l); 4];
                }
                "border-top" => own.lines[0] = Some(css_line(&low)),
                "border-left" => own.lines[1] = Some(css_line(&low)),
                "border-bottom" => own.lines[2] = Some(css_line(&low)),
                "border-right" => own.lines[3] = Some(css_line(&low)),
                _ => {}
            }
        }
    }

    /// Rules with one element or class as their selector; the others are left out.
    fn read_rules(&mut self, css: &str) {
        let mut rest = css;
        while let Some(i) = rest.find("/*") {
            let end = rest[i..].find("*/").map_or(rest.len(), |e| i + e + 2);
            let head = rest[..i].to_string();
            self.add_rules(&head);
            rest = &rest[end..];
        }
        self.add_rules(rest);
    }

    fn add_rules(&mut self, css: &str) {
        for rule in css.split('}') {
            let Some((selectors, body)) = rule.split_once('{') else { continue };
            for s in selectors.split(',') {
                let s = s.trim().trim_start_matches("<!--").trim();
                if s.starts_with("@page") {
                    self.page_rule(body);
                }
                let (name, class) = s.split_once('.').map_or((s, None), |(n, c)| (n, Some(c)));
                let plain = |t: &str| t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
                if s.is_empty() || !plain(name) || !class.is_none_or(plain) || self.rules.len() >= MAX_RULES {
                    continue;
                }
                let name = (!name.is_empty()).then(|| name.to_ascii_lowercase());
                self.rules.push((name, class.map(str::to_string), body.to_string()));
            }
        }
    }

    fn page_rule(&mut self, body: &str) {
        for d in body.split(';') {
            let Some((k, v)) = d.split_once(':') else { continue };
            let sides: Vec<i32> = v.split_whitespace().filter_map(|p| self.length(p)).collect();
            match (k.trim(), &sides[..]) {
                ("size", [w, h]) if *w >= 1200 && *h >= 1200 => (self.page.width, self.page.height) = (*w, *h),
                ("margin", [all]) => {
                    (self.page.top, self.page.right, self.page.bottom, self.page.left) = (*all, *all, *all, *all);
                }
                ("margin", [t, r, b, l]) => (self.page.top, self.page.right, self.page.bottom, self.page.left) = (*t, *r, *b, *l),
                ("margin-left", [v]) => self.page.left = *v,
                ("margin-right", [v]) => self.page.right = *v,
                ("margin-top", [v]) => self.page.top = *v,
                ("margin-bottom", [v]) => self.page.bottom = *v,
                _ => {}
            }
        }
    }

    // ---------------------------------------------------------------- tables

    fn start_table<'b>(&mut self, get: &impl Fn(&str) -> Option<&'b str>, own: Own, before: &Style) {
        let style = get("style").unwrap_or("");
        let border = get("border").is_some_and(|b| b != "0") || own.border == Some(true);
        // With a rule for its cells the lines are those of the rule.
        let by_rule = self.rules.iter().any(|(n, _, css)| matches!(n.as_deref(), Some("td" | "th")) && css.contains("border"));
        let centered = get("align") == Some("center") || style.contains("auto") || before.justify == Justification::Center;
        let padding = get("cellpadding").and_then(|p| p.parse::<i32>().ok()).map(|p| p.clamp(0, 100) * 25 / 2);
        let left = self.st.left;
        (self.st.left, self.st.right, self.st.first, self.st.justify) = (0, 0, 0, Justification::Left);
        self.tables.push(TableState {
            rows: Vec::new(),
            widths: BTreeMap::new(),
            covered: Vec::new(),
            column: 0,
            head: false,
            lines: border || by_rule,
            padding,
            own,
            centered,
            left,
            outer: std::mem::take(&mut self.frame),
        });
    }

    fn start_row(&mut self) {
        let head = self.open.iter().rev().take_while(|o| o.name != "table").any(|o| o.name == "thead");
        let Some(t) = self.tables.last_mut() else { return };
        for c in &mut t.covered {
            *c = c.saturating_sub(u32::from(!t.rows.is_empty()));
        }
        t.head = head;
        t.column = 0;
        t.rows.push(Row { header: head, cells: Vec::new() });
    }

    fn start_cell<'b>(&mut self, head: bool, get: &impl Fn(&str) -> Option<&'b str>, own: &Own) {
        let n = |name: &str, most: u32| get(name).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(1).clamp(1, most);
        let (columns, rows) = (n("colspan", 64), n("rowspan", 255));
        let Some(t) = self.tables.last_mut() else { return };
        while t.covered.get(t.column).is_some_and(|&c| c > 0) {
            t.column += 1;
        }
        let from = t.column;
        let to = (from + columns as usize).min(64);
        if t.covered.len() < to {
            t.covered.resize(to, 0);
        }
        if let (Some(w), 1) = (own.width, columns) {
            t.widths.entry(from).or_insert(w);
        }
        for c in t.covered.iter_mut().take(to).skip(from) {
            *c = rows;
        }
        t.column = to;
        let usual = if t.lines { None } else { Some(CellLine::None) };
        let lines = own.lines.map(|l| l.or(usual).filter(|l| *l != CellLine::Single));
        let cell = Cell {
            columns: to.saturating_sub(from).max(1) as u8,
            rows: rows as u8,
            blocks: Vec::new(),
            fill: own.fill,
            lines,
            vertical: if get("valign").is_some() || own.vertical > 0 { own.vertical } else { 0 },
        };
        if from >= 64 {
            return;
        }
        if let Some(r) = t.rows.last_mut() {
            r.cells.push(cell);
            r.header |= head && r.cells.len() == 1 && t.head;
        }
        self.frame = Frame::default();
        self.gap = 0;
    }

    fn end_cell(&mut self) {
        self.flush();
        self.gap = 0;
        let mut blocks = std::mem::take(&mut self.frame).blocks;
        if let Some(c) = self.tables.last_mut().and_then(|t| t.rows.last_mut()).and_then(|r| r.cells.last_mut()) {
            // More than 64 columns go into the last one.
            c.blocks.append(&mut blocks);
        }
    }

    fn end_table(&mut self) {
        let Some(mut t) = self.tables.pop() else { return };
        // Text between the cells belongs to none of them: it goes in front of the table.
        self.flush();
        let loose = std::mem::replace(&mut self.frame, std::mem::take(&mut t.outer)).blocks;
        self.frame.blocks.extend(loose);
        let columns = t.covered.len();
        t.rows.retain(|r| !r.cells.is_empty());
        if columns == 0 || t.rows.is_empty() {
            return;
        }
        let page = (self.page.width - self.page.left - self.page.right).max(1200);
        let whole = match t.own.width {
            Some(Width::Length(w)) if w > 0 => w.min(page),
            Some(Width::Percent(p)) if p > 0 => page * p / 100,
            _ => 0,
        };
        // As wide as the longest text wants, as long as it fits; every column gets a part of it.
        let mut wish = vec![600i32; columns];
        for r in &t.rows {
            let mut at = 0;
            for c in &r.cells {
                let longest = Block::plain_text(&c.blocks).lines().map(|l| l.chars().count()).max().unwrap_or(0);
                if c.columns == 1 && at < columns {
                    wish[at] = wish[at].max((longest.min(200) as i32 + 2) * 100);
                }
                at += usize::from(c.columns);
            }
        }
        let base = if whole > 0 { whole } else { page };
        let given: Vec<Option<i32>> = (0..columns)
            .map(|i| match t.widths.get(&i) {
                Some(Width::Length(w)) if *w > 0 => Some(*w),
                Some(Width::Percent(p)) if *p > 0 => Some(base * p / 100),
                _ => None,
            })
            .collect();
        let taken: i32 = given.iter().flatten().sum();
        let free: i64 = wish.iter().zip(&given).filter(|(_, g)| g.is_none()).map(|(w, _)| i64::from(*w)).sum();
        let room = i64::from((base - taken).max(600 * given.iter().filter(|g| g.is_none()).count() as i32));
        let stretch = whole > 0 || free > room;
        let widths = wish
            .iter()
            .zip(&given)
            .map(|(w, g)| g.unwrap_or(if stretch { (i64::from(*w) * room / free.max(1)) as i32 } else { *w }))
            .collect();
        let first = t.rows.iter().position(|r| !r.header).unwrap_or(t.rows.len());
        for r in t.rows.iter_mut().skip(first) {
            r.header = false;
        }
        let table = Table { columns: widths, rows: t.rows, indent: t.left, centered: t.centered, side_margin: t.padding };
        self.frame.blocks.push(Block::Table(table));
        self.gap = t.own.bottom.unwrap_or(0);
    }

    // -------------------------------------------------------------- pictures

    fn picture<'b>(&mut self, source: &str, get: &impl Fn(&str) -> Option<&'b str>, own: &Own) {
        let data = if let Some(rest) = source.strip_prefix("data:") {
            let Some((head, body)) = rest.split_once(',') else { return };
            if !head.ends_with(";base64") {
                return;
            }
            Some(super::picture_out::from_base64(body))
        } else {
            self.picture_file(source)
        };
        let Some(data) = data.filter(|d| crate::graphics::decode_graphic(d).is_ok()) else {
            // The text in its place, as a browser shows it.
            if let Some(alt) = get("alt").filter(|a| !a.trim().is_empty()) {
                self.text(&format!("[{}]", xml::escape(alt)));
            }
            return;
        };
        let width = match own.width {
            Some(Width::Length(w)) => w,
            Some(Width::Percent(p)) => 7800 * p / 100,
            None => 0,
        };
        let style = get("style").unwrap_or("");
        let in_line = !matches!(get("align"), Some("left" | "right")) && !style.contains("float");
        let (mut width, mut height) = (width, own.height.unwrap_or(0));
        if (width > 0) != (height > 0) {
            if let Ok(g) = crate::graphics::decode_graphic(&data) {
                let (w, h) = g.natural_size_wpu();
                if width > 0 {
                    height = (i64::from(width) * i64::from(h) / i64::from(w.max(1))) as i32;
                } else {
                    width = (i64::from(height) * i64::from(w) / i64::from(h.max(1))) as i32;
                }
            }
        }
        self.frame.line.push(Inline::Picture(Picture { data: PictureData::File(data.into()), width, height, in_line }));
    }

    /// A picture beside the page: in its folder or one below, never elsewhere.
    fn picture_file(&self, source: &str) -> Option<Vec<u8>> {
        let folder = self.folder?;
        let name = percent_decoded(source.split(['?', '#']).next()?);
        let path = Path::new(&name);
        let inside = path.components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir));
        if name.is_empty() || name.contains(':') || name.contains('\\') || !inside {
            return None;
        }
        let path = folder.join(path);
        let about = std::fs::metadata(&path).ok()?;
        if !about.is_file() || about.len() > MAX_PICTURE {
            return None;
        }
        // A link in the folder may lead out of it.
        let real = std::fs::canonicalize(&path).ok()?;
        let base = std::fs::canonicalize(if folder.as_os_str().is_empty() { Path::new(".") } else { folder }).ok()?;
        real.starts_with(base).then(|| std::fs::read(real).ok()).flatten()
    }

    fn finish(mut self) -> Flow {
        while !self.open.is_empty() {
            self.pop();
        }
        self.flush();
        let mut blocks = std::mem::take(&mut self.frame.blocks);
        let (mut marks, mut notes) = (self.note_marks.into_iter(), self.notes);
        fill_notes(&mut blocks, &mut marks, &mut notes);
        let mut section = Section { page: Some(self.page), ..Section::default() };
        section.headers.odd = self.header;
        let mut flow = self.flow;
        flow.blocks = vec![Block::Section(Box::new(section))];
        flow.blocks.append(&mut blocks);
        flow.summary.descriptive_name = self.title.split_whitespace().collect::<Vec<_>>().join(" ");
        flow.font.get_or_insert(("Times New Roman".into(), 600));
        flow
    }
}

/// Blocks of a note without the blank behind its number.
fn without_blank(mut blocks: Vec<Block>) -> Vec<Block> {
    blocks.retain(|b| !matches!(b, Block::Paragraph(p) if p.content.is_empty()));
    blocks
}

fn fill_notes(blocks: &mut [Block], marks: &mut impl Iterator<Item = (String, bool)>, notes: &mut BTreeMap<String, Vec<Block>>) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => {
                for i in &mut p.content {
                    if let Inline::Note { blocks, .. } = i {
                        if let Some((id, _)) = marks.next() {
                            *blocks = notes.remove(&id).unwrap_or_default();
                        }
                    }
                }
            }
            Block::Table(t) => t.rows.iter_mut().flat_map(|r| &mut r.cells).for_each(|c| fill_notes(&mut c.blocks, marks, notes)),
            Block::Section(_) => {}
        }
    }
}

/// What a place for a note is called by wordexact, LibreOffice and Word: an endnote or not, and a
/// name that is the same for its mark and its text.
fn note_number(name: &str) -> Option<(bool, String)> {
    const NAMES: [(&str, bool); 8] = [
        ("sdfootnote", false), ("sdendnote", true), ("_ftn", false), ("_edn", true), ("ftn", false), ("edn", true), ("fn", false), ("en", true),
    ];
    let (rest, end) = NAMES.iter().find_map(|(n, end)| Some((name.strip_prefix(n)?, *end)))?;
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    (digits > 0 && matches!(&rest[digits..], "" | "sym")).then(|| (end, format!("{}{}", if end { "e" } else { "f" }, &rest[..digits])))
}

/// A link from the text of a note back to its mark.
fn note_of_link(target: &str) -> bool {
    let t = target.trim_start_matches('#');
    ["fnref", "enref", "_ftnref", "_ednref"].iter().any(|n| t.starts_with(n)) || t.starts_with("sd") && t.ends_with("anc")
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "menu" | "dir" | "li" | "dl" | "dt" | "dd" | "pre" | "xmp"
            | "blockquote" | "table" | "center" | "address" | "section" | "article" | "aside" | "header" | "footer" | "main" | "nav"
            | "figure" | "figcaption" | "form" | "fieldset" | "details" | "summary" | "hr" | "multicol" | "caption" | "body" | "legend"
    )
}

/// Where a tag ends; `>` inside quotes does not count.
fn tag_end(b: &[u8]) -> Option<usize> {
    let mut quote = 0u8;
    let mut value = false;
    for (i, &c) in b.iter().enumerate() {
        match (quote, c) {
            (0, b'>') => return Some(i),
            // Quotes count only behind `=`: an apostrophe elsewhere is a slip.
            (0, b'"' | b'\'') if value => quote = c,
            (q, c) if q != 0 && q == c => quote = 0,
            _ => {}
        }
        if !c.is_ascii_whitespace() {
            value = c == b'=';
        }
    }
    // A quote without its end: the first `>` then.
    b.iter().position(|&c| c == b'>')
}

fn attributes(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && out.len() < 200 {
        if b[i].is_ascii_whitespace() || matches!(b[i], b'/' | b'=' | b'"' | b'\'') {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' {
            i += 1;
        }
        let name = s[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if b.get(i) == Some(&b'=') {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let (from, to) = match b.get(i) {
                Some(&q @ (b'"' | b'\'')) => {
                    let end = b[i + 1..].iter().position(|&c| c == q).map_or(b.len(), |n| i + 1 + n);
                    (i + 1, end)
                }
                _ => (i, b[i..].iter().position(u8::is_ascii_whitespace).map_or(b.len(), |n| i + n)),
            };
            value = resolve(&s[from..to], true);
            i = to + 1;
        }
        out.push((name, value));
    }
    out
}

/// Where `</name` stands, in letters of any case; the end of the text if it does not.
fn end_tag(s: &str, name: &str) -> usize {
    let found = s.match_indices("</").find(|(i, _)| s.as_bytes().get(i + 2..i + 2 + name.len()).is_some_and(|t| t.eq_ignore_ascii_case(name.as_bytes())));
    found.map_or(s.len(), |f| f.0)
}

fn without_tags(s: &str) -> String {
    let (mut out, mut inside) = (String::new(), false);
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

fn percent_decoded(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok());
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn vertical(v: &str) -> u8 {
    match v.trim().to_ascii_lowercase().as_str() {
        "middle" | "center" => 1,
        "bottom" => 2,
        _ => 0,
    }
}

fn css_line(v: &str) -> CellLine {
    let zero = v.split_whitespace().any(|w| matches!(w, "0" | "0px" | "0pt" | "none" | "hidden"));
    let thick = v.split_whitespace().filter_map(|w| w.strip_suffix("px")).filter_map(|n| n.parse::<f64>().ok()).any(|n| n >= 3.0);
    match () {
        _ if zero => CellLine::None,
        _ if v.contains("double") => CellLine::Double,
        _ if thick || v.contains("thick") => CellLine::Thick,
        _ => CellLine::Single,
    }
}

pub fn color(v: &str) -> Option<[u8; 3]> {
    let v = v.trim().to_ascii_lowercase();
    if let Some(h) = v.strip_prefix('#').or((v.len() == 6).then_some(v.as_str())) {
        let digit = |i: usize| h.as_bytes().get(i).and_then(|c| char::from(*c).to_digit(16)).map(|d| d as u8);
        return match h.len() {
            3 => Some([digit(0)? * 17, digit(1)? * 17, digit(2)? * 17]),
            6 | 8 => Some([digit(0)? * 16 + digit(1)?, digit(2)? * 16 + digit(3)?, digit(4)? * 16 + digit(5)?]),
            _ => None,
        };
    }
    if let Some(r) = v.strip_prefix("rgb(").or(v.strip_prefix("rgba(")) {
        let n: Vec<u8> = r.trim_end_matches(')').split([',', ' ']).filter(|s| !s.is_empty()).filter_map(|s| s.trim().parse().ok()).take(3).collect();
        return n.try_into().ok();
    }
    Some(match v.as_str() {
        "black" => [0, 0, 0],
        "white" => [255, 255, 255],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "lime" => [0, 255, 0],
        "blue" => [0, 0, 255],
        "navy" => [0, 0, 128],
        "yellow" => [255, 255, 0],
        "gray" | "grey" => [128, 128, 128],
        "silver" | "lightgray" | "lightgrey" => [192, 192, 192],
        "maroon" => [128, 0, 0],
        "purple" => [128, 0, 128],
        "fuchsia" | "magenta" => [255, 0, 255],
        "olive" => [128, 128, 0],
        "teal" => [0, 128, 128],
        "aqua" | "cyan" => [0, 255, 255],
        "orange" => [255, 165, 0],
        "brown" => [165, 42, 42],
        "pink" => [255, 192, 203],
        _ => return None,
    })
}

/// Names of letters in HTML 4, in the order of their codes from 160, and some beyond.
const LATIN: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute thorn yuml";
const OTHERS: &[(&str, char)] = &[
    ("amp", '&'), ("lt", '<'), ("gt", '>'), ("quot", '"'), ("apos", '\''), ("OElig", 'Œ'), ("oelig", 'œ'), ("Scaron", 'Š'),
    ("scaron", 'š'), ("Yuml", 'Ÿ'), ("fnof", 'ƒ'), ("circ", 'ˆ'), ("tilde", '˜'), ("ensp", ' '), ("emsp", ' '), ("thinsp", ' '),
    ("ndash", '–'), ("mdash", '—'), ("lsquo", '‘'), ("rsquo", '’'), ("sbquo", '‚'), ("ldquo", '“'), ("rdquo", '”'),
    ("bdquo", '„'), ("dagger", '†'), ("Dagger", '‡'), ("bull", '•'), ("hellip", '…'), ("permil", '‰'), ("prime", '′'),
    ("Prime", '″'), ("lsaquo", '‹'), ("rsaquo", '›'), ("euro", '€'), ("trade", '™'), ("larr", '←'), ("uarr", '↑'),
    ("rarr", '→'), ("darr", '↓'), ("harr", '↔'), ("minus", '−'), ("infin", '∞'), ("asymp", '≈'), ("ne", '≠'), ("equiv", '≡'),
    ("le", '≤'), ("ge", '≥'), ("sum", '∑'), ("prod", '∏'), ("radic", '√'), ("part", '∂'), ("int", '∫'), ("loz", '◊'),
    ("spades", '♠'), ("clubs", '♣'), ("hearts", '♥'), ("diams", '♦'), ("Alpha", 'Α'), ("Beta", 'Β'), ("Gamma", 'Γ'),
    ("Delta", 'Δ'), ("Theta", 'Θ'), ("Lambda", 'Λ'), ("Pi", 'Π'), ("Sigma", 'Σ'), ("Phi", 'Φ'), ("Psi", 'Ψ'), ("Omega", 'Ω'),
    ("alpha", 'α'), ("beta", 'β'), ("gamma", 'γ'), ("delta", 'δ'), ("epsilon", 'ε'), ("zeta", 'ζ'), ("eta", 'η'), ("theta", 'θ'),
    ("iota", 'ι'), ("kappa", 'κ'), ("lambda", 'λ'), ("mu", 'μ'), ("nu", 'ν'), ("xi", 'ξ'), ("pi", 'π'), ("rho", 'ρ'),
    ("sigma", 'σ'), ("tau", 'τ'), ("phi", 'φ'), ("chi", 'χ'), ("psi", 'ψ'), ("omega", 'ω'),
];

/// Text with its entities resolved; what is none stays as it is.
pub fn unescape(s: &str) -> String {
    resolve(s, false)
}

/// In an attribute `&copy=1` is a part of an address, not a sign: a name counts there only with `;`.
fn resolve(s: &str, attribute: bool) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..].find(|c: char| !c.is_ascii_alphanumeric() && c != '#').map_or(rest.len(), |n| n + 1);
        let name = &rest[1..end.min(34)];
        let number = name.strip_prefix('#').and_then(|n| match n.strip_prefix(['x', 'X']) {
            Some(h) => u32::from_str_radix(h, 16).ok(),
            None => n.parse().ok(),
        });
        let c = match number {
            // Many pages mean the letters of Windows by these.
            Some(n @ 0x80..=0x9F) => Some(crate::convert::cp1252_to_char(n as u8)),
            Some(n) => char::from_u32(n).filter(|c| *c != '\0'),
            None => OTHERS
                .iter()
                .find(|(n, _)| *n == name)
                .map(|e| e.1)
                .or_else(|| LATIN.split(' ').position(|n| n == name).and_then(|n| char::from_u32(160 + n as u32))),
        };
        let c = c.filter(|_| !(attribute && number.is_none() && rest[end..].starts_with('=')));
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[end..];
                rest = rest.strip_prefix(';').unwrap_or(rest);
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}
