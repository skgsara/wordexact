//! Writes HTML 5 with the formats in `style` attributes, one file or a page with its pictures beside it.
//!
//! WP 8.1 writes HTML 3.2 with FONT elements; this keeps what it keeps (headings, attributes,
//! alignment, tables, notes at the end, links, pictures in files) and also indents, spacing and fonts.

use std::fmt::Write;

use super::picture_out;
use super::xml::escape;
use super::{attr, Block, CellLine, CharFormat, Field, Flow, HeaderSet, Inline, LineSpacing, Marker, Paragraph, Picture, Table};
use crate::codes::PageNumberMethod;
use crate::document::Document;
use crate::layout::Justification;

/// A page and the pictures it shows.
#[derive(Debug, Default)]
pub struct Page {
    pub html: Vec<u8>,
    /// Name of the file, without a folder, and its content.
    pub pictures: Vec<(String, Vec<u8>)>,
}

/// One file with the pictures inside it.
pub fn write(doc: &Document) -> Vec<u8> {
    write_flow(&super::flow::of_document(doc), None).html
}

/// A page whose pictures are files in `folder` (a relative path for the links).
pub fn write_page(doc: &Document, folder: &str) -> Page {
    write_flow(&super::flow::of_document(doc), Some(folder))
}

struct Out<'a> {
    text: String,
    folder: Option<&'a str>,
    page: Page,
    /// The document is a page of the Web, whose Custom HTML goes out as it is.
    web: bool,
    /// Text of footnotes and endnotes, for the end of the page.
    notes: [Vec<&'a [Block]>; 2],
    methods: [PageNumberMethod; 2],
}

pub fn write_flow(flow: &Flow, folder: Option<&str>) -> Page {
    let (font, size) = flow.font.clone().unwrap_or_else(|| ("Times New Roman".into(), 600));
    let s = &flow.summary;
    let title = if s.descriptive_name.is_empty() { "Document" } else { &s.descriptive_name };
    let page = flow.blocks.iter().find_map(|b| match b {
        Block::Section(s) => s.page,
        _ => None,
    });
    let page = page.unwrap_or_default();
    let mut o = Out { text: String::new(), folder, page: Page::default(), web: flow.web.is_some(), notes: Default::default(), methods: flow.note_methods.map(Option::unwrap_or_default) };
    let mut head = String::from("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    let _ = writeln!(head, "<title>{}</title>", escape(title));
    for (name, text) in [("author", &s.author), ("description", &s.abstract_text), ("keywords", &s.keywords), ("subject", &s.subject)] {
        if !text.is_empty() {
            let _ = writeln!(head, "<meta name=\"{name}\" content=\"{}\">", escape(text));
        }
    }
    if let Some((_, base)) = flow.web.as_ref().filter(|w| !w.1.is_empty()) {
        let _ = writeln!(head, "<base href=\"{}\">", escape(base));
    }
    let colors = flow.web.as_ref().map_or(String::new(), |(c, _)| {
        format!(
            "body {{ color: {}; background: {} }}\na:link {{ color: {} }}\na:visited {{ color: {} }}\na:active {{ color: {} }}\n",
            color(c.text),
            color(c.background),
            color(c.link),
            color(c.visited),
            color(c.active)
        )
    });
    let _ = write!(
        head,
        "<style>\n@page {{ size: {} {}; margin: {} {} {} {} }}\n\
         body {{ font-family: {}; font-size: {}; max-width: {}; margin: 1em auto; padding: 0 1em }}\n\
         p, h1, h2, h3, h4, h5, h6 {{ margin: 0; font-size: 1em; font-weight: normal; min-height: 1em }}\n\
         table {{ border-collapse: collapse; margin: 0.2em 0 }}\ntd {{ border: 1px solid #000; padding: 0.05in 0.08in; vertical-align: top }}\n\
         .notes {{ border-top: 1px solid #000; margin-top: 2em; padding-top: 0.5em; font-size: 0.9em }}\n{colors}</style>\n</head>\n<body>\n",
        inches(page.width),
        inches(page.height),
        inches(page.top),
        inches(page.right),
        inches(page.bottom),
        inches(page.left),
        family(&font),
        points(size),
        inches((page.width - page.left - page.right).max(1200)),
    );
    o.blocks(&flow.blocks);
    for end in [false, true] {
        let mut n = 0;
        let notes = std::mem::take(&mut o.notes[usize::from(end)]);
        if notes.is_empty() {
            continue;
        }
        let name = if end { "en" } else { "fn" };
        let _ = writeln!(o.text, "<section class=\"notes {}\">", if end { "endnotes" } else { "footnotes" });
        for blocks in notes {
            n += 1;
            let _ = writeln!(o.text, "<div id=\"{name}{n}\"><a href=\"#{name}ref{n}\">{}</a>", o.methods[usize::from(end)].format_number(n));
            o.blocks(blocks);
            o.text.push_str("</div>\n");
        }
        o.text.push_str("</section>\n");
    }
    head.push_str(&o.text);
    head.push_str("</body>\n</html>\n");
    o.page.html = head.into_bytes();
    o.page
}

fn inches(wpu: i32) -> String {
    let n = (i64::from(wpu) * 1000 + 600).div_euclid(1200);
    let (sign, n) = if n < 0 { ("-", -n) } else { ("", n) };
    let text = format!("{sign}{}.{:03}", n / 1000, n % 1000);
    format!("{}in", text.trim_end_matches('0').trim_end_matches('.'))
}

/// From 1/50 pt.
fn points(size: u32) -> String {
    let text = format!("{}.{:02}", size / 50, size % 50 * 2);
    format!("{}pt", text.trim_end_matches('0').trim_end_matches('.'))
}

fn family(font: &str) -> String {
    let low = font.to_ascii_lowercase();
    let kind = match () {
        _ if low.contains("courier") || low.contains("mono") => "monospace",
        _ if ["arial", "helvet", "sans", "univers", "swiss", "verdana"].iter().any(|n| low.contains(n)) => "sans-serif",
        _ => "serif",
    };
    format!("'{}', {kind}", escape(&font.replace(['\'', ';', '}', '{'], "")))
}

fn color(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

impl<'a> Out<'a> {
    fn blocks(&mut self, blocks: &'a [Block]) {
        let mut columns = false;
        for b in blocks {
            match b {
                Block::Paragraph(p) => self.paragraph(p),
                Block::Table(t) => self.table(t),
                Block::Section(s) => {
                    if std::mem::take(&mut columns) {
                        self.text.push_str("</div>\n");
                    }
                    for (set, name) in [(&s.headers, "header"), (&s.footers, "footer")] {
                        self.header(set, name);
                    }
                    if let Some(c) = &s.columns {
                        let _ = writeln!(self.text, "<div style=\"columns: {}\">", c.num_cols);
                        columns = true;
                    }
                    if s.new_page {
                        self.text.push_str("<hr class=\"page-break\" style=\"break-after: page; border: 0\">\n");
                    }
                }
            }
        }
        if columns {
            self.text.push_str("</div>\n");
        }
    }

    /// A page of the web has no edges; the header of the first page stands at the top once, and
    /// a footer that is only a number says nothing there.
    fn header(&mut self, set: &'a HeaderSet, name: &str) {
        let Some(blocks) = set.first.as_ref().or(set.odd.as_ref()).filter(|_| name == "header") else { return };
        if Block::plain_text(blocks).trim().is_empty() || self.text.contains("<header>") {
            return;
        }
        let _ = writeln!(self.text, "<{name}>");
        self.blocks(blocks);
        let _ = writeln!(self.text, "</{name}>");
    }

    fn paragraph_style(&self, p: &Paragraph) -> String {
        let f = &p.format;
        let mut out = String::new();
        let align = match f.justify {
            Justification::Left => "",
            Justification::Center => "center",
            Justification::Right => "right",
            Justification::Full | Justification::All => "justify",
        };
        if !align.is_empty() {
            let _ = write!(out, "text-align: {align}; ");
        }
        for (name, v) in [
            ("margin-left", f.left),
            ("margin-right", f.right),
            ("text-indent", f.first),
            ("margin-top", f.before),
            ("margin-bottom", f.after),
        ] {
            if v != 0 {
                let _ = write!(out, "{name}: {}; ", inches(v));
            }
        }
        let _ = match f.line {
            LineSpacing::Lines(0x1_0000) => Ok(()),
            LineSpacing::Lines(n) => {
                let hundredths = (u64::from(n) * 116 + 0x8000) / 0x1_0000;
                write!(out, "line-height: {}.{:02}; ", hundredths / 100, hundredths % 100)
            }
            LineSpacing::AtLeast(h) | LineSpacing::Exactly(h) => write!(out, "line-height: {}; ", inches(h)),
        };
        if f.page_break_before {
            out.push_str("break-before: page; ");
        }
        if f.border {
            out.push_str("border: 1px solid #000; ");
        }
        if let Some(c) = f.fill {
            let _ = write!(out, "background: {}; ", color(c));
        }
        out.truncate(out.trim_end_matches([' ', ';']).len());
        out
    }

    fn paragraph(&mut self, p: &'a Paragraph) {
        let name = match p.heading {
            Some(n @ 1..=6) => format!("h{n}"),
            _ => "p".to_string(),
        };
        let mut style = self.paragraph_style(p);
        // A number with the text hanging behind it: the tab is a box as wide as the hang.
        let hang = -p.format.first;
        let first_tab = p.content.iter().position(|i| matches!(i, Inline::Tab)).filter(|_| hang > 0);
        let tabs = p.content.iter().filter(|i| matches!(i, Inline::Tab | Inline::Indent)).count();
        if tabs > usize::from(first_tab.is_some()) {
            let gap = if style.is_empty() { "" } else { "; " };
            let _ = write!(style, "{gap}white-space: pre-wrap; tab-size: 0.5in");
        }
        let _ = write!(self.text, "<{name}");
        if !style.is_empty() {
            let _ = write!(self.text, " style=\"{style}\"");
        }
        self.text.push('>');
        let boxed = format!("<span style=\"display: inline-block; min-width: {}; text-indent: 0\">", inches(hang));
        if let Some(Marker { text, format, .. }) = &p.marker {
            self.text.push_str(&boxed);
            self.run(text, format);
            self.text.push_str("</span>");
        } else if let Some(at) = first_tab {
            self.text.push_str(&boxed);
            self.inlines(&p.content[..at]);
            self.text.push_str("</span>");
            self.inlines(&p.content[at + 1..]);
            let _ = writeln!(self.text, "</{name}>");
            return;
        }
        if p.content.is_empty() {
            self.text.push_str("<br>");
        }
        self.inlines(&p.content);
        let _ = writeln!(self.text, "</{name}>");
    }

    fn run(&mut self, text: &str, f: &CharFormat) {
        if f.has(attr::HIDDEN) {
            return;
        }
        if self.web && f.has(attr::REDLINE) && f.has(attr::DOUBLE_UNDERLINE) {
            self.text.push_str(text);
            return;
        }
        let mut style = String::new();
        if let Some(n) = &f.font {
            let _ = write!(style, "font-family: {}; ", family(n));
        }
        if let Some(n) = f.size {
            let _ = write!(style, "font-size: {}; ", points(n));
        }
        let reverse = f.has(attr::REVERSE);
        if let Some(c) = if reverse { Some([255; 3]) } else { f.color } {
            let _ = write!(style, "color: {}; ", color(c));
        }
        if let Some(c) = if reverse { Some([0; 3]) } else { f.highlight } {
            let _ = write!(style, "background: {}; ", color(c));
        }
        for (bit, css) in [
            (attr::SMALL_CAPS, "font-variant: small-caps; "),
            (attr::CAPS, "text-transform: uppercase; "),
            (attr::DOUBLE_UNDERLINE, "text-decoration: underline double; "),
            (attr::OUTLINE, "-webkit-text-stroke: 0.5px; color: transparent; "),
            (attr::SHADOW, "text-shadow: 1px 1px 1px #888; "),
        ] {
            if f.has(bit) {
                style.push_str(css);
            }
        }
        const ELEMENTS: [(u16, &str); 7] = [
            (attr::BOLD, "strong"),
            (attr::ITALIC, "em"),
            (attr::UNDERLINE, "u"),
            (attr::STRIKEOUT, "s"),
            (attr::REDLINE, "ins"),
            (attr::SUPERSCRIPT, "sup"),
            (attr::SUBSCRIPT, "sub"),
        ];
        if !style.is_empty() {
            let _ = write!(self.text, "<span style=\"{}\">", style.trim_end_matches([' ', ';']));
        }
        for (bit, name) in ELEMENTS {
            if f.has(bit) {
                let _ = write!(self.text, "<{name}>");
            }
        }
        // Blanks beside each other would become one.
        let text = escape(text).replace('\u{A0}', "&nbsp;").replace("  ", " &nbsp;");
        self.text.push_str(&text);
        for (bit, name) in ELEMENTS.iter().rev() {
            if f.has(*bit) {
                let _ = write!(self.text, "</{name}>");
            }
        }
        if !style.is_empty() {
            self.text.push_str("</span>");
        }
    }

    fn inlines(&mut self, content: &'a [Inline]) {
        let mut link = false;
        for i in content {
            match i {
                Inline::Text(t, f) => self.run(t, f),
                Inline::Tab | Inline::Indent => self.text.push('\t'),
                Inline::LineBreak | Inline::ColumnBreak => self.text.push_str("<br>"),
                Inline::PageBreak => self.text.push_str("<br style=\"break-after: page\">"),
                Inline::SoftHyphen => self.text.push_str("&shy;"),
                Inline::HardHyphen => self.text.push('\u{2011}'),
                Inline::Note { end, blocks } => {
                    let notes = &mut self.notes[usize::from(*end)];
                    notes.push(blocks);
                    let (n, name) = (notes.len(), if *end { "en" } else { "fn" });
                    let class = if *end { "endnote" } else { "footnote" };
                    let _ = write!(self.text, "<sup class=\"{class}\"><a id=\"{name}ref{n}\" href=\"#{name}{n}\">{}</a></sup>", self.methods[usize::from(*end)].format_number(n as u32));
                }
                Inline::Comment(blocks) => {
                    // Two hyphens would end it, however many there are.
                    let mut text = Block::plain_text(blocks);
                    while text.contains("--") {
                        text = text.replace("--", "- -");
                    }
                    let _ = write!(self.text, "<!-- {} -->", text.trim());
                }
                Inline::Field(Field::Date(t), f) => self.run(t, f),
                Inline::Field(..) => {}
                Inline::Picture(p) => self.picture(p),
                Inline::TextBox(b) => {
                    // The text goes on around it; it may hold paragraphs, which a span must not in HTML.
                    let width = if b.width > 0 { format!("width: {}; ", inches(b.width)) } else { String::new() };
                    let line = if b.border { "border: 1px solid #000; " } else { "" };
                    let _ = write!(self.text, "<span class=\"box\" style=\"float: right; {width}{line}padding: 0.05in; margin: 0 0 0 0.1in\">");
                    for (k, b) in b.blocks.iter().enumerate() {
                        if k > 0 {
                            self.text.push_str("<br>");
                        }
                        match b {
                            Block::Paragraph(p) => self.inlines(&p.content),
                            Block::Table(_) => {
                                let text = Block::plain_text(std::slice::from_ref(b));
                                self.text.push_str(&escape(text.trim_end()).replace('\n', "<br>"));
                            }
                            Block::Section(_) => {}
                        }
                    }
                    self.text.push_str("</span>");
                }
                Inline::Rule => self.text.push_str("<span class=\"rule\" style=\"display: block; border-top: 1px solid #000\"></span>"),
                Inline::BookmarkStart(n) => {
                    let _ = write!(self.text, "<a id=\"{}\"></a>", escape(&anchor(n)));
                }
                Inline::BookmarkEnd(_) => {}
                Inline::LinkStart(target) if !link => {
                    let (address, place) = target.split_once('#').unwrap_or((target, ""));
                    let place = if place.is_empty() { String::new() } else { format!("#{}", anchor(place)) };
                    let _ = write!(self.text, "<a href=\"{}{}\">", escape(address), escape(&place));
                    link = true;
                }
                Inline::LinkEnd if link => {
                    self.text.push_str("</a>");
                    link = false;
                }
                Inline::LinkStart(_) | Inline::LinkEnd => {}
            }
        }
        if link {
            self.text.push_str("</a>");
        }
    }

    fn picture(&mut self, p: &Picture) {
        let Some(f) = picture_out::for_web(p) else { return };
        let source = match self.folder {
            Some(folder) => {
                let pictures = &mut self.page.pictures;
                let name = match pictures.iter().find(|(_, b)| *b == f.bytes) {
                    Some((n, _)) => n.clone(),
                    None => {
                        let n = format!("image{}.{}", pictures.len() + 1, f.extension);
                        pictures.push((n.clone(), f.bytes));
                        n
                    }
                };
                let folder: String = folder.chars().flat_map(url_letter).collect();
                format!("{folder}/{name}")
            }
            None => {
                let kind = match f.extension {
                    "svg" => "svg+xml",
                    "jpg" => "jpeg",
                    other => other,
                };
                format!("data:image/{kind};base64,{}", picture_out::base64(&f.bytes))
            }
        };
        let place = if p.in_line { "" } else { "float: right; margin-left: 0.1in; " };
        let _ = write!(
            self.text,
            "<img src=\"{source}\" alt=\"\" style=\"{place}width: {}; height: {}\">",
            inches(p.width.max(12)),
            inches(p.height.max(12))
        );
    }

    fn table(&mut self, t: &'a Table) {
        let place = match (t.centered, t.indent) {
            (true, _) => "margin: 0.2em auto; ".to_string(),
            (_, 0) => String::new(),
            (_, n) => format!("margin-left: {}; ", inches(n)),
        };
        let _ = writeln!(self.text, "<table style=\"{place}width: {}\">\n<colgroup>", inches(t.columns.iter().sum()));
        for w in &t.columns {
            let _ = writeln!(self.text, "<col style=\"width: {}\">", inches(*w));
        }
        self.text.push_str("</colgroup>\n");
        let heads = t.rows.iter().take_while(|r| r.header).count();
        for (r, row) in t.rows.iter().enumerate() {
            if r == 0 && heads > 0 {
                self.text.push_str("<thead>\n");
            }
            if r == heads {
                self.text.push_str("<tbody>\n");
            }
            self.text.push_str("<tr>\n");
            for c in &row.cells {
                self.text.push_str("<td");
                for (name, n) in [("colspan", c.columns), ("rowspan", c.rows)] {
                    if n > 1 {
                        let _ = write!(self.text, " {name}=\"{n}\"");
                    }
                }
                let mut style = String::new();
                for (side, line) in ["top", "left", "bottom", "right"].iter().zip(c.lines) {
                    let _ = match line {
                        None | Some(CellLine::Single) => Ok(()),
                        Some(CellLine::None) => write!(style, "border-{side}: none; "),
                        Some(CellLine::Double) => write!(style, "border-{side}: 3px double #000; "),
                        Some(CellLine::Thick) => write!(style, "border-{side}: 3px solid #000; "),
                    };
                }
                if let Some(f) = c.fill {
                    let _ = write!(style, "background: {}; ", color(f));
                }
                if c.vertical > 0 {
                    let _ = write!(style, "vertical-align: {}; ", if c.vertical == 1 { "middle" } else { "bottom" });
                }
                if !style.is_empty() {
                    let _ = write!(self.text, " style=\"{}\"", style.trim_end_matches([' ', ';']));
                }
                self.text.push('>');
                self.blocks(&c.blocks);
                self.text.push_str("</td>\n");
            }
            self.text.push_str("</tr>\n");
            if r + 1 == heads {
                self.text.push_str("</thead>\n");
            }
        }
        if heads < t.rows.len() {
            self.text.push_str("</tbody>\n");
        }
        self.text.push_str("</table>\n");
    }
}

/// A name for `id`: no blanks.
fn anchor(name: &str) -> String {
    name.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect()
}

/// A letter of a file name in a link.
fn url_letter(c: char) -> Vec<char> {
    match c {
        'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' | '~' | '/' => vec![c],
        c => c.to_string().bytes().flat_map(|b| format!("%{b:02X}").chars().collect::<Vec<_>>()).collect(),
    }
}
