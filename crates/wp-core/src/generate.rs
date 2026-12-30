//! Clean-room WordPerfect 8.1 Generated Lists (TOC, Index, TOA, Cross-References)
//! and Master/Subdocument Expand & Condense engine.
//!
//! Strictly deterministic integer logic with zero GUI, FreeType, or OS dependencies.

use crate::codes::{Attribute, CrossRefKind, PageNumberMethod, TocPageFormat, Token};
use crate::document::Document;
use crate::layout::{
    collect_layout_index, FontMetricsProvider, LayoutIndexData, LayoutOptions, ListIndexEntry,
};
use crate::refs::{generated_entry, RefCode, RefDefinition};
use crate::wpd::{StyleDefinition, WpdError, WpdPrefix};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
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

    for pass in 1..=MAX_GENERATE_PASSES {
        let min = doc.min_cursor();
        let prev_body: Vec<Token> = doc.tokens().iter_range(min..doc.tokens().len()).cloned().collect();
        let index = collect_layout_index(doc, metrics, options);

        let mut next_body = Vec::with_capacity(prev_body.len());
        let mut gen_depth = 0usize;
        let mut generated = false;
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
                    if let (0, true, Some(end)) = (gen_depth, generated, next_body.last_mut()) {
                        *end = tok.clone(); // the end code of the file itself
                    }
                    // WP leaves an empty line after the generated text.
                    let next = prev_body.get(i);
                    if gen_depth == 0 && generated && next.is_some_and(|t| !t.is_line_break()) {
                        next_body.push(Token::HardReturn);
                    }
                    generated = false;
                    continue;
                }
                if gen_depth > 0 {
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
                        generated = true;
                        i += 1;
                        continue;
                    }
                    _ => {}
                }
            } else if gen_depth > 0 {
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

fn expand_tokens_recursive(
    prefix: &mut WpdPrefix,
    input: &[Token],
    base_dir: &Path,
    visited: &mut BTreeSet<PathBuf>,
    depth: usize,
    report: &mut MasterDocReport,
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
        let expanded_child =
            expand_tokens_recursive(prefix, &child_body, child_base, visited, depth + 1, report)?;
        visited.remove(&canon);

        report.subdocs_processed += 1;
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
    let new_body = expand_tokens_recursive(&mut prefix, &body, base_dir, &mut visited, 0, &mut report)?;
    if report.subdocs_processed > 0 {
        doc.replace_wpd_prefix_and_body(prefix, new_body);
    }
    Ok(report)
}

/// File contents for the expanded subdocument text `inner` of `doc`.
///
/// The master holds only the text and the packets it refers to. Everything else in the
/// existing file at `dst` (Document Summary, initial style, printer, unknown packets, ...) is
/// kept. An existing file that is not a readable subdocument is an error: something else took
/// its place since it was expanded.
fn subdocument_file_bytes(doc: &Document, inner: &[Token], dst: &Path) -> io::Result<Vec<u8>> {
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
            if let Some(master) = doc.wpd_prefix() {
                prefix.clone_and_remap_from(master, &mut body);
            }
            let mut tokens: Vec<Token> = old.tokens().iter_range(0..min).cloned().collect();
            tokens.extend(body);
            (prefix, tokens)
        }
        None => match doc.wpd_prefix() {
            Some(p) => p.extract_subset_for_tokens(inner),
            None => {
                let (p, mut os) = WpdPrefix::minimal_wp81();
                os.extend(inner.iter().cloned());
                (p, os)
            }
        },
    };
    let encoded = crate::wpd::encode_document_area(&tokens);
    Ok(prefix.serialize_with_doc_area(&encoded))
}

/// Condense expanded `[Subdoc Begin: path]..[Subdoc End: path]` blocks back into `[Subdoc: path]`,
/// optionally extracting and saving each subdocument's subset prefix and tokens to disk.
pub fn condense_master_document(
    doc: &mut Document,
    base_dir: &Path,
    save_subdocs: bool,
) -> Result<MasterDocReport, WpdError> {
    let min = doc.min_cursor();
    let body: Vec<Token> = doc.tokens().iter_range(min..doc.tokens().len()).cloned().collect();
    let mut report = MasterDocReport::default();
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0usize;
    let mut changed = false;

    while i < body.len() {
        if let Some(end) = deleted_text_end(&body, i) {
            out.extend_from_slice(&body[i..end]);
            i = end;
            continue;
        }
        let begin_path = match &body[i] {
            Token::RawVariable(rv) => match doc.ref_code(rv) {
                Some(RefCode::SubdocBegin(path)) => Some(path),
                _ => None,
            },
            _ => None,
        };
        let Some(path_str) = begin_path else {
            out.push(body[i].clone());
            i += 1;
            continue;
        };

        let mut depth = 1usize;
        let mut j = i + 1;
        while j < body.len() {
            if let Token::RawVariable(rv) = &body[j] {
                if (rv.group, rv.subgroup) == (0xD4, 0x0E) {
                    depth += 1;
                } else if (rv.group, rv.subgroup) == (0xD4, 0x0F) {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
            }
            j += 1;
        }
        if j == body.len() {
            // Without its end code, nobody knows where the subdocument ends.
            out.push(body[i].clone());
            i += 1;
            continue;
        }
        let inner = &body[i + 1..j];
        if save_subdocs {
            let dst = {
                let p = Path::new(&path_str);
                if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    base_dir.join(p)
                }
            };
            if let Some(parent) = dst.parent() {
                if !parent.as_os_str().is_empty() && !parent.exists() {
                    let _ = fs::create_dir_all(parent);
                }
            }
            let written = subdocument_file_bytes(doc, inner, &dst)
                .and_then(|bytes| crate::atomic_file::atomic_write(&dst, &bytes));
            if written.is_ok() {
                report.saved_paths.push(path_str.clone());
            } else {
                // The master holds the only copy of these edits: keep the text expanded.
                report.missing_paths.push(path_str.clone());
                let next = (j + 1).min(body.len());
                out.extend_from_slice(&body[i..next]);
                i = next;
                continue;
            }
        }
        report.subdocs_processed += 1;
        let link = RefCode::Subdoc(path_str.clone());
        out.extend(doc.ensure_wpd_prefix_mut().ref_code(&link));
        changed = true;
        i = if j < body.len() { j + 1 } else { j };
    }

    if changed {
        doc.replace_body_tokens_preserving_prefix(out);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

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
