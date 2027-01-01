//! Plain text in the ways WP 8.1 lists: ASCII Text and ISO Latin Text with a line end behind every
//! line, both "Generic Word Processor" forms with one behind every paragraph, and delimited text.

use super::{attr, Block, Field, Flow, Inline, LineSpacing, Paragraph, Table};
use crate::document::Document;
use crate::layout::Justification;

/// Ten letters to an inch, as WP counts for such files.
const COLUMN: i32 = 120;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Set {
    Ascii,
    Latin,
}

/// Write `doc` as text; `lines` puts an end behind every line, else there is one for a paragraph.
pub fn write(doc: &Document, set: Set, lines: bool) -> Vec<u8> {
    let flow = super::flow::of_document(doc);
    let mut w = TextWriter { out: String::new(), width: 65, left: 0, lines, notes: [Vec::new(), Vec::new()] };
    w.flow(&flow);
    let mut bytes = Vec::with_capacity(w.out.len());
    for c in w.out.chars() {
        match c {
            '\u{A0}' => bytes.push(b' '),
            '\0'..='~' => bytes.push(c as u8),
            '\u{A1}'..='\u{FF}' if set == Set::Latin => bytes.push(c as u32 as u8),
            c => bytes.extend(ascii(c).bytes()),
        }
    }
    bytes
}

/// A letter in those of ASCII: without its accent, or written out.
pub fn ascii(c: char) -> String {
    let base = match c {
        ' '..='~' => return c.to_string(),
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{2032}' | '\u{B4}' | '\u{2039}' | '\u{203A}' => "'",
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{2033}' | '\u{AB}' | '\u{BB}' => "\"",
        '\u{2010}'..='\u{2013}' | '\u{2212}' => "-",
        '\u{2014}' | '\u{2015}' => "--",
        '\u{2026}' => "...",
        '\u{2022}' | '\u{25CF}' | '\u{25AA}' | '\u{25A0}' => "*",
        '\u{25CB}' | '\u{25E6}' => "o",
        '\u{A0}' => " ",
        '\u{AD}' => "",
        '©' => "(c)",
        '®' => "(R)",
        '™' => "(TM)",
        '€' => "EUR",
        '£' => "GBP",
        '½' => "1/2",
        '¼' => "1/4",
        '¾' => "3/4",
        '×' => "x",
        '÷' => "/",
        '±' => "+/-",
        '°' => " deg",
        'À'..='Å' | 'Ā' | 'Ă' | 'Ą' => "A",
        'à'..='å' | 'ā' | 'ă' | 'ą' | 'ª' => "a",
        'Æ' => "AE",
        'æ' => "ae",
        'Ç' | 'Ć' | 'Č' | 'Ĉ' | 'Ċ' => "C",
        'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' | '¢' => "c",
        'Ð' | 'Ď' | 'Đ' => "D",
        'ð' | 'ď' | 'đ' => "d",
        'È'..='Ë' | 'Ē' | 'Ė' | 'Ę' | 'Ě' => "E",
        'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'Ğ' | 'Ģ' => "G",
        'ğ' | 'ģ' => "g",
        'Ì'..='Ï' | 'Ī' | 'Į' | 'İ' => "I",
        'ì'..='ï' | 'ī' | 'į' | 'ı' => "i",
        'Ł' | 'Ľ' | 'Ĺ' | 'Ļ' => "L",
        'ł' | 'ľ' | 'ĺ' | 'ļ' => "l",
        'Ñ' | 'Ń' | 'Ň' | 'Ņ' => "N",
        'ñ' | 'ń' | 'ň' | 'ņ' => "n",
        'Ò'..='Ö' | 'Ø' | 'Ō' | 'Ő' => "O",
        'ò'..='ö' | 'ø' | 'ō' | 'ő' | 'º' => "o",
        'Œ' => "OE",
        'œ' => "oe",
        'Ŕ' | 'Ř' => "R",
        'ŕ' | 'ř' => "r",
        'Ś' | 'Š' | 'Ş' | 'Ș' => "S",
        'ś' | 'š' | 'ş' | 'ș' => "s",
        'ß' => "ss",
        'Ť' | 'Ţ' | 'Ț' => "T",
        'ť' | 'ţ' | 'ț' => "t",
        'Þ' => "Th",
        'þ' => "th",
        'Ù'..='Ü' | 'Ū' | 'Ů' | 'Ű' | 'Ų' => "U",
        'ù'..='ü' | 'ū' | 'ů' | 'ű' | 'ų' => "u",
        'Ý' | 'Ÿ' => "Y",
        'ý' | 'ÿ' => "y",
        'Ź' | 'Ż' | 'Ž' => "Z",
        'ź' | 'ż' | 'ž' => "z",
        '\u{2000}'..='\u{200A}' => " ",
        _ => "?",
    };
    base.to_string()
}

struct TextWriter {
    out: String,
    /// Of the text, in letters.
    width: usize,
    left: usize,
    lines: bool,
    notes: [Vec<String>; 2],
}

impl TextWriter {
    fn flow(&mut self, flow: &Flow) {
        self.blocks(&flow.blocks);
        for (end, notes) in std::mem::take(&mut self.notes).into_iter().enumerate() {
            let method = flow.note_methods[end].unwrap_or_default();
            if !notes.is_empty() {
                self.out.push_str(if self.out.ends_with('\n') { "\n" } else { "\n\n" });
            }
            for (i, text) in notes.iter().enumerate() {
                let line = format!("{}. {text}", method.format_number(i as u32 + 1));
                self.wrapped(&line, 0, 0, Justification::Left);
            }
        }
    }

    fn blocks(&mut self, blocks: &[Block]) {
        for (i, b) in blocks.iter().enumerate() {
            match b {
                Block::Section(s) => {
                    if let Some(p) = s.page {
                        self.width = ((p.width - p.left - p.right) / COLUMN).clamp(20, 400) as usize;
                    }
                    if s.new_page && i > 0 {
                        self.out.push('\u{C}');
                    }
                }
                Block::Paragraph(p) => self.paragraph(p),
                Block::Table(t) => self.table(t),
            }
        }
    }

    /// The text of a paragraph with its tabs filled by blanks. `from` is the column it starts in.
    fn text_of(&mut self, p: &Paragraph, from: usize) -> String {
        let mut out = String::new();
        let mut column = from;
        let stops: Vec<usize> = p.format.tabs.iter().map(|t| (t.at / COLUMN).max(0) as usize).collect();
        let mut add = |out: &mut String, t: &str| {
            for c in t.chars() {
                column = if c == '\n' { from } else { column + 1 };
                out.push(c);
            }
            column
        };
        if let Some(m) = &p.marker {
            add(&mut out, &m.text);
            add(&mut out, " ");
        }
        for i in &p.content {
            match i {
                Inline::Text(t, f) if !f.has(attr::HIDDEN) => {
                    if f.has(attr::CAPS) {
                        add(&mut out, &t.to_uppercase());
                    } else {
                        add(&mut out, t);
                    }
                }
                Inline::Field(Field::Date(t), _) => drop(add(&mut out, t)),
                Inline::Tab | Inline::Indent => {
                    let at = add(&mut out, "");
                    let to = stops.iter().copied().find(|&s| s > at).unwrap_or((at / 5 + 1) * 5);
                    add(&mut out, &" ".repeat((to - at).min(200)));
                }
                Inline::LineBreak | Inline::ColumnBreak => drop(add(&mut out, "\n")),
                Inline::PageBreak => drop(add(&mut out, "\u{C}")),
                Inline::HardHyphen => drop(add(&mut out, "-")),
                Inline::Note { end, blocks } => {
                    let text = Block::plain_text(blocks).split_whitespace().collect::<Vec<_>>().join(" ");
                    let notes = &mut self.notes[usize::from(*end)];
                    notes.push(text);
                    let mark = format!("[{}]", notes.len());
                    add(&mut out, &mark);
                }
                Inline::TextBox(b) => drop(add(&mut out, Block::plain_text(&b.blocks).trim_end())),
                Inline::Rule => drop(add(&mut out, &"-".repeat(self.width.min(200)))),
                _ => {}
            }
        }
        out
    }

    fn paragraph(&mut self, p: &Paragraph) {
        let f = &p.format;
        if f.page_break_before && !self.out.is_empty() {
            self.out.push('\u{C}');
        }
        let (left, first) = ((f.left / COLUMN).clamp(0, 100) as usize, ((f.left + f.first) / COLUMN).clamp(0, 100) as usize);
        let text = self.text_of(p, first);
        if !self.lines {
            // Nothing but the text: the reader lays it out.
            self.out.push_str(&text);
            self.out.push('\n');
            return;
        }
        let blank = |wpu: i32| (wpu + 100) / 232;
        (0..blank(f.before).min(5)).for_each(|_| self.out.push('\n'));
        let right = (f.right / COLUMN).clamp(0, 100) as usize;
        let whole = self.width;
        self.width = whole.saturating_sub(right).max(10);
        for (i, line) in text.split('\n').enumerate() {
            self.wrapped(line, if i == 0 { first } else { left }, left, f.justify);
        }
        self.width = whole;
        let spacing = match f.line {
            LineSpacing::Lines(n) => (n.saturating_sub(0x1_0000) + 0x8000) / 0x1_0000,
            _ => 0,
        };
        (0..(blank(f.after) + spacing as i32).min(5)).for_each(|_| self.out.push('\n'));
    }

    fn wrapped(&mut self, text: &str, first: usize, left: usize, justify: Justification) {
        let (mut line, mut indent, mut used) = (String::new(), first, 0);
        let width = self.width;
        let mut end = |line: &str, indent: usize, used: usize| {
            let line = line.trim_end_matches(' ');
            let free = (width + self.left).saturating_sub(indent + used);
            let pad = match justify {
                Justification::Center => indent + free / 2,
                Justification::Right => indent + free,
                _ => indent,
            };
            if !line.is_empty() {
                self.out.push_str(&" ".repeat(pad));
            }
            self.out.push_str(line);
            self.out.push('\n');
        };
        for word in text.split_inclusive(' ') {
            let bare = word.trim_end_matches(' ').chars().count();
            if self.lines && used > 0 && indent + used + bare > width && bare > 0 {
                let count = line.trim_end_matches(' ').chars().count();
                end(&line, indent, count);
                line.clear();
                (indent, used) = (left, 0);
            }
            line.push_str(word);
            used += word.chars().count();
        }
        let count = line.trim_end_matches(' ').chars().count();
        end(&line, indent, count);
    }

    /// Cells beside each other, each as wide as its column.
    fn table(&mut self, t: &Table) {
        if !self.lines {
            for r in &t.rows {
                let cells: Vec<String> = r.cells.iter().map(|c| one_line(&c.blocks)).collect();
                self.out.push_str(&cells.join("\t"));
                self.out.push('\n');
            }
            return;
        }
        let edges: Vec<usize> = t
            .columns
            .iter()
            .scan(0, |x, w| {
                *x += w;
                Some((*x / COLUMN).max(1) as usize)
            })
            .collect();
        let mut covered: Vec<(u8, u8)> = vec![(0, 1); t.columns.len()];
        for r in &t.rows {
            let mut parts: Vec<(usize, Vec<String>)> = Vec::new();
            let (mut c, mut cells) = (0, r.cells.iter());
            while c < t.columns.len() {
                let from = if c == 0 { 0 } else { edges[c - 1] };
                let (rest, width) = covered[c];
                let cell = if rest > 0 { None } else { cells.next() };
                let span = if rest > 0 { width } else { cell.map_or(1, |x| x.columns.max(1)) };
                let to = (c + usize::from(span)).min(t.columns.len());
                if rest > 0 {
                    covered[c].0 -= 1;
                } else if let Some(x) = cell {
                    covered[c] = (x.rows.saturating_sub(1), span);
                    let mut w = TextWriter {
                        out: String::new(),
                        width: edges[to - 1].saturating_sub(from + 1).max(4),
                        left: 0,
                        lines: true,
                        notes: std::mem::take(&mut self.notes),
                    };
                    w.blocks(&x.blocks);
                    self.notes = w.notes;
                    parts.push((from, w.out.trim_end().lines().map(str::to_string).collect()));
                }
                c = to;
            }
            let height = parts.iter().map(|p| p.1.len()).max().unwrap_or(0).max(1);
            for i in 0..height {
                let mut line = String::new();
                for (from, text) in &parts {
                    if let Some(t) = text.get(i).filter(|t| !t.is_empty()) {
                        let at = line.chars().count();
                        line.push_str(&" ".repeat(from.saturating_sub(at).max(usize::from(at > 0))));
                        line.push_str(t);
                    }
                }
                self.out.push_str(line.trim_end());
                self.out.push('\n');
            }
        }
    }
}

fn one_line(blocks: &[Block]) -> String {
    Block::plain_text(blocks).split('\n').filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Fields and records: of a merge data file, else a record for every row of a table and for every
/// paragraph, with its tabs as the ends of fields. WP writes all of the text too.
pub fn write_delimited(doc: &Document) -> Vec<u8> {
    use crate::merge::MergeDataSource;
    let rows: Vec<Vec<String>> = if MergeDataSource::is_wpd_data_doc(doc) {
        let data = MergeDataSource::from_wpd_data_doc(doc);
        let names = (!data.field_names.is_empty()).then(|| data.field_names.clone());
        let text = |f: &Vec<crate::codes::Token>| f.iter().filter_map(crate::codes::Token::to_plain_text).collect::<String>();
        names.into_iter().chain(data.records.iter().map(|r| r.fields.iter().map(text).collect())).collect()
    } else {
        let flow = super::flow::of_document(doc);
        let mut rows: Vec<Vec<String>> = Vec::new();
        for b in &flow.blocks {
            match b {
                Block::Table(t) => rows.extend(t.rows.iter().map(|r| r.cells.iter().map(|c| one_line(&c.blocks)).collect())),
                b => rows.extend(Block::plain_text(std::slice::from_ref(b)).lines().map(|l| l.split('\t').map(str::to_string).collect())),
            }
        }
        // An empty line between paragraphs is no record.
        rows.retain(|r: &Vec<String>| r.len() > 1 || r.iter().any(|f| !f.trim().is_empty()));
        rows
    };
    let mut out = String::new();
    for r in rows {
        let fields: Vec<String> = r.iter().map(|f| format!("\"{}\"", f.trim_end_matches('\n').replace('"', "\"\""))).collect();
        out.push_str(&fields.join(","));
        out.push('\n');
    }
    out.into_bytes()
}

/// Delimited text as WP opens it: a merge data file.
pub fn import_delimited(bytes: &[u8]) -> Document {
    use crate::merge::MergeDataSource;
    let text = crate::convert::decode_text_bytes(bytes);
    let data = MergeDataSource::from_delimited_text(&text, &Default::default());
    let mut doc = Document::new();
    let names: Vec<crate::merge::MergeRecord> =
        if data.field_names.is_empty() { Vec::new() } else { vec![crate::merge::MergeRecord::from_strings(data.field_names.clone())] };
    for r in names.iter().chain(&data.records) {
        for f in &r.fields {
            doc.insert_tokens(f);
            doc.insert_merge_end_field();
        }
        doc.insert_merge_end_record();
    }
    doc.set_merge_file(Some(crate::merge_codes::MergeFileKind::TextData), None);
    doc.move_cursor_doc_start();
    doc
}

/// Text whose single line ends belong to the lines: paragraphs are apart by an empty line, or
/// begin with a blank. This is WP's "ASCII Text (Line Feed -> SRt)".
pub fn joined_lines(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let new = line.trim().is_empty() || line.starts_with([' ', '\t']) || out.is_empty() || out.ends_with('\n');
        if new {
            if !out.is_empty() {
                out.push('\n');
            }
        } else if !out.ends_with(['-', ' ']) {
            out.push(' ');
        }
        out.push_str(line.trim_end());
    }
    out
}
