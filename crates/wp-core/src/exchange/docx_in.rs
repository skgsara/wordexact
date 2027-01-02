//! Word files of 2007 and later (`.docx`, ISO/IEC 29500 WordprocessingML).
//!
//! Read: what [`super::doc97`] reads, from `document.xml` and the parts it names. Not read:
//! drawings that are no picture or text, equations (their text stays), form fields, macros.

use std::collections::BTreeMap;
use std::rc::Rc;

use super::doc97::{field_kind, fit_headers, heading_level, link_target, without_note_number, OpenField};
use super::numbering::{symbol, Counters, Kind, Level};
use super::xml::{self, Element, Node};
use super::zip::Archive;
use super::{attr, Block, Cell, CellLine, CharFormat, Field, Flow, HeaderSet, Inline, LineSpacing, Marker};
use super::{from_twips as wpu, PageLayout, Paragraph, ParagraphFormat, Picture, PictureData, Row, Section, Tab, Table, TextBox, MAX_DEPTH};
use crate::codes::{ColumnDef, ColumnType, ColumnWidthSpec, PageNumberMethod, TabAlign};
use crate::layout::Justification;

/// Is this ZIP file a Word document?
pub fn is_docx(bytes: &[u8]) -> bool {
    Archive::open(bytes).is_some_and(|a| document_name(&a).is_some())
}

fn document_name(a: &Archive) -> Option<String> {
    let names: Vec<&str> = a.names().collect();
    if names.contains(&"word/document.xml") {
        return Some("word/document.xml".into());
    }
    // Some programs give it another name; the relations of the package know it.
    let rels = xml::parse(&a.file("_rels/.rels")?)?;
    let target = rels
        .elements()
        .find(|r| r.attribute("Type").is_some_and(|t| t.ends_with("/officeDocument")))?
        .attribute("Target")?
        .trim_start_matches('/')
        .to_string();
    (target.ends_with(".xml") && target.contains("word/")).then_some(target)
}

#[derive(Default)]
struct Style {
    based_on: Option<String>,
    name: String,
    outline: Option<u8>,
    paragraph: Option<Element>,
    character: Option<Element>,
    table: Option<Element>,
}

struct Num {
    levels: Vec<Level>,
    list: u32,
}

struct Reader<'a> {
    zip: &'a Archive<'a>,
    styles: BTreeMap<String, Style>,
    defaults: (Option<Element>, Option<Element>),
    default_style: String,
    /// What [`Reader::style_format`] found, by style.
    formats: std::cell::RefCell<BTreeMap<String, (CharFormat, ParagraphFormat)>>,
    numbers: BTreeMap<String, Num>,
    notes: [BTreeMap<String, Element>; 3],
    /// Relations of the part that is being read: target, and whether it is outside the file.
    relations: BTreeMap<String, (String, bool)>,
    theme: [Option<String>; 2],
    counters: Counters,
    fields: Vec<OpenField>,
    even_headers: bool,
    bookmarks: BTreeMap<String, Rc<str>>,
    sections: Vec<Section>,
    letters: usize,
    note_methods: [Option<PageNumberMethod>; 2],
    /// Of header and footer, for the sections that say nothing about them.
    heights: [i32; 2],
    /// Headers and footers of the sections so far, by kind: a section without one goes on with them.
    inherited: [HeaderSet; 2],
}

fn number(e: Option<&Element>) -> Option<i32> {
    integer(e?.val()?)
}

/// Lengths are whole numbers in most files; some programs write fractions or units.
fn integer(s: &str) -> Option<i32> {
    let s = s.trim();
    let (digits, unit) = s.split_at(s.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(s.len()));
    let value: f64 = digits.parse().ok().filter(|v: &f64| v.is_finite())?;
    let twips = match unit {
        "pt" => value * 20.0,
        "in" => value * 1440.0,
        "cm" => value * 1440.0 / 2.54,
        "mm" => value * 144.0 / 2.54,
        _ => value,
    };
    Some(twips.clamp(-2e9, 2e9) as i32)
}

fn length(e: &Element, name: &str) -> Option<i32> {
    e.attribute(name).and_then(integer).map(wpu)
}

fn on(e: &Element) -> bool {
    !matches!(e.val(), Some("0" | "false" | "off" | "none"))
}

fn hex(s: Option<&str>) -> Option<[u8; 3]> {
    let s = s.filter(|s| s.len() == 6 && s.is_ascii())?;
    let part = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

fn fill(e: &Element) -> Option<[u8; 3]> {
    let fill = hex(e.attribute("fill"));
    let percent = e.val().and_then(|v| v.strip_prefix("pct")).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0).min(100);
    if percent == 0 {
        return if e.val() == Some("solid") { hex(e.attribute("color")).or(Some([0; 3])) } else { fill };
    }
    let (back, fore) = (fill.unwrap_or([255; 3]), hex(e.attribute("color")).unwrap_or([0; 3]));
    let part = |i: usize| ((u32::from(fore[i]) * percent + u32::from(back[i]) * (100 - percent)) / 100) as u8;
    Some([part(0), part(1), part(2)])
}

fn highlight(name: &str) -> Option<[u8; 3]> {
    Some(match name {
        "yellow" => [255, 255, 0],
        "green" => [0, 255, 0],
        "cyan" => [0, 255, 255],
        "magenta" => [255, 0, 255],
        "blue" => [0, 0, 255],
        "red" => [255, 0, 0],
        "darkBlue" => [0, 0, 128],
        "darkCyan" => [0, 128, 128],
        "darkGreen" => [0, 128, 0],
        "darkMagenta" => [128, 0, 128],
        "darkRed" => [128, 0, 0],
        "darkYellow" => [128, 128, 0],
        "darkGray" => [128, 128, 128],
        "lightGray" => [192, 192, 192],
        "black" => [0, 0, 0],
        _ => return None,
    })
}

fn line(e: &Element) -> Option<CellLine> {
    Some(match e.val()? {
        "nil" | "none" => CellLine::None,
        "double" => CellLine::Double,
        "thick" => CellLine::Thick,
        _ if e.attribute("sz").and_then(integer).unwrap_or(4) >= 18 => CellLine::Thick,
        _ => CellLine::Single,
    })
}

const FOOTNOTES: usize = 0;
const ENDNOTES: usize = 1;
const COMMENTS: usize = 2;

pub fn read(bytes: &[u8]) -> Option<Flow> {
    let zip = Archive::open(bytes)?;
    let name = document_name(&zip)?;
    let part = |name: &str| zip.file(name).and_then(|b| xml::parse(&b));
    let document = part(&name)?;
    let folder = name.rsplit_once('/').map_or("", |(f, _)| f).to_string();
    let mut r = Reader {
        zip: &zip,
        styles: BTreeMap::new(),
        defaults: (None, None),
        default_style: String::new(),
        formats: Default::default(),
        numbers: BTreeMap::new(),
        notes: Default::default(),
        relations: BTreeMap::new(),
        theme: [None, None],
        counters: Counters::default(),
        fields: Vec::new(),
        even_headers: false,
        bookmarks: BTreeMap::new(),
        sections: Vec::new(),
        letters: 0,
        // Word's own way for endnotes is i, ii, iii.
        note_methods: [None, Some(PageNumberMethod::LowerRoman)],
        heights: [0; 2],
        inherited: Default::default(),
    };
    if let Some(t) = part(&format!("{folder}/theme/theme1.xml")) {
        for (slot, name) in r.theme.iter_mut().zip(["majorFont", "minorFont"]) {
            *slot = t.find(name).and_then(|f| f.child("latin")).and_then(|l| l.attribute("typeface")).map(str::to_string);
        }
    }
    if let Some(s) = part(&format!("{folder}/styles.xml")) {
        r.read_styles(s);
    }
    if let Some(n) = part(&format!("{folder}/numbering.xml")) {
        r.read_numbering(&n);
    }
    if let Some(s) = part(&format!("{folder}/settings.xml")) {
        r.even_headers = s.child("evenAndOddHeaders").is_some_and(on);
        for (slot, name) in r.note_methods.iter_mut().zip(["footnotePr", "endnotePr"]) {
            if let Some(f) = s.child(name).and_then(|e| e.child("numFmt")).and_then(Element::val) {
                *slot = method(f);
            }
        }
    }
    for (slot, file) in ["footnotes", "endnotes", "comments"].iter().enumerate() {
        if let Some(e) = part(&format!("{folder}/{file}.xml")) {
            for n in e.children {
                if let Node::Element(n) = n {
                    if let Some(id) = n.attribute("id").map(str::to_string) {
                        r.notes[slot].insert(id, n);
                    }
                }
            }
        }
    }
    r.relations = relations(&zip, &name);
    let body = document.child("body")?;
    let mut blocks = Vec::new();
    r.blocks(body, &mut blocks, 0);
    // The properties of a section stand at its end.
    if let Some(e) = body.elements().filter(|e| &*e.name == "sectPr").last() {
        let s = r.section(e);
        r.sections.push(s);
    }
    let mut sections = std::mem::take(&mut r.sections).into_iter();
    let mut out = Vec::new();
    let mut next = sections.next();
    if let Some(mut s) = next.take() {
        s.new_page = false;
        out.push(Block::Section(Box::new(s)));
    }
    for b in blocks {
        match b {
            // A place holder for the end of a section.
            Block::Section(_) => {
                if let Some(s) = sections.next() {
                    out.push(Block::Section(Box::new(s)));
                }
            }
            b => out.push(b),
        }
    }
    let base = r.style_format(&r.default_style.clone());
    let font = (base.0.font.unwrap_or_else(|| "Times New Roman".into()), base.0.size.unwrap_or(500));
    let mut flow = Flow { font: Some(font), blocks: out, widow: true, note_methods: r.note_methods, ..Flow::default() };
    flow.balance_columns();
    if let Some(core) = part("docProps/core.xml") {
        let text = |n: &str| core.child(n).map(Element::text).unwrap_or_default();
        let s = &mut flow.summary;
        (s.descriptive_name, s.subject, s.author) = (text("title"), text("subject"), text("creator"));
        (s.keywords, s.abstract_text) = (text("keywords"), text("description"));
    }
    Some(flow)
}

fn relations(zip: &Archive, part: &str) -> BTreeMap<String, (String, bool)> {
    let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
    let Some(e) = zip.file(&format!("{folder}/_rels/{file}.rels")).and_then(|b| xml::parse(&b)) else {
        return BTreeMap::new();
    };
    e.elements()
        .filter_map(|r| {
            let (id, target) = (r.attribute("Id")?, r.attribute("Target")?);
            let outside = r.attribute("TargetMode") == Some("External");
            let target = match (outside, target.strip_prefix('/')) {
                (true, _) => target.to_string(),
                (_, Some(t)) => t.to_string(),
                _ => {
                    let mut parts: Vec<&str> = folder.split('/').collect();
                    for p in target.split('/') {
                        match p {
                            ".." => drop(parts.pop()),
                            "." => {}
                            p => parts.push(p),
                        }
                    }
                    parts.join("/")
                }
            };
            Some((id.to_string(), (target, outside)))
        })
        .collect()
}

impl Reader<'_> {
    fn read_styles(&mut self, root: Element) {
        if let Some(d) = root.child("docDefaults") {
            let part = |a: &str, b: &str| d.child(a).and_then(|e| e.child(b)).cloned();
            self.defaults = (part("pPrDefault", "pPr"), part("rPrDefault", "rPr"));
        }
        for s in root.elements().filter(|e| &*e.name == "style") {
            let Some(id) = s.attribute("styleId") else { continue };
            if s.attribute("type") == Some("paragraph") && s.attribute("default").is_some_and(|d| d != "0") {
                self.default_style = id.to_string();
            }
            let paragraph = s.child("pPr").cloned();
            self.styles.insert(
                id.to_string(),
                Style {
                    based_on: s.child("basedOn").and_then(Element::val).map(str::to_string),
                    name: s.child("name").and_then(Element::val).unwrap_or(id).to_string(),
                    outline: paragraph.as_ref().and_then(|p| number(p.child("outlineLvl"))).map(|n| n.clamp(0, 9) as u8),
                    paragraph,
                    character: s.child("rPr").cloned(),
                    table: s.child("tblPr").cloned(),
                },
            );
        }
    }

    /// Style `id` and those it is based on, the plainest first.
    fn style_line(&self, id: &str) -> Vec<&Style> {
        let mut out = Vec::new();
        let mut at = id;
        while let Some(s) = self.styles.get(at) {
            out.push(s);
            match &s.based_on {
                Some(b) if out.len() < 20 => at = b,
                _ => break,
            }
        }
        out.reverse();
        out
    }

    /// Formats of a paragraph style, with the defaults of the document below it.
    fn style_format(&self, id: &str) -> (CharFormat, ParagraphFormat) {
        if let Some(f) = self.formats.borrow().get(id) {
            return f.clone();
        }
        let f = self.read_style_format(id);
        self.formats.borrow_mut().insert(id.to_string(), f.clone());
        f
    }

    fn read_style_format(&self, id: &str) -> (CharFormat, ParagraphFormat) {
        let (mut c, mut p) = (CharFormat::default(), ParagraphFormat::default());
        if let Some(e) = &self.defaults.1 {
            self.characters(e, &mut c);
        }
        if let Some(e) = &self.defaults.0 {
            paragraph(e, &mut p);
        }
        for s in self.style_line(id) {
            if let Some(e) = &s.paragraph {
                paragraph(e, &mut p);
            }
            if let Some(e) = &s.character {
                self.characters(e, &mut c);
            }
        }
        (c, p)
    }

    fn characters(&self, e: &Element, f: &mut CharFormat) {
        // The style of the letters first, whatever its place.
        if let Some(id) = e.child("rStyle").and_then(Element::val) {
            for s in self.style_line(id) {
                if let Some(e) = &s.character {
                    self.direct(e, f);
                }
            }
        }
        self.direct(e, f);
    }

    fn direct(&self, e: &Element, f: &mut CharFormat) {
        for p in e.elements() {
            let bit = match &*p.name {
                "b" => attr::BOLD,
                "i" => attr::ITALIC,
                "strike" | "dstrike" => attr::STRIKEOUT,
                "outline" => attr::OUTLINE,
                "shadow" => attr::SHADOW,
                "smallCaps" => attr::SMALL_CAPS,
                "caps" => attr::CAPS,
                "vanish" => attr::HIDDEN,
                _ => 0,
            };
            if bit != 0 {
                f.set(bit, on(p));
                continue;
            }
            match &*p.name {
                "u" => {
                    let kind = p.val().unwrap_or("single");
                    f.set(attr::UNDERLINE, !matches!(kind, "none" | "double" | "wavyDouble"));
                    f.set(attr::DOUBLE_UNDERLINE, matches!(kind, "double" | "wavyDouble"));
                }
                "vertAlign" => {
                    f.set(attr::SUPERSCRIPT, p.val() == Some("superscript"));
                    f.set(attr::SUBSCRIPT, p.val() == Some("subscript"));
                }
                "sz" => {
                    if let Some(n) = p.val().and_then(|v| v.parse::<f64>().ok()).filter(|n| (2.0..=3276.0).contains(n)) {
                        f.size = Some((n * 25.0) as u32);
                    }
                }
                "color" => f.color = hex(p.val()).filter(|c| *c != [0; 3]),
                "highlight" => f.highlight = p.val().and_then(highlight),
                "shd" => f.highlight = fill(p).filter(|c| *c != [255; 3]),
                "rFonts" => {
                    let themed = |n: &str| match p.attribute(n)? {
                        t if t.starts_with("major") => self.theme[0].clone(),
                        t if t.starts_with("minor") => self.theme[1].clone(),
                        _ => None,
                    };
                    let name = themed("asciiTheme")
                        .or_else(|| p.attribute("ascii").map(str::to_string))
                        .or_else(|| themed("hAnsiTheme"))
                        .or_else(|| p.attribute("hAnsi").map(str::to_string));
                    if let Some(n) = name.filter(|n| !n.trim().is_empty()) {
                        f.font = Some(n.as_str().into());
                    }
                }
                _ => {}
            }
        }
    }

    fn read_numbering(&mut self, root: &Element) {
        let mut lists: BTreeMap<String, Vec<Level>> = BTreeMap::new();
        for a in root.elements().filter(|e| &*e.name == "abstractNum") {
            let Some(id) = a.attribute("abstractNumId") else { continue };
            let mut levels = vec![Level { start: 1, kind: Kind::None, ..Level::default() }; 9];
            for l in a.elements().filter(|e| &*e.name == "lvl") {
                let n = l.attribute("ilvl").and_then(integer).unwrap_or(0).clamp(0, 8) as usize;
                levels[n] = self.level(l);
            }
            lists.insert(id.to_string(), levels);
        }
        for n in root.elements().filter(|e| &*e.name == "num") {
            let (Some(id), Some(list)) = (n.attribute("numId"), n.child("abstractNumId").and_then(Element::val)) else { continue };
            let Some(mut levels) = lists.get(list).cloned() else { continue };
            for o in n.elements().filter(|e| &*e.name == "lvlOverride") {
                let k = o.attribute("ilvl").and_then(integer).unwrap_or(0).clamp(0, 8) as usize;
                if let Some(l) = o.child("lvl") {
                    levels[k] = self.level(l);
                }
                if let Some(start) = number(o.child("startOverride")) {
                    levels[k].start = start.max(0) as u32;
                }
            }
            // A list whose start is set anew is counted by itself.
            let own = n.child("lvlOverride").is_some();
            let list = list.parse().unwrap_or(0u32).wrapping_mul(2);
            let list = if own { id.parse().unwrap_or(0u32).wrapping_mul(2) | 1 } else { list };
            self.numbers.insert(id.to_string(), Num { levels, list });
        }
    }

    fn level(&self, l: &Element) -> Level {
        let kind = Kind::from_name(l.child("numFmt").and_then(Element::val).unwrap_or("decimal"));
        let mut format = CharFormat::default();
        if let Some(e) = l.child("rPr") {
            self.characters(e, &mut format);
        }
        let font = format.font.clone().unwrap_or_else(|| "".into());
        let text = l.child("lvlText").and_then(Element::val).unwrap_or("");
        let mut template = String::new();
        let mut chars = text.chars().take(super::MAX_NUMBER).peekable();
        while let Some(c) = chars.next() {
            match (c, chars.peek().and_then(|d| d.to_digit(10)).filter(|d| *d > 0)) {
                ('%', Some(d)) => {
                    chars.next();
                    template.push(char::from(d as u8));
                }
                (c, _) if kind == Kind::Bullet => template.push(symbol(&font, c)),
                (c, _) => template.push(c),
            }
        }
        if kind == Kind::Bullet {
            format.font = None;
        }
        let ind = l.child("pPr").and_then(|p| p.child("ind"));
        let (left, first) = ind.map_or((None, None), indents);
        let start = number(l.child("start")).unwrap_or(1).max(0) as u32;
        let no_tab = matches!(l.child("suff").and_then(Element::val), Some("nothing" | "space"));
        Level { start, kind, template, format, left, first, no_tab }
    }

    // ----------------------------------------------------------------- blocks

    fn blocks(&mut self, e: &Element, out: &mut Vec<Block>, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        for c in e.elements() {
            match &*c.name {
                "p" => self.one_paragraph(c, out, depth),
                "tbl" => {
                    let t = self.table(c, depth);
                    out.push(Block::Table(t));
                }
                "sdt" => {
                    if let Some(c) = c.child("sdtContent") {
                        self.blocks(c, out, depth + 1);
                    }
                }
                "customXml" | "ins" | "moveTo" | "smartTag" => self.blocks(c, out, depth + 1),
                "AlternateContent" => {
                    if let Some(c) = c.child("Choice").or_else(|| c.child("Fallback")) {
                        self.blocks(c, out, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }

    fn one_paragraph(&mut self, e: &Element, out: &mut Vec<Block>, depth: usize) {
        if self.letters > super::MAX_TEXT {
            return;
        }
        let props = e.child("pPr");
        let id = props.and_then(|p| p.child("pStyle")).and_then(Element::val).unwrap_or(&self.default_style).to_string();
        let (base, mut format) = self.style_format(&id);
        let style = self.styles.get(&id);
        let name = style.map(|s| s.name.clone()).unwrap_or_default();
        let outline = self.style_line(&id).iter().rev().find_map(|s| s.outline);
        let outline = props.and_then(|p| number(p.child("outlineLvl"))).map(|n| n.clamp(0, 9) as u8).or(outline);
        // The number of a list can come from the style.
        let (mut list, mut level) = (None, 0);
        for p in self.style_line(&id).iter().filter_map(|s| s.paragraph.as_ref()).chain(props) {
            if let Some(n) = p.child("numPr") {
                list = n.child("numId").and_then(Element::val).map(str::to_string).or(list);
                level = number(n.child("ilvl")).unwrap_or(level);
            }
        }
        let level = level.clamp(0, 8) as usize;
        let mark = props.and_then(|p| p.child("rPr")).map(|e| {
            let mut f = base.clone();
            self.characters(e, &mut f);
            f
        });
        let mark = mark.unwrap_or_else(|| base.clone());
        let mut marker = None;
        if let Some((text, l)) = list.and_then(|n| {
            let n = self.numbers.get(&n)?;
            Some((self.counters.next(n.list, level, &n.levels), n.levels.get(level)?.clone()))
        }) {
            // The indents of the level, unless the paragraph has its own.
            format.left = l.left.unwrap_or(format.left);
            format.first = l.first.unwrap_or(format.first);
            if !text.is_empty() {
                let mut f = CharFormat { attributes: mark.attributes | l.format.attributes, ..mark.clone() };
                f.set(attr::HIDDEN, false);
                f.font = l.format.font.clone().or(f.font);
                f.size = l.format.size.or(f.size);
                f.color = l.format.color.or(f.color);
                marker = Some(Marker { text, format: f, level: level as u8, bullet: l.kind == Kind::Bullet });
            }
        }
        if let Some(p) = props {
            paragraph(p, &mut format);
        }
        self.letters += super::PARAGRAPH_WEIGHT;
        let mut content = Vec::new();
        self.runs(e, &base, &mut content, depth);
        let plain = id == self.default_style;
        out.push(Block::Paragraph(Paragraph {
            format,
            heading: heading_level(&name).or(outline.filter(|n| *n < 9).map(|n| n + 1)),
            style: (!plain && !name.is_empty()).then(|| name.as_str().into()),
            marker,
            content,
        }));
        if let Some(s) = props.and_then(|p| p.child("sectPr")).filter(|_| depth == 0) {
            let s = self.section(s);
            self.sections.push(s);
            // A paragraph that holds nothing but the end of the section.
            if matches!(out.last(), Some(Block::Paragraph(p)) if p.content.is_empty()) {
                out.pop();
            }
            out.push(Block::Section(Box::default()));
        }
    }

    // ------------------------------------------------------------------- text

    fn runs(&mut self, e: &Element, base: &CharFormat, out: &mut Vec<Inline>, depth: usize) {
        for c in e.elements() {
            match &*c.name {
                "r" => self.run(c, base, out, depth),
                "hyperlink" => {
                    let address = c.attribute("id").and_then(|id| self.relations.get(id)).map(|r| r.0.clone()).unwrap_or_default();
                    let place = c.attribute("anchor").map(|a| format!("#{a}")).unwrap_or_default();
                    let target = address + &place;
                    if !target.is_empty() {
                        out.push(Inline::LinkStart(target.as_str().into()));
                    }
                    self.runs(c, base, out, depth);
                    if !target.is_empty() {
                        out.push(Inline::LinkEnd);
                    }
                }
                "fldSimple" => {
                    let code = c.attribute("instr").unwrap_or("").to_string();
                    let mut f = base.clone();
                    if let Some(r) = c.child("r").and_then(|r| r.child("rPr")) {
                        self.characters(r, &mut f);
                    }
                    match (field_kind(&code), link_target(&code)) {
                        (Some(k), _) => out.push(Inline::Field(k, f)),
                        (_, Some(t)) => {
                            out.push(Inline::LinkStart(t));
                            self.runs(c, base, out, depth);
                            out.push(Inline::LinkEnd);
                        }
                        _ => self.runs(c, base, out, depth),
                    }
                }
                "ins" | "moveTo" => self.changed(c, attr::REDLINE, base, out, depth),
                "del" | "moveFrom" => self.changed(c, attr::STRIKEOUT, base, out, depth),
                "smartTag" | "sdtContent" | "customXml" | "dir" | "bdo" => self.runs(c, base, out, depth),
                "sdt" => {
                    if let Some(c) = c.child("sdtContent") {
                        self.runs(c, base, out, depth);
                    }
                }
                "bookmarkStart" => {
                    // Names that start with an underline are Word's own.
                    if let (Some(id), Some(name)) = (c.attribute("id"), c.attribute("name").filter(|n| !n.starts_with('_'))) {
                        let name: Rc<str> = name.into();
                        self.bookmarks.insert(id.to_string(), name.clone());
                        out.push(Inline::BookmarkStart(name));
                    }
                }
                "bookmarkEnd" => {
                    if let Some(name) = c.attribute("id").and_then(|id| self.bookmarks.remove(id)) {
                        out.push(Inline::BookmarkEnd(name));
                    }
                }
                "oMath" | "oMathPara" => self.add_text(&c.text(), base, out),
                "AlternateContent" => {
                    if let Some(c) = c.child("Choice").or_else(|| c.child("Fallback")) {
                        self.runs(c, base, out, depth);
                    }
                }
                _ => {}
            }
        }
    }

    fn changed(&mut self, e: &Element, bit: u16, base: &CharFormat, out: &mut Vec<Inline>, depth: usize) {
        let from = out.len();
        self.runs(e, base, out, depth);
        for i in &mut out[from..] {
            if let Inline::Text(_, f) | Inline::Field(_, f) = i {
                f.set(bit, true);
            }
        }
    }

    fn hidden(&self) -> bool {
        self.fields.iter().any(|f| !f.in_result || f.replaced)
    }

    fn add_text(&mut self, text: &str, f: &CharFormat, out: &mut Vec<Inline>) {
        if text.is_empty() || self.hidden() {
            return;
        }
        self.letters += text.len();
        match out.last_mut() {
            Some(Inline::Text(t, last)) if last == f => t.push_str(text),
            _ => out.push(Inline::Text(text.into(), f.clone())),
        }
    }

    fn run(&mut self, e: &Element, base: &CharFormat, out: &mut Vec<Inline>, depth: usize) {
        let mut f = base.clone();
        if let Some(p) = e.child("rPr") {
            self.characters(p, &mut f);
        }
        for c in e.elements() {
            match &*c.name {
                "t" | "delText" => {
                    let text = c.text();
                    // Without `xml:space` the blanks around the text do not count.
                    let keep = c.attribute("space") == Some("preserve");
                    let text = if keep { text.as_str() } else { text.trim_matches([' ', '\t', '\r', '\n']) };
                    self.add_text(text, &f, out);
                }
                "instrText" => {
                    if let Some(open) = self.fields.last_mut().filter(|o| !o.in_result && o.code.len() < 4000) {
                        open.code.push_str(&c.text());
                    }
                }
                "fldChar" => match c.attribute("fldCharType") {
                    Some("begin") => self.fields.push(OpenField::default()),
                    Some("separate") => {
                        if let Some(mut open) = self.fields.pop() {
                            if let Some(target) = link_target(&open.code).filter(|_| !self.hidden()) {
                                open.is_link = true;
                                out.push(Inline::LinkStart(target));
                            }
                            open.in_result = true;
                            open.replaced = field_kind(&open.code).is_some();
                            self.fields.push(open);
                        }
                    }
                    Some("end") => {
                        if let Some(open) = self.fields.pop() {
                            if open.is_link {
                                out.push(Inline::LinkEnd);
                            } else if let Some(k) = field_kind(&open.code).filter(|_| !self.hidden()) {
                                out.push(Inline::Field(k, f.clone()));
                            }
                        }
                    }
                    _ => {}
                },
                _ if self.hidden() => {}
                "tab" => out.push(Inline::Tab),
                "ptab" => out.push(Inline::Tab),
                "br" => out.push(match c.attribute("type") {
                    Some("page") => Inline::PageBreak,
                    Some("column") => Inline::ColumnBreak,
                    _ => Inline::LineBreak,
                }),
                "cr" => out.push(Inline::LineBreak),
                "noBreakHyphen" => out.push(Inline::HardHyphen),
                "softHyphen" => out.push(Inline::SoftHyphen),
                "pgNum" => out.push(Inline::Field(Field::PageNumber, f.clone())),
                "sym" => {
                    let code = c.attribute("char").and_then(|s| u32::from_str_radix(s, 16).ok()).and_then(char::from_u32);
                    let font = c.attribute("font").unwrap_or("Symbol");
                    self.add_text(&symbol(font, code.unwrap_or('•')).to_string(), &f, out);
                }
                "footnoteReference" => self.note(c, FOOTNOTES, out, depth),
                "endnoteReference" => self.note(c, ENDNOTES, out, depth),
                "commentReference" => self.note(c, COMMENTS, out, depth),
                "drawing" | "pict" | "object" => self.drawing(c, out, depth),
                "AlternateContent" => {
                    if let Some(d) = c.child("Choice").or_else(|| c.child("Fallback")) {
                        for d in d.elements() {
                            self.drawing(d, out, depth);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn note(&mut self, e: &Element, kind: usize, out: &mut Vec<Inline>, depth: usize) {
        // Taken out, so that a note in itself cannot go round.
        let Some(id) = e.attribute("id") else { return };
        let Some(note) = self.notes[kind].remove(id) else { return };
        let file = ["footnotes", "endnotes", "comments"][kind];
        let saved = self.relations_of(file);
        let fields = std::mem::take(&mut self.fields);
        let mut blocks = Vec::new();
        self.blocks(&note, &mut blocks, depth + 1);
        self.fields = fields;
        self.relations = saved;
        out.push(match kind {
            COMMENTS => Inline::Comment(blocks),
            _ => Inline::Note { end: kind == ENDNOTES, blocks: without_note_number(blocks) },
        });
    }

    /// Use the relations of another part; returns those in use before.
    fn relations_of(&mut self, file: &str) -> BTreeMap<String, (String, bool)> {
        std::mem::replace(&mut self.relations, relations(self.zip, &format!("word/{file}.xml")))
    }

    fn drawing(&mut self, e: &Element, out: &mut Vec<Inline>, depth: usize) {
        let frame = e.child("inline").or_else(|| e.child("anchor"));
        let emu = |s: Option<&str>| s.and_then(|s| s.parse::<i64>().ok()).map_or(0, |v| (v.clamp(0, 50_000_000) / 762) as i32);
        let size = frame.and_then(|f| f.child("extent")).map(|x| (emu(x.attribute("cx")), emu(x.attribute("cy"))));
        // VML writes the size in a style sheet: `width:72pt;height:36pt`.
        let vml = || {
            let style = e.find("shape").or_else(|| e.find("rect"))?.attribute("style")?;
            let part = |name: &str| {
                style.split(';').filter_map(|p| p.split_once(':')).find(|(n, _)| n.trim() == name).and_then(|(_, v)| integer(v)).map_or(0, wpu)
            };
            Some((part("width"), part("height")))
        };
        let (width, height) = size.or_else(vml).unwrap_or((0, 0));
        let in_line = frame.is_none_or(|f| &*f.name == "inline");
        let id = e
            .find("blip")
            .and_then(|b| b.attribute("embed"))
            .or_else(|| e.find("imagedata").and_then(|i| i.attribute("id")))
            .map(str::to_string);
        if let Some(data) = id.and_then(|id| self.relations.get(&id)).filter(|r| !r.1).and_then(|r| self.zip.file(&r.0)) {
            out.push(Inline::Picture(Picture { data: PictureData::File(data.into()), width, height, in_line }));
        } else if let Some(text) = e.find("txbxContent") {
            let mut blocks = Vec::new();
            self.blocks(text, &mut blocks, depth + 1);
            out.push(Inline::TextBox(TextBox { blocks, width, height, border: true }));
        }
    }

    // ----------------------------------------------------------------- tables

    fn table(&mut self, e: &Element, depth: usize) -> Table {
        let mut t = Table::default();
        let mut borders: [Option<CellLine>; 6] = [None; 6];
        let mut margin = None;
        let props = e.child("tblPr");
        let style = props.and_then(|p| p.child("tblStyle")).and_then(Element::val).map(str::to_string);
        let from_style: Vec<Element> =
            style.map(|s| self.style_line(&s).iter().filter_map(|s| s.table.clone()).collect()).unwrap_or_default();
        for p in from_style.iter().chain(props) {
            if let Some(b) = p.child("tblBorders") {
                set_lines(b, &mut borders);
            }
            if let Some(m) = p.child("tblCellMar").and_then(|m| m.child("left").or_else(|| m.child("start"))) {
                margin = length(m, "w");
            }
            if let Some(j) = p.child("jc").and_then(Element::val) {
                t.centered = j == "center";
            }
            if let Some(i) = p.child("tblInd").filter(|i| i.attribute("type") != Some("pct")) {
                t.indent = length(i, "w").unwrap_or(0);
            }
        }
        t.side_margin = Some(margin.unwrap_or(90));
        let grid = e.child("tblGrid").map(|g| g.elements().filter_map(|c| length(c, "w")).collect::<Vec<_>>());
        t.columns = grid.unwrap_or_default();
        let mut rows = Vec::new();
        rows_of(e, &mut rows, 0);
        // The cell that goes on downwards in each column.
        let mut open: Vec<Option<(usize, usize)>> = Vec::new();
        let last = rows.len().saturating_sub(1);
        for (r, row) in rows.into_iter().enumerate() {
            let props = row.child("trPr");
            let skipped = props.and_then(|p| number(p.child("gridBefore"))).unwrap_or(0).clamp(0, 63) as usize;
            let mut out = Row { header: props.and_then(|p| p.child("tblHeader")).is_some_and(on), cells: Vec::new() };
            let mut column = 0;
            if skipped > 0 {
                out.cells.push(Cell { columns: skipped as u8, lines: [Some(CellLine::None); 4], ..Cell::default() });
                column = skipped;
            }
            let mut cells = Vec::new();
            cells_of(row, &mut cells, 0);
            for c in cells {
                let props = c.child("tcPr");
                let span = props.and_then(|p| number(p.child("gridSpan"))).unwrap_or(1).clamp(1, 64) as usize;
                let to = column + span;
                if to > 64 {
                    break;
                }
                open.resize(open.len().max(to), None);
                while t.columns.len() < to {
                    let n = t.columns.len() + 1 - column;
                    let w = props.and_then(|p| p.child("tcW")).and_then(|w| length(w, "w")).unwrap_or(0);
                    t.columns.push((w / span.max(n) as i32).max(0));
                }
                let merge = props.and_then(|p| p.child("vMerge"));
                if merge.is_some_and(|m| m.val() != Some("restart")) {
                    if let Some((above, n)) = open[column] {
                        let above_cell: &mut Cell = &mut t.rows[above].cells[n];
                        above_cell.rows = (r - above + 1).min(255) as u8;
                        column = to;
                        continue;
                    }
                }
                let slot = merge.is_some().then_some((r, out.cells.len()));
                open[column..to].fill(slot);
                let mut lines: [Option<CellLine>; 6] = [None; 6];
                if let Some(b) = props.and_then(|p| p.child("tcBorders")) {
                    set_lines(b, &mut lines);
                }
                let outside = [r == 0, column == 0, r == last, to >= t.columns.len()];
                let mut own = [None; 4];
                for (side, line) in own.iter_mut().enumerate() {
                    let of_table = borders[match (side, outside[side]) {
                        (side, true) => side,
                        (0 | 2, _) => 4,
                        _ => 5,
                    }];
                    // WP's own line is a single one.
                    *line = match lines[side].or(of_table).unwrap_or(CellLine::None) {
                        CellLine::Single => None,
                        other => Some(other),
                    };
                }
                let fields = std::mem::take(&mut self.fields);
                let mut blocks = Vec::new();
                self.blocks(c, &mut blocks, depth + 1);
                self.fields = fields;
                out.cells.push(Cell {
                    columns: span as u8,
                    rows: 1,
                    blocks,
                    fill: props.and_then(|p| p.child("shd")).and_then(fill),
                    lines: own,
                    vertical: match props.and_then(|p| p.child("vAlign")).and_then(Element::val) {
                        Some("center") => 1,
                        Some("bottom") => 2,
                        _ => 0,
                    },
                });
                column = to;
            }
            t.rows.push(out);
        }
        if t.columns.iter().all(|&w| w == 0) {
            t.columns.fill(0);
        }
        t
    }

    // --------------------------------------------------------------- sections

    fn section(&mut self, e: &Element) -> Section {
        let mut page = PageLayout { header_gap: 600, footer_gap: 600, ..PageLayout::default() };
        let mut s = Section { new_page: true, ..Section::default() };
        for p in e.elements() {
            let set = |v: &mut i32, name: &str| {
                if let Some(n) = length(p, name) {
                    *v = n;
                }
            };
            match &*p.name {
                "pgSz" => {
                    set(&mut page.width, "w");
                    set(&mut page.height, "h");
                }
                "pgMar" => {
                    set(&mut page.left, "left");
                    set(&mut page.right, "right");
                    set(&mut page.top, "top");
                    set(&mut page.bottom, "bottom");
                    set(&mut page.header_gap, "header");
                    set(&mut page.footer_gap, "footer");
                    page.left += length(p, "gutter").unwrap_or(0);
                    (page.top, page.bottom) = (page.top.abs(), page.bottom.abs());
                }
                "type" => s.new_page = !matches!(p.val(), Some("continuous" | "nextColumn")),
                "titlePg" => s.title_page = on(p),
                "pgNumType" => {
                    s.first_page = p.attribute("start").and_then(integer).map(|n| n.clamp(0, 32_767) as u16);
                    s.page_method = p.attribute("fmt").map(|f| method(f).unwrap_or(PageNumberMethod::Arabic));
                }
                "cols" => {
                    let n = p.attribute("num").and_then(integer).unwrap_or(1).clamp(1, 24) as u8;
                    let gap = length(p, "space").unwrap_or(600);
                    let widths: Vec<&Element> = p.elements().filter(|c| &*c.name == "col").collect();
                    let equal = p.attribute("equalWidth").is_none_or(|v| v != "0" && v != "false");
                    if !equal && widths.len() >= 2 {
                        let mut specs = Vec::new();
                        for (i, c) in widths.iter().take(24).enumerate() {
                            if i > 0 {
                                let gap = length(widths[i - 1], "space").unwrap_or(0);
                                specs.push(ColumnWidthSpec::FixedWpu(gap));
                            }
                            specs.push(ColumnWidthSpec::FixedWpu(length(c, "w").unwrap_or(1200).max(120)));
                        }
                        let num_cols = widths.len().min(24) as u8;
                        s.columns = Some(ColumnDef { col_type: ColumnType::Newspaper, row_spacing_fp16: 0x1_0000, num_cols, specs });
                    } else if n > 1 {
                        s.columns = Some(ColumnDef::equal(ColumnType::Newspaper, n, gap, 0x1_0000));
                    }
                }
                _ => {}
            }
        }
        for p in e.elements().filter(|p| matches!(&*p.name, "headerReference" | "footerReference")) {
            let Some((file, false)) = p.attribute("id").and_then(|id| self.relations.get(id)).cloned() else { continue };
            let Some(root) = self.zip.file(&file).and_then(|b| xml::parse(&b)) else { continue };
            let saved = std::mem::replace(&mut self.relations, relations(self.zip, &file));
            let fields = std::mem::take(&mut self.fields);
            let mut blocks = Vec::new();
            self.blocks(&root, &mut blocks, 1);
            self.fields = fields;
            self.relations = saved;
            let set: &mut HeaderSet = if &*p.name == "headerReference" { &mut s.headers } else { &mut s.footers };
            match p.attribute("type") {
                Some("even") if self.even_headers => set.even = Some(blocks),
                Some("first") if s.title_page => set.first = Some(blocks),
                Some("even" | "first") => {}
                _ => set.odd = Some(blocks),
            }
        }
        for (set, old) in [&mut s.headers, &mut s.footers].into_iter().zip(&mut self.inherited) {
            for (own, old) in [(&set.odd, &mut old.odd), (&set.even, &mut old.even), (&set.first, &mut old.first)] {
                if own.is_some() {
                    old.clone_from(own);
                }
            }
            // The first page of the section shows that of the one before, and the next ones go back.
            if s.title_page && set.first.is_none() && old.first.is_some() {
                *set = HeaderSet { even: old.even.clone().filter(|_| self.even_headers), ..old.clone() };
            }
        }
        s.page = Some(page);
        fit_headers(&mut s, &mut self.heights);
        s
    }
}

fn method(name: &str) -> Option<PageNumberMethod> {
    Some(match name {
        "upperRoman" => PageNumberMethod::UpperRoman,
        "lowerRoman" => PageNumberMethod::LowerRoman,
        "upperLetter" => PageNumberMethod::UpperAlpha,
        "lowerLetter" => PageNumberMethod::LowerAlpha,
        "decimal" => PageNumberMethod::Arabic,
        _ => return None,
    })
}

/// Rows of a table, also those in content controls.
fn rows_of<'a>(e: &'a Element, out: &mut Vec<&'a Element>, depth: usize) {
    for c in e.elements() {
        match &*c.name {
            "tr" => out.push(c),
            "sdt" | "sdtContent" | "ins" | "customXml" if depth < 8 => rows_of(c, out, depth + 1),
            _ => {}
        }
    }
}

fn cells_of<'a>(e: &'a Element, out: &mut Vec<&'a Element>, depth: usize) {
    for c in e.elements() {
        match &*c.name {
            "tc" => out.push(c),
            "sdt" | "sdtContent" | "customXml" if depth < 8 => cells_of(c, out, depth + 1),
            _ => {}
        }
    }
}

/// Lines in the order of [`Cell::lines`], then those between rows and between columns.
fn set_lines(e: &Element, lines: &mut [Option<CellLine>; 6]) {
    for b in e.elements() {
        let side = match &*b.name {
            "top" => 0,
            "left" | "start" => 1,
            "bottom" => 2,
            "right" | "end" => 3,
            "insideH" => 4,
            "insideV" => 5,
            _ => continue,
        };
        lines[side] = line(b).or(lines[side]);
    }
}

/// Left and first line indent of an `ind` element.
fn indents(e: &Element) -> (Option<i32>, Option<i32>) {
    let left = length(e, "left").or_else(|| length(e, "start"));
    let first = length(e, "hanging").map(|h| -h).or_else(|| length(e, "firstLine"));
    (left, first)
}

/// Apply paragraph properties.
fn paragraph(e: &Element, f: &mut ParagraphFormat) {
    for p in e.elements() {
        match &*p.name {
            "jc" => {
                f.justify = match p.val().unwrap_or("") {
                    "center" => Justification::Center,
                    "right" | "end" => Justification::Right,
                    "both" => Justification::Full,
                    "distribute" => Justification::All,
                    _ => Justification::Left,
                }
            }
            "ind" => {
                let (left, first) = indents(p);
                f.left = left.unwrap_or(f.left);
                f.first = first.unwrap_or(f.first);
                f.right = length(p, "right").or_else(|| length(p, "end")).unwrap_or(f.right);
            }
            "spacing" => {
                let automatic = |n: &str| p.attribute(n).is_some_and(|v| v != "0" && v != "false");
                f.before = if automatic("beforeAutospacing") { 233 } else { length(p, "before").unwrap_or(f.before) };
                f.after = if automatic("afterAutospacing") { 233 } else { length(p, "after").unwrap_or(f.after) };
                if let Some(n) = p.attribute("line").and_then(integer) {
                    f.line = match p.attribute("lineRule") {
                        Some("exact") => LineSpacing::Exactly(wpu(n.abs())),
                        Some("atLeast") => LineSpacing::AtLeast(wpu(n)),
                        _ => LineSpacing::Lines((n.unsigned_abs().min(24_000) * 0x1_0000 / 240).max(0x4000)),
                    };
                }
            }
            "tabs" => {
                for t in p.elements() {
                    let Some(at) = length(t, "pos") else { continue };
                    f.tabs.retain(|x| x.at != at);
                    let align = match t.val().unwrap_or("left") {
                        "center" => TabAlign::Center,
                        "right" | "end" => TabAlign::Right,
                        "decimal" => TabAlign::Decimal,
                        "left" | "start" | "num" => TabAlign::Left,
                        _ => continue,
                    };
                    let leader = t.attribute("leader").is_some_and(|l| l != "none");
                    f.tabs.push(Tab { at, align, leader });
                }
                f.tabs.sort_by_key(|t| t.at);
                f.tabs.truncate(64);
            }
            "pageBreakBefore" => f.page_break_before = on(p),
            "keepNext" => f.keep_next = on(p),
            "keepLines" => f.keep_lines = on(p),
            "pBdr" => {
                let side = |n: &str| p.child(n).and_then(line).is_some_and(|l| l != CellLine::None);
                f.border = side("top") && side("bottom");
            }
            "shd" => f.fill = fill(p).filter(|c| *c != [255; 3]),
            _ => {}
        }
    }
}
