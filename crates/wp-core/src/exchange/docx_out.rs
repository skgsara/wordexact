//! Writes `.docx`: WordprocessingML for Word 2007 and later. The same document gives the same bytes.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::rc::Rc;

use super::xml::escape;
use super::zip::Writer;
use super::{attr, picture_out, Block, CellLine, CharFormat, Field, Flow, HeaderSet, Inline, LineSpacing};
use super::{to_twips as twips, Paragraph, ParagraphFormat, Picture, Section, Table, TextBox};
use crate::codes::{ColumnWidthSpec, PageNumberMethod, TabAlign};
use crate::document::Document;
use crate::layout::Justification;

const MAIN: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// Names of the vocabularies the parts use.
fn names() -> String {
    format!(
        "xmlns:w=\"{MAIN}\" xmlns:r=\"{OFFICE}\" \
         xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" \
         xmlns:v=\"urn:schemas-microsoft-com:vml\""
    )
}

pub fn write(doc: &Document) -> Vec<u8> {
    write_flow(&super::flow::of_document(doc))
}

/// What the parts share.
#[derive(Default)]
struct Shared {
    media: Vec<(String, Vec<u8>)>,
    headers: Vec<(String, String, Part)>,
    notes: [String; 2],
    /// Relations of `footnotes.xml`, `endnotes.xml` and `comments.xml`.
    note_parts: [Part; 3],
    note_count: [usize; 2],
    comments: String,
    comment_count: usize,
    drawings: usize,
    bookmarks: BTreeMap<Rc<str>, usize>,
    bookmark_count: usize,
    /// Of the text on the page.
    width: i32,
    /// Left pages have headers or footers of their own somewhere.
    both: bool,
}

/// Relations of one part.
#[derive(Default, Clone)]
struct Part {
    relations: Vec<(String, String, bool)>,
}

impl Part {
    fn relation(&mut self, kind: &str, target: &str, outside: bool) -> String {
        let entry = (kind.to_string(), target.to_string(), outside);
        let at = self.relations.iter().position(|r| *r == entry).unwrap_or_else(|| {
            self.relations.push(entry);
            self.relations.len() - 1
        });
        format!("rId{}", at + 1)
    }

    fn xml(&self) -> String {
        let mut out = format!("{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\">");
        for (i, (kind, target, outside)) in self.relations.iter().enumerate() {
            let mode = if *outside { " TargetMode=\"External\"" } else { "" };
            let _ = write!(
                out,
                "<Relationship Id=\"rId{}\" Type=\"{OFFICE}/{kind}\" Target=\"{}\"{mode}/>",
                i + 1,
                escape(target)
            );
        }
        out + "</Relationships>"
    }
}

pub fn write_flow(flow: &Flow) -> Vec<u8> {
    let mut shared = Shared::default();
    let mut part = Part::default();
    part.relation("styles", "styles.xml", false);
    part.relation("settings", "settings.xml", false);
    part.relation("fontTable", "fontTable.xml", false);
    let mut body = String::new();
    shared.both = flow.blocks.iter().any(|b| matches!(b, Block::Section(s) if s.headers.even.is_some() || s.footers.even.is_some()));
    // The properties of a section stand in its last paragraph, those of the last one at the end.
    let mut section: Option<&Section> = None;
    let mut inherited = Section::default();
    let mut out_of_date = String::new();
    for (i, b) in flow.blocks.iter().enumerate() {
        match b {
            Block::Section(s) => {
                shared.width = s.page.map_or(7800, |p| p.width - p.left - p.right);
                if let Some(old) = section.replace(s) {
                    // What kind of break it is stands with the section behind it.
                    let xml = section_xml(old, &mut inherited, &out_of_date, &mut part, &mut shared);
                    let _ = write!(body, "<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>{xml}</w:pPr></w:p>");
                }
                out_of_date = if s.new_page { "nextPage" } else { "continuous" }.to_string();
            }
            Block::Paragraph(p) => paragraph(p, &mut body, &mut part, &mut shared),
            Block::Table(t) => {
                table(t, &mut body, &mut part, &mut shared);
                // Two tables that follow each other would become one.
                if matches!(flow.blocks.get(i + 1), Some(Block::Table(_)) | None) {
                    body.push_str("<w:p/>");
                }
            }
        }
    }
    let usual = Section { page: Some(Default::default()), ..Section::default() };
    body.push_str(&section_xml(section.unwrap_or(&usual), &mut inherited, &out_of_date, &mut part, &mut shared));

    for (i, name) in ["footnotes", "endnotes"].iter().enumerate() {
        if shared.note_count[i] > 0 {
            part.relation(name, &format!("{name}.xml"), false);
        }
    }
    if shared.comment_count > 0 {
        part.relation("comments", "comments.xml", false);
    }
    package(flow, shared, part, body)
}

fn package(flow: &Flow, shared: Shared, part: Part, body: String) -> Vec<u8> {
    let names = names();
    let mut zip = Writer::default();
    let mut types = format!(
        "{HEAD}<Types xmlns=\"{PACKAGE}/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>"
    );
    for (extension, kind) in [("png", "image/png"), ("jpeg", "image/jpeg"), ("wmf", "image/x-wmf")] {
        if shared.media.iter().any(|(n, _)| n.ends_with(extension)) {
            let _ = write!(types, "<Default Extension=\"{extension}\" ContentType=\"{kind}\"/>");
        }
    }
    let word = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let mut add_type = |name: &str, kind: &str| {
        let _ = write!(types, "<Override PartName=\"/{name}\" ContentType=\"{kind}\"/>");
    };
    add_type("word/document.xml", &format!("{word}.document.main+xml"));
    add_type("word/styles.xml", &format!("{word}.styles+xml"));
    add_type("word/settings.xml", &format!("{word}.settings+xml"));
    add_type("word/fontTable.xml", &format!("{word}.fontTable+xml"));
    add_type("docProps/core.xml", "application/vnd.openxmlformats-package.core-properties+xml");
    for (i, name) in ["footnotes", "endnotes"].iter().enumerate() {
        if shared.note_count[i] > 0 {
            add_type(&format!("word/{name}.xml"), &format!("{word}.{name}+xml"));
        }
    }
    if shared.comment_count > 0 {
        add_type("word/comments.xml", &format!("{word}.comments+xml"));
    }
    for (name, _, _) in &shared.headers {
        let kind = if name.starts_with("header") { "header" } else { "footer" };
        add_type(&format!("word/{name}"), &format!("{word}.{kind}+xml"));
    }
    types.push_str("</Types>");
    zip.add("[Content_Types].xml", types.as_bytes());
    zip.add(
        "_rels/.rels",
        format!(
            "{HEAD}<Relationships xmlns=\"{PACKAGE}/relationships\">\
             <Relationship Id=\"rId1\" Type=\"{OFFICE}/officeDocument\" Target=\"word/document.xml\"/>\
             <Relationship Id=\"rId2\" Type=\"{PACKAGE}/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\
             </Relationships>"
        )
        .as_bytes(),
    );
    let s = &flow.summary;
    zip.add(
        "docProps/core.xml",
        format!(
            "{HEAD}<cp:coreProperties xmlns:cp=\"{PACKAGE}/metadata/core-properties\" \
             xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title><dc:subject>{}</dc:subject>\
             <dc:creator>{}</dc:creator><cp:keywords>{}</cp:keywords><dc:description>{}</dc:description></cp:coreProperties>",
            escape(&s.descriptive_name),
            escape(&s.subject),
            escape(&s.author),
            escape(&s.keywords),
            escape(&s.abstract_text)
        )
        .as_bytes(),
    );
    zip.add("word/document.xml", format!("{HEAD}<w:document {names}><w:body>{body}</w:body></w:document>").as_bytes());
    zip.add("word/_rels/document.xml.rels", part.xml().as_bytes());
    zip.add("word/styles.xml", styles(flow).as_bytes());
    zip.add("word/settings.xml", settings(flow).as_bytes());
    let texts = shared.headers.iter().map(|h| h.1.as_str()).chain([body.as_str(), &shared.notes[0], &shared.notes[1]]);
    zip.add("word/fontTable.xml", font_table(flow, texts).as_bytes());
    for (i, name) in ["footnotes", "endnotes"].iter().enumerate() {
        if shared.note_count[i] > 0 {
            let one = &name[..name.len() - 1];
            let line = |id: i32, kind: &str, element: &str| {
                format!("<w:{one} w:type=\"{kind}\" w:id=\"{id}\"><w:p><w:r><w:{element}/></w:r></w:p></w:{one}>")
            };
            let text = line(-1, "separator", "separator") + &line(0, "continuationSeparator", "continuationSeparator") + &shared.notes[i];
            zip.add(&format!("word/{name}.xml"), format!("{HEAD}<w:{name} {names}>{text}</w:{name}>").as_bytes());
        }
    }
    if shared.comment_count > 0 {
        zip.add("word/comments.xml", format!("{HEAD}<w:comments {names}>{}</w:comments>", shared.comments).as_bytes());
    }
    for (name, part) in ["footnotes", "endnotes", "comments"].iter().zip(&shared.note_parts) {
        if !part.relations.is_empty() {
            zip.add(&format!("word/_rels/{name}.xml.rels"), part.xml().as_bytes());
        }
    }
    for (name, text, part) in &shared.headers {
        let element = if name.starts_with("header") { "hdr" } else { "ftr" };
        zip.add(&format!("word/{name}"), format!("{HEAD}<w:{element} {names}>{text}</w:{element}>").as_bytes());
        if !part.relations.is_empty() {
            zip.add(&format!("word/_rels/{name}.rels"), part.xml().as_bytes());
        }
    }
    for (name, bytes) in &shared.media {
        zip.add(&format!("word/{name}"), bytes);
    }
    zip.finish()
}

/// Serif, sans serif or fixed: what a program needs to know of a font it does not have.
fn font_table<'a>(flow: &Flow, texts: impl Iterator<Item = &'a str>) -> String {
    let mut fonts = std::collections::BTreeSet::new();
    fonts.insert(escape(flow.font.as_ref().map_or("Times New Roman", |f| &f.0)).to_string());
    for t in texts {
        fonts.extend(t.split("w:ascii=\"").skip(1).filter_map(|p| p.split('"').next()).map(str::to_string));
    }
    let mut out = format!("{HEAD}<w:fonts xmlns:w=\"{MAIN}\">");
    for f in fonts {
        let (family, pitch, like) = match super::font_kind(&f) {
            super::FontKind::Fixed => ("modern", "fixed", "Courier New"),
            super::FontKind::Sans => ("swiss", "variable", "Arial"),
            super::FontKind::Serif => ("roman", "variable", "Times New Roman"),
        };
        let like = if f == like { String::new() } else { format!("<w:altName w:val=\"{like}\"/>") };
        let _ = write!(out, "<w:font w:name=\"{f}\">{like}<w:family w:val=\"{family}\"/><w:pitch w:val=\"{pitch}\"/></w:font>");
    }
    out + "</w:fonts>"
}

fn styles(flow: &Flow) -> String {
    let (font, size) = flow.font.clone().unwrap_or_else(|| ("Times New Roman".into(), 600));
    let font = escape(&font);
    let mut out = format!(
        "{HEAD}<w:styles xmlns:w=\"{MAIN}\"><w:docDefaults><w:rPrDefault><w:rPr>\
         <w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\" w:eastAsia=\"{font}\" w:cs=\"{font}\"/><w:sz w:val=\"{}\"/></w:rPr></w:rPrDefault>\
         <w:pPrDefault/></w:docDefaults>\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>",
        size / 25
    );
    let mut seen = [false; 9];
    let mut levels = Vec::new();
    all_paragraphs(&flow.blocks, &mut |p| {
        if let Some(n) = p.heading.filter(|n| (1..=9).contains(n)) {
            if !std::mem::replace(&mut seen[usize::from(n) - 1], true) {
                let format = p.content.iter().find_map(|i| match i {
                    Inline::Text(_, f) => Some(f.clone()),
                    _ => None,
                });
                levels.push((n, format.unwrap_or_default()));
            }
        }
    });
    levels.sort_by_key(|l| l.0);
    for (n, f) in levels {
        let _ = write!(
            out,
            "<w:style w:type=\"paragraph\" w:styleId=\"Heading{n}\"><w:name w:val=\"heading {n}\"/><w:basedOn w:val=\"Normal\"/>\
             <w:next w:val=\"Normal\"/><w:pPr><w:keepNext/><w:outlineLvl w:val=\"{}\"/></w:pPr>{}</w:style>",
            n - 1,
            run_properties(&f)
        );
    }
    out + "</w:styles>"
}

fn all_paragraphs<'a>(blocks: &'a [Block], each: &mut impl FnMut(&'a Paragraph)) {
    for b in blocks {
        match b {
            Block::Paragraph(p) => each(p),
            Block::Table(t) => t.rows.iter().flat_map(|r| &r.cells).for_each(|c| all_paragraphs(&c.blocks, each)),
            Block::Section(_) => {}
        }
    }
}

fn settings(flow: &Flow) -> String {
    let even = flow.blocks.iter().any(|b| matches!(b, Block::Section(s) if s.headers.even.is_some() || s.footers.even.is_some()));
    let mut out = format!("{HEAD}<w:settings xmlns:w=\"{MAIN}\">");
    if even {
        out.push_str("<w:evenAndOddHeaders/>");
    }
    // Word's own ways are 1, 2, 3 for footnotes and i, ii, iii for endnotes; WP's are 1, 2, 3.
    for (name, m) in ["footnotePr", "endnotePr"].iter().zip(flow.note_methods) {
        let _ = write!(out, "<w:{name}><w:numFmt w:val=\"{}\"/></w:{name}>", method(m.unwrap_or(PageNumberMethod::Arabic)));
    }
    out + "<w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat></w:settings>"
}

fn method(m: PageNumberMethod) -> &'static str {
    match m {
        PageNumberMethod::Arabic => "decimal",
        PageNumberMethod::LowerAlpha => "lowerLetter",
        PageNumberMethod::UpperAlpha => "upperLetter",
        PageNumberMethod::LowerRoman => "lowerRoman",
        PageNumberMethod::UpperRoman => "upperRoman",
    }
}

fn hex(c: [u8; 3]) -> String {
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

// -------------------------------------------------------------------- sections

fn section_xml(s: &Section, inherited: &mut Section, kind: &str, part: &mut Part, shared: &mut Shared) -> String {
    let mut out = String::from("<w:sectPr>");
    let mut title = s.title_page;
    for (set, name, old) in
        [(&s.headers, "header", &mut inherited.headers), (&s.footers, "footer", &mut inherited.footers)]
    {
        // Word goes on with the headers of the section before only if all kinds are left out.
        let mut set: HeaderSet = set.clone();
        if set == *old {
            set = HeaderSet::default();
        } else if !set.is_empty() {
            *old = set.clone();
        }
        if set.odd.is_some() && set.even.is_none() && (shared.both || old.even.is_some()) {
            set.even = set.odd.clone();
        }
        title |= set.first.is_some();
        for (blocks, kind) in [(&set.odd, "default"), (&set.even, "even"), (&set.first, "first")] {
            let Some(blocks) = blocks else { continue };
            let mut own = Part::default();
            let mut text = String::new();
            for b in blocks {
                match b {
                    Block::Paragraph(p) => paragraph(p, &mut text, &mut own, shared),
                    Block::Table(t) => {
                        table(t, &mut text, &mut own, shared);
                        text.push_str("<w:p/>");
                    }
                    Block::Section(_) => {}
                }
            }
            if text.is_empty() {
                text.push_str("<w:p/>");
            }
            let file = format!("{name}{}.xml", shared.headers.len() + 1);
            let id = part.relation(name, &file, false);
            let _ = write!(out, "<w:{name}Reference w:type=\"{kind}\" r:id=\"{id}\"/>");
            shared.headers.push((file, text, own));
        }
    }
    if !kind.is_empty() {
        let _ = write!(out, "<w:type w:val=\"{kind}\"/>");
    }
    let p = s.page.unwrap_or_default();
    let turned = if p.width > p.height { " w:orient=\"landscape\"" } else { "" };
    let _ = write!(out, "<w:pgSz w:w=\"{}\" w:h=\"{}\"{turned}/>", twips(p.width), twips(p.height));
    // Word measures to the text; the header starts at a distance of its own.
    let lines = |set: &HeaderSet| {
        let text = set.odd.as_ref().or(set.first.as_ref()).filter(|t| !t.is_empty())?;
        Some(Block::plain_text(text).lines().count().max(1) as i32 * 232)
    };
    let (head, foot) = (lines(&inherited.headers), lines(&inherited.footers));
    let _ = write!(
        out,
        "<w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"0\"/>",
        twips(p.top + head.map_or(0, |h| h + p.header_gap)),
        twips(p.right),
        twips(p.bottom + foot.map_or(0, |h| h + p.footer_gap)),
        twips(p.left),
        twips(if head.is_some() { p.top } else { 600 }),
        twips(if foot.is_some() { p.bottom } else { 600 })
    );
    if s.first_page.is_some() || s.page_method.is_some() {
        out.push_str("<w:pgNumType");
        if let Some(m) = s.page_method {
            let _ = write!(out, " w:fmt=\"{}\"", method(m));
        }
        if let Some(n) = s.first_page {
            let _ = write!(out, " w:start=\"{n}\"");
        }
        out.push_str("/>");
    }
    if let Some(c) = &s.columns {
        let places = c.resolve_columns(p.left, p.right, p.width);
        let equal = c.specs.iter().step_by(2).all(|w| matches!(w, ColumnWidthSpec::Proportional(_)))
            && places.windows(2).all(|w| (w[0].1 - w[1].1).abs() <= 2);
        let gap = |i: usize| places.get(i + 1).map_or(0, |n| n.0 - places[i].0 - places[i].1);
        if equal {
            let _ = write!(out, "<w:cols w:num=\"{}\" w:space=\"{}\"/>", places.len(), twips(gap(0)));
        } else {
            let _ = write!(out, "<w:cols w:num=\"{}\" w:equalWidth=\"0\">", places.len());
            for (i, (_, w)) in places.iter().enumerate() {
                let _ = write!(out, "<w:col w:w=\"{}\" w:space=\"{}\"/>", twips(*w), twips(gap(i)));
            }
            out.push_str("</w:cols>");
        }
    }
    if title {
        out.push_str("<w:titlePg/>");
    }
    out + "</w:sectPr>"
}

// ------------------------------------------------------------------ paragraphs

fn paragraph_properties(p: &Paragraph) -> String {
    let (f, usual) = (&p.format, ParagraphFormat::default());
    let mut out = String::new();
    if let Some(n) = p.heading {
        let _ = write!(out, "<w:pStyle w:val=\"Heading{n}\"/>");
    }
    for (on, name) in [(f.keep_next && p.heading.is_none(), "keepNext"), (f.keep_lines, "keepLines"), (f.page_break_before, "pageBreakBefore")] {
        if on {
            let _ = write!(out, "<w:{name}/>");
        }
    }
    if f.border {
        out.push_str("<w:pBdr>");
        for side in ["top", "left", "bottom", "right"] {
            let _ = write!(out, "<w:{side} w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"auto\"/>");
        }
        out.push_str("</w:pBdr>");
    }
    if let Some(c) = f.fill {
        let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(c));
    }
    let mut stops = f.tabs.clone();
    stops.retain(|t| t.at > -12_000);
    if !stops.is_empty() {
        out.push_str("<w:tabs>");
        for t in &stops {
            let align = match t.align {
                TabAlign::Left => "left",
                TabAlign::Center => "center",
                TabAlign::Right => "right",
                TabAlign::Decimal => "decimal",
            };
            let leader = if t.leader { " w:leader=\"dot\"" } else { "" };
            let _ = write!(out, "<w:tab w:val=\"{align}\"{leader} w:pos=\"{}\"/>", twips(t.at));
        }
        out.push_str("</w:tabs>");
    }
    if (f.before, f.after, f.line) != (usual.before, usual.after, usual.line) {
        let _ = write!(out, "<w:spacing w:before=\"{}\" w:after=\"{}\"", twips(f.before), twips(f.after));
        let _ = match f.line {
            LineSpacing::Lines(n) => write!(out, " w:line=\"{}\" w:lineRule=\"auto\"/>", (u64::from(n) * 240 + 0x8000) / 0x1_0000),
            LineSpacing::AtLeast(h) => write!(out, " w:line=\"{}\" w:lineRule=\"atLeast\"/>", twips(h)),
            LineSpacing::Exactly(h) => write!(out, " w:line=\"{}\" w:lineRule=\"exact\"/>", twips(h)),
        };
    }
    if (f.left, f.right, f.first) != (0, 0, 0) {
        let _ = write!(out, "<w:ind w:left=\"{}\" w:right=\"{}\"", twips(f.left), twips(f.right));
        let _ = match f.first {
            n if n < 0 => write!(out, " w:hanging=\"{}\"/>", twips(-n)),
            n => write!(out, " w:firstLine=\"{}\"/>", twips(n)),
        };
    }
    let just = match f.justify {
        Justification::Left => "",
        Justification::Center => "center",
        Justification::Right => "right",
        Justification::Full => "both",
        Justification::All => "distribute",
    };
    if !just.is_empty() {
        let _ = write!(out, "<w:jc w:val=\"{just}\"/>");
    }
    if out.is_empty() { out } else { format!("<w:pPr>{out}</w:pPr>") }
}

fn run_properties(f: &CharFormat) -> String {
    let mut out = String::new();
    if let Some(n) = &f.font {
        let n = escape(n);
        let _ = write!(out, "<w:rFonts w:ascii=\"{n}\" w:hAnsi=\"{n}\" w:eastAsia=\"{n}\" w:cs=\"{n}\"/>");
    }
    for (bit, name) in [
        (attr::BOLD, "b"),
        (attr::ITALIC, "i"),
        (attr::CAPS, "caps"),
        (attr::SMALL_CAPS, "smallCaps"),
        (attr::STRIKEOUT, "strike"),
        (attr::OUTLINE, "outline"),
        (attr::SHADOW, "shadow"),
        (attr::HIDDEN, "vanish"),
    ] {
        if f.has(bit) {
            let _ = write!(out, "<w:{name}/>");
        }
    }
    let reverse = f.has(attr::REVERSE);
    if let Some(c) = if reverse { Some([255; 3]) } else { f.color.or(f.has(attr::REDLINE).then_some([255, 0, 0])) } {
        let _ = write!(out, "<w:color w:val=\"{}\"/>", hex(c));
    }
    if let Some(n) = f.size {
        let _ = write!(out, "<w:sz w:val=\"{}\"/><w:szCs w:val=\"{}\"/>", (n / 25).max(2), (n / 25).max(2));
    }
    if f.has(attr::DOUBLE_UNDERLINE) {
        out.push_str("<w:u w:val=\"double\"/>");
    } else if f.has(attr::UNDERLINE) {
        out.push_str("<w:u w:val=\"single\"/>");
    }
    if let Some(c) = if reverse { Some([0; 3]) } else { f.highlight } {
        let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(c));
    }
    if f.has(attr::SUPERSCRIPT) {
        out.push_str("<w:vertAlign w:val=\"superscript\"/>");
    } else if f.has(attr::SUBSCRIPT) {
        out.push_str("<w:vertAlign w:val=\"subscript\"/>");
    }
    if out.is_empty() { out } else { format!("<w:rPr>{out}</w:rPr>") }
}

fn paragraph(p: &Paragraph, out: &mut String, part: &mut Part, shared: &mut Shared) {
    out.push_str("<w:p>");
    out.push_str(&paragraph_properties(p));
    if let Some(m) = &p.marker {
        let _ = write!(out, "<w:r>{}<w:t xml:space=\"preserve\">{}</w:t></w:r><w:r><w:tab/></w:r>", run_properties(&m.format), escape(&m.text));
    }
    inlines(&p.content, out, part, shared);
    out.push_str("</w:p>");
}

fn inlines(content: &[Inline], out: &mut String, part: &mut Part, shared: &mut Shared) {
    let mut link = false;
    for i in content {
        match i {
            Inline::Text(t, f) => {
                let _ = write!(out, "<w:r>{}", run_properties(f));
                let t = t.replace('\u{2028}', " ");
                let _ = write!(out, "<w:t xml:space=\"preserve\">{}</w:t></w:r>", escape(&t));
            }
            Inline::Tab | Inline::Indent => out.push_str("<w:r><w:tab/></w:r>"),
            Inline::LineBreak => out.push_str("<w:r><w:br/></w:r>"),
            Inline::PageBreak => out.push_str("<w:r><w:br w:type=\"page\"/></w:r>"),
            Inline::ColumnBreak => out.push_str("<w:r><w:br w:type=\"column\"/></w:r>"),
            Inline::SoftHyphen => out.push_str("<w:r><w:softHyphen/></w:r>"),
            Inline::HardHyphen => out.push_str("<w:r><w:noBreakHyphen/></w:r>"),
            Inline::Note { end, blocks } => {
                let k = usize::from(*end);
                let name = ["footnote", "endnote"][k];
                shared.note_count[k] += 1;
                let id = shared.note_count[k];
                let number = format!("<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:{name}Ref/></w:r><w:r><w:t xml:space=\"preserve\"> </w:t></w:r>");
                let text = part_text(blocks, &number, k, shared);
                let _ = write!(shared.notes[k], "<w:{name} w:id=\"{id}\">{text}</w:{name}>");
                let _ = write!(out, "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:{name}Reference w:id=\"{id}\"/></w:r>");
            }
            Inline::Comment(blocks) => {
                let id = shared.comment_count;
                shared.comment_count += 1;
                let text = part_text(blocks, "", 2, shared);
                let _ = write!(shared.comments, "<w:comment w:id=\"{id}\" w:author=\"\" w:initials=\"\">{text}</w:comment>");
                let _ = write!(out, "<w:r><w:commentReference w:id=\"{id}\"/></w:r>");
            }
            Inline::Field(f, format) => {
                let (code, shown) = match f {
                    Field::PageNumber => ("PAGE", "1".to_string()),
                    Field::PageCount => ("NUMPAGES", "1".to_string()),
                    Field::Date(t) => ("DATE", escape(t)),
                };
                let props = run_properties(format);
                let _ = write!(
                    out,
                    "<w:r>{props}<w:fldChar w:fldCharType=\"begin\"/></w:r><w:r>{props}<w:instrText xml:space=\"preserve\"> {code} </w:instrText></w:r>\
                     <w:r>{props}<w:fldChar w:fldCharType=\"separate\"/></w:r><w:r>{props}<w:t>{shown}</w:t></w:r><w:r>{props}<w:fldChar w:fldCharType=\"end\"/></w:r>"
                );
            }
            Inline::Picture(p) => picture(p, out, part, shared),
            Inline::TextBox(b) => text_box(b, out, part, shared),
            Inline::Rule => picture(&picture_out::rule(shared.width.max(1200)), out, part, shared),
            Inline::BookmarkStart(name) => {
                let id = shared.bookmark_count;
                shared.bookmark_count += 1;
                shared.bookmarks.insert(name.clone(), id);
                let _ = write!(out, "<w:bookmarkStart w:id=\"{id}\" w:name=\"{}\"/>", escape(&bookmark_name(name)));
            }
            Inline::BookmarkEnd(name) => {
                if let Some(id) = shared.bookmarks.remove(name) {
                    let _ = write!(out, "<w:bookmarkEnd w:id=\"{id}\"/>");
                }
            }
            Inline::LinkStart(target) if !link => {
                let (address, place) = target.split_once('#').unwrap_or((target, ""));
                out.push_str("<w:hyperlink");
                if !address.is_empty() {
                    let id = part.relation("hyperlink", address, true);
                    let _ = write!(out, " r:id=\"{id}\"");
                }
                if !place.is_empty() {
                    let _ = write!(out, " w:anchor=\"{}\"", escape(&bookmark_name(place)));
                }
                out.push('>');
                link = true;
            }
            Inline::LinkEnd if link => {
                out.push_str("</w:hyperlink>");
                link = false;
            }
            Inline::LinkStart(_) | Inline::LinkEnd => {}
        }
    }
    if link {
        out.push_str("</w:hyperlink>");
    }
}

/// Word allows letters, digits and underlines, 40 of them, and no digit at the start.
fn bookmark_name(name: &str) -> String {
    let mut out: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).take(40).collect();
    if !out.starts_with(char::is_alphabetic) {
        out.insert(0, 'b');
        out = out.chars().take(40).collect();
    }
    out
}

/// The paragraphs of a note or comment (`k`: which of [`Shared::note_parts`]). There are no notes in notes.
fn part_text(blocks: &[Block], number: &str, k: usize, shared: &mut Shared) -> String {
    let (mut out, mut own) = (String::new(), std::mem::take(&mut shared.note_parts[k]));
    let mut number = number;
    all_paragraphs(blocks, &mut |p| {
        out.push_str("<w:p>");
        out.push_str(&paragraph_properties(p));
        out.push_str(std::mem::take(&mut number));
        let plain: Vec<Inline> = p
            .content
            .iter()
            .filter(|i| !matches!(i, Inline::Note { .. } | Inline::Comment(_)))
            .cloned()
            .collect();
        inlines(&plain, &mut out, &mut own, shared);
        out.push_str("</w:p>");
    });
    shared.note_parts[k] = own;
    if out.is_empty() {
        out = format!("<w:p>{number}</w:p>");
    }
    out
}

fn picture(p: &Picture, out: &mut String, part: &mut Part, shared: &mut Shared) {
    let Some(file) = picture_out::for_word(p) else { return };
    let name = match shared.media.iter().find(|(n, b)| *b == file.bytes && n.ends_with(file.extension)) {
        Some((n, _)) => n.clone(),
        None => {
            let n = format!("media/image{}.{}", shared.media.len() + 1, file.extension);
            shared.media.push((n.clone(), file.bytes));
            n
        }
    };
    let id = part.relation("image", &name, false);
    shared.drawings += 1;
    let n = shared.drawings;
    let (w, h) = (i64::from(p.width.max(12)) * 762, i64::from(p.height.max(12)) * 762);
    let inner = format!(
        "<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr>\
         <pic:cNvPr id=\"{n}\" name=\"Picture {n}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{id}\"/>\
         <a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"
    );
    let about = format!("<wp:docPr id=\"{n}\" name=\"Picture {n}\"/>");
    if p.in_line {
        let _ = write!(
            out,
            "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{w}\" cy=\"{h}\"/>{about}{inner}</wp:inline></w:drawing></w:r>"
        );
    } else {
        let _ = write!(
            out,
            "<w:r><w:drawing><wp:anchor distT=\"91440\" distB=\"91440\" distL=\"91440\" distR=\"91440\" simplePos=\"0\" relativeHeight=\"{n}\" \
             behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>\
             <wp:positionH relativeFrom=\"margin\"><wp:align>right</wp:align></wp:positionH>\
             <wp:positionV relativeFrom=\"paragraph\"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx=\"{w}\" cy=\"{h}\"/>\
             <wp:wrapSquare wrapText=\"bothSides\"/>{about}{inner}</wp:anchor></w:drawing></w:r>"
        );
    }
}

fn text_box(b: &TextBox, out: &mut String, part: &mut Part, shared: &mut Shared) {
    let mut text = String::new();
    for block in &b.blocks {
        match block {
            Block::Paragraph(p) => paragraph(p, &mut text, part, shared),
            Block::Table(t) => {
                table(t, &mut text, part, shared);
                text.push_str("<w:p/>");
            }
            Block::Section(_) => {}
        }
    }
    if text.is_empty() {
        text.push_str("<w:p/>");
    }
    shared.drawings += 1;
    let points = |v: i32| format!("{}.{}pt", v * 3 / 50, v * 30 / 50 % 10);
    let width = points(if b.width > 0 { b.width } else { 3000 });
    let (height, fit) = if b.height > 0 { (points(b.height), "") } else { ("36pt".to_string(), ";mso-fit-shape-to-text:t") };
    let _ = write!(
        out,
        "<w:r><w:pict><v:rect id=\"box{}\" style=\"position:absolute;width:{width};height:{height};mso-position-horizontal:right;\
         mso-position-horizontal-relative:margin;mso-position-vertical-relative:text;z-index:{}\" stroked=\"{}\" filled=\"f\">\
         <v:textbox style=\"mso-fit-shape-to-text:{}{fit}\"><w:txbxContent>{text}</w:txbxContent></v:textbox>\
         <w10:wrap xmlns:w10=\"urn:schemas-microsoft-com:office:word\" type=\"square\"/></v:rect></w:pict></w:r>",
        shared.drawings,
        shared.drawings,
        if b.border { "t" } else { "f" },
        if b.height > 0 { "f" } else { "t" },
    );
}

// ---------------------------------------------------------------------- tables

fn table(t: &Table, out: &mut String, part: &mut Part, shared: &mut Shared) {
    let margin = t.side_margin.unwrap_or(90);
    let total: i32 = t.columns.iter().sum();
    let _ = write!(out, "<w:tbl><w:tblPr><w:tblW w:w=\"{}\" w:type=\"dxa\"/>", twips(total));
    if t.centered {
        out.push_str("<w:jc w:val=\"center\"/>");
    } else if t.indent != 0 {
        let _ = write!(out, "<w:tblInd w:w=\"{}\" w:type=\"dxa\"/>", twips(t.indent));
    }
    out.push_str("<w:tblBorders>");
    for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        let _ = write!(out, "<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>");
    }
    let _ = write!(
        out,
        "</w:tblBorders><w:tblLayout w:type=\"fixed\"/><w:tblCellMar><w:left w:w=\"{0}\" w:type=\"dxa\"/><w:right w:w=\"{0}\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid>",
        twips(margin)
    );
    for w in &t.columns {
        let _ = write!(out, "<w:gridCol w:w=\"{}\"/>", twips(*w));
    }
    out.push_str("</w:tblGrid>");
    // Cells that go on downwards: rows left and width, by column.
    let mut covered: Vec<(u8, u8)> = vec![(0, 1); t.columns.len()];
    for row in &t.rows {
        out.push_str("<w:tr>");
        if row.header {
            out.push_str("<w:trPr><w:tblHeader/></w:trPr>");
        }
        let (mut c, mut cells) = (0, row.cells.iter());
        while c < t.columns.len() {
            let (left, width) = covered[c];
            let cell = if left > 0 { None } else { cells.next() };
            let span = if left > 0 { width } else { cell.map_or(1, |x| x.columns.max(1)) };
            let to = (c + usize::from(span)).min(t.columns.len());
            let w: i32 = t.columns[c..to].iter().sum();
            let _ = write!(out, "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/>", twips(w));
            if to - c > 1 {
                let _ = write!(out, "<w:gridSpan w:val=\"{}\"/>", to - c);
            }
            if left > 0 {
                covered[c].0 -= 1;
                out.push_str("<w:vMerge/></w:tcPr><w:p/></w:tc>");
                c = to;
                continue;
            }
            let Some(x) = cell else {
                out.push_str("</w:tcPr><w:p/></w:tc>");
                c = to;
                continue;
            };
            if x.rows > 1 {
                covered[c] = (x.rows - 1, span);
                out.push_str("<w:vMerge w:val=\"restart\"/>");
            }
            if x.lines.iter().any(Option::is_some) {
                out.push_str("<w:tcBorders>");
                for (side, line) in ["top", "left", "bottom", "right"].iter().zip(x.lines) {
                    let (kind, size) = match line {
                        None => continue,
                        Some(CellLine::None) => ("nil", 0),
                        Some(CellLine::Single) => ("single", 4),
                        Some(CellLine::Double) => ("double", 4),
                        Some(CellLine::Thick) => ("single", 24),
                    };
                    let _ = write!(out, "<w:{side} w:val=\"{kind}\" w:sz=\"{size}\" w:space=\"0\" w:color=\"auto\"/>");
                }
                out.push_str("</w:tcBorders>");
            }
            if let Some(f) = x.fill {
                let _ = write!(out, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(f));
            }
            if x.vertical > 0 {
                let _ = write!(out, "<w:vAlign w:val=\"{}\"/>", if x.vertical == 1 { "center" } else { "bottom" });
            }
            out.push_str("</w:tcPr>");
            let before = out.len();
            all_paragraphs(&x.blocks, &mut |p| paragraph(p, out, part, shared));
            if out.len() == before {
                out.push_str("<w:p/>");
            }
            out.push_str("</w:tc>");
            c = to;
        }
        out.push_str("</w:tr>");
    }
    out.push_str("</w:tbl>");
}
