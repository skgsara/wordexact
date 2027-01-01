//! Writes RTF 1.6, which Word 97 and WP 8.1 read.

use std::fmt::Write;
use std::rc::Rc;

use super::{attr, picture_out, Block, CellLine, CharFormat, Field, Flow, HeaderSet, Inline, LineSpacing};
use super::{to_twips as twips, Paragraph, ParagraphFormat, Picture, Section, Table};
use crate::codes::{ColumnWidthSpec, PageNumberMethod, TabAlign};
use crate::document::Document;
use crate::layout::Justification;

pub fn write(doc: &Document) -> Vec<u8> {
    write_flow(&super::flow::of_document(doc))
}

struct Out {
    text: String,
    fonts: Vec<Rc<str>>,
    colors: Vec<[u8; 3]>,
    /// Size of text that says nothing, in half points.
    size: u32,
    inherited: [HeaderSet; 2],
    /// Of the text on the page.
    width: i32,
}

pub fn write_flow(flow: &Flow) -> Vec<u8> {
    let (font, size) = flow.font.clone().unwrap_or_else(|| ("Times New Roman".into(), 600));
    let mut o = Out { text: String::new(), fonts: vec![font], colors: Vec::new(), size: size / 25, inherited: Default::default(), width: 7800 };
    let mut levels: Vec<(u8, CharFormat)> = Vec::new();
    let mut sections = 0;
    for b in &flow.blocks {
        match b {
            Block::Section(s) => {
                if sections > 0 {
                    o.text.push_str("\\sect\n");
                }
                sections += 1;
                o.section(s);
            }
            Block::Paragraph(p) => {
                if let Some(n) = p.heading.filter(|n| !levels.iter().any(|l| l.0 == *n)) {
                    let format = p.content.iter().find_map(|i| match i {
                        Inline::Text(_, f) => Some(f.clone()),
                        _ => None,
                    });
                    levels.push((n, format.unwrap_or_default()));
                }
                o.paragraph(p, "", "\\par\n");
            }
            Block::Table(t) => o.table(t),
        }
    }
    let body = std::mem::take(&mut o.text);
    levels.sort_by_key(|l| l.0);
    let mut styles = String::from("{\\stylesheet{\\snext0 Normal;}");
    for (n, f) in &levels {
        let _ = write!(styles, "{{\\s{n}\\keepn\\outlinelevel{}{} \\sbasedon0\\snext0 heading {n};}}", n - 1, o.character(f));
    }
    styles.push_str("}\n");

    let mut out = format!("{{\\rtf1\\ansi\\ansicpg1252\\uc1\\deff0{{\\fonttbl");
    for (i, f) in o.fonts.iter().enumerate() {
        let low = f.to_ascii_lowercase();
        let family = match () {
            _ if low.contains("courier") || low.contains("mono") => "fmodern",
            _ if ["arial", "helvet", "sans", "univers", "swiss", "verdana"].iter().any(|n| low.contains(n)) => "fswiss",
            _ => "froman",
        };
        let _ = write!(out, "{{\\f{i}\\{family} {};}}", escape(f));
    }
    out.push_str("}\n{\\colortbl;");
    for c in &o.colors {
        let _ = write!(out, "\\red{}\\green{}\\blue{};", c[0], c[1], c[2]);
    }
    out.push_str("}\n");
    out.push_str(&styles);
    let s = &flow.summary;
    out.push_str("{\\info");
    for (name, text) in [
        ("title", &s.descriptive_name),
        ("subject", &s.subject),
        ("author", &s.author),
        ("keywords", &s.keywords),
        ("doccomm", &s.abstract_text),
    ] {
        if !text.is_empty() {
            let _ = write!(out, "{{\\{name} {}}}", escape(text));
        }
    }
    out.push_str("}\n");
    let page = flow.blocks.iter().find_map(|b| match b {
        Block::Section(s) => s.page,
        _ => None,
    });
    let p = page.unwrap_or_default();
    let _ = write!(out, "\\paperw{}\\paperh{}\\margl{}\\margr{}", twips(p.width), twips(p.height), twips(p.left), twips(p.right));
    let _ = write!(out, "\\margt{}\\margb{}", twips(p.top), twips(p.bottom));
    if flow.widow {
        out.push_str("\\widowctrl");
    }
    if flow.blocks.iter().any(|b| matches!(b, Block::Section(s) if s.headers.even.is_some() || s.footers.even.is_some())) {
        out.push_str("\\facingp");
    }
    out.push_str("\\ftnbj\\aenddoc");
    for (name, m) in ["ftnn", "aftnn"].iter().zip(flow.note_methods) {
        let _ = write!(out, "\\{name}{}", method(m.unwrap_or(PageNumberMethod::Arabic)));
    }
    let _ = writeln!(out, "\\f0\\fs{}", o.size);
    out.push_str(&body);
    out.push_str("}\n");
    out.into_bytes()
}

fn method(m: PageNumberMethod) -> &'static str {
    match m {
        PageNumberMethod::Arabic => "ar",
        PageNumberMethod::LowerAlpha => "alc",
        PageNumberMethod::UpperAlpha => "auc",
        PageNumberMethod::LowerRoman => "rlc",
        PageNumberMethod::UpperRoman => "ruc",
    }
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '\u{A0}' => out.push_str("\\~"),
            '\n' | '\r' | '\t' => out.push(' '),
            '\u{2018}' => out.push_str("\\lquote "),
            '\u{2019}' => out.push_str("\\rquote "),
            '\u{201C}' => out.push_str("\\ldblquote "),
            '\u{201D}' => out.push_str("\\rdblquote "),
            '\u{2013}' => out.push_str("\\endash "),
            '\u{2014}' => out.push_str("\\emdash "),
            '\u{2022}' => out.push_str("\\bullet "),
            ' '..='~' => out.push(c),
            c if c < ' ' => {}
            // ISO 8859-1 is the same in the character set of the file.
            '\u{A1}'..='\u{FF}' => {
                let _ = write!(out, "\\'{:02x}", c as u32);
            }
            c => {
                for u in c.encode_utf16(&mut [0; 2]) {
                    let _ = write!(out, "\\u{}?", *u as i16);
                }
            }
        }
    }
    out
}

impl Out {
    fn color(&mut self, c: [u8; 3]) -> usize {
        match self.colors.iter().position(|x| *x == c) {
            Some(i) => i + 1,
            None => {
                self.colors.push(c);
                self.colors.len()
            }
        }
    }

    fn character(&mut self, f: &CharFormat) -> String {
        let mut out = String::new();
        if let Some(n) = &f.font {
            let i = self.fonts.iter().position(|x| x == n).unwrap_or_else(|| {
                self.fonts.push(n.clone());
                self.fonts.len() - 1
            });
            let _ = write!(out, "\\f{i}");
        }
        if let Some(n) = f.size {
            let _ = write!(out, "\\fs{}", (n / 25).max(2));
        }
        for (bit, word) in [
            (attr::BOLD, "b"),
            (attr::ITALIC, "i"),
            (attr::UNDERLINE, "ul"),
            (attr::DOUBLE_UNDERLINE, "uldb"),
            (attr::STRIKEOUT, "strike"),
            (attr::SUPERSCRIPT, "super"),
            (attr::SUBSCRIPT, "sub"),
            (attr::SMALL_CAPS, "scaps"),
            (attr::CAPS, "caps"),
            (attr::OUTLINE, "outl"),
            (attr::SHADOW, "shad"),
            (attr::HIDDEN, "v"),
        ] {
            if f.has(bit) {
                out.push('\\');
                out.push_str(word);
            }
        }
        let reverse = f.has(attr::REVERSE);
        let fore = if reverse { Some([255; 3]) } else { f.color.or(f.has(attr::REDLINE).then_some([255, 0, 0])) };
        if let Some(c) = fore {
            let n = self.color(c);
            let _ = write!(out, "\\cf{n}");
        }
        if let Some(c) = if reverse { Some([0; 3]) } else { f.highlight } {
            let n = self.color(c);
            let _ = write!(out, "\\chcbpat{n}\\cb{n}\\highlight{n}");
        }
        out
    }

    fn paragraph_format(&mut self, p: &Paragraph) -> String {
        let (f, usual) = (&p.format, ParagraphFormat::default());
        let mut out = String::from("\\pard\\plain");
        let _ = write!(out, "\\f0\\fs{}", self.size);
        if let Some(n) = p.heading {
            let _ = write!(out, "\\s{n}\\outlinelevel{}", n - 1);
        }
        match f.justify {
            Justification::Left => {}
            Justification::Center => out.push_str("\\qc"),
            Justification::Right => out.push_str("\\qr"),
            Justification::Full => out.push_str("\\qj"),
            Justification::All => out.push_str("\\qd"),
        }
        for (word, v) in [("li", f.left), ("ri", f.right), ("fi", f.first), ("sb", f.before), ("sa", f.after)] {
            if v != 0 {
                let _ = write!(out, "\\{word}{}", twips(v));
            }
        }
        if f.line != usual.line {
            let _ = match f.line {
                LineSpacing::Lines(n) => write!(out, "\\sl{}\\slmult1", (u64::from(n) * 240 + 0x8000) / 0x1_0000),
                LineSpacing::AtLeast(h) => write!(out, "\\sl{}\\slmult0", twips(h)),
                LineSpacing::Exactly(h) => write!(out, "\\sl-{}\\slmult0", twips(h)),
            };
        }
        for (on, word) in [(f.keep_next, "keepn"), (f.keep_lines, "keep"), (f.page_break_before, "pagebb")] {
            if on {
                let _ = write!(out, "\\{word}");
            }
        }
        for t in &f.tabs {
            out.push_str(match t.align {
                TabAlign::Left => "",
                TabAlign::Center => "\\tqc",
                TabAlign::Right => "\\tqr",
                TabAlign::Decimal => "\\tqdec",
            });
            if t.leader {
                out.push_str("\\tldot");
            }
            let _ = write!(out, "\\tx{}", twips(t.at));
        }
        if f.border {
            for side in ["t", "l", "b", "r"] {
                let _ = write!(out, "\\brdr{side}\\brdrs\\brdrw15\\brsp20");
            }
        }
        if let Some(c) = f.fill {
            let n = self.color(c);
            let _ = write!(out, "\\cbpat{n}");
        }
        out
    }

    fn paragraph(&mut self, p: &Paragraph, more: &str, end: &str) {
        let f = self.paragraph_format(p);
        self.text.push_str(&f);
        self.text.push_str(more);
        self.text.push(' ');
        if let Some(m) = &p.marker {
            let f = self.character(&m.format);
            let _ = write!(self.text, "{{{f} {}}}\\tab ", escape(&m.text));
        }
        self.inlines(&p.content);
        self.text.push_str(end);
    }

    /// The paragraphs of a header or note, without the end of the last.
    fn part(&mut self, blocks: &[Block], number: &str) {
        let mut number = number;
        for (i, b) in blocks.iter().enumerate() {
            let end = if i + 1 == blocks.len() { "" } else { "\\par\n" };
            match b {
                Block::Paragraph(p) => {
                    let f = self.paragraph_format(p);
                    let _ = write!(self.text, "{f} {}", std::mem::take(&mut number));
                    self.inlines(&p.content);
                    self.text.push_str(end);
                }
                Block::Table(t) => self.table(t),
                Block::Section(_) => {}
            }
        }
        if blocks.is_empty() {
            self.text.push_str(number);
        }
    }

    fn inlines(&mut self, content: &[Inline]) {
        let mut link = false;
        for i in content {
            match i {
                Inline::Text(t, f) => {
                    let f = self.character(f);
                    if f.is_empty() {
                        self.text.push_str(&escape(t));
                    } else {
                        let _ = write!(self.text, "{{{f} {}}}", escape(t));
                    }
                }
                Inline::Tab | Inline::Indent => self.text.push_str("\\tab "),
                Inline::LineBreak => self.text.push_str("\\line "),
                Inline::PageBreak => self.text.push_str("\\page "),
                Inline::ColumnBreak => self.text.push_str("\\column "),
                Inline::SoftHyphen => self.text.push_str("\\-"),
                Inline::HardHyphen => self.text.push_str("\\_"),
                Inline::Note { end, blocks } => {
                    let kind = if *end { "\\ftnalt" } else { "" };
                    let _ = write!(self.text, "{{\\super\\chftn}}{{\\footnote{kind} ");
                    self.part(blocks, "{\\super\\chftn} ");
                    self.text.push('}');
                }
                Inline::Comment(blocks) => {
                    self.text.push_str("{\\chatn{\\*\\annotation ");
                    self.part(blocks, "{\\chatn} ");
                    self.text.push_str("}}");
                }
                Inline::Field(f, format) => {
                    let format = self.character(format);
                    let _ = match f {
                        Field::PageNumber => write!(self.text, "{{{format}\\field{{\\*\\fldinst PAGE}}{{\\fldrslt 1}}}}"),
                        Field::PageCount => write!(self.text, "{{{format}\\field{{\\*\\fldinst NUMPAGES}}{{\\fldrslt 1}}}}"),
                        Field::Date(t) => write!(self.text, "{{{format} {}}}", escape(t)),
                    };
                }
                Inline::Picture(p) => self.picture(p),
                Inline::Rule => self.picture(&picture_out::rule(self.width.max(1200))),
                Inline::TextBox(b) => {
                    // A frame: WP 8.1 and every version of Word know it.
                    let (w, h) = (if b.width > 0 { b.width } else { 3000 }, b.height);
                    let edge = if b.border { "\\brdrt\\brdrs\\brdrw10\\brdrl\\brdrs\\brdrw10\\brdrb\\brdrs\\brdrw10\\brdrr\\brdrs\\brdrw10" } else { "" };
                    let _ = write!(
                        self.text,
                        "{{\\shp{{\\*\\shpinst\\shpleft0\\shptop0\\shpright{}\\shpbottom{}\\shpbxmargin\\shpbypara\\shpwr2\\shpwrk0\
                         {{\\sp{{\\sn shapeType}}{{\\sv 202}}}}{{\\sp{{\\sn posh}}{{\\sv 3}}}}{{\\sp{{\\sn fLine}}{{\\sv {}}}}}{{\\shptxt ",
                        twips(w),
                        twips(if h > 0 { h } else { 720 }),
                        u8::from(!edge.is_empty())
                    );
                    self.part(&b.blocks, "");
                    self.text.push_str("\\par}}}");
                }
                Inline::BookmarkStart(n) => {
                    let _ = write!(self.text, "{{\\*\\bkmkstart {}}}", escape(n));
                }
                Inline::BookmarkEnd(n) => {
                    let _ = write!(self.text, "{{\\*\\bkmkend {}}}", escape(n));
                }
                Inline::LinkStart(target) if !link => {
                    let (address, place) = target.split_once('#').unwrap_or((target, ""));
                    let mut code = String::from("HYPERLINK ");
                    if !address.is_empty() {
                        let _ = write!(code, "\"{}\" ", escape(address));
                    }
                    if !place.is_empty() {
                        let _ = write!(code, "\\\\l \"{}\" ", escape(place));
                    }
                    let _ = write!(self.text, "{{\\field{{\\*\\fldinst {code}}}{{\\fldrslt ");
                    link = true;
                }
                Inline::LinkEnd if link => {
                    self.text.push_str("}}");
                    link = false;
                }
                Inline::LinkStart(_) | Inline::LinkEnd => {}
            }
        }
        if link {
            self.text.push_str("}}");
        }
    }

    fn picture(&mut self, p: &Picture) {
        let Some(f) = picture_out::for_word(p) else { return };
        let (w, h) = (twips(p.width.max(12)), twips(p.height.max(12)));
        let (kind, bytes) = match f.extension {
            "png" => ("\\pngblip", &f.bytes[..]),
            "jpeg" => ("\\jpegblip", &f.bytes[..]),
            // Without the 22 bytes that only files have.
            _ => ("\\wmetafile8", f.bytes.get(22..).unwrap_or(&[])),
        };
        let _ = write!(self.text, "{{\\pict{kind}\\picw{0}\\pich{1}\\picwgoal{w}\\pichgoal{h}\n", w * 127 / 72, h * 127 / 72);
        for line in bytes.chunks(64) {
            for b in line {
                let _ = write!(self.text, "{b:02x}");
            }
            self.text.push('\n');
        }
        self.text.push('}');
    }

    fn table(&mut self, t: &Table) {
        let margin = t.side_margin.unwrap_or(90);
        let mut covered: Vec<(u8, u8)> = vec![(0, 1); t.columns.len()];
        for row in &t.rows {
            let mut head = format!("\\trowd\\trgaph{}\\trleft{}", twips(margin), twips(t.indent));
            if t.centered {
                head.push_str("\\trqc");
            }
            if row.header {
                head.push_str("\\trhdr");
            }
            let mut text: Vec<Option<&super::Cell>> = Vec::new();
            let (mut c, mut cells) = (0, row.cells.iter());
            while c < t.columns.len() {
                let (left, width) = covered[c];
                let cell = if left > 0 { None } else { cells.next() };
                let span = if left > 0 { width } else { cell.map_or(1, |x| x.columns.max(1)) };
                let to = (c + usize::from(span)).min(t.columns.len());
                if left > 0 {
                    covered[c].0 -= 1;
                    head.push_str("\\clvmrg");
                } else if let Some(x) = cell.filter(|x| x.rows > 1) {
                    covered[c] = (x.rows - 1, span);
                    head.push_str("\\clvmgf");
                }
                if let Some(x) = cell {
                    head.push_str(["", "\\clvertalc", "\\clvertalb"][usize::from(x.vertical.min(2))]);
                    if let Some(f) = x.fill {
                        let n = self.color(f);
                        let _ = write!(head, "\\clcbpat{n}");
                    }
                }
                for (side, line) in ["t", "l", "b", "r"].iter().zip(cell.map_or([None; 4], |x| x.lines)) {
                    let _ = match line {
                        None | Some(CellLine::Single) => write!(head, "\\clbrdr{side}\\brdrs\\brdrw10"),
                        Some(CellLine::Double) => write!(head, "\\clbrdr{side}\\brdrdb\\brdrw10"),
                        Some(CellLine::Thick) => write!(head, "\\clbrdr{side}\\brdrs\\brdrw45"),
                        Some(CellLine::None) => write!(head, "\\clbrdr{side}\\brdrnone"),
                    };
                }
                let edge: i32 = t.columns[..to].iter().sum();
                let _ = write!(head, "\\cellx{}", twips(t.indent + edge));
                text.push(cell);
                c = to;
            }
            self.text.push_str(&head);
            self.text.push('\n');
            for cell in text {
                let paragraphs: Vec<&Paragraph> = cell
                    .iter()
                    .flat_map(|c| &c.blocks)
                    .filter_map(|b| match b {
                        Block::Paragraph(p) => Some(p),
                        _ => None,
                    })
                    .collect();
                let last = paragraphs.len().wrapping_sub(1);
                for (i, p) in paragraphs.iter().enumerate() {
                    self.paragraph(p, "\\intbl", if i == last { "\\cell\n" } else { "\\par\n" });
                }
                if paragraphs.is_empty() {
                    self.text.push_str("\\pard\\plain\\intbl\\cell\n");
                }
            }
            self.text.push_str("\\row\n");
        }
        self.text.push_str("\\pard\\plain ");
    }

    fn section(&mut self, s: &Section) {
        let p = s.page.unwrap_or_default();
        self.width = p.width - p.left - p.right;
        self.text.push_str("\\sectd");
        self.text.push_str(if s.new_page { "\\sbkpage" } else { "\\sbknone" });
        let turned = if p.width > p.height { "\\lndscpsxn" } else { "" };
        let _ = write!(self.text, "\\pgwsxn{}\\pghsxn{}{turned}", twips(p.width), twips(p.height));
        let mut changed = [false; 2];
        for ((set, old), changed) in [&s.headers, &s.footers].into_iter().zip(&mut self.inherited).zip(&mut changed) {
            if !set.is_empty() && set != old {
                *old = set.clone();
                *changed = true;
            }
        }
        let lines = |set: &HeaderSet| {
            let text = set.odd.as_ref().or(set.first.as_ref()).filter(|t| !t.is_empty())?;
            Some(Block::plain_text(text).lines().count().max(1) as i32 * 232)
        };
        let (head, foot) = (lines(&self.inherited[0]), lines(&self.inherited[1]));
        let _ = write!(
            self.text,
            "\\marglsxn{}\\margrsxn{}\\margtsxn{}\\margbsxn{}\\headery{}\\footery{}",
            twips(p.left),
            twips(p.right),
            twips(p.top + head.map_or(0, |h| h + p.header_gap)),
            twips(p.bottom + foot.map_or(0, |h| h + p.footer_gap)),
            twips(if head.is_some() { p.top } else { 600 }),
            twips(if foot.is_some() { p.bottom } else { 600 })
        );
        if let Some(n) = s.first_page {
            let _ = write!(self.text, "\\pgnrestart\\pgnstarts{n}");
        }
        if let Some(m) = s.page_method {
            self.text.push_str(match m {
                PageNumberMethod::Arabic => "\\pgndec",
                PageNumberMethod::LowerAlpha => "\\pgnlcltr",
                PageNumberMethod::UpperAlpha => "\\pgnucltr",
                PageNumberMethod::LowerRoman => "\\pgnlcrm",
                PageNumberMethod::UpperRoman => "\\pgnucrm",
            });
        }
        if let Some(c) = &s.columns {
            let places = c.resolve_columns(p.left, p.right, p.width);
            let gap = |i: usize| places.get(i + 1).map_or(0, |n| n.0 - places[i].0 - places[i].1);
            let _ = write!(self.text, "\\cols{}\\colsx{}", places.len(), twips(gap(0)));
            if c.specs.iter().step_by(2).any(|w| matches!(w, ColumnWidthSpec::FixedWpu(_))) {
                for (i, (_, w)) in places.iter().enumerate() {
                    let _ = write!(self.text, "\\colno{}\\colw{}\\colsr{}", i + 1, twips(*w), twips(gap(i)));
                }
            }
        }
        if s.title_page || s.headers.first.is_some() || s.footers.first.is_some() {
            self.text.push_str("\\titlepg");
        }
        self.text.push('\n');
        let inherited = self.inherited.clone();
        let both = inherited.iter().any(|s| s.even.is_some());
        for ((set, name), changed) in inherited.iter().zip(["header", "footer"]).zip(changed) {
            // Without a word about it a section has the headers of the one before.
            if !changed {
                continue;
            }
            let kinds = if both { [(&set.odd, "r"), (&set.even, "l"), (&set.first, "f")] } else { [(&set.odd, ""), (&None, ""), (&set.first, "f")] };
            for (blocks, kind) in kinds {
                if let Some(blocks) = blocks {
                    let _ = write!(self.text, "{{\\{name}{kind} ");
                    self.part(blocks, "");
                    self.text.push_str("\\par}\n");
                }
            }
        }
    }
}
