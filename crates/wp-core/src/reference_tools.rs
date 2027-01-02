//! What the bars and dialogs of Tools > Reference work on: the definitions of lists, tables of
//! contents, indexes and tables of authorities, the names in use, and the concordance of an
//! index. The codes are in `docs/re/26-native-refs.md` and `docs/re/40-tools-menu.md`.

use std::path::{Path, PathBuf};

use crate::codes::{DefList, DefToa, RawVariableFunction, TocPageFormat, Token};
use crate::document::Document;
use crate::refs::{
    definition_options, name_bytes, take_name, DefinitionOptions, RefCode, RefDefinition, PACKET_REF_DEFINITION,
    PACKET_TOA_ENTRY,
};
use crate::wpd::{WpdPrefix, FORMAT_PARTS, FORMAT_TOTAL_PAGES};

/// A definition with its options, and the packet it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredDefinition {
    pub pid: u16,
    pub definition: RefDefinition,
    pub options: DefinitionOptions,
}

/// A full form of a table of authorities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullForm {
    /// Place of its code.
    pub at: usize,
    pub short_form: String,
    pub section: String,
}

/// How the numbers are named in a page number format that a person types.
const FORMAT_NAMES: [(&str, char); 5] = [
    ("[Pg #]", '\u{F920}'),
    ("[SPg #]", FORMAT_PARTS[0]),
    ("[Chp #]", FORMAT_PARTS[1]),
    ("[Vol #]", FORMAT_PARTS[2]),
    ("[Tot Pages #]", FORMAT_TOTAL_PAGES[0]),
];

/// A page number format as a file has it, from one with names as `[Pg #]`.
pub fn page_format_from_names(text: &str) -> String {
    FORMAT_NAMES.iter().fold(text.to_string(), |t, (name, mark)| t.replace(name, &mark.to_string()))
}

/// The opposite of [`page_format_from_names`].
pub fn page_format_with_names(format: &str) -> String {
    FORMAT_NAMES.iter().fold(format.replace(FORMAT_TOTAL_PAGES[1], "[Tot Pages #]"), |t, (name, mark)| {
        t.replace(*mark, name)
    })
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn definition_name(def: &RefDefinition) -> Option<(u8, &str)> {
    match def {
        RefDefinition::List(d) => Some((1, &d.name)),
        RefDefinition::Toa(d) => Some((3, &d.section)),
        _ => None,
    }
}

impl Document {
    /// Every definition of a list or of a section of a table of authorities, whether a code of the
    /// text uses it or not, as WP's Define dialogs show them.
    pub fn named_definitions(&self) -> Vec<StoredDefinition> {
        let Some(prefix) = self.wpd_prefix() else { return Vec::new() };
        let mut out: Vec<StoredDefinition> = Vec::new();
        for pid in prefix.packets.iter().filter(|p| p.packet_type == PACKET_REF_DEFINITION).map(|p| p.id) {
            let Some(found) = stored(prefix, pid) else { continue };
            let Some(name) = definition_name(&found.definition) else { continue };
            let known = |d: &StoredDefinition| {
                definition_name(&d.definition).is_some_and(|n| n.0 == name.0 && same_name(n.1, name.1))
            };
            if !out.iter().any(known) {
                out.push(found);
            }
        }
        out.sort_by_key(|d| definition_name(&d.definition).map(|n| n.1.to_lowercase()));
        out
    }

    /// The definition that the code at `at` names.
    pub fn definition_at(&self, at: usize) -> Option<StoredDefinition> {
        let token = self.tokens().get(at)?;
        let Token::RawVariable(rv) = &*token else { return None };
        if (rv.group, rv.subgroup) != (0xD3, 0x16) {
            return None;
        }
        stored(self.wpd_prefix()?, *rv.prefix_ids().first()?)
    }

    fn named_packet(&self, def: &RefDefinition) -> Option<u16> {
        let (kind, name) = definition_name(def)?;
        let same = |d: &StoredDefinition| {
            definition_name(&d.definition).is_some_and(|n| n.0 == kind && same_name(n.1, name))
        };
        self.named_definitions().into_iter().find(same).map(|d| d.pid)
    }

    /// Store a definition without a code in the text. One of the same name takes the new settings.
    pub fn store_definition(&mut self, def: &RefDefinition, options: &DefinitionOptions) -> u16 {
        let old = self.named_packet(def);
        self.change_definition(old, def, options)
    }

    /// Give the definition in packet `old` other settings (also another name), or store a new one.
    pub fn change_definition(&mut self, old: Option<u16>, def: &RefDefinition, options: &DefinitionOptions) -> u16 {
        let prefix = self.wpd_prefix_for_edit();
        let (_, pid) = prefix.definition_with(def, options, old);
        self.note_prefix_mutated();
        pid
    }

    /// Put a definition into the text at the cursor, with WP's note in the place of its text.
    pub fn insert_definition_with(&mut self, def: &RefDefinition, options: &DefinitionOptions) {
        let old = self.named_packet(def);
        let prefix = self.wpd_prefix_for_edit();
        let (kind, pid) = prefix.definition_with(def, options, old);
        // WP puts it at the start of the paragraph; the cursor stays at its text.
        let after = self.tokens().len() - self.cursor();
        // Behind the definitions that are there: they are written in the order of their codes.
        let is_definition = |i: &usize| matches!(&self.tokens()[*i], Token::RawVariable(rv) if (rv.group, rv.subgroup) == (0xD3, 0x16));
        let start = (self.paragraph_start()..self.cursor()).find(|i| !is_definition(i)).unwrap_or(self.cursor());
        self.set_cursor(start);
        self.insert_definition_code(def, WpdPrefix::definition_code(kind, pid), false);
        self.set_cursor(self.tokens().len() - after);
    }

    /// Start of the paragraph of the cursor, behind codes of the page.
    fn paragraph_start(&self) -> usize {
        let min = self.min_cursor();
        let at = self.cursor();
        (min..at).rev().find(|&i| self.tokens()[i].is_paragraph_end()).map_or(min, |i| i + 1)
    }

    /// Whether a code of the text uses packet `pid`.
    fn uses_packet(&self, pid: u16) -> bool {
        self.tokens().iter().any(|t| match t {
            Token::RawVariable(rv) if (rv.group, rv.subgroup) == (0xD3, 0x16) => rv.prefix_ids().contains(&pid),
            _ => false,
        })
    }

    /// Remove the stored definition `def`; `false` if a code of the text uses it.
    pub fn delete_definition(&mut self, def: &RefDefinition) -> bool {
        let Some(pid) = self.named_packet(def) else { return true };
        if self.uses_packet(pid) {
            return false;
        }
        let prefix = self.wpd_prefix_for_edit();
        if let Some(p) = prefix.packets.iter_mut().find(|p| p.id == pid) {
            // An empty slot, as WP leaves behind: numbers of packets must not change.
            (p.packet_type, p.flags) = (0, 0);
            p.data.clear();
        }
        self.note_prefix_mutated();
        true
    }

    /// Take the lists (`0xD3 0x16` kind 1) or sections (kind 3) of another document over; the
    /// names that came.
    pub fn retrieve_definitions(&mut self, from: &Document, authorities: bool) -> Vec<String> {
        let mut names = Vec::new();
        for d in from.named_definitions() {
            if matches!(d.definition, RefDefinition::Toa(_)) != authorities {
                continue;
            }
            self.store_definition(&d.definition, &d.options);
            names.extend(definition_name(&d.definition).map(|n| n.1.to_string()));
        }
        names
    }

    /// Meaning of each reference code of the text with its place.
    fn ref_codes(&self) -> impl Iterator<Item = (usize, RefCode)> + '_ {
        self.tokens().iter().enumerate().filter_map(|(i, t)| match t {
            Token::RawVariable(rv) => Some((i, self.ref_code(rv)?)),
            _ => None,
        })
    }

    /// Names of the lists that marks or definitions use, in order.
    pub fn list_names(&self) -> Vec<String> {
        let defined = self.named_definitions().into_iter().filter_map(|d| match d.definition {
            RefDefinition::List(d) => Some(d.name),
            _ => None,
        });
        let marked = self.ref_codes().filter_map(|(_, c)| match c {
            RefCode::ListMark(name) => Some(name),
            _ => None,
        });
        sorted_names(defined.chain(marked))
    }

    /// Headings of the index marks, each with its subheadings.
    pub fn index_headings(&self) -> Vec<(String, Vec<String>)> {
        let marks: Vec<(String, String)> = self
            .ref_codes()
            .filter_map(|(_, c)| match c {
                RefCode::IndexMark { heading, subheading } => Some((heading, subheading)),
                _ => None,
            })
            .collect();
        let names = sorted_names(marks.iter().map(|m| m.0.clone()));
        let subs = |h: &String| sorted_names(marks.iter().filter(|m| same_name(&m.0, h)).map(|m| m.1.clone()));
        names.into_iter().map(|h| (subs(&h), h)).map(|(s, h)| (h, s)).collect()
    }

    /// Names of the targets of cross-references, used or only referred to.
    pub fn target_names(&self) -> Vec<String> {
        sorted_names(self.ref_codes().filter_map(|(_, c)| match c {
            RefCode::Target(name) | RefCode::CrossRef(_, name) => Some(name),
            _ => None,
        }))
    }

    /// Names of the counters of the document.
    pub fn counter_names(&self) -> Vec<String> {
        sorted_names(self.wpd_prefix().iter().flat_map(|p| &p.packets).filter_map(|p| Some(p.parse_counter_data()?.name)))
    }

    /// The full forms of the tables of authorities.
    pub fn full_forms(&self) -> Vec<FullForm> {
        let mut out: Vec<FullForm> = self
            .ref_codes()
            .filter_map(|(at, c)| match c {
                RefCode::ToaFull { section, short_form, .. } => Some(FullForm { at, short_form, section }),
                _ => None,
            })
            .collect();
        out.sort_by_key(|f| f.short_form.to_lowercase());
        out
    }

    /// Names of the sections of tables of authorities.
    pub fn section_names(&self) -> Vec<String> {
        let defined = self.named_definitions().into_iter().filter_map(|d| match d.definition {
            RefDefinition::Toa(d) => Some(d.section),
            _ => None,
        });
        sorted_names(defined.chain(self.full_forms().into_iter().map(|f| f.section)))
    }

    /// Give the full form whose code is at `at` another short form and section.
    pub fn rename_full_form(&mut self, at: usize, short_form: &str, section: &str) -> bool {
        let pid = match self.tokens().get(at).as_deref() {
            Some(Token::RawVariable(rv)) if (rv.group, rv.subgroup) == (0xD4, 0x07) => rv.prefix_ids().first().copied(),
            _ => None,
        };
        let Some(pid) = pid else { return false };
        let full = |p: &&mut crate::wpd::PrefixPacket| p.id == pid && p.packet_type == PACKET_TOA_ENTRY && p.child_ids().is_some();
        let Some(p) = self.wpd_prefix_for_edit().packets.iter_mut().find(full) else { return false };
        p.data.truncate(4);
        p.data.extend(name_bytes(short_form));
        p.data.extend(name_bytes(section));
        self.note_prefix_mutated();
        true
    }
}

fn stored(prefix: &WpdPrefix, pid: u16) -> Option<StoredDefinition> {
    let code = WpdPrefix::definition_code(0, pid);
    let Token::RawVariable(rv) = code else { return None };
    let Some(RefCode::Define(definition)) = crate::refs::decode(Some(prefix), &rv) else { return None };
    Some(StoredDefinition { pid, definition, options: definition_options(prefix, pid)? })
}

fn sorted_names(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names.filter(|n| !n.trim().is_empty()) {
        if !out.iter().any(|n| same_name(n, &name)) {
            out.push(name);
        }
    }
    out.sort_by_key(|n| n.to_lowercase());
    out
}

impl StoredDefinition {
    /// A list as WP's Create List dialog starts.
    pub fn new_list() -> Self {
        let definition = RefDefinition::List(DefList { name: String::new(), format: TocPageFormat::FlushRightDotLeader });
        Self { pid: 0, definition, options: DefinitionOptions::default() }
    }

    /// A section as WP's Create Table of Authorities dialog starts.
    pub fn new_section() -> Self {
        let definition = RefDefinition::Toa(DefToa { section: String::new(), ..DefToa::default() });
        Self { pid: 0, definition, options: DefinitionOptions::default() }
    }

    pub fn name(&self) -> &str {
        definition_name(&self.definition).map_or("", |n| n.1)
    }
}

// ---- Concordance ----

/// A word or phrase to look up, and the index entry it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConcordanceEntry {
    phrase: Vec<char>,
    /// Heading and subheading of the index mark beside the phrase; without one the phrase itself.
    mark: Option<(String, String)>,
    /// The phrase as the concordance has it: what the index shows.
    pub(crate) text: String,
}

/// The entries of a concordance document: one in each paragraph. Of several index marks in a
/// paragraph WP uses the last.
pub(crate) fn concordance_entries(doc: &Document) -> Vec<ConcordanceEntry> {
    let mut out = Vec::new();
    let (mut text, mut mark) = (String::new(), None);
    let mut deleted = false;
    let mut close = |text: &mut String, mark: &mut Option<(String, String)>| {
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        text.clear();
        let mark = mark.take();
        if !words.is_empty() {
            out.push(ConcordanceEntry { phrase: words.chars().map(fold).collect(), mark, text: words });
        }
    };
    for token in doc.tokens().iter() {
        match token {
            Token::RawFixed { code: 0xF1, payload } => match payload.first() {
                Some(0) => deleted = true,
                Some(1) => deleted = false,
                _ => {}
            },
            _ if deleted => {}
            t if t.is_paragraph_end() => close(&mut text, &mut mark),
            t => match t {
                Token::RawVariable(rv) if doc.ref_code(rv).is_some() => {
                    if let Some(RefCode::IndexMark { heading, subheading }) = doc.ref_code(rv) {
                        mark = Some((heading, subheading));
                    }
                }
                t => text.extend(t.to_plain_text()),
            },
        }
    }
    close(&mut text, &mut mark);
    out
}

/// A letter as WP compares it: capitals count as small letters, and the two apostrophes are one.
fn fold(c: char) -> char {
    match c {
        '\u{2019}' => '\'',
        '\u{A0}' => ' ',
        c => c.to_lowercase().next().unwrap_or(c),
    }
}

/// Whether `c` belongs to a word: WP finds `zebra` in `zebra-crossing` and `(zebra)`, and not in
/// `zebra's` or `zebras`.
fn in_word(c: char) -> bool {
    c.is_alphanumeric() || c == '\''
}

/// WP's own mark for a word of the concordance, `0xD4 0x14`: heading and subheading in the code
/// itself. Reveal Codes does not show it.
pub(crate) fn concordance_mark(heading: &str, subheading: &str) -> Token {
    let mut nd = name_bytes(heading);
    nd.extend(name_bytes(subheading));
    let mut body = vec![0];
    body.extend_from_slice(&(nd.len() as u16).to_le_bytes());
    body.extend(nd);
    Token::RawVariable(RawVariableFunction::new(0xD4, 0x14, body))
}

pub(crate) fn read_concordance_mark(rv: &RawVariableFunction) -> Option<(String, String)> {
    if (rv.group, rv.subgroup) != (0xD4, 0x14) {
        return None;
    }
    let mut nd = rv.non_deletable_and_deletable()?.0;
    Some((take_name(&mut nd), take_name(&mut nd)))
}

/// `body` without the marks of an earlier concordance and with those of `entries`.
pub(crate) fn mark_concordance(body: &[Token], entries: &[ConcordanceEntry]) -> Vec<Token> {
    // The letters of the text, each with its token. Codes between them do not matter; text of
    // notes, generated text and text that WP keeps for Undo is left out.
    let mut text: Vec<(char, usize, char)> = Vec::new();
    let (mut deleted, mut generated, mut note) = (false, 0usize, None);
    for (i, token) in body.iter().enumerate() {
        match token {
            Token::RawFixed { code: 0xF1, payload } => {
                match payload.first() {
                    Some(0) => deleted = true,
                    Some(1) => deleted = false,
                    _ => {}
                }
                continue;
            }
            Token::RawVariable(rv) => {
                if note.is_some() {
                    if note == Some((rv.group, rv.subgroup)) {
                        note = None;
                    }
                    continue;
                }
                if rv.note_on().is_some() {
                    note = Some((rv.group, rv.subgroup + 1));
                } else if rv.is_gen_txt_begin() {
                    generated += 1;
                } else if rv.is_gen_txt_end() {
                    generated = generated.saturating_sub(1);
                }
            }
            _ => {}
        }
        if deleted || generated > 0 || note.is_some() {
            continue;
        }
        let typed = token.typed();
        let end = typed.is_paragraph_end().then_some('\n');
        if let Some(c) = end.or_else(|| typed.to_plain_text()) {
            // Two spaces in the text are one for a phrase.
            if !(c == ' ' && text.last().is_some_and(|t| t.0 == ' ')) {
                text.push((fold(c), i, c));
            }
        }
    }
    // Where each first letter occurs, so that a long concordance does not go over the text again
    // and again.
    let mut starts: std::collections::HashMap<char, Vec<usize>> = Default::default();
    for (k, t) in text.iter().enumerate() {
        if k == 0 || !in_word(text[k - 1].0) || !in_word(t.0) {
            starts.entry(t.0).or_default().push(k);
        }
    }
    let mut marks: Vec<(usize, usize, Token)> = Vec::new();
    for (n, entry) in entries.iter().enumerate() {
        let Some(first) = entry.phrase.first() else { continue };
        for &k in starts.get(first).into_iter().flatten() {
            let end = k + entry.phrase.len();
            let Some(found) = text.get(k..end) else { continue };
            let inside = |c: Option<&(char, usize, char)>| c.is_some_and(|c| in_word(c.0));
            if !found.iter().map(|t| &t.0).eq(&entry.phrase) || in_word(found[found.len() - 1].0) && inside(text.get(end)) {
                continue;
            }
            let words: String = found.iter().map(|t| t.2).collect();
            let (heading, sub) = entry.mark.clone().unwrap_or((words, String::new()));
            marks.push((found[found.len() - 1].1, n, concordance_mark(&heading, &sub)));
        }
    }
    marks.sort_by_key(|m| (m.0, m.1));
    let mut marks = marks.into_iter().peekable();
    let mut out = Vec::with_capacity(body.len() + marks.len());
    for (i, token) in body.iter().enumerate() {
        if !matches!(token, Token::RawVariable(rv) if (rv.group, rv.subgroup) == (0xD4, 0x14)) {
            out.push(token.clone());
        }
        while let Some(m) = marks.next_if(|m| m.0 == i) {
            out.push(m.2);
        }
    }
    out
}

/// The file of a concordance: its path, or the same name beside the document.
pub(crate) fn concordance_file(path: &str, base_dir: Option<&Path>) -> Option<PathBuf> {
    let given = Path::new(path.trim());
    if given.as_os_str().is_empty() {
        return None;
    }
    let beside = base_dir.map(|dir| dir.join(given));
    beside.into_iter().chain([given.to_path_buf()]).find(|p| p.is_file())
}
