//! Runs a merge: the commands of a form file over the records of a data file.
//!
//! The rules follow live WP 8.1 merges; see `docs/re/24-native-merge.md`.

use crate::codes::Token;
use crate::document::Document;
use crate::merge::{MergeDataSource, MergeError, MergeOptions, MergeRecord, MergeReport};
use crate::merge_codes::{
    cmd, merge_command_name, text_tokens, MergeCode, HIDDEN_TEXT_OFF, HIDDEN_TEXT_ON,
};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// Work a merge may do before it is stopped: a form can loop for ever.
const MAX_STEPS: u64 = 40_000_000;
/// Work for one record. A real form needs some thousands.
const MAX_RECORD_STEPS: u64 = 2_000_000;
/// Tokens a merge may produce.
const MAX_OUTPUT: usize = 8_000_000;
/// Forms, data files and commands within commands.
const MAX_DEPTH: usize = 32;
const MAX_VARIABLE_CHARS: usize = 1 << 16;
const MAX_VARIABLES: usize = 1 << 14;
const MAX_FILES: usize = 64;

/// What a merge needs from its surroundings.
pub trait MergeHost {
    /// The document that a command such as `NESTFORM` names.
    fn read_document(&mut self, _name: &str) -> Option<Document> {
        None
    }
    /// Text typed at a `KEYBOARD` command. `None` leaves the place empty.
    fn keyboard(&mut self, _prompt: &str) -> Option<String> {
        None
    }
    /// Variables that have a value before the merge begins.
    fn variables(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// The answer to `GETSTRING`.
    fn get_string(&mut self, _prompt: &str, _title: &str) -> Option<String> {
        None
    }
    /// A command for the person who watches the merge: `BEEP`, `PROMPT`, `STATUSPROMPT`, `WAIT` and
    /// those about the screen. They leave no trace in the text. `false` if nothing was done, which the report then says.
    fn message(&mut self, _command: u8, _text: &str) -> bool {
        false
    }
    /// `doc` as it is laid out with the fonts of the program, for the line `SYSTEM(line)` tells.
    fn lay_out(&self, _doc: &Document) -> Option<crate::layout::DocumentLayout> {
        None
    }
    /// Play a macro that the form names or holds, in `doc`: the document made so far, with the
    /// cursor at its end. The error says why it was not played. A form is no program a person has
    /// started, so a host asks first.
    fn play_macro(&mut self, _macro: &MergeMacro, _doc: &mut Document) -> Result<(), String> {
        Err("is not run: macros of a form are not allowed here".into())
    }
    /// Print the text made so far (`PRINT`). Without a printer (`false`) it stays in the document.
    fn print(&mut self, _doc: &Document) -> bool {
        false
    }
}

/// The macro of `NESTMACRO` and `CHAINMACRO` (a file) or of `EMBEDMACRO` (its text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeMacro {
    File(String),
    Source(String),
}

/// Play `what` in `doc`. A file is looked for in `folder` only, like all files a form names.
/// `printer` gets what the macro prints.
pub fn play_merge_macro(folder: &std::path::Path, what: &MergeMacro, doc: &mut Document, printer: Option<&mut crate::macro_engine::MacroPrinter>) -> Result<(), String> {
    thread_local! {
        /// How many macros of forms are being played inside one another.
        static DEPTH: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    }
    struct Inside;
    impl Drop for Inside {
        fn drop(&mut self) {
            DEPTH.set(DEPTH.get() - 1);
        }
    }
    // A macro can merge the form that plays it.
    if DEPTH.get() >= 4 {
        return Err("is not run: the macro and the form start each other again and again".into());
    }
    DEPTH.set(DEPTH.get() + 1);
    let _inside = Inside;
    let source = match what {
        MergeMacro::Source(text) => text.clone(),
        MergeMacro::File(name) => {
            let file = name.trim().rsplit(['/', '\\', ':']).next().unwrap_or_default();
            if matches!(file, "" | "." | "..") || folder.as_os_str().is_empty() {
                return Err(format!("macro {name} was not found beside the form"));
            }
            let mut path = folder.join(file);
            if path.extension().is_none() {
                path.set_extension("wcm");
            }
            let bytes = std::fs::read(&path).map_err(|_| format!("macro {file} was not found beside the form"))?;
            crate::macro_engine::decode_wcm_source(&bytes).map_err(|e| format!("{file}: {e}"))?
        }
    };
    let mut host = crate::macro_engine::HeadlessMacroHost::new(doc);
    let mut pass = printer.map(|p| move |doc: &Document, options: &crate::PrintJobOptions| p(doc, options));
    host.printer = pass.as_mut().map(|p| p as &mut crate::macro_engine::MacroPrinter);
    crate::macro_engine::execute_macro(&source, &mut host, 1_000_000).map(|_| ()).map_err(|e| e.to_string())
}

/// [`FolderMergeHost`] that plays the macros of the form, for a person who has agreed to that.
pub struct MacroMergeHost(pub FolderMergeHost);

impl MergeHost for MacroMergeHost {
    fn read_document(&mut self, name: &str) -> Option<Document> {
        self.0.read_document(name)
    }
    fn play_macro(&mut self, what: &MergeMacro, doc: &mut Document) -> Result<(), String> {
        play_merge_macro(&self.0 .0, what, doc, None)
    }
}

/// A host that knows no files and has no user.
pub struct NoMergeHost;
impl MergeHost for NoMergeHost {}

/// Host that reads the files a form names from the folder of the form, whatever folder the form
/// asks for: a form comes with a document and must not reach other files.
pub struct FolderMergeHost(pub std::path::PathBuf);

impl MergeHost for FolderMergeHost {
    fn read_document(&mut self, name: &str) -> Option<Document> {
        read_beside(&self.0, name)
    }
}

/// Read the document `name` (any path in it is ignored) from `folder`.
pub fn read_beside(folder: &std::path::Path, name: &str) -> Option<Document> {
    let file = name.trim().rsplit(['/', '\\', ':']).next().filter(|f| !f.is_empty() && *f != "..")?;
    let bytes = std::fs::read(folder.join(file)).ok()?;
    let (doc, _) = crate::convert::import_document(&bytes, None, None, None).ok()?;
    Some(doc)
}

/// The tokens of a form, without deleted text kept for undo, and where each command ends.
struct Program {
    tokens: Vec<Token>,
    /// For the on code of a command: the index of its off code.
    close: BTreeMap<usize, usize>,
}

impl Program {
    fn new(tokens: Vec<Token>) -> Rc<Self> {
        let mut open: Vec<(u8, usize)> = Vec::new();
        let mut close = BTreeMap::new();
        for (i, tok) in tokens.iter().enumerate() {
            match merge_code(tok) {
                Some(MergeCode::On(c)) => open.push((c, i)),
                Some(MergeCode::Off(c)) => {
                    // An off code closes the nearest open command; others in between are broken.
                    if let Some((_, at)) = open.last().filter(|(on, _)| *on == c) {
                        close.insert(*at, i);
                        open.pop();
                    }
                }
                _ => {}
            }
        }
        Rc::new(Self { tokens, close })
    }

    /// Index after the command that starts at `i`.
    fn after(&self, i: usize) -> usize {
        self.close.get(&i).map_or(i + 1, |c| c + 1)
    }

    /// The parameters of the command at `on`, without the codes that hide them.
    fn params(&self, on: usize) -> std::ops::Range<usize> {
        let mut range = on + 1..self.close.get(&on).copied().unwrap_or(on + 1);
        let is = |i: usize, b: u8| matches!(self.tokens.get(i), Some(Token::RawSingleByte(x)) if *x == b);
        if range.len() >= 2 && is(range.start, HIDDEN_TEXT_ON) && is(range.end - 1, HIDDEN_TEXT_OFF) {
            range = range.start + 1..range.end - 1;
        }
        range
    }
}

fn merge_code(tok: &Token) -> Option<MergeCode> {
    match tok {
        Token::RawVariable(rv) => rv.merge_code(),
        _ => None,
    }
}

/// The body of a document as a merge reads it: no deleted text, no undo marks.
pub(crate) fn live_tokens<'a>(tokens: impl Iterator<Item = &'a Token>) -> Vec<Token> {
    let mut deleted = 0usize;
    let mut out = Vec::new();
    for tok in tokens {
        match tok {
            Token::RawFixed { code: 0xF1, payload } => match payload.first() {
                Some(0) => deleted += 1,
                Some(1) => deleted = deleted.saturating_sub(1),
                _ => {}
            },
            Token::RawVariable(rv) if rv.group == 0xD4 && rv.subgroup == 0x5F => {}
            _ if deleted == 0 => out.push(tok.clone()),
            _ => {}
        }
    }
    out
}

fn plain(tokens: &[Token]) -> String {
    tokens.iter().filter_map(Token::to_plain_text).collect()
}

/// `true` for a hard return of any form.
pub(crate) fn is_hard_return(tok: &Token) -> bool {
    match &*tok.typed() {
        Token::HardReturn => true,
        Token::RawVariable(rv) => rv.is_hard_eol(),
        _ => false,
    }
}

pub(crate) fn is_hard_page(tok: &Token) -> bool {
    match &*tok.typed() {
        Token::HardPage => true,
        Token::RawVariable(rv) => rv.is_hard_page(),
        _ => false,
    }
}

/// How the commands that were run left the form.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    Done,
    /// Go on with the next record.
    NextRecord,
    /// The merge is over.
    Stop,
}

enum Loop {
    For { body: usize, name: String, value: i32, stop: i32, step: i32 },
    Each { body: usize, name: String, values: std::vec::IntoIter<Vec<Token>> },
    While { at: usize },
    Switch,
}

struct Source {
    data: Rc<MergeDataSource>,
    record: usize,
    /// Records to use, by index; all of them for nested data.
    selected: Vec<usize>,
}

impl Source {
    fn record(&self) -> Option<&MergeRecord> {
        self.data.records.get(*self.selected.get(self.record)?)
    }
}

/// The output so far, and what decides whether its last line is left out.
#[derive(Default)]
struct Output {
    tokens: Vec<Token>,
    line_start: usize,
    /// The line starts after a hard return (WP keeps the first line of a page).
    after_return: bool,
    blank_field: bool,
    in_table: bool,
    /// Labels or subdivision in force. Like WP, the form for every record does not repeat it.
    sheet: Option<crate::sheet::SheetCode>,
}

/// Row, column or name of the cell in which `tokens` end, `0` outside of a table.
fn cell_here(tokens: &[Token], what: &str) -> String {
    let code = |t: &Token| match t {
        Token::RawVariable(v) => (v.group, v.subgroup),
        _ => (0, 0),
    };
    let (mut row, mut col) = (0usize, 0usize);
    for t in tokens {
        match code(t) {
            (0xD4, 0x2A) | (0xD0, 0x11) => (row, col) = (0, 0),
            (0xD0, 0x0B | 0x10) => (row, col) = (row + 1, 1),
            (0xD0, 0x0A) => col += 1,
            _ => {}
        }
    }
    match what {
        _ if row == 0 => "0".into(),
        "row" => row.to_string(),
        "column" => col.to_string(),
        _ => format!("{}{row}", crate::macro_engine::col_idx_to_letters(col - 1)),
    }
}

/// Behind the last record the fields of that record still have their values, but for one (live WP 8.1): the last
/// field of the data file is empty if it is the first one asked for and nothing has read it before.
#[derive(Default)]
struct PastEnd {
    /// Fields read since the last look for a record, and before it.
    read: BTreeSet<usize>,
    before: BTreeSet<usize>,
    /// No field was asked for since then.
    first: bool,
}

impl PastEnd {
    /// Whether `field` has its value.
    fn reads(&mut self, field: usize, last: bool) -> bool {
        if std::mem::take(&mut self.first) && last && !self.before.contains(&field) {
            return false;
        }
        self.read.insert(field);
        true
    }
}

struct Merge<'a> {
    host: &'a mut dyn MergeHost,
    prefix: Document,
    sources: Vec<Source>,
    variables: BTreeMap<String, Vec<Token>>,
    files: BTreeMap<String, Option<(Rc<Program>, Rc<Document>)>>,
    date: String,
    page_off: bool,
    remove_blank_lines: bool,
    /// The form to go on with after the last record.
    chain: Option<String>,
    /// The data file to go on with after the last record.
    chain_data: Option<String>,
    /// The macro to play in the finished document.
    chain_macro: Option<String>,
    steps: u64,
    /// `steps` at the start of the record.
    record_steps: u64,
    made: usize,
    warnings: BTreeSet<String>,
    report: MergeReport,
    past_end: std::cell::RefCell<PastEnd>,
    /// The form has a REPEATROW in a table row, which `run_merge` repeats.
    repeats_row: bool,
}

/// Make the codes in the fields of `data` refer to packets of `doc`.
fn adopt_fields(doc: &mut Document, data: &mut MergeDataSource) {
    let Some(prefix) = data.prefix.take() else { return };
    let mut all: Vec<Token> = Vec::new();
    for field in data.records.iter_mut().flat_map(|r| &mut r.fields) {
        all.append(field);
        all.push(Token::RawSingleByte(0));
    }
    doc.ensure_wpd_prefix_mut().clone_and_remap_from(&prefix, &mut all);
    let mut parts = all.split(|t| *t == Token::RawSingleByte(0));
    for field in data.records.iter_mut().flat_map(|r| &mut r.fields) {
        *field = parts.next().unwrap_or_default().to_vec();
    }
}

/// Merge `form` with `data`, asking `host` for what the form needs besides.
pub fn run_merge(
    form: &Document,
    data: &MergeDataSource,
    selected: Vec<usize>,
    opts: &MergeOptions,
    host: &mut dyn MergeHost,
) -> Result<(Document, MergeReport), MergeError> {
    let mut doc = form.clone_shell_for_output();
    if doc.merge_file_kind().is_some() {
        // The result is no merge file.
        doc.set_merge_file(None, None);
    }
    let mut data = data.clone();
    adopt_fields(&mut doc, &mut data);
    let total_records = data.records.len();
    let copies = opts.copies_per_record.max(1);
    let first_variables = host.variables().iter().map(|(k, v)| (variable_key(k), text_tokens(v))).collect();
    let mut merge = Merge {
        host,
        prefix: doc.clone(),
        sources: vec![Source { data: Rc::new(data), record: 0, selected }],
        variables: first_variables,
        files: BTreeMap::new(),
        date: opts.fixed_date.clone().unwrap_or_else(crate::dates::today_long),
        page_off: !opts.separate_pages,
        remove_blank_lines: opts.remove_blank_lines_from_empty_fields,
        chain: None,
        chain_data: None,
        chain_macro: None,
        steps: 0,
        record_steps: 0,
        made: 0,
        warnings: BTreeSet::new(),
        report: MergeReport { total_records, ..MergeReport::default() },
        repeats_row: false,
        past_end: Default::default(),
    };
    let mut program = Program::new(live_tokens(form.tokens().iter().skip(form.min_cursor())));
    let mut out = Output::default();
    let mut emitted = false;
    // REPEATROW in a table row: the form is written once, and that row once for each record.
    let mut repeats = repeated_rows(&program.tokens).into_iter();
    let repeated = repeats.next();
    if let Some(row) = repeated.clone() {
        merge.repeats_row = true;
        merge.record_steps = merge.steps;
        let records = merge.sources[0].selected.len();
        let mut flow = merge.run(&program, 0..row.start, &mut out, 0);
        for record in 0..records {
            if flow == Flow::Stop {
                break;
            }
            merge.sources[0].record = record;
            merge.record_steps = merge.steps;
            flow = merge.run(&program, row.clone(), &mut out, 0);
            merge.report.records_merged += 1;
        }
        let mut at = row.end;
        // Every later REPEATROW looks for a record as well, in front of its row and behind it, and finds none:
        // its row is written once.
        merge.no_record_left();
        for next in repeats {
            if next.start >= at && flow != Flow::Stop {
                flow = merge.run(&program, at..next.start, &mut out, 0);
                merge.no_record_left();
                if flow != Flow::Stop {
                    flow = merge.run(&program, next.clone(), &mut out, 0);
                }
                at = next.end;
            }
            merge.no_record_left();
        }
        if flow != Flow::Stop {
            merge.run(&program, at..program.tokens.len(), &mut out, 0);
        }
        merge.sources.truncate(1);
        merge.report.copies_emitted += 1;
    }
    'forms: for _ in 0..if repeated.is_some() { 0 } else { MAX_DEPTH } {
        merge.sources[0].record = 0;
        while merge.sources[0].record < merge.sources[0].selected.len() || merge.next_data_file() {
            let first = merge.sources[0].record;
            for _ in 0..copies {
                merge.sources[0].record = first;
                merge.record_steps = merge.steps;
                if std::mem::replace(&mut emitted, true) {
                    if !merge.page_off {
                        merge.push(&mut out, Token::HardPage);
                    }
                }
                let flow = merge.run(&program, 0..program.tokens.len(), &mut out, 0);
                merge.sources.truncate(1);
                merge.report.copies_emitted += 1;
                if flow == Flow::Stop {
                    merge.report.records_merged += 1;
                    break 'forms;
                }
            }
            merge.report.records_merged += 1;
            merge.sources[0].record += 1;
        }
        let Some(name) = merge.chain.take() else { break };
        match merge.file(&name) {
            Some((next, _)) => program = next,
            None => break,
        }
    }
    let Merge { prefix, mut report, mut warnings, chain_macro, host, .. } = merge;
    doc = prefix;
    doc.insert_tokens(&crate::document::nested_tables_as_text(out.tokens));
    if let Some(name) = chain_macro {
        if let Err(why) = host.play_macro(&MergeMacro::File(name), &mut doc) {
            warnings.insert(format!("CHAINMACRO {why}"));
        }
    }
    report.warnings = warnings.into_iter().collect();
    doc.move_cursor_doc_start();
    Ok((doc, report))
}

/// Put an envelope for each of the `selected` records after the letters in `doc`. The mailing
/// address of `spec` holds fields as `FIELD(Name)`; lines that stay empty are left out.
pub fn append_envelopes(doc: &mut Document, data: &MergeDataSource, selected: &[usize], spec: &crate::merge::EnvelopeSpec) {
    for record in selected.iter().filter_map(|i| data.records.get(*i)) {
        let fill = |line: &str| {
            let (mut out, mut rest) = (String::new(), line);
            while let Some((before, after)) = rest.split_once("FIELD(") {
                let Some((name, tail)) = after.split_once(')') else { break };
                out += before;
                out += data.get_text(record, name).trim();
                rest = tail;
            }
            out + rest
        };
        let lines: Vec<String> = spec.mailing_address.lines().map(fill).filter(|l| !l.trim().is_empty()).collect();
        let one = crate::merge::EnvelopeSpec { mailing_address: lines.join("\n"), ..spec.clone() };
        crate::merge::append_envelope_to_document(doc, &one);
    }
    doc.move_cursor_doc_start();
}

/// The table rows of the form that hold a REPEATROW command, one for each command: from the Row
/// code up to the next Row code or the end of the table. Live WP 8.1 writes the form once and the
/// first of these rows once for each record, without page breaks. Outside a table row the
/// command does nothing (docs/re/24).
fn repeated_rows(tokens: &[Token]) -> Vec<std::ops::Range<usize>> {
    let is_row = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_table_row());
    let ends_row = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_table_row() || v.is_table_off());
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    let mut row = None;
    for (at, tok) in tokens.iter().enumerate() {
        if ends_row(tok) {
            for open in out.iter_mut().filter(|r| r.end == usize::MAX) {
                open.end = at;
            }
            row = is_row(tok).then_some(at);
        } else if let (Some(start), true) =
            (row, matches!(merge_code(tok), Some(code) if matches!(code.command(), 0x20 | 0x21)))
        {
            out.push(start..usize::MAX);
        }
    }
    // A row without an end is no row.
    out.retain(|r| r.end != usize::MAX);
    out
}

impl Merge<'_> {
    /// The document made so far.
    fn so_far(&self, out: &Output) -> Document {
        let mut doc = self.prefix.clone();
        doc.insert_tokens(&crate::document::nested_tables_as_text(out.tokens.clone()));
        doc
    }

    /// The page where the text now ends, or the distance of its line from the top of the paper in inches, as WP's
    /// status bar has it.
    fn place(&self, out: &Output, line: bool) -> String {
        let mut doc = self.so_far(out);
        if cell_here(&out.tokens, "row") != "0" {
            doc.insert_token(Token::RawVariable(crate::codes::RawVariableFunction::table_off()));
            doc.set_cursor(doc.tokens().len() - 1);
        }
        let layout = self.host.lay_out(&doc).unwrap_or_else(|| {
            crate::layout::layout_document_pages(&doc, &crate::layout::FallbackMetrics, &crate::layout::LayoutOptions::default())
        });
        let Some(at) = layout.cursor else { return String::new() };
        if !line {
            return (at.page_index + 1).to_string();
        }
        let text = format!("{:.4}", crate::units::Wpu(at.cursor.y_top_wpu).to_inches());
        let text = text.trim_end_matches('0');
        if text.ends_with('.') { format!("{text}0") } else { text.to_string() }
    }

    /// A REPEATROW has looked for another record of the data file, and there was none.
    fn no_record_left(&mut self) {
        let end = self.past_end.get_mut();
        (end.before, end.first) = (std::mem::take(&mut end.read), true);
    }

    /// Go on with `doc`, which a macro has changed.
    fn take_over(&mut self, mut doc: Document, out: &mut Output) {
        out.tokens = doc.tokens().iter_range(doc.min_cursor()..doc.tokens().len()).cloned().collect();
        out.line_start = out.tokens.iter().rposition(|t| matches!(t, Token::HardReturn | Token::HardPage)).map_or(0, |i| i + 1);
        doc.delete_range(doc.min_cursor(), doc.tokens().len());
        self.prefix = doc;
    }

    /// Count work. `false` when the form has done too much and must end.
    fn step(&mut self, n: usize) -> bool {
        self.steps = self.steps.saturating_add(n as u64);
        let in_record = self.steps - self.record_steps;
        if self.steps <= MAX_STEPS && in_record <= MAX_RECORD_STEPS && self.made <= MAX_OUTPUT {
            return true;
        }
        self.warnings.insert("the form does not end; the merge was stopped".to_string());
        false
    }

    fn push(&mut self, out: &mut Output, tok: Token) {
        self.made += 1;
        if let Token::RawVariable(rv) = &tok {
            let code = rv.sheet_code();
            if code.is_some() {
                if code == out.sheet {
                    return;
                }
                out.sheet = code;
            }
        }
        let page = is_hard_page(&tok);
        if !page && !is_hard_return(&tok) {
            let table = match &tok {
                Token::RawVariable(v) if v.is_table_def_on() => Some(true),
                Token::RawVariable(v) if v.is_table_off() => Some(false),
                _ => None,
            };
            out.tokens.push(tok);
            if let Some(in_table) = table {
                // The rest of the line is a new one.
                out.in_table = in_table;
                out.line_start = out.tokens.len();
                out.after_return = false;
                out.blank_field = false;
            }
            return;
        }
        let line = &out.tokens[out.line_start..];
        let blank = line.iter().filter_map(Token::to_plain_text).all(char::is_whitespace)
            && !line.iter().any(|t| merge_code(t).is_some());
        let can_remove = !page && !out.in_table && self.remove_blank_lines;
        if can_remove && out.blank_field && out.after_return && blank {
            self.report.blank_lines_removed += 1;
            // Formatting that starts on the line goes on after it.
            let kept: Vec<Token> = out
                .tokens
                .drain(out.line_start..)
                .filter(|t| t.to_plain_text().is_none() && !t.is_tab())
                .collect();
            out.tokens.extend(kept);
        } else {
            out.tokens.push(tok);
            out.after_return = !page;
        }
        out.line_start = out.tokens.len();
        out.blank_field = false;
    }

    fn push_all(&mut self, out: &mut Output, tokens: Vec<Token>) {
        self.steps += tokens.len() as u64;
        for tok in tokens {
            self.push(out, tok);
        }
    }

    fn warn(&mut self, command: u8, why: &str) {
        let name = merge_command_name(command).unwrap_or("?");
        self.warnings.insert(format!("{name} {why}"));
    }

    /// The form named by a command, read once.
    fn file(&mut self, name: &str) -> Option<(Rc<Program>, Rc<Document>)> {
        let key = name.trim().to_string();
        if let Some(known) = self.files.get(&key) {
            return known.clone();
        }
        let read = if self.files.len() < MAX_FILES { self.host.read_document(&key) } else { None };
        let found = read.map(|doc| {
            let mut tokens = live_tokens(doc.tokens().iter().skip(doc.min_cursor()));
            if let Some(source) = doc.wpd_prefix() {
                self.prefix.ensure_wpd_prefix_mut().clone_and_remap_from(source, &mut tokens);
            }
            (Program::new(tokens), Rc::new(doc))
        });
        if found.is_none() {
            self.warnings.insert(format!("file \"{key}\" was not found"));
        }
        self.files.insert(key, found.clone());
        found
    }

    /// All records of the data file named by a command.
    fn data_file(&mut self, name: &str) -> Option<Source> {
        let (_, doc) = self.file(name)?;
        // Copies its records: count them as work.
        self.step(doc.tokens().len());
        let mut data = MergeDataSource::from_wpd_data_doc(&doc);
        adopt_fields(&mut self.prefix, &mut data);
        let selected = (0..data.records.len()).collect();
        Some(Source { data: Rc::new(data), record: 0, selected })
    }

    /// Go on with the data file of the last `CHAINDATA` after the end of the main one.
    fn next_data_file(&mut self) -> bool {
        let Some(source) = self.chain_data.take().and_then(|name| self.data_file(&name)) else {
            return false;
        };
        let found = !source.selected.is_empty() && self.step(1);
        self.sources[0] = source;
        found
    }

    /// The parameters of the command at `on` after the commands in them have run.
    fn params(&mut self, prog: &Rc<Program>, on: usize, depth: usize) -> Vec<Token> {
        let mut out = Output::default();
        let blank_lines = std::mem::replace(&mut self.remove_blank_lines, false);
        if depth < MAX_DEPTH {
            self.run(prog, prog.params(on), &mut out, depth + 1);
        }
        self.remove_blank_lines = blank_lines;
        out.tokens
    }

    fn field(&self, name: &str) -> &[Token] {
        let name = name.trim();
        let name = name.strip_suffix('?').unwrap_or(name).trim_end();
        let Some(source) = self.sources.last() else { return &[] };
        if self.repeats_row && self.sources.len() == 1 {
            if let Some(field) = source.data.field_index(name) {
                if !self.past_end.borrow_mut().reads(field, field + 1 == source.data.field_names.len()) {
                    return &[];
                }
            }
        }
        source.record().map_or(&[], |record| source.data.get_tokens(record, name))
    }

    fn variable(&self, name: &str) -> &[Token] {
        self.variables.get(&variable_key(name)).map_or(&[], Vec::as_slice)
    }

    fn assign(&mut self, name: &str, mut value: Vec<Token>) {
        let key = variable_key(name);
        value.truncate(MAX_VARIABLE_CHARS);
        self.made += value.len();
        if self.variables.len() < MAX_VARIABLES || self.variables.contains_key(&key) {
            self.variables.insert(key, value);
        }
    }

    /// Position after the command that ends the block around `at`, and that command.
    /// `opens` start nested blocks; `ends` close them; `stops` are looked for in this block only.
    fn skip(
        &mut self,
        prog: &Program,
        mut at: usize,
        end: usize,
        opens: &[u8],
        ends: &[u8],
        stops: &[u8],
    ) -> Option<(usize, u8)> {
        let mut depth = 0usize;
        let from = at;
        let found = loop {
            if at >= end {
                break None;
            }
            match merge_code(&prog.tokens[at]) {
                Some(MergeCode::On(c)) => {
                    if depth == 0 && stops.contains(&c) {
                        break Some((at, c));
                    }
                    depth += usize::from(opens.contains(&c));
                    at = prog.after(at);
                    continue;
                }
                Some(MergeCode::Single(c)) if ends.contains(&c) => {
                    if depth == 0 {
                        break Some((at + 1, c));
                    }
                    depth -= 1;
                }
                Some(MergeCode::Single(c)) if depth == 0 && stops.contains(&c) => {
                    break Some((at + 1, c));
                }
                _ => {}
            }
            at += 1;
        };
        self.step(at.max(from) - from + 1);
        found
    }

    fn condition(&mut self, command: u8, params: &[Token]) -> bool {
        let text = plain(params);
        match command {
            cmd::IFBLANK => plain(self.field(&text)).trim().is_empty(),
            cmd::IFNOTBLANK => !plain(self.field(&text)).trim().is_empty(),
            cmd::IFEXISTS => self.variables.contains_key(&variable_key(&text)),
            _ => matches!(evaluate(&text), Some(Value::Number(n)) if n != 0),
        }
    }

    /// Run the commands of `prog` in `range`.
    fn run(
        &mut self,
        prog: &Rc<Program>,
        range: std::ops::Range<usize>,
        out: &mut Output,
        depth: usize,
    ) -> Flow {
        const IFS: [u8; 4] = [cmd::IF, cmd::IFBLANK, cmd::IFEXISTS, cmd::IFNOTBLANK];
        const LOOPS: [u8; 4] = [cmd::FORNEXT, cmd::FOREACH, cmd::WHILE, cmd::SWITCH];
        const LOOP_ENDS: [u8; 3] = [cmd::ENDFOR, cmd::ENDWHILE, cmd::ENDSWITCH];
        let end = range.end;
        let mut loops: Vec<Loop> = Vec::new();
        let mut calls: Vec<usize> = Vec::new();
        let mut at = range.start;
        while at < end {
            if !self.step(1) {
                return Flow::Stop;
            }
            let tok = &prog.tokens[at];
            let (command, on) = match merge_code(tok) {
                None => {
                    self.push(out, tok.clone());
                    at += 1;
                    continue;
                }
                Some(MergeCode::Off(_)) => {
                    at += 1;
                    continue;
                }
                Some(code) => (code.command(), at),
            };
            at = prog.after(on).min(end);
            match command {
                cmd::COMMENT | cmd::LABEL => {}
                cmd::FIELD => {
                    let name = plain(&self.params(prog, on, depth));
                    let value = self.field(&name).to_vec();
                    self.report.fields_substituted += 1;
                    // The last field of a line tells: one that the data file does not have keeps the line (live WP 8.1).
                    let plain_name = name.trim().strip_suffix('?').unwrap_or(name.trim()).trim_end();
                    let known = self.sources.last().is_some_and(|s| s.data.field_index(plain_name).is_some());
                    let is_blank = plain(&value).trim().is_empty();
                    out.blank_field = known && (out.blank_field || is_blank);
                    self.push_all(out, value);
                }
                cmd::DATE => {
                    let date = text_tokens(&self.date);
                    self.report.fields_substituted += 1;
                    self.push_all(out, date);
                }
                cmd::VARIABLE => {
                    let name = plain(&self.params(prog, on, depth));
                    let value = self.variable(&name).to_vec();
                    self.push_all(out, value);
                }
                cmd::INSERT => {
                    let text = self.params(prog, on, depth);
                    self.push_all(out, text);
                }
                cmd::CODES => {
                    let codes = self.params(prog, on, depth);
                    let is_text = |t: &Token| t.to_plain_text().is_some() || t.is_line_break() || t.is_tab();
                    self.push_all(out, codes.into_iter().filter(|t| !is_text(t)).collect());
                }
                cmd::CAPS | cmd::FIRSTCAP | cmd::TOUPPER | cmd::TOLOWER => {
                    let text = self.params(prog, on, depth);
                    self.push_all(out, change_case(command, text));
                }
                cmd::STRLEN | cmd::STRPOS | cmd::SUBSTR | cmd::CTON | cmd::NTOC | cmd::CHAR => {
                    let args = split_params(self.params(prog, on, depth));
                    match string_function(command, &args) {
                        Some(text) => self.push_all(out, text),
                        None => self.warn(command, "is not supported"),
                    }
                }
                cmd::POSTNET => {
                    let zip = plain(&self.params(prog, on, depth));
                    self.push(out, Token::RawVariable(crate::bar_code::bar_code(&zip)));
                }
                cmd::ASSIGN | cmd::ASSIGNLOCAL => {
                    let mut args = split_params(self.params(prog, on, depth)).into_iter();
                    let name = plain(&args.next().unwrap_or_default());
                    let value = args.next().unwrap_or_default();
                    let value = match evaluate(&plain(&value)) {
                        Some(Value::Number(n)) => text_tokens(&n.to_string()),
                        Some(Value::Quoted(s)) => text_tokens(&s),
                        Some(Value::Word(_)) | None => value,
                    };
                    self.assign(&name, value);
                }
                cmd::GETSTRING => {
                    let args = split_params(self.params(prog, on, depth));
                    let arg = |i: usize| args.get(i).map(|a| plain(a)).unwrap_or_default();
                    let answer = self.host.get_string(&arg(1), &arg(2));
                    if answer.is_none() {
                        self.warn(command, "had no answer");
                    }
                    self.assign(&arg(0), text_tokens(&answer.unwrap_or_default()));
                }
                cmd::KEYBOARD => {
                    let prompt = plain(&self.params(prog, on, depth));
                    match self.host.keyboard(&prompt) {
                        Some(text) => self.push_all(out, text_tokens(&text)),
                        None => self.warn(command, "had no answer"),
                    }
                }
                cmd::IF | cmd::IFBLANK | cmd::IFEXISTS | cmd::IFNOTBLANK => {
                    let params = self.params(prog, on, depth);
                    if !self.condition(command, &params) {
                        let next = self.skip(prog, at, end, &IFS, &[cmd::ENDIF], &[cmd::ELSE]);
                        at = next.map_or(end, |n| n.0);
                    }
                }
                cmd::ELSE => {
                    let next = self.skip(prog, at, end, &IFS, &[cmd::ENDIF], &[]);
                    at = next.map_or(end, |n| n.0);
                }
                cmd::FORNEXT => {
                    let args = split_params(self.params(prog, on, depth));
                    let number = |i: usize| match evaluate(&plain(args.get(i)?)) {
                        Some(Value::Number(n)) => Some(n),
                        _ => None,
                    };
                    let name = args.first().map(|a| plain(a)).unwrap_or_default();
                    let value = number(1).unwrap_or(0);
                    self.assign(&name, text_tokens(&value.to_string()));
                    loops.push(Loop::For {
                        body: at,
                        name,
                        value,
                        stop: number(2).unwrap_or(value),
                        step: number(3).unwrap_or(1),
                    });
                }
                cmd::FOREACH => {
                    let mut args = split_params(self.params(prog, on, depth));
                    let name = plain(&if args.is_empty() { Vec::new() } else { args.remove(0) });
                    let mut values = args.into_iter();
                    match values.next() {
                        Some(first) => {
                            self.assign(&name, first);
                            loops.push(Loop::Each { body: at, name, values });
                        }
                        None => {
                            let next = self.skip(prog, at, end, &LOOPS, &LOOP_ENDS, &[]);
                            at = next.map_or(end, |n| n.0);
                        }
                    }
                }
                cmd::WHILE => {
                    let params = self.params(prog, on, depth);
                    if self.condition(command, &params) {
                        loops.push(Loop::While { at: on });
                    } else {
                        let next = self.skip(prog, at, end, &LOOPS, &LOOP_ENDS, &[]);
                        at = next.map_or(end, |n| n.0);
                    }
                }
                cmd::SWITCH => {
                    let value = plain(&self.params(prog, on, depth));
                    let stops = [cmd::CASEOF, cmd::DEFAULT];
                    let mut default = None;
                    let mut from = at;
                    at = loop {
                        match self.skip(prog, from, end, &LOOPS, &LOOP_ENDS, &stops) {
                            Some((case, cmd::CASEOF)) => {
                                from = prog.after(case);
                                let cases = split_params(self.params(prog, case, depth));
                                if cases.iter().any(|c| plain(c) == value) {
                                    break from;
                                }
                            }
                            Some((next, cmd::DEFAULT)) => {
                                default.get_or_insert(next);
                                from = next;
                            }
                            other => break default.or(other.map(|n| n.0)).unwrap_or(end),
                        }
                        if !self.step(1) {
                            return Flow::Stop;
                        }
                    }
                    .min(end);
                    loops.push(Loop::Switch);
                }
                // The end of a case that was run.
                cmd::CASEOF | cmd::DEFAULT => {
                    let next = self.skip(prog, at, end, &LOOPS, &LOOP_ENDS, &[]);
                    at = next.map_or(end, |n| n.0);
                    if matches!(loops.last(), Some(Loop::Switch)) {
                        loops.pop();
                    }
                }
                cmd::ENDSWITCH => {
                    if matches!(loops.last(), Some(Loop::Switch)) {
                        loops.pop();
                    }
                }
                cmd::BREAK if !loops.is_empty() => {
                    loops.pop();
                    let next = self.skip(prog, at, end, &LOOPS, &LOOP_ENDS, &[]);
                    at = next.map_or(end, |n| n.0);
                }
                cmd::NEXT | cmd::ENDFOR | cmd::ENDWHILE => {
                    if command == cmd::NEXT {
                        while matches!(loops.last(), Some(Loop::Switch)) {
                            loops.pop();
                            let next = self.skip(prog, at, end, &LOOPS, &LOOP_ENDS, &[]);
                            at = next.map_or(end, |n| n.0);
                        }
                        if !loops.is_empty() {
                            let next = self.skip(prog, at, end, &LOOPS, &LOOP_ENDS, &[]);
                            at = next.map_or(end, |n| n.0);
                        }
                    }
                    let mut new_value = None;
                    let again = match loops.last_mut() {
                        Some(Loop::For { body, name, value, stop, step }) => {
                            let next = value.saturating_add(*step);
                            let more = (*step > 0 && next > *value && next <= *stop)
                                || (*step < 0 && next < *value && next >= *stop);
                            more.then(|| {
                                *value = next;
                                new_value = Some((name.clone(), text_tokens(&next.to_string())));
                                *body
                            })
                        }
                        Some(Loop::Each { body, name, values }) => values.next().map(|v| {
                            new_value = Some((name.clone(), v));
                            *body
                        }),
                        // `WHILE` itself decides, and starts the loop anew.
                        Some(Loop::While { at }) => {
                            let at = *at;
                            loops.pop();
                            loops.push(Loop::Switch);
                            Some(at)
                        }
                        Some(Loop::Switch) | None => None,
                    };
                    if let Some((name, value)) = new_value {
                        self.assign(&name, value);
                    }
                    match again {
                        Some(body) => {
                            at = body;
                            if matches!(loops.last(), Some(Loop::Switch)) {
                                loops.pop();
                            }
                        }
                        None => {
                            loops.pop();
                        }
                    }
                }
                cmd::GO | cmd::CALL => {
                    let label = plain(&self.params(prog, on, depth));
                    match self.label(prog, &label, end) {
                        Some(to) => {
                            if command == cmd::CALL {
                                calls.push(at);
                            }
                            at = to;
                        }
                        None => self.warn(command, "names a label that does not exist"),
                    }
                }
                cmd::RETURN | cmd::RETURNCANCEL | cmd::RETURNERROR => match calls.pop() {
                    Some(back) => at = back,
                    // The end of a nested form.
                    None if depth > 0 => return Flow::Done,
                    None => {}
                },
                cmd::NEXTRECORD => {
                    let nested = self.sources.len() > 1;
                    if let Some(source) = self.sources.last_mut() {
                        source.record += 1;
                        if source.record >= source.selected.len() {
                            if nested {
                                self.sources.pop();
                            } else if !self.next_data_file() {
                                return Flow::Stop;
                            }
                        }
                    }
                }
                cmd::PAGEOFF => self.page_off = true,
                cmd::PAGEON => self.page_off = false,
                cmd::NESTDATA => {
                    let name = plain(&self.params(prog, on, depth));
                    if self.sources.len() >= MAX_DEPTH {
                        self.warn(command, "is nested too deeply");
                    } else if let Some(source) = self.data_file(&name) {
                        self.sources.push(source);
                    }
                    if !self.step(0) {
                        return Flow::Stop;
                    }
                }
                // The form goes on with the first record of the other file.
                cmd::SUBSTDATA => {
                    let name = plain(&self.params(prog, on, depth));
                    if let Some(source) = self.data_file(&name) {
                        self.sources.pop();
                        self.sources.push(source);
                    }
                    if !self.step(0) {
                        return Flow::Stop;
                    }
                }
                cmd::CHAINDATA => self.chain_data = Some(plain(&self.params(prog, on, depth))),
                // Commands for the document that the merge makes.
                cmd::MRGCMND => self.push_all(out, prog.tokens[prog.params(on)].to_vec()),
                cmd::NESTFORM | cmd::SUBSTFORM => {
                    let name = plain(&self.params(prog, on, depth));
                    if depth >= MAX_DEPTH {
                        self.warn(command, "is nested too deeply");
                    } else if let Some((form, _)) = self.file(&name) {
                        let flow = self.run(&form, 0..form.tokens.len(), out, depth + 1);
                        if flow != Flow::Done {
                            return flow;
                        }
                        if command == cmd::SUBSTFORM {
                            return Flow::NextRecord;
                        }
                    }
                }
                cmd::CHAINFORM => {
                    let name = plain(&self.params(prog, on, depth));
                    self.chain = Some(name);
                }
                cmd::DOCUMENT => {
                    let name = plain(&self.params(prog, on, depth));
                    if let Some((doc, _)) = self.file(&name) {
                        self.push_all(out, doc.tokens.clone());
                    }
                }
                cmd::STOP | cmd::CONTINUE | cmd::ENDFIELD | cmd::ENDRECORD => return Flow::Stop,
                cmd::QUIT => {
                    let rest = prog.tokens[at..end].to_vec();
                    self.push_all(out, rest);
                    return Flow::Stop;
                }
                cmd::SYSTEM => {
                    let name = plain(&self.params(prog, on, depth)).trim().to_ascii_lowercase();
                    let value = match name.as_str() {
                        // The result has no name yet.
                        "name" | "path" => String::new(),
                        "row" | "column" | "cell" => cell_here(&out.tokens, &name),
                        "footnote" | "endnote" => {
                            let sub = if name == "footnote" { 0x00 } else { 0x02 };
                            out.tokens.iter().filter(|t| matches!(t, Token::RawVariable(v) if (v.group, v.subgroup) == (0xD7, sub))).count().to_string()
                        }
                        "page" | "line" => self.place(out, name == "line"),
                        _ => {
                            // WP ends the merge at a name it does not know.
                            self.warn(command, "names something unknown; the merge ended there");
                            return Flow::Stop;
                        }
                    };
                    self.push_all(out, value.chars().map(Token::Char).collect());
                }
                cmd::CHAINMACRO => self.chain_macro = Some(plain(&self.params(prog, on, depth))),
                cmd::EMBEDMACRO | cmd::NESTMACRO => {
                    let text = plain(&self.params(prog, on, depth));
                    let what = if command == cmd::EMBEDMACRO { MergeMacro::Source(text) } else { MergeMacro::File(text) };
                    let mut doc = self.so_far(out);
                    match self.host.play_macro(&what, &mut doc) {
                        Ok(()) => self.take_over(doc, out),
                        Err(why) => self.warn(command, &why),
                    }
                }
                // Nobody presses a key while the merge runs.
                cmd::LOOK => {
                    let name = plain(&self.params(prog, on, depth));
                    self.assign(&name, Vec::new());
                }
                cmd::PRINT => {
                    let doc = self.so_far(out);
                    if self.host.print(&doc) {
                        self.report.printed += 1;
                        *out = Output { sheet: out.sheet.take(), ..Output::default() };
                    } else {
                        self.warn(command, "did not print; the text stays in the document");
                    }
                }
                // Commands about the screen, the keys and the speed of a merge: BEEP, CANCELOFF,
                // CANCELON, DISPLAYSTOP, PROCESSON, PROCESSOFF, REWRITE, STEPOFF, STEPON, FEPOFF,
                // FEPON. They do not change the text in WP either (docs/re/40).
                0x00 | 0x02 | 0x03 | 0x07 | 0x15 | 0x19 | 0x1A | 0x1B | 0x1D..=0x1F => {
                    if !self.host.message(command, "") {
                        self.warn(command, "is skipped");
                    }
                }
                // REPEATROW: `run_merge` repeats its row. Outside a table row it does nothing, in
                // WP too.
                0x20 | 0x21 => {
                    if !self.repeats_row {
                        self.warn(command, "is skipped: it is not in a table row");
                    }
                }
                cmd::BREAK | cmd::ENDIF | cmd::FIELDNAMES => {}
                // PROMPT, STATUSPROMPT and WAIT concern the person who watches the merge.
                0x7A | 0x7C | 0x90 => {
                    let text = plain(&self.params(prog, on, depth));
                    if !self.host.message(command, &text) {
                        self.warn(command, "is skipped: nobody watches this merge");
                    }
                }
                // ONCANCEL and ONERROR: what to do after a break or an error.
                0x76 | 0x78 => self.warn(command, "is skipped: the merge cannot be broken off"),
                _ => self.warn(command, "is not supported"),
            }
        }
        Flow::Done
    }

    /// Position after `LABEL(name)` in `prog`.
    fn label(&mut self, prog: &Program, name: &str, end: usize) -> Option<usize> {
        let mut at = 0;
        let found = loop {
            if at >= end {
                break None;
            }
            let next = prog.after(at);
            if merge_code(&prog.tokens[at]) == Some(MergeCode::On(cmd::LABEL))
                && plain(&prog.tokens[prog.params(at)]).trim().eq_ignore_ascii_case(name.trim())
            {
                break Some(next);
            }
            at = next;
        };
        self.step(at);
        found
    }
}

fn variable_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Split parameters at semicolons. Blanks before a parameter do not belong to it.
fn split_params(tokens: Vec<Token>) -> Vec<Vec<Token>> {
    let mut out = vec![Vec::new()];
    for tok in tokens {
        let last = out.last_mut().expect("never empty");
        match tok {
            Token::Char(';') => out.push(Vec::new()),
            Token::Char(' ') | Token::HardReturn if last.is_empty() => {}
            tok => last.push(tok),
        }
    }
    out
}

fn change_case(command: u8, mut tokens: Vec<Token>) -> Vec<Token> {
    let mut start = true;
    for tok in &mut tokens {
        let Token::Char(c) = tok else { continue };
        let upper = match command {
            cmd::TOLOWER => {
                // Letters whose other case is more than one letter stay as they are.
                let mut lower = c.to_lowercase();
                if let (Some(l), None) = (lower.next(), lower.next()) {
                    *c = l;
                }
                continue;
            }
            cmd::TOUPPER => true,
            cmd::FIRSTCAP => std::mem::replace(&mut start, false),
            _ => std::mem::replace(&mut start, c.is_whitespace()) && !c.is_whitespace(),
        };
        if upper {
            let mut upper = c.to_uppercase();
            if let (Some(u), None) = (upper.next(), upper.next()) {
                *c = u;
            }
        }
    }
    tokens
}

fn string_function(command: u8, args: &[Vec<Token>]) -> Option<Vec<Token>> {
    let text = |i: usize| args.get(i).map(|a| plain(a)).unwrap_or_default();
    let number = |i: usize| match evaluate(&text(i)) {
        Some(Value::Number(n)) => Some(n.max(0) as usize),
        _ => None,
    };
    let count = |n: usize| text_tokens(&n.to_string());
    Some(match command {
        cmd::STRLEN => count(text(0).chars().count()),
        cmd::STRPOS => {
            let (whole, part) = (text(0), text(1));
            count(whole.find(&part).map_or(0, |at| whole[..at].chars().count() + 1))
        }
        cmd::SUBSTR => {
            let start = number(1).unwrap_or(1).max(1);
            let len = number(2).unwrap_or(usize::MAX);
            let first = args.first().cloned().unwrap_or_default();
            first.into_iter().filter(|t| t.to_plain_text().is_some()).skip(start - 1).take(len).collect()
        }
        // Only the ASCII set is known: WP itself fails on other characters.
        cmd::CTON => count(text(0).chars().next().filter(char::is_ascii)? as usize),
        cmd::NTOC => vec![Token::Char(char::from(
            u8::try_from(number(0)?).ok().filter(|b| (0x20..0x7F).contains(b))?,
        ))],
        _ => return None,
    })
}

/// Value of an expression in `IF`, `WHILE`, `ASSIGN` and the like.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    Number(i32),
    Quoted(String),
    /// Text without quotes: it can be compared, but it is not a result.
    Word(String),
}

impl Value {
    fn text(&self) -> Option<&str> {
        match self {
            Value::Number(_) => None,
            Value::Quoted(s) | Value::Word(s) => Some(s),
        }
    }
}

/// Evaluate `text`, or return `None` if it is not an expression.
fn evaluate(text: &str) -> Option<Value> {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut parser = Expression { chars: &chars, at: 0, depth: 0 };
    let value = parser.logical()?;
    parser.blanks();
    (parser.at == chars.len()).then_some(value)
}

struct Expression<'a> {
    chars: &'a [char],
    at: usize,
    depth: usize,
}

impl Expression<'_> {
    fn blanks(&mut self) {
        while self.chars.get(self.at).is_some_and(|c| c.is_whitespace()) {
            self.at += 1;
        }
    }

    /// Take the first of `ops` that comes next.
    fn operator<'o>(&mut self, ops: &[&'o str]) -> Option<&'o str> {
        self.blanks();
        let rest = &self.chars[self.at..];
        let op = ops.iter().find(|op| op.chars().enumerate().all(|(i, c)| rest.get(i) == Some(&c)))?;
        self.at += op.len();
        Some(op)
    }

    fn logical(&mut self) -> Option<Value> {
        let mut left = self.comparison()?;
        while let Some(op) = self.operator(&["&", "|"]) {
            let right = self.comparison()?;
            let truth = |v: &Value| matches!(v, Value::Number(n) if *n != 0);
            let (l, r) = (truth(&left), truth(&right));
            left = Value::Number(-i32::from(if op == "&" { l && r } else { l || r }));
        }
        Some(left)
    }

    fn comparison(&mut self) -> Option<Value> {
        let mut left = self.sum()?;
        while let Some(op) = self.operator(&["!=", "<>", "<=", ">=", "=", "<", ">"]) {
            let right = self.sum()?;
            let order = match (&left, &right) {
                (Value::Number(a), Value::Number(b)) => Some(a.cmp(b)),
                (a, b) => a.text().zip(b.text()).map(|(a, b)| a.cmp(b)),
            };
            let holds = match (op, order) {
                ("!=" | "<>", order) => order.is_none_or(|o| o.is_ne()),
                (_, None) => false,
                ("=", Some(o)) => o.is_eq(),
                ("<", Some(o)) => o.is_lt(),
                (">", Some(o)) => o.is_gt(),
                ("<=", Some(o)) => o.is_le(),
                (_, Some(o)) => o.is_ge(),
            };
            left = Value::Number(-i32::from(holds));
        }
        Some(left)
    }

    fn sum(&mut self) -> Option<Value> {
        let mut left = self.product()?;
        while let Some(op) = self.operator(&["+", "-"]) {
            let right = self.product()?;
            left = arithmetic(op, left, right)?;
        }
        Some(left)
    }

    fn product(&mut self) -> Option<Value> {
        let mut left = self.operand()?;
        while let Some(op) = self.operator(&["*", "/", "%"]) {
            let right = self.operand()?;
            left = arithmetic(op, left, right)?;
        }
        Some(left)
    }

    fn operand(&mut self) -> Option<Value> {
        self.blanks();
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let value = self.operand_inner();
        self.depth -= 1;
        value
    }

    fn operand_inner(&mut self) -> Option<Value> {
        match self.chars.get(self.at)? {
            '(' => {
                self.at += 1;
                let value = self.logical()?;
                self.operator(&[")"])?;
                Some(value)
            }
            '-' | '+' | '!' => {
                let op = self.chars[self.at];
                self.at += 1;
                match (op, self.operand()?) {
                    ('-', Value::Number(n)) => Some(Value::Number(n.wrapping_neg())),
                    ('+', Value::Number(n)) => Some(Value::Number(n)),
                    ('!', Value::Number(n)) => Some(Value::Number(-i32::from(n == 0))),
                    ('!', _) => Some(Value::Number(-1)),
                    _ => None,
                }
            }
            '"' => {
                let start = self.at + 1;
                let len = self.chars[start..].iter().position(|c| *c == '"');
                let end = len.map_or(self.chars.len(), |l| start + l);
                self.at = (end + 1).min(self.chars.len());
                Some(Value::Quoted(self.chars[start..end].iter().collect()))
            }
            _ => {
                let start = self.at;
                while self.chars.get(self.at).is_some_and(|c| !"()=<>&|!+-*/%".contains(*c)) {
                    self.at += 1;
                }
                let word: String = self.chars[start..self.at].iter().collect();
                let word = word.trim_end();
                if word.is_empty() || word.contains('"') {
                    return None;
                }
                if word.bytes().all(|b| b.is_ascii_digit()) {
                    let digits = word.bytes().map(|b| u32::from(b - b'0'));
                    let n = digits.fold(0u32, |n, d| n.wrapping_mul(10).wrapping_add(d));
                    return Some(Value::Number(n as i32));
                }
                Some(Value::Word(word.to_string()))
            }
        }
    }
}

fn arithmetic(op: &str, left: Value, right: Value) -> Option<Value> {
    let (a, b) = match (&left, &right) {
        (Value::Number(a), Value::Number(b)) => (*a, *b),
        (Value::Quoted(_), Value::Quoted(_)) => return Some(left),
        _ => return None,
    };
    Some(Value::Number(match op {
        "+" => a.wrapping_add(b),
        "-" => a.wrapping_sub(b),
        "*" => a.wrapping_mul(b),
        // WP divides without a sign.
        "/" => (a as u32).checked_div(b as u32)? as i32,
        _ => (a as u32).checked_rem(b as u32)? as i32,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions_give_the_values_of_wp() {
        for (text, value) in [
            ("017", 17),
            ("10-3-2", 5),
            ("2+3*4", 14),
            ("(1+2)*3", 9),
            ("7>3", -1),
            ("7<3", 0),
            ("!0", -1),
            ("1&0", 0),
            ("\"x\"=\"x\"", -1),
            ("\"A\"=\"a\"", 0),
            ("Rome=Rome", -1),
            ("Rome=Paris", 0),
            ("\"5\"=5", 0),
            ("5 + 6", 11),
            ("+1", 1),
            ("-7/2", 2_147_483_644),
            ("4000000000", -294_967_296),
        ] {
            assert_eq!(evaluate(text), Some(Value::Number(value)), "{text}");
        }
        for text in ["", "a\"=\"a", "2.5+1", "x+1", "a b +1", "1+", "(1", "5/0"] {
            assert_eq!(evaluate(text), None, "{text}");
        }
        assert_eq!(evaluate("\"a\"+\"b\""), Some(Value::Quoted("a".into())));
        assert_eq!(evaluate(&"(".repeat(100_000)), None);
        assert_eq!(evaluate(&"-".repeat(100_000)), None);
    }
}
