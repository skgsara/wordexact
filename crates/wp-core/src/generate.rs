//! Clean-room WordPerfect 8.1 Generated Lists (TOC, Index, TOA, Cross-References)
//! and Master/Subdocument Expand & Condense engine.
//!
//! Strictly deterministic integer logic with zero GUI, FreeType, or OS dependencies.

use crate::codes::{
    Attribute, CrossRefKind, PageNumberMethod, RawVariableFunction, TocPageFormat, Token,
};
use crate::document::Document;
use crate::layout::{
    collect_layout_index, FontMetricsProvider, LayoutIndexData, LayoutOptions, ListIndexEntry,
};
use crate::refs::{generated_entry, RefCode, RefDefinition};
use crate::wpd::{StyleDefinition, WpdError, WpdPrefix};
use serde::{Deserialize, Serialize};
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const MAX_GENERATE_PASSES: usize = 4;
const MAX_SUBDOC_DEPTH: usize = 8;

/// Summary returned by `generate_document()`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenerateReport {
    pub passes: usize,
    pub toc_entries: usize,
    pub index_entries: usize,
    pub toa_entries: usize,
    pub list_entries: usize,
    pub xrefs_resolved: usize,
    pub xrefs_unresolved: usize,
}

/// Summary returned by `expand_master_document()` / `condense_master_document()`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MasterDocReport {
    pub subdocs_processed: usize,
    pub saved_paths: Vec<String>,
    pub missing_paths: Vec<String>,
    /// Those of `missing_paths` whose file was changed by something else since it was expanded.
    #[serde(default)]
    pub changed_paths: Vec<String>,
    /// Those of `missing_paths` whose expanded text is not what their file holds, when condensing
    /// was not to save it.
    #[serde(default)]
    pub unsaved_paths: Vec<String>,
    /// For condensing: why each of `missing_paths` was left expanded.
    #[serde(default)]
    pub problems: Vec<String>,
}

impl MasterDocReport {
    fn leave_expanded(&mut self, path: &str, why: &str) {
        self.missing_paths.push(path.to_string());
        self.problems.push(format!("{path}: {why}"));
    }
}

fn file_digest(bytes: &[u8]) -> String {
    crate::sha256_hex(bytes)[..16].to_string()
}

/// Digests of the subdocument files whose text a document holds expanded, as they were when they
/// were read; `None` if the copies come from different versions. WP's codes have no place for
/// this, so it lasts only as long as the document is open
/// (see [`note_subdocument_files`]).
pub(crate) type SubdocDigests = BTreeMap<PathBuf, Option<String>>;

fn note_digest(digests: &mut SubdocDigests, file: PathBuf, digest: String) {
    match digests.entry(file) {
        Entry::Vacant(e) => drop(e.insert(Some(digest))),
        Entry::Occupied(mut e) if *e.get() != Some(digest) => drop(e.insert(None)),
        Entry::Occupied(_) => {}
    }
}

/// The same for all paths to one file.
fn file_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Collapse sorted distinct page numbers as WP does: only three or more in a row become a range
/// (`{1,2,3,5,8,9}` -> `"1-3, 5, 8, 9"`).
pub fn collapse_page_ranges(pages: &BTreeSet<u32>) -> String {
    let pages = pages.iter().map(|&p| (p, PageNumberMethod::Arabic)).collect();
    page_list(&pages, true)
}

/// Pages of an entry in document order, with the way each page writes its number.
type Pages = Vec<(u32, PageNumberMethod)>;

fn add_page(pages: &mut Pages, page: u32, method: PageNumberMethod) {
    if !pages.contains(&(page, method)) {
        pages.push((page, method));
    }
}

fn page_list(pages: &Pages, combine: bool) -> String {
    let mut parts = Vec::new();
    let mut rest = &pages[..];
    while let Some(&(first, method)) = rest.first() {
        let run = rest
            .iter()
            .enumerate()
            .take_while(|&(i, p)| *p == (first.saturating_add(i as u32), method))
            .count();
        let take = if combine && run >= 3 { run } else { 1 };
        let number = |p: &(u32, PageNumberMethod)| p.1.format_number(p.0);
        parts.push(match take {
            1 => number(&rest[0]),
            _ => format!("{}-{}", number(&rest[0]), number(&rest[take - 1])),
        });
        rest = &rest[take..];
    }
    parts.join(", ")
}

/// Place of one character in WP's sorted lists: class, letter or number, other letter, capital.
type SortWeight = (u8, u32, u8, bool);

/// Order of WP's sorted lists: space, punctuation in WP's own order, digits, Greek and other
/// scripts, Latin letters without their accents, and then the other symbols by WP number.
fn sort_key(text: &str) -> Vec<SortWeight> {
    const PUNCTUATION: &str = " .,:;!?\"'`(){}$\u{a2}\u{a3}\u{a5}+-*/^<=>%#&@\\_|~";
    let weigh = |c: char| {
        if let Some(at) = PUNCTUATION.find(c) {
            return (0, at as u32, 0, false);
        }
        if c.is_ascii_digit() {
            return (1, u32::from(c), 0, false);
        }
        let (base, other) = base_letter(c);
        if base.is_ascii_alphabetic() {
            return (3, u32::from(base.to_ascii_lowercase()), other, c.is_uppercase());
        }
        let symbol = match crate::unicode_to_wp_extended_char(c) {
            Some((set, n)) => u32::from(set) << 8 | u32::from(n),
            None => 0x1_0000 + u32::from(c),
        };
        match c.is_alphabetic() {
            true => (2, c.to_lowercase().next().map_or(0, u32::from), 0, c.is_uppercase()),
            false => (4, if c.is_ascii() { 0 } else { symbol }, 0, c == ']'),
        }
    };
    text.chars().map(weigh).collect()
}

/// Key of an index heading: WP lists headings that differ only in case or accents once.
fn index_key(text: &str) -> Vec<SortWeight> {
    let mut key = sort_key(text);
    key.iter_mut().filter(|w| w.0 != 4).for_each(|w| w.3 = false);
    key
}

/// Letter that WP sorts `c` with, and 1 for a letter of its own that comes after that one.
fn base_letter(c: char) -> (char, u8) {
    const ACCENTED: [(char, &str); 19] = [
        ('a', "àáâãäåāăą"),
        ('c', "çćĉċč"),
        ('d', "ďđ"),
        ('e', "èéêëēĕėęě"),
        ('g', "ĝğġģ"),
        ('h', "ĥħ"),
        ('i', "ìíîïĩīĭįı"),
        ('j', "ĵ"),
        ('k', "ķ"),
        ('l', "ĺļľŀł"),
        ('n', "ńņň"),
        ('o', "òóôõöøōŏő"),
        ('r', "ŕŗř"),
        ('s', "ßśŝşš"),
        ('t', "ţťŧ"),
        ('u', "ùúûüũūŭůűų"),
        ('w', "ŵ"),
        ('y', "ýÿŷ"),
        ('z', "źżž"),
    ];
    let lower = c.to_lowercase().next().unwrap_or(c);
    match lower {
        'æ' => ('a', 1),
        'ð' => ('d', 1),
        'ñ' => ('n', 1),
        'œ' => ('o', 1),
        'þ' => ('z', 1),
        _ => match ACCENTED.iter().find(|(_, set)| set.contains(lower)) {
            Some(&(base, _)) => (base, 0),
            None => (c, 0),
        },
    }
}

/// End of the deleted text that WP keeps for its Undo from token `start` (`0xF1 0x00` to
/// `0xF1 0x01`). Its codes do not count.
fn deleted_text_end(tokens: &[Token], start: usize) -> Option<usize> {
    let mark = |t: &Token| match t {
        Token::RawFixed { code: 0xF1, payload } => payload.first().copied(),
        _ => None,
    };
    if mark(tokens.get(start)?) != Some(0) {
        return None;
    }
    let end = tokens[start..].iter().position(|t| mark(t) == Some(1));
    Some(end.map_or(tokens.len(), |end| start + end + 1))
}

fn text_tokens(text: &str) -> Vec<Token> {
    text.chars().map(Token::Char).collect()
}

/// Text of a marked range as WP copies it: with its attributes, without notes and other codes.
fn entry_text(marked: &[Token]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut open = Vec::new();
    let mut hidden_until = None;
    for tok in marked {
        if let Token::RawVariable(rv) = tok {
            if hidden_until == Some((rv.group, rv.subgroup)) {
                hidden_until = None;
                continue;
            } else if hidden_until.is_none() && rv.note_on().is_some() {
                hidden_until = Some((rv.group, rv.subgroup + 1));
                continue;
            }
        }
        if hidden_until.is_some() {
            continue;
        }
        let tok = &*tok.typed();
        match tok {
            Token::RawVariable(rv) if rv.group == 0xE0 => {
                let is_indent = rv.subgroup == 0x30;
                out.push(if is_indent { tok.clone() } else { Token::Tab });
                continue;
            }
            Token::AttrOn(attr) => {
                open.push(*attr);
                out.push(tok.clone());
                continue;
            }
            Token::AttrOff(attr) => {
                if let Some(at) = open.iter().rposition(|a| a == attr) {
                    open.remove(at);
                    out.push(tok.clone());
                }
                continue;
            }
            _ => {}
        }
        match tok.to_plain_text() {
            Some(_) if tok.is_line_break() => {
                if !matches!(out.last(), None | Some(Token::Char(' '))) {
                    out.push(Token::Char(' '));
                }
            }
            Some(_) => out.push(tok.clone()),
            None => {}
        }
    }
    out.extend(open.into_iter().rev().map(Token::AttrOff));
    out
}

fn plain(tokens: &[Token]) -> String {
    tokens.iter().filter_map(Token::to_plain_text).collect()
}

/// The text WP generates for `def`, and how many entries it has. `styles` are those of the
/// definition's packet, one for each level.
fn build_definition(
    def: &RefDefinition,
    styles: &[Option<StyleDefinition>],
    index: &LayoutIndexData,
) -> (Vec<Token>, usize) {
    let style = |level: usize| styles.get(level).and_then(Option::as_ref);
    let mut out = Vec::new();
    let mut count = 0usize;
    let mut push = |level: usize, text: Vec<Token>, format: TocPageFormat, pages: &str| {
        out.extend(generated_entry(style(level), text, format, pages));
        count += 1;
    };
    match def {
        RefDefinition::Toc(def) => {
            for entry in index.toc_entries.iter().filter(|e| e.level <= def.num_levels) {
                let level = usize::from(entry.level.clamp(1, 5)) - 1;
                let page = entry.page_method.format_number(entry.page_number);
                push(level, entry_text(&entry.text), def.formats[level], &page);
            }
        }
        RefDefinition::List(def) => {
            let same = |e: &&ListIndexEntry| e.list.eq_ignore_ascii_case(&def.name);
            for entry in index.list_entries.iter().filter(same) {
                let page = entry.page_method.format_number(entry.page_number);
                push(0, entry_text(&entry.text), def.format, &page);
            }
        }
        RefDefinition::Index { format, combine } => {
            type Entry = (String, Pages);
            type Heading = (String, Pages, BTreeMap<Vec<SortWeight>, Entry>);
            let mut headings: BTreeMap<Vec<SortWeight>, Heading> = BTreeMap::new();
            for e in index.index_entries.iter().filter(|e| !e.heading.trim().is_empty()) {
                let (heading, sub) = (e.heading.trim(), e.subheading.trim());
                let new = || (heading.to_string(), Pages::new(), BTreeMap::new());
                let slot = headings.entry(index_key(heading)).or_insert_with(new);
                let pages = if sub.is_empty() {
                    if slot.1.is_empty() {
                        slot.0 = heading.to_string();
                    }
                    &mut slot.1
                } else {
                    let new = || (sub.to_string(), Pages::new());
                    &mut slot.2.entry(index_key(sub)).or_insert_with(new).1
                };
                add_page(pages, e.page_number, e.page_method);
            }
            for (heading, pages, subs) in headings.into_values() {
                push(0, text_tokens(&heading), *format, &page_list(&pages, *combine));
                for (sub, pages) in subs.into_values() {
                    push(1, text_tokens(&sub), *format, &page_list(&pages, *combine));
                }
            }
        }
        RefDefinition::Toa(def) => {
            // Entries by short form; the full form decides the section.
            let mut entries: Vec<(String, Option<(&str, Vec<Token>)>, Pages)> = Vec::new();
            for e in &index.toa_entries {
                let short = match e.short_form.trim() {
                    "" => plain(&e.full_text).trim().to_string(),
                    short => short.to_string(),
                };
                let at = entries.iter().position(|(s, ..)| s.eq_ignore_ascii_case(&short));
                let at = at.unwrap_or_else(|| {
                    entries.push((short, None, Pages::new()));
                    entries.len() - 1
                });
                let entry = &mut entries[at];
                if let (None, Some(section)) = (&entry.1, &e.section) {
                    entry.1 = Some((section, toa_text(&e.full_text, def.underlining_allowed)));
                }
                add_page(&mut entry.2, e.page_number, e.page_method);
            }
            let mut listed: Vec<(Vec<Token>, Pages)> = entries
                .into_iter()
                .filter_map(|(short, full, pages)| match full {
                    Some((section, text)) => {
                        section.trim().eq_ignore_ascii_case(def.section.trim()).then_some((text, pages))
                    }
                    // WP lists a short form without full form in every section, with a star.
                    None => Some((text_tokens(&format!("*{short}")), pages)),
                })
                .collect();
            listed.sort_by_cached_key(|(text, _)| sort_key(&plain(text)));
            for (text, pages) in listed {
                push(0, text, def.format, &page_list(&pages, def.combine));
            }
        }
    }
    (out, count)
}

/// Full form of an authority with its attributes, on one line.
fn toa_text(full: &[Token], underlining: bool) -> Vec<Token> {
    full.iter()
        .filter(|t| match t {
            Token::AttrOn(Attribute::Underline) | Token::AttrOff(Attribute::Underline) => underlining,
            Token::AttrOn(_) | Token::AttrOff(_) => true,
            t => t.to_plain_text().is_some_and(|c| c != '\n'),
        })
        .cloned()
        .collect()
}

fn resolve_xref_value(kind: &CrossRefKind, target: &str, index: &LayoutIndexData) -> Option<String> {
    let val = index.targets.get(target)?;
    let s = match kind {
        CrossRefKind::Page => val.page_method.format_number(val.page),
        CrossRefKind::SecondaryPage => val.page.to_string(),
        CrossRefKind::Chapter => "1".to_string(),
        CrossRefKind::Volume => "1".to_string(),
        CrossRefKind::ParagraphNumber => {
            if val.paragraph_number.is_empty() {
                "?".to_string()
            } else {
                val.paragraph_number.clone()
            }
        }
        CrossRefKind::FootnoteNumber => val.footnote_number.to_string(),
        CrossRefKind::EndnoteNumber => val.endnote_number.to_string(),
        CrossRefKind::Counter(name) | CrossRefKind::Box(name) => val
            .counter_values
            .get(&crate::outline::counter_name(name))
            .cloned()
            .unwrap_or_else(|| "?".to_string()),
    };
    Some(s)
}

/// Regenerate all TOC, Index, Table of Authorities, and Cross-Reference fields in `doc`
/// using a fixed-point loop (up to 4 passes) until pagination and token stream stabilize.
pub fn generate_document(
    doc: &mut Document,
    metrics: &dyn FontMetricsProvider,
    options: &LayoutOptions,
) -> GenerateReport {
    let mut report = GenerateReport::default();
    doc.ensure_wpd_prefix_mut();

    let changes_text = |t: &Token| match t {
        Token::RawVariable(rv) => {
            rv.is_gen_txt_begin()
                || rv.is_gen_txt_end()
                || matches!(doc.ref_code(rv), Some(RefCode::CrossRef(..) | RefCode::Define(_)))
        }
        _ => false,
    };
    if !doc.tokens().iter().any(changes_text) {
        // Nothing to generate: no need to lay out a long document.
        report.passes = 1;
        return report;
    }

    for pass in 1..=MAX_GENERATE_PASSES {
        let min = doc.min_cursor();
        let prev_body: Vec<Token> = doc.tokens().iter_range(min..doc.tokens().len()).cloned().collect();
        let index = collect_layout_index(doc, metrics, options);

        let mut next_body = Vec::with_capacity(prev_body.len());
        let mut gen_depth = 0usize;
        // Place of the end code of the text just generated, until the old text has been passed.
        let mut generated: Option<usize> = None;
        let mut old_text = OpenAttributes::default();
        let mut i = 0usize;
        let mut toc_total = 0usize;
        let mut index_total = 0usize;
        let mut toa_total = 0usize;
        let mut list_total = 0usize;
        let mut xrefs_ok = 0usize;
        let mut xrefs_missing = 0usize;

        while i < prev_body.len() {
            if let Some(end) = deleted_text_end(&prev_body, i) {
                if gen_depth == 0 {
                    next_body.extend_from_slice(&prev_body[i..end]);
                }
                i = end;
                continue;
            }
            let tok = &prev_body[i];
            if let Token::RawVariable(rv) = tok {
                if rv.is_gen_txt_begin() {
                    gen_depth = gen_depth.saturating_add(1);
                    i += 1;
                    continue;
                }
                if rv.is_gen_txt_end() {
                    gen_depth = gen_depth.saturating_sub(1);
                    i += 1;
                    if let (0, Some(end)) = (gen_depth, generated) {
                        next_body[end] = tok.clone(); // the end code of the file itself
                    }
                    if gen_depth == 0 {
                        next_body.extend(std::mem::take(&mut old_text).0);
                    }
                    // WP leaves an empty line after the generated text.
                    let next = prev_body.get(i);
                    if gen_depth == 0 && generated.is_some() && next.is_some_and(|t| !t.is_line_break()) {
                        next_body.push(Token::HardReturn);
                    }
                    generated = None;
                    continue;
                }
                if gen_depth > 0 {
                    old_text.add(tok);
                    i += 1;
                    continue;
                }

                match doc.ref_code(rv) {
                    Some(RefCode::CrossRef(kind, target)) => {
                        // Replace the text between the two codes.
                        let ref_code = |t: &Token| match t {
                            Token::RawVariable(r) if r.group == 0xD5 => Some(r.subgroup),
                            _ => None,
                        };
                        let end = prev_body[i + 1..]
                            .iter()
                            .take_while(|t| !t.is_line_break())
                            .position(|t| ref_code(t).is_some())
                            .map(|n| n + 1)
                            .filter(|n| ref_code(&prev_body[i + n]) == Some(rv.subgroup + 1));
                        next_body.push(tok.clone());
                        let old = &prev_body[i + 1..i + end.unwrap_or(1).max(1)];
                        // Chapter and volume numbers other than 1 are only known to WP.
                        let keep = matches!(kind, CrossRefKind::Chapter | CrossRefKind::Volume)
                            && !matches!(plain(old).as_str(), "" | "?");
                        match resolve_xref_value(&kind, &target, &index).filter(|v| v != "?" && !keep) {
                            Some(v) => {
                                xrefs_ok += 1;
                                next_body.extend(text_tokens(&v));
                            }
                            // Numbers that this program does not work out stay as WP wrote them.
                            None if index.targets.contains_key(&target) && !old.is_empty() => {
                                xrefs_missing += 1;
                                next_body.extend_from_slice(old);
                            }
                            None => {
                                xrefs_missing += 1;
                                next_body.push(Token::Char('?'));
                            }
                        }
                        next_body.push(match end {
                            Some(end) => prev_body[i + end].clone(),
                            None => crate::refs::cross_ref_end(&kind),
                        });
                        i += end.unwrap_or(0) + 1;
                        continue;
                    }
                    Some(RefCode::Define(def)) => {
                        let prefix = doc.wpd_prefix().expect("ensured above");
                        let styles = crate::refs::definition_styles(prefix, rv);
                        let (text, n) = build_definition(&def, &styles, &index);
                        *match def {
                            RefDefinition::Toc(_) => &mut toc_total,
                            RefDefinition::List(_) => &mut list_total,
                            RefDefinition::Index { .. } => &mut index_total,
                            RefDefinition::Toa(_) => &mut toa_total,
                        } += n;
                        next_body.push(tok.clone());
                        next_body.push(crate::refs::generated_begin());
                        next_body.extend(text);
                        next_body.push(crate::refs::generated_end());
                        generated = Some(next_body.len() - 1);
                        i += 1;
                        continue;
                    }
                    _ => {}
                }
            } else if gen_depth > 0 {
                old_text.add(tok);
                i += 1;
                continue;
            }

            next_body.push(tok.clone());
            i += 1;
        }

        report = GenerateReport {
            passes: pass,
            toc_entries: toc_total,
            index_entries: index_total,
            toa_entries: toa_total,
            list_entries: list_total,
            xrefs_resolved: xrefs_ok,
            xrefs_unresolved: xrefs_missing,
        };

        if next_body == prev_body {
            break;
        }
        doc.replace_body_tokens_preserving_prefix(next_body);
    }

    report
}

/// Attribute codes of a text whose other half is outside it, without those of links.
#[derive(Default)]
struct OpenAttributes(Vec<Token>, crate::refs::LinkCodes);

impl OpenAttributes {
    fn add(&mut self, tok: &Token) {
        match tok {
            _ if self.1.holds(tok) => {}
            Token::AttrOn(_) => self.0.push(tok.clone()),
            Token::AttrOff(attr) => {
                match self.0.iter().rposition(|t| *t == Token::AttrOn(*attr)) {
                    Some(on) => drop(self.0.remove(on)),
                    None => self.0.push(tok.clone()),
                }
            }
            _ => {}
        }
    }
}

fn expand_tokens_recursive(
    prefix: &mut WpdPrefix,
    input: &[Token],
    base_dir: &Path,
    visited: &mut BTreeSet<PathBuf>,
    depth: usize,
    report: &mut MasterDocReport,
    digests: &mut SubdocDigests,
) -> Result<Vec<Token>, WpdError> {
    let mut out = Vec::with_capacity(input.len());
    let mut deleted_until = 0;
    for (i, tok) in input.iter().enumerate() {
        if let Some(end) = deleted_text_end(input, i) {
            deleted_until = deleted_until.max(end);
        }
        let code = match tok {
            Token::RawVariable(rv) if i >= deleted_until => crate::refs::decode(Some(prefix), rv),
            _ => None,
        };
        let Some(RefCode::Subdoc(rel_str)) = code else {
            out.push(tok.clone());
            continue;
        };
        if depth >= MAX_SUBDOC_DEPTH {
            report.missing_paths.push(rel_str.clone());
            out.push(tok.clone());
            continue;
        }
        let candidate = {
            let p = Path::new(&rel_str);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                base_dir.join(p)
            }
        };
        let canon = match fs::canonicalize(&candidate) {
            Ok(c) => c,
            Err(_) => {
                report.missing_paths.push(rel_str.clone());
                out.push(tok.clone());
                continue;
            }
        };
        if !visited.insert(canon.clone()) {
            report.missing_paths.push(rel_str.clone());
            out.push(tok.clone());
            continue;
        }
        let bytes = match fs::read(&canon) {
            Ok(b) => b,
            Err(_) => {
                visited.remove(&canon);
                report.missing_paths.push(rel_str.clone());
                out.push(tok.clone());
                continue;
            }
        };
        let child = Document::from_wpd_bytes(&bytes)?;
        let child_min = child.min_cursor();
        let mut child_body: Vec<Token> = child
            .tokens()
            .iter_range(child_min..child.tokens().len())
            .cloned()
            .collect();
        if let Some(child_prefix) = child.wpd_prefix() {
            prefix.clone_and_remap_from(child_prefix, &mut child_body);
        }
        let child_base = canon.parent().unwrap_or(base_dir);
        let expanded_child = expand_tokens_recursive(
            prefix, &child_body, child_base, visited, depth + 1, report, digests,
        )?;
        visited.remove(&canon);

        report.subdocs_processed += 1;
        note_digest(digests, canon, file_digest(&bytes));
        let [begin, end] = prefix.subdoc_text(&rel_str);
        out.push(begin);
        out.extend(expanded_child);
        out.push(end);
    }
    Ok(out)
}

/// Expand all `[Subdoc: path]` links inside `doc` relative to `base_dir`, recursively
/// remapping referenced prefix packets with canonical path cycle protection.
pub fn expand_master_document(
    doc: &mut Document,
    base_dir: &Path,
) -> Result<MasterDocReport, WpdError> {
    let min = doc.min_cursor();
    let body: Vec<Token> = doc.tokens().iter_range(min..doc.tokens().len()).cloned().collect();
    let has_links = body.iter().any(|t| {
        matches!(
            t,
            Token::RawVariable(rv) if (rv.group, rv.subgroup) == (0xD4, 0x09)
        )
    });
    let mut report = MasterDocReport::default();
    if !has_links {
        return Ok(report);
    }
    let mut prefix = doc.ensure_wpd_prefix_mut().clone();
    let mut visited = BTreeSet::new();
    let mut read = SubdocDigests::new();
    let new_body = expand_tokens_recursive(
        &mut prefix, &body, base_dir, &mut visited, 0, &mut report, &mut read,
    )?;
    if report.subdocs_processed > 0 {
        // What is known about copies that were expanded before still holds for them.
        let mut digests = SubdocDigests::new();
        for tok in &body {
            let Token::RawVariable(rv) = tok else { continue };
            if let Some(RefCode::SubdocBegin(path)) = doc.ref_code(rv) {
                let file = file_key(&base_dir.join(path));
                let known = doc.subdoc_digests.get(&file).cloned().flatten();
                digests.insert(file, known);
            }
        }
        for (file, digest) in read {
            match digest {
                Some(digest) => note_digest(&mut digests, file, digest),
                None => drop(digests.insert(file, None)),
            }
        }
        doc.subdoc_digests = digests;
        doc.replace_wpd_prefix_and_body(prefix, new_body);
    }
    Ok(report)
}

/// File contents for the expanded subdocument text `inner` of a master with prefix `master`.
///
/// The master holds only the text and the packets it refers to. Everything else in the
/// existing file at `dst` (Document Summary, initial style, printer, unknown packets, ...) is
/// kept. An existing file that is not a readable subdocument is an error: something else took
/// its place since it was expanded.
fn subdocument_file_bytes(
    master: Option<&WpdPrefix>,
    inner: &[Token],
    dst: &Path,
) -> io::Result<Vec<u8>> {
    let old = match fs::read(dst) {
        Ok(bytes) => Some(Document::from_wpd_bytes(&bytes).map_err(io::Error::other)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let (prefix, tokens) = match old.as_ref().and_then(|o| Some((o, o.wpd_prefix()?))) {
        Some((old, old_prefix)) => {
            let min = old.min_cursor();
            let old_body: Vec<Token> =
                old.tokens().iter_range(min..old.tokens().len()).cloned().collect();
            let mut prefix = old_prefix.clone();
            prefix.remove_packets_of_tokens(&old_body);
            let mut body = inner.to_vec();
            if let Some(master) = master {
                prefix.clone_and_remap_from(master, &mut body);
            }
            let mut tokens: Vec<Token> = old.tokens().iter_range(0..min).cloned().collect();
            tokens.extend(body);
            (prefix, tokens)
        }
        None => match master {
            Some(p) => p.extract_subset_for_tokens(inner),
            None => {
                let (p, mut os) = WpdPrefix::minimal_wp81();
                os.extend(inner.iter().cloned());
                (p, os)
            }
        },
    };
    let mut encoded = crate::wpd::encode_document_area(&tokens);
    // Offsets in the codes were those of the text in the master.
    crate::refs::store_begin_offsets(&mut encoded);
    Ok(prefix.serialize_with_doc_area(&encoded))
}

/// Whether expanding `path` now would give the expanded text `inner` of `doc`, so that the file
/// `dst` holds nothing that the master does not.
fn file_holds_same_text(doc: &Document, inner: &[Token], path: &str, base_dir: &Path, dst: &Path) -> bool {
    let Some(mut prefix) = doc.wpd_prefix().cloned() else { return false };
    let Some(link) = prefix.ref_code(&RefCode::Subdoc(path.to_string())) else { return false };
    let (mut visited, mut report) = (BTreeSet::new(), MasterDocReport::default());
    let expanded = expand_tokens_recursive(
        &mut prefix,
        &[link],
        base_dir,
        &mut visited,
        0,
        &mut report,
        &mut SubdocDigests::new(),
    );
    // Saving the master completed codes and calculated tables, so save and load both.
    let saved = |prefix: &WpdPrefix, inner: &[Token]| {
        let mut copy = doc.clone_shell_for_output();
        copy.replace_wpd_prefix_and_body(prefix.clone(), inner.to_vec());
        let copy = Document::from_wpd_bytes(&copy.to_wpd_bytes()).ok()?;
        let body: Vec<Token> =
            copy.tokens().iter_range(copy.min_cursor()..copy.tokens().len()).cloned().collect();
        subdocument_file_bytes(copy.wpd_prefix(), &body, dst).ok()
    };
    match (expanded.as_deref(), doc.wpd_prefix()) {
        (Ok([_, now @ .., _]), Some(master)) => {
            saved(&prefix, now).is_some_and(|now| Some(now) == saved(master, inner))
        }
        _ => false,
    }
}

/// To be called when a master document was opened from a file in `base_dir`: note which files of its
/// expanded subdocuments hold the text as it is in the master. Later, condensing can tell edits in
/// the master from changes of those files.
pub fn note_subdocument_files(doc: &mut Document, base_dir: &Path) {
    let min = doc.min_cursor();
    let body: Vec<Token> = doc.tokens().iter_range(min..doc.tokens().len()).cloned().collect();
    let mut digests = SubdocDigests::new();
    for (begin, end) in subdocument_ends(doc, &body) {
        let Token::RawVariable(code) = &body[begin] else { continue };
        let Some((_, path)) = subdocument_edge(doc, code) else { continue };
        let dst = base_dir.join(&path);
        let Ok(bytes) = fs::read(&dst) else { continue };
        if file_holds_same_text(doc, &body[begin + 1..end], &path, base_dir, &dst) {
            note_digest(&mut digests, file_key(&dst), file_digest(&bytes));
        } else {
            digests.insert(file_key(&dst), None);
        }
    }
    doc.subdoc_digests = digests;
}

/// Position of the `[Subdoc End]` for each `[Subdoc Begin]` in `body` that has one.
fn subdocument_ends(doc: &Document, body: &[Token]) -> BTreeMap<usize, usize> {
    let mut open: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut ends = BTreeMap::new();
    let mut i = 0usize;
    while i < body.len() {
        if let Some(end) = deleted_text_end(body, i) {
            i = end;
            continue;
        }
        if let Token::RawVariable(rv) = &body[i] {
            match subdocument_edge(doc, rv) {
                Some((true, path)) => open.entry(path).or_default().push(i),
                Some((false, path)) => {
                    let begin = open.get_mut(&path).and_then(Vec::pop);
                    ends.extend(begin.map(|begin| (begin, i)));
                }
                None => {}
            }
        }
        i += 1;
    }
    ends
}

/// Whether `code` begins or ends expanded text, and the path of its subdocument.
fn subdocument_edge(doc: &Document, code: &RawVariableFunction) -> Option<(bool, String)> {
    if (code.group, code.subgroup) != (0xD4, 0x0E) && (code.group, code.subgroup) != (0xD4, 0x0F) {
        return None;
    }
    Some((code.subgroup == 0x0E, crate::refs::subdoc_path(doc.wpd_prefix(), code)))
}

/// Condense expanded `[Subdoc Begin: path]..[Subdoc End: path]` blocks back into `[Subdoc: path]`,
/// optionally extracting and saving each subdocument's subset prefix and tokens to disk.
///
/// Text that cannot be saved, or whose end is not marked any more, stays expanded. Without
/// `save_subdocs` so does text that is not in its file as it is here.
pub fn condense_master_document(
    doc: &mut Document,
    base_dir: &Path,
    save_subdocs: bool,
) -> Result<MasterDocReport, WpdError> {
    let options = CondenseOptions { save_subdocs, ..Default::default() };
    condense_master_document_with(doc, base_dir, options)
}

/// What [`condense_master_document_with`] does with the expanded text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CondenseOptions {
    /// Write the expanded text to the files of the subdocuments.
    pub save_subdocs: bool,
    /// Also replace files that something else changed since they were expanded.
    pub overwrite_changed: bool,
    /// Without `save_subdocs`: give up text that is not in the files.
    pub discard_unsaved: bool,
}

/// `condense_master_document` with a decision about files and text that differ.
pub fn condense_master_document_with(
    doc: &mut Document,
    base_dir: &Path,
    options: CondenseOptions,
) -> Result<MasterDocReport, WpdError> {
    let CondenseOptions { save_subdocs, overwrite_changed, discard_unsaved } = options;
    struct Block {
        range: std::ops::Range<usize>,
        path: String,
    }
    /// The file of one or more blocks and what to write to it.
    struct Target {
        dst: PathBuf,
        bytes: Vec<u8>,
        problem: Option<String>,
    }

    let min = doc.min_cursor();
    let body: Vec<Token> = doc.tokens().iter_range(min..doc.tokens().len()).cloned().collect();
    let mut report = MasterDocReport::default();
    let ends = subdocument_ends(doc, &body);
    let mut blocks: Vec<Block> = Vec::new();
    let mut i = 0usize;
    while i < body.len() {
        if let Some(end) = deleted_text_end(&body, i) {
            i = end;
            continue;
        }
        if let Token::RawVariable(rv) = &body[i] {
            if let Some((true, path)) = subdocument_edge(doc, rv) {
                if let Some(&end) = ends.get(&i) {
                    blocks.push(Block { range: i..end + 1, path });
                    i = end;
                } else {
                    report.leave_expanded(&path, "the code that marks its end is missing");
                }
            }
        }
        i += 1;
    }

    // One file can be linked more than once, and then all its copies must agree.
    let mut targets: BTreeMap<PathBuf, Target> = BTreeMap::new();
    let mut target_keys: Vec<PathBuf> = Vec::new();
    for b in blocks.iter().filter(|_| save_subdocs) {
        let dst = base_dir.join(&b.path);
        let key = file_key(&dst);
        target_keys.push(key.clone());
        let inner = &body[b.range.start + 1..b.range.end - 1];
        let built = subdocument_file_bytes(doc.wpd_prefix(), inner, &dst);
        let (bytes, mut problem) = match built {
            Ok(bytes) => (bytes, None),
            Err(e) => (Vec::new(), Some(format!("cannot save it ({e})"))),
        };
        if problem.is_none() && !overwrite_changed {
            // The same check as for saving a document whose file changed since it was opened.
            let known = doc.subdoc_digests.get(&key).cloned().flatten();
            let changed = |d: Vec<u8>| match &known {
                _ if d == bytes => false,
                Some(digest) => *digest != file_digest(&d),
                // The master was closed since then: the file must hold the text as it is here.
                None => !file_holds_same_text(doc, inner, &b.path, base_dir, &dst),
            };
            if fs::read(&dst).is_ok_and(changed) {
                problem = Some("its file was changed by something else since it was expanded".into());
                if !report.changed_paths.contains(&b.path) {
                    report.changed_paths.push(b.path.clone());
                }
            }
        }
        match targets.entry(key) {
            Entry::Vacant(e) => {
                e.insert(Target { dst, bytes, problem });
            }
            Entry::Occupied(mut e) => {
                let first = e.get_mut();
                if first.problem.is_none() {
                    first.problem = problem.or_else(|| {
                        (first.bytes != bytes)
                            .then(|| "it is included more than once and the copies differ".into())
                    });
                }
            }
        }
    }
    let mut saved: BTreeSet<&PathBuf> = BTreeSet::new();

    let mut out = Vec::with_capacity(body.len());
    let mut pos = 0usize;
    for (n, b) in blocks.iter().enumerate() {
        out.extend_from_slice(&body[pos..b.range.start]);
        pos = b.range.end;
        if save_subdocs {
            let key = &target_keys[n];
            let target = targets.get_mut(key).expect("one target for each block");
            if target.problem.is_none() && saved.insert(key) {
                if let Some(parent) = target.dst.parent() {
                    if !parent.as_os_str().is_empty() && !parent.exists() {
                        let _ = fs::create_dir_all(parent);
                    }
                }
                match crate::atomic_file::atomic_write(&target.dst, &target.bytes) {
                    Ok(_) => {
                        report.saved_paths.push(b.path.clone());
                        // For Undo, which brings back the expanded text.
                        let digest = file_digest(&target.bytes);
                        doc.subdoc_digests.insert(file_key(&target.dst), Some(digest));
                    }
                    Err(e) => target.problem = Some(format!("cannot save it ({e})")),
                }
            }
            if let Some(why) = &target.problem {
                // The master holds the only copy of these edits: keep the text expanded.
                report.leave_expanded(&b.path, why);
                out.extend_from_slice(&body[b.range.clone()]);
                continue;
            }
        } else if !discard_unsaved {
            let inner = &body[b.range.start + 1..b.range.end - 1];
            let dst = base_dir.join(&b.path);
            if !file_holds_same_text(doc, inner, &b.path, base_dir, &dst) {
                let why = if dst.exists() {
                    "its text here differs from its file and was not to be saved"
                } else {
                    "its file does not exist and its text was not to be saved"
                };
                report.leave_expanded(&b.path, why);
                report.unsaved_paths.push(b.path.clone());
                out.extend_from_slice(&body[b.range.clone()]);
                continue;
            }
        }
        report.subdocs_processed += 1;
        let link = RefCode::Subdoc(b.path.clone());
        out.extend(doc.ensure_wpd_prefix_mut().ref_code(&link));
    }
    out.extend_from_slice(&body[pos..]);

    if report.subdocs_processed > 0 {
        doc.replace_body_tokens_preserving_prefix(out);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overwrite_options() -> CondenseOptions {
        CondenseOptions { save_subdocs: true, overwrite_changed: true, ..Default::default() }
    }

    /// Condensing without saving used to drop the edits, and the whole text of a subdocument
    /// whose file was gone.
    #[test]
    fn condense_without_saving_keeps_edited_text_expanded() {
        let dir = std::env::temp_dir().join(format!("wx_condense_unsaved_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut child = Document::new();
        child.insert_str("child text\n");
        fs::write(dir.join("a.wpd"), child.to_wpd_bytes()).unwrap();
        fs::write(dir.join("b.wpd"), child.to_wpd_bytes()).unwrap();
        let expanded = || {
            let mut master = Document::new();
            for name in ["a.wpd", "b.wpd"] {
                master.insert_subdoc_link(name);
                master.insert_str("between\n");
            }
            expand_master_document(&mut master, &dir).unwrap();
            master
        };
        let mut master = expanded();
        let rep = condense_master_document(&mut master, &dir, false).unwrap();
        assert_eq!((rep.subdocs_processed, rep.problems.len()), (2, 0));

        let edited = || {
            let mut master = expanded();
            let (at, _) = master.find_text("child", 0, crate::FindOptions::default()).unwrap();
            master.set_cursor(at);
            master.insert_str("EDITED ");
            master
        };
        let mut master = edited();
        let rep = condense_master_document(&mut master, &dir, false).unwrap();
        assert_eq!((rep.subdocs_processed, &rep.unsaved_paths[..]), (1, &["a.wpd".to_string()][..]));
        assert!(master.plain_text().contains("EDITED child text"));
        assert_eq!(master.plain_text().matches("child").count(), 1);

        let mut master = expanded();
        fs::remove_file(dir.join("b.wpd")).unwrap();
        let rep = condense_master_document(&mut master, &dir, false).unwrap();
        assert_eq!(rep.unsaved_paths, ["b.wpd"]);
        assert!(master.plain_text().contains("child text"));

        fs::write(dir.join("b.wpd"), child.to_wpd_bytes()).unwrap();
        let mut master = edited();
        let discard = CondenseOptions { discard_unsaved: true, ..Default::default() };
        let rep = condense_master_document_with(&mut master, &dir, discard).unwrap();
        assert_eq!((rep.subdocs_processed, rep.unsaved_paths.len()), (2, 0));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn condense_keeps_what_the_master_does_not_hold() {
        let dir = std::env::temp_dir().join(format!("wx_condense_keep_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("c.wpd");
        let mut child = Document::new();
        child.insert_str("Chapter ");
        child.insert_header_footer(
            crate::codes::HeaderFooterKind::HeaderA,
            crate::codes::HeaderFooterOccurrence::Every,
            &[Token::Char('H')],
        );
        child.set_document_summary(&crate::wpd::DocumentSummary {
            author: "Jane".to_string(),
            ..Default::default()
        });
        // Something this program knows nothing about.
        child.ensure_wpd_prefix_mut().append_packet(0, 0x7E, 1, vec![1, 2, 3]);
        fs::write(&path, child.to_wpd_bytes()).unwrap();

        let round = |edit: &str| {
            let mut master = Document::new();
            master.insert_subdoc_link("c.wpd");
            expand_master_document(&mut master, &dir).unwrap();
            if !edit.is_empty() {
                assert_eq!(master.replace_all("Chapter", edit, Default::default()), 1);
            }
            let rep = condense_master_document(&mut master, &dir, true).unwrap();
            assert_eq!(rep.saved_paths, ["c.wpd"]);
            fs::read(&path).unwrap()
        };
        let first = round("");
        let saved = Document::from_wpd_bytes(&first).unwrap();
        assert_eq!(saved.reveal_codes_string(), child.reveal_codes_string());
        let prefix = saved.wpd_prefix().unwrap();
        assert_eq!(prefix.document_summary().unwrap().author, "Jane");
        assert!(prefix.packets.iter().any(|p| p.packet_type == 0x7E && p.data == [1, 2, 3]));
        // Doing it again must not pile up copies of the packets the text uses.
        assert_eq!(round(""), first);
        let edited = Document::from_wpd_bytes(&round("Edited")).unwrap();
        assert!(edited.plain_text().starts_with("Edited"));
        assert!(edited.wpd_prefix().unwrap().document_summary().is_some());

        // Another kind of file took its place: leave it alone and keep the text expanded.
        let mut master = Document::new();
        master.insert_subdoc_link("c.wpd");
        expand_master_document(&mut master, &dir).unwrap();
        fs::write(&path, b"not a document").unwrap();
        let rep = condense_master_document(&mut master, &dir, true).unwrap();
        assert_eq!(rep.missing_paths, ["c.wpd"]);
        assert_eq!(fs::read(&path).unwrap(), b"not a document");
        assert!(master.plain_text().contains("Edited"));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Master `M1 [Subdoc] M2 [Subdoc]..` with every link to `c.wpd` expanded.
    fn expanded_master(dir: &Path, links: usize) -> Document {
        let mut child = Document::new();
        child.insert_str("Chapter text");
        // A packet, so that the copies refer to different packet ids.
        child.insert_font_face("Courier", Some(600));
        child.insert_str(" more");
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("c.wpd"), child.to_wpd_bytes()).unwrap();
        let mut master = Document::new();
        for i in 0..links {
            master.insert_str(&format!("M{i} "));
            master.insert_subdoc_link("c.wpd");
        }
        master.insert_str(" Tail");
        expand_master_document(&mut master, dir).unwrap();
        master
    }

    /// The master closed and opened again, which forgets the version of the expanded file.
    fn reopened(master: &Document) -> Document {
        Document::from_wpd_bytes(&master.to_wpd_bytes()).unwrap()
    }

    fn file_text(path: &Path) -> String {
        Document::from_wpd_bytes(&fs::read(path).unwrap()).unwrap().plain_text()
    }

    #[test]
    fn condense_leaves_a_subdocument_without_end_code_expanded() {
        let dir = std::env::temp_dir().join(format!("wx_condense_end_{}", std::process::id()));
        for (save, reopen) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut master = expanded_master(&dir, 2);
            if reopen {
                master = reopened(&master);
            }
            let is_end = |t: &Token| {
                matches!(t, Token::RawVariable(rv) if (rv.group, rv.subgroup) == (0xD4, 0x0F))
            };
            // Without the first end code, then without the last one.
            for skip in 0..2 {
                let mut n = 0;
                let min = master.min_cursor();
                let body: Vec<Token> = master
                    .tokens()
                    .iter_range(min..master.tokens().len())
                    .filter(|t| {
                        n += usize::from(is_end(t));
                        !(is_end(t) && n == skip + 1)
                    })
                    .cloned()
                    .collect();
                let mut doc = master.clone();
                doc.replace_body_tokens_preserving_prefix(body);
                let rep = condense_master_document(&mut doc, &dir, save).unwrap();
                assert_eq!((rep.subdocs_processed, rep.missing_paths.len()), (1, 1));
                assert!(rep.problems[0].contains("end is missing"), "{:?}", rep.problems);
                let text = doc.plain_text();
                assert!(text.contains("M0 ") && text.contains("M1 "), "{text}");
                assert!(text.ends_with(" Tail") && text.contains("Chapter text"), "{text}");
                assert_eq!(file_text(&dir.join("c.wpd")), "Chapter text more");
            }
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn condense_does_not_overwrite_a_file_changed_since_it_was_expanded() {
        let dir = std::env::temp_dir().join(format!("wx_condense_chg_{}", std::process::id()));
        for reopen in [false, true] {
            let mut master = expanded_master(&dir, 1);
            if reopen {
                master = reopened(&master);
            }
            let path = dir.join("c.wpd");
            let mut other = Document::from_wpd_bytes(&fs::read(&path).unwrap()).unwrap();
            other.insert_str("Other author ");
            fs::write(&path, other.to_wpd_bytes()).unwrap();

            let expanded = master.reveal_codes_string();
            let rep = condense_master_document(&mut master, &dir, true).unwrap();
            assert_eq!(rep.changed_paths, ["c.wpd"]);
            assert_eq!(rep.missing_paths, ["c.wpd"]);
            assert_eq!(master.reveal_codes_string(), expanded);
            assert!(file_text(&path).contains("Other author"));

            // Told to, it does replace the file.
            let rep = condense_master_document_with(&mut master, &dir, overwrite_options()).unwrap();
            assert_eq!((rep.saved_paths, rep.missing_paths), (vec!["c.wpd".to_string()], vec![]));
            assert_eq!(file_text(&path), "Chapter text more");
            assert!(!master.plain_text().contains("Chapter"));
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Without knowing which version was expanded, only a file with the same text is replaced.
    #[test]
    fn condense_after_reopening_the_master_asks_before_it_replaces_other_text() {
        let dir = std::env::temp_dir().join(format!("wx_condense_reopen_{}", std::process::id()));
        let path = dir.join("c.wpd");
        // Nothing was changed: both copies become links again.
        let mut master = reopened(&expanded_master(&dir, 2));
        let rep = condense_master_document(&mut master, &dir, true).unwrap();
        assert_eq!((rep.subdocs_processed, rep.changed_paths.len()), (2, 0), "{:?}", rep.problems);
        assert_eq!(file_text(&path), "Chapter text more");

        // Codes that depend on their place or that saving completes do not count as changes.
        let mut child = Document::new();
        child.insert_str("Visit ");
        let link = crate::HyperlinkDef { target: "x.wpd".into(), bookmark: String::new() };
        child.insert_hyperlink(&link, "here");
        child.insert_str("\n");
        child.insert_table(2, 2, None, &[], None);
        child.insert_merge_field("Name");
        fs::write(&path, child.to_wpd_bytes()).unwrap();
        let mut master = Document::new();
        master.insert_str("Before ");
        master.insert_subdoc_link("c.wpd");
        expand_master_document(&mut master, &dir).unwrap();
        let mut master = reopened(&master);
        let rep = condense_master_document(&mut master, &dir, true).unwrap();
        assert_eq!((rep.subdocs_processed, rep.changed_paths.len()), (1, 0), "{:?}", rep.problems);
        assert_eq!(file_text(&path), child.plain_text());

        // Changed in the master, or only a code of the file: no telling which one is newer.
        let mut master = reopened(&expanded_master(&dir, 1));
        master.replace_all("Chapter", "Edited", Default::default());
        let rep = condense_master_document(&mut master, &dir, true).unwrap();
        assert_eq!((rep.changed_paths.len(), rep.saved_paths.len()), (1, 0));
        assert!(master.plain_text().contains("Edited text"));
        assert_eq!(file_text(&path), "Chapter text more");
        let rep = condense_master_document_with(&mut master, &dir, overwrite_options()).unwrap();
        assert_eq!(rep.saved_paths, ["c.wpd"]);
        assert_eq!(file_text(&path), "Edited text more");

        let mut master = reopened(&expanded_master(&dir, 1));
        let mut other = Document::from_wpd_bytes(&fs::read(&path).unwrap()).unwrap();
        other.insert_font_face("Helve-WP", Some(700));
        fs::write(&path, other.to_wpd_bytes()).unwrap();
        let rep = condense_master_document(&mut master, &dir, true).unwrap();
        assert_eq!(rep.changed_paths, ["c.wpd"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A master that is opened from a file knows which files it matches at that time.
    #[test]
    fn edits_after_reopening_are_told_from_changed_files() {
        let dir = std::env::temp_dir().join(format!("wx_condense_noted_{}", std::process::id()));
        let path = dir.join("c.wpd");
        let mut master = reopened(&expanded_master(&dir, 1));
        note_subdocument_files(&mut master, &dir);
        master.replace_all("Chapter", "Edited", Default::default());
        let mut later = master.clone();
        let rep = condense_master_document(&mut master, &dir, true).unwrap();
        assert_eq!((rep.saved_paths, rep.changed_paths), (vec!["c.wpd".to_string()], vec![]));
        assert_eq!(file_text(&path), "Edited text more");

        // Another program changes the file after the master was opened.
        let mut other = Document::new();
        other.insert_str("Other author");
        fs::write(&path, other.to_wpd_bytes()).unwrap();
        let rep = condense_master_document(&mut later, &dir, true).unwrap();
        assert_eq!(rep.changed_paths, ["c.wpd"]);

        // The file was different already when the master was opened.
        let mut master = reopened(&expanded_master(&dir, 1));
        fs::write(&path, other.to_wpd_bytes()).unwrap();
        note_subdocument_files(&mut master, &dir);
        master.replace_all("Chapter", "Edited", Default::default());
        let rep = condense_master_document(&mut master, &dir, true).unwrap();
        assert_eq!(rep.changed_paths, ["c.wpd"]);
        assert_eq!(file_text(&path), "Other author");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A second link expanded from a newer version must not hide that the first is older.
    #[test]
    fn condense_notices_copies_of_different_versions() {
        let dir = std::env::temp_dir().join(format!("wx_condense_ver_{}", std::process::id()));
        let mut master = expanded_master(&dir, 1);
        let path = dir.join("c.wpd");
        let mut other = Document::from_wpd_bytes(&fs::read(&path).unwrap()).unwrap();
        other.insert_str("Other author ");
        fs::write(&path, other.to_wpd_bytes()).unwrap();
        master.set_cursor(master.tokens().len());
        master.insert_subdoc_link("c.wpd");
        expand_master_document(&mut master, &dir).unwrap();
        // Without the newer copy, only the older text is left.
        let at = master.tokens().iter().rposition(|t| {
            matches!(t, Token::RawVariable(rv) if (rv.group, rv.subgroup) == (0xD4, 0x0E))
        });
        let min = master.min_cursor();
        let body = master.tokens().iter_range(min..at.unwrap()).cloned().collect();
        master.replace_body_tokens_preserving_prefix(body);
        let rep = condense_master_document(&mut master, &dir, true).unwrap();
        assert_eq!(rep.changed_paths, ["c.wpd"]);
        assert!(file_text(&path).contains("Other author"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn condense_does_not_drop_edits_in_one_of_two_copies() {
        let dir = std::env::temp_dir().join(format!("wx_condense_two_{}", std::process::id()));
        let path = dir.join("c.wpd");
        // Same text in both: saved once.
        let mut master = expanded_master(&dir, 2);
        assert_eq!(master.replace_all("Chapter", "Edited", Default::default()), 2);
        let rep = condense_master_document(&mut master, &dir, true).unwrap();
        assert_eq!((rep.subdocs_processed, rep.saved_paths.len()), (2, 1));
        assert_eq!(file_text(&path), "Edited text more");

        for copy in 0..2 {
            let mut master = expanded_master(&dir, 2);
            let at = (0..master.tokens().len())
                .filter(|&i| master.tokens().get(i) == Some(&Token::Char('C')))
                .nth(copy)
                .unwrap();
            master.set_cursor(at);
            master.insert_str("New ");
            let rep = condense_master_document(&mut master, &dir, true).unwrap();
            assert_eq!(rep.missing_paths, ["c.wpd", "c.wpd"]);
            assert!(rep.saved_paths.is_empty());
            assert!(master.plain_text().contains("New Chapter text"));
            assert_eq!(file_text(&path), "Chapter text more");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn condense_keeps_text_expanded_when_its_file_cannot_be_saved() {
        let dir = std::env::temp_dir().join(format!("wx_condense_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        let mut child = Document::new();
        child.insert_str("Chapter text");
        fs::write(dir.join("sub").join("c.wpd"), child.to_wpd_bytes()).unwrap();
        let mut master = Document::new();
        master.insert_subdoc_link("sub/c.wpd");
        expand_master_document(&mut master, &dir).unwrap();
        let expanded = master.reveal_codes_string();
        assert!(expanded.contains("Chapter text"));

        // A file where the folder was: the subdocument cannot be written any more.
        fs::remove_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub"), b"").unwrap();
        let rep = condense_master_document(&mut master, &dir, true).unwrap();
        assert_eq!(rep.missing_paths, ["sub/c.wpd"]);
        assert_eq!(master.reveal_codes_string(), expanded);
        fs::remove_dir_all(&dir).unwrap();
    }
}
