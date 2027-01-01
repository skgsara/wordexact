//! ExpressDocs templates.
//!
//! A template of WP 8.1 (`.wpt`) is a merge form: `GETSTRING(variable;prompt;title)` asks for what
//! the document needs, `VARIABLE(name)` puts it in, and the variables `wptName`, `wptTitl`,
//! `wptComp`, `wptAddr`, `wptCity`, `wptPhon` and `wptFax` hold the Personal Info. The text
//! `*BEGIN*` marks where typing begins; the macro `edocbeg.wcm` at the end goes there. The list of
//! the dialog shows the Descriptive Name of the document summary.
//!
//! The templates here are wordexact's own, made from the short sources below. WP 8.1 runs them
//! too. Files of the user's directory come next to them in the list.

use std::path::{Path, PathBuf};

use crate::codes::{Attribute, Token};
use crate::document::Document;
use crate::layout::Justification;
use crate::merge::{MergeDataSource, MergeOptions, MergeRecord};
use crate::merge_codes::cmd;
use crate::merge_engine::{run_merge, MergeHost};
use crate::wpd::DocumentSummary;

/// The mark for the place where typing begins.
pub const BEGIN_MARK: &str = "*BEGIN*";
/// The variables of the Personal Info, in the order of the dialog.
pub const PERSONAL_VARIABLES: [&str; 7] = ["wptName", "wptTitl", "wptComp", "wptAddr", "wptCity", "wptPhon", "wptFax"];
pub const PERSONAL_LABELS: [&str; 7] = ["Name:", "Title:", "Company:", "Address:", "City, State Zip:", "Phone:", "Fax:"];

/// File name, description and source. In a source `{ask V;Prompt}` asks, `{var V}` shows the
/// answer again, `{my Name}` is of the Personal Info, `{b}` `{i}` switch attributes, `{size 18}`,
/// `{center}`, `{right}`, `{left}`, `{date}`, `{begin}`, `{page}`; `{table 3}` and `{/table}`
/// enclose rows of cells with `|` between them, `{line}` is a line from margin to margin.
const BUILT_IN: [(&str, &str, &str); 11] = [
    (
        "agenda.wpt",
        "Agenda - Meeting with times and speakers",
        "{size 18}{b}{ask Meeting;Name of the meeting}{/b}{size 12}\n{line}\nDate: {ask Date;Date of the meeting}\nPlace: {ask Place;Place}\nCalled by: {my Name}\n\n\
         {table 3}{b}Time{/b}|{b}Subject{/b}|{b}Speaker{/b}\n|{begin}|\n||\n||\n||\n||\n{/table}\nNotes:\n",
    ),
    (
        "fax.wpt",
        "Fax - Cover sheet with sender and number of pages",
        "{size 28}{b}Fax{/b}{size 12}\n{my Comp}\n{my Addr}\n{my City}\n{line}\n\
         {table 2}To: {ask Name;Name of recipient}|From: {my Name}\nFax: {ask Fax;Fax number}|Fax: {my Fax}\nPages: {ask Pages;Pages (including this one)}|Phone: {my Phon}\nRegarding: {ask Re;Regarding}|Date: {date}\n{/table}\n{begin}\n",
    ),
    (
        "invoice.wpt",
        "Invoice - Items, amounts and total",
        "{size 18}{b}{my Comp}{/b}{size 12}\n{my Addr}\n{my City}\nPhone: {my Phon}   Fax: {my Fax}\n{line}\n{right}{size 18}Invoice {ask No;Invoice number}{size 12}\n{date}\n{left}\n\
         {ask Name;Name of customer}\n{ask Addr;Address}\n{ask City;City, State Zip}\n\n\
         {table 3}{b}Item{/b}|{b}Quantity{/b}|{b}Amount{/b}\n{begin}||\n||\n||\n||\n||\n{b}Total{/b}||\n{/table}\nPlease pay within {ask Days;Days until payment is due} days.\n",
    ),
    (
        "letter.wpt",
        "Letter - With your name and address at the top",
        "{center}{size 16}{b}{my Comp}{/b}{size 12}\n{my Addr}\n{my City}\n{my Phon}\n{left}{line}\n{date}\n\n\n{ask Name;Name of recipient}\n{ask Org;Organization}\n{ask Addr;Address}\n{ask City;City, State Zip}\n\n\
         Dear {ask Salutation;Salutation}:\n\n{begin}\n\nSincerely,\n\n\n\n{my Name}\n{my Titl}\n",
    ),
    (
        "letterpl.wpt",
        "Letter - Plain, for paper with a printed letterhead",
        "{top 2}{date}\n\n\n{ask Name;Name of recipient}\n{ask Addr;Address}\n{ask City;City, State Zip}\n\n\
         Dear {ask Salutation;Salutation}:\n\n{begin}\n\nSincerely,\n\n\n\n{my Name}\n{my Titl}\n",
    ),
    (
        "memo.wpt",
        "Memo - To, from, date and subject",
        "{size 24}{b}Memorandum{/b}{size 12}\n\n{b}To:{/b}{tab}{tab}{ask Name;Name of recipient}\n{b}From:{/b}{tab}{my Name}\n{b}Copy:{/b}{tab}{tab}{ask CC;Copy to}\n{b}Date:{/b}{tab}{tab}{date}\n{b}Re:{/b}{tab}{tab}{ask Re;Regarding}\n{line}\n{begin}\n",
    ),
    (
        "message.wpt",
        "Phone message - Who called, when and why",
        "{size 18}{b}While you were out{/b}{size 12}\n{line}\nFor: {ask For;Message for}\nCaller: {ask Caller;Name of caller}\nOf: {ask Org;Organization}\nPhone: {ask Phone;Phone number of caller}\nTaken by: {my Name}, {date}\n{line}\nMessage: {begin}\n",
    ),
    (
        "press.wpt",
        "Press release - For release at once or on a date",
        "{size 18}{b}Press Release{/b}{size 12}\n{my Comp}\n{line}\nFor release: {ask When;Date of release, or \"at once\"}\nContact: {my Name}, {my Phon}\n\n{center}{size 16}{b}{ask Headline;Headline}{/b}{size 12}\n{left}\n{ask Town;Town the report comes from}, {date} - {begin}\n\n{center}# # #\n",
    ),
    (
        "report.wpt",
        "Report - Title page and numbered pages",
        "{top 3}{center}{size 24}{b}{ask Title;Title of the report}{/b}{size 14}\n\n{ask Subtitle;Subtitle}\n\n\n{my Name}\n{my Titl}\n{my Comp}\n\n{date}{size 12}{page}{top 1}{numbers}{left}{size 16}{b}Summary{/b}{size 12}\n\n{begin}\n\n{size 16}{b}Introduction{/b}{size 12}\n\n\n{size 16}{b}Results{/b}{size 12}\n\n\n{size 16}{b}Conclusions{/b}{size 12}\n\n",
    ),
    (
        "resume.wpt",
        "Resume - Objective, experience and education",
        "{center}{size 20}{b}{my Name}{/b}{size 12}\n{my Addr}\n{my City}\n{my Phon}\n{left}{line}\n{b}Objective{/b}\n{ask Objective;The position you look for}\n\n{b}Experience{/b}\n{begin}\n\n{b}Education{/b}\n{ask School;School and degree}\n\n{b}Skills{/b}\n\n\n{b}References{/b}\nSent on request.\n",
    ),
    (
        "todo.wpt",
        "To do list - Tasks with dates",
        "{size 18}{b}To do{/b}{size 12}\n{my Name}, {date}\n\n{table 3}{b}Task{/b}|{b}By{/b}|{b}Done{/b}\n{begin}||\n||\n||\n||\n||\n||\n||\n||\n{/table}\n",
    ),
];

/// A line of the list in the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateEntry {
    pub description: String,
    pub file: String,
    /// `None` for one of wordexact's own.
    pub path: Option<PathBuf>,
}

/// wordexact's templates and those of `folder`, sorted by their descriptions as in WP. A file
/// with the name of one of ours takes its place.
pub fn list(folder: Option<&Path>) -> Vec<TemplateEntry> {
    let mut out: Vec<TemplateEntry> =
        BUILT_IN.iter().map(|(f, d, _)| TemplateEntry { description: d.to_string(), file: f.to_string(), path: None }).collect();
    let files = folder.and_then(|f| std::fs::read_dir(f).ok()).into_iter().flatten().flatten().take(2000);
    for path in files.map(|f| f.path()) {
        let is = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wpt"));
        let (true, Some(file)) = (is && path.is_file(), path.file_name().map(|n| n.to_string_lossy().into_owned())) else { continue };
        let Some(doc) = read(&path) else { continue };
        let name = doc.document_summary().map(|s| s.descriptive_name).filter(|n| !n.trim().is_empty());
        out.retain(|e| e.file != file);
        out.push(TemplateEntry { description: name.unwrap_or_else(|| file.clone()), file, path: Some(path) });
    }
    out.sort_by_key(|e| (e.description.to_lowercase(), e.file.clone()));
    out
}

/// Give a template file the description that the list shows (File Info of the dialog).
pub fn describe(path: &Path, description: &str) -> Result<(), String> {
    let mut doc = read(path).ok_or_else(|| format!("{}: not a template", path.display()))?;
    let mut s = doc.document_summary().unwrap_or_default();
    s.descriptive_name = description.trim().to_string();
    doc.set_document_summary(&s);
    crate::atomic_write(path, &doc.to_wpd_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

fn read(path: &Path) -> Option<Document> {
    let bytes = std::fs::read(path).ok()?;
    crate::convert::import_document(&bytes, None, Some(path), None).ok().map(|d| d.0)
}

/// The form of a template: by the name of one of ours, or from a file.
pub fn open(entry: &TemplateEntry) -> Result<Document, String> {
    match &entry.path {
        Some(p) => read(p).ok_or_else(|| format!("{}: not a template", p.display())),
        None => built_in(&entry.file).ok_or_else(|| format!("no template {}", entry.file)),
    }
}

/// One of wordexact's own templates.
pub fn built_in(file: &str) -> Option<Document> {
    let (_, description, source) = BUILT_IN.iter().find(|t| t.0.eq_ignore_ascii_case(file))?;
    let mut b = Builder { doc: Document::new() };
    b.doc.set_initial_font("Times New Roman", 600);
    b.source(source);
    // As in WP's own templates; this macro goes to the mark and deletes it.
    b.doc.insert_merge_command(cmd::CHAINMACRO, "edocbeg.wcm");
    b.doc.set_document_summary(&DocumentSummary { descriptive_name: description.to_string(), ..DocumentSummary::default() });
    b.doc.move_cursor_doc_start();
    Some(b.doc)
}

struct Builder {
    doc: Document,
}

impl Builder {
    fn source(&mut self, source: &str) {
        let mut rest = source;
        while let Some(at) = rest.find('{') {
            self.text(&rest[..at]);
            rest = &rest[at + 1..];
            let (code, behind) = rest.split_once('}').unwrap_or((rest, ""));
            rest = behind;
            if let Some(n) = code.strip_prefix("table ") {
                let (rows, behind) = rest.split_once("{/table}").unwrap_or((rest, ""));
                self.table(n.parse().unwrap_or(2), rows);
                rest = behind.strip_prefix('\n').unwrap_or(behind);
            } else {
                self.code(code);
            }
        }
        self.text(rest);
    }

    fn text(&mut self, t: &str) {
        let tokens: Vec<Token> = t.chars().map(crate::merge::char_to_token).collect();
        self.doc.insert_tokens(&tokens);
    }

    fn code(&mut self, code: &str) {
        let (name, value) = code.split_once(' ').unwrap_or((code, ""));
        let inches = |v: &str| crate::units::Wpu(v.parse().unwrap_or(1) * 1200);
        match name {
            "ask" => {
                let (variable, prompt) = value.split_once(';').unwrap_or((value, value));
                self.doc.insert_merge_command(cmd::GETSTRING, &format!("{variable};{prompt};ExpressDocs"));
                self.doc.insert_merge_command(cmd::VARIABLE, variable);
            }
            "var" => self.doc.insert_merge_command(cmd::VARIABLE, value),
            "my" => self.doc.insert_merge_command(cmd::VARIABLE, &format!("wpt{value}")),
            "b" | "/b" => self.doc.toggle_attribute(Attribute::Bold),
            "i" | "/i" => self.doc.toggle_attribute(Attribute::Italic),
            "size" => self.doc.insert_font_size(value.parse::<u32>().unwrap_or(12) * 50),
            "center" => self.doc.insert_justification(Justification::Center),
            "right" => self.doc.insert_justification(Justification::Right),
            "left" => self.doc.insert_justification(Justification::Left),
            "top" => self.doc.insert_margin(Token::MarginTop(inches(value))),
            "tab" => self.doc.insert_token(Token::Tab),
            // A date that is that of the day the document is made.
            "date" => self.doc.insert_merge_command(cmd::DATE, ""),
            "begin" => self.text(BEGIN_MARK),
            "page" => self.doc.insert_token(Token::HardPage),
            "numbers" => self.doc.insert_page_number_position(crate::codes::PageNumberPosition::BottomCenter),
            "line" => {
                self.doc.insert_graphics_line(&crate::native_graphics::LineSpec::horizontal());
                self.doc.insert_token(Token::HardReturn);
            }
            _ => {}
        }
    }

    fn table(&mut self, columns: usize, rows: &str) {
        let rows: Vec<&str> = rows.trim_matches('\n').split('\n').collect();
        let mut cells = Vec::new();
        for cell in rows.iter().flat_map(|r| r.split('|')) {
            let mut b = Builder { doc: Document::new() };
            b.source(cell);
            let min = b.doc.min_cursor();
            cells.push(b.doc.tokens().iter().skip(min).cloned().collect());
        }
        cells.resize(columns * rows.len(), Vec::new());
        self.doc.insert_table(columns, rows.len(), None, &cells, None);
        self.doc.set_cursor(self.doc.tokens().len());
    }
}

/// Answers of the user for a template, with the variables of the Personal Info.
struct Filling<'a> {
    personal: &'a [String; 7],
    ask: &'a mut dyn FnMut(&str, &str) -> Option<String>,
    cancelled: bool,
}

impl MergeHost for Filling<'_> {
    fn variables(&self) -> Vec<(String, String)> {
        PERSONAL_VARIABLES.iter().zip(self.personal).map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    fn keyboard(&mut self, prompt: &str) -> Option<String> {
        self.get_string(prompt, "")
    }

    fn get_string(&mut self, prompt: &str, title: &str) -> Option<String> {
        if self.cancelled {
            return None;
        }
        let answer = (self.ask)(prompt, title);
        self.cancelled = answer.is_none();
        answer
    }
}

/// Make a document of a template. `ask` gets each prompt and its title; `None` from it stops the
/// whole thing, and then there is no document. The cursor stands where typing begins.
pub fn fill(
    form: &Document,
    personal: &[String; 7],
    fixed_date: Option<&str>,
    ask: &mut dyn FnMut(&str, &str) -> Option<String>,
) -> Result<Option<Document>, String> {
    let mut host = Filling { personal, ask, cancelled: false };
    let data = MergeDataSource { records: vec![MergeRecord::default()], ..MergeDataSource::default() };
    let opts = MergeOptions { fixed_date: fixed_date.map(str::to_string), remove_blank_lines_from_empty_fields: false, ..MergeOptions::default() };
    let (mut doc, _) = run_merge(form, &data, vec![0], &opts, &mut host).map_err(|e| e.to_string())?;
    if host.cancelled {
        return Ok(None);
    }
    doc.move_cursor_doc_start();
    let text: Vec<Option<char>> = doc
        .tokens()
        .iter()
        .map(|t| match t {
            Token::Char(c) => Some(*c),
            _ => None,
        })
        .collect();
    let mark: Vec<Option<char>> = BEGIN_MARK.chars().map(Some).collect();
    if let Some(at) = text.windows(mark.len()).position(|w| w == mark) {
        doc.delete_range(at, at + mark.len());
        doc.set_cursor(at);
    }
    // The description is that of the template.
    if let Some(mut s) = doc.document_summary() {
        s.descriptive_name.clear();
        doc.set_document_summary(&s);
    }
    Ok(Some(doc))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> [String; 7] {
        ["Ann Writer", "Editor", "Test Company", "12 Main Street", "Town, ST 12345", "555-1111", "555-2222"].map(String::from)
    }

    #[test]
    fn every_template_can_be_filled_in() {
        for e in list(None) {
            let form = open(&e).unwrap();
            assert!(form.merge_file_kind().is_some(), "{}", e.file);
            assert_eq!(form.document_summary().unwrap().descriptive_name, e.description);
            let mut asked = Vec::new();
            let doc = fill(&form, &me(), Some("January 1, 2027"), &mut |p, _| {
                asked.push(p.to_string());
                Some(format!("<{p}>"))
            });
            let doc = doc.unwrap().unwrap();
            let (text, codes) = (doc.plain_text(), doc.reveal_codes_string());
            assert!(!codes.contains("MRG") && !text.contains(BEGIN_MARK), "{}: {codes}", e.file);
            for p in &asked {
                assert!(text.contains(&format!("<{p}>")), "{}: {p} in {text}", e.file);
            }
            assert!(text.contains("Ann Writer") || text.contains("Test Company"), "{}: {text}", e.file);
            assert!(doc.merge_file_kind().is_none());
            let again = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
            assert_eq!(again.plain_text(), text);
        }
    }

    #[test]
    fn templates_of_the_user_can_be_described() {
        let dir = std::env::temp_dir().join(format!("wx_templates_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mine.wpt");
        std::fs::write(&path, built_in("memo.wpt").unwrap().to_wpd_bytes()).unwrap();
        describe(&path, " My memo ").unwrap();
        let all = list(Some(&dir));
        let mine = all.iter().find(|e| e.file == "mine.wpt").unwrap();
        assert_eq!(mine.description, "My memo");
        assert_eq!(open(mine).unwrap().reveal_codes_string(), built_in("memo.wpt").unwrap().reveal_codes_string());
        assert!(describe(&dir.join("none.wpt"), "x").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cancel_makes_no_document() {
        let form = built_in("letter.wpt").unwrap();
        assert!(fill(&form, &me(), None, &mut |_, _| None).unwrap().is_none());
    }
}
