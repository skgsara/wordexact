//! Clean-room WordPerfect 8.1 Generated Lists (TOC, Index, TOA, Cross-References)
//! and Master/Subdocument Expand & Condense engine.
//!
//! Strictly deterministic integer logic with zero GUI, FreeType, or OS dependencies.

use crate::codes::{CrossRefKind, DefToa, DefToc, RawVariableFunction, TabAction, TocPageFormat, Token};
use crate::document::Document;
use crate::layout::{collect_layout_index, FontMetricsProvider, LayoutIndexData, LayoutOptions};
use crate::wpd::{WpdError, WpdPrefix};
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

/// Collapse sorted distinct page numbers into compact ranges (e.g. `{1,2,3,5,8,9}` -> `"1-3, 5, 8-9"`).
pub fn collapse_page_ranges(pages: &BTreeSet<u32>) -> String {
    let vals: Vec<u32> = pages.iter().copied().collect();
    if vals.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    let mut start = vals[0];
    let mut prev = vals[0];
    for &p in &vals[1..] {
        if p == prev.saturating_add(1) {
            prev = p;
        } else {
            if start == prev {
                parts.push(start.to_string());
            } else {
                parts.push(format!("{start}-{prev}"));
            }
            start = p;
            prev = p;
        }
    }
    if start == prev {
        parts.push(start.to_string());
    } else {
        parts.push(format!("{start}-{prev}"));
    }
    parts.join(", ")
}

fn push_page_number_suffix(out: &mut Vec<Token>, fmt: TocPageFormat, text: &str) {
    if text.is_empty() {
        return;
    }
    match fmt {
        TocPageFormat::None => {}
        TocPageFormat::FollowsEntry => {
            out.push(Token::Char(' '));
            out.push(Token::Char(' '));
            for ch in text.chars() {
                out.push(Token::Char(ch));
            }
        }
        TocPageFormat::FollowsEntryParens => {
            out.push(Token::Char(' '));
            out.push(Token::Char('('));
            for ch in text.chars() {
                out.push(Token::Char(ch));
            }
            out.push(Token::Char(')'));
        }
        TocPageFormat::FlushRight => {
            out.push(Token::RawVariable(RawVariableFunction::tab_action_code(
                TabAction::FlushRight { dot_leader: false },
            )));
            for ch in text.chars() {
                out.push(Token::Char(ch));
            }
        }
        TocPageFormat::FlushRightDotLeader => {
            out.push(Token::RawVariable(RawVariableFunction::tab_action_code(
                TabAction::FlushRight { dot_leader: true },
            )));
            for ch in text.chars() {
                out.push(Token::Char(ch));
            }
        }
    }
}

fn push_str_tokens(out: &mut Vec<Token>, text: &str) {
    for ch in text.chars() {
        match ch {
            '\n' => out.push(Token::HardReturn),
            '\t' => out.push(Token::Tab),
            other => out.push(Token::Char(other)),
        }
    }
}

fn build_toc_tokens(def: &DefToc, index: &LayoutIndexData) -> (Vec<Token>, usize) {
    let mut out = Vec::new();
    let mut count = 0usize;
    let max_lvl = def.num_levels.clamp(1, 5);
    for entry in &index.toc_entries {
        if entry.level > max_lvl {
            continue;
        }
        let lvl = entry.level.clamp(1, 5);
        for _ in 1..lvl {
            out.push(Token::Tab);
        }
        push_str_tokens(&mut out, &entry.text);
        let pg_str = entry.page_method.format_number(entry.page_number);
        let fmt = def.formats[(lvl - 1) as usize];
        push_page_number_suffix(&mut out, fmt, &pg_str);
        out.push(Token::HardReturn);
        count += 1;
    }
    (out, count)
}

fn build_index_tokens(fmt: TocPageFormat, index: &LayoutIndexData) -> (Vec<Token>, usize) {
    // Key: lowercase heading -> (display heading, direct pages, subheading map).
    let mut groups: BTreeMap<
        String,
        (String, BTreeSet<u32>, BTreeMap<String, (String, BTreeSet<u32>)>),
    > = BTreeMap::new();
    for entry in &index.index_entries {
        let h_trim = entry.heading.trim();
        if h_trim.is_empty() {
            continue;
        }
        let h_key = h_trim.to_ascii_lowercase();
        let slot = groups
            .entry(h_key)
            .or_insert_with(|| (h_trim.to_string(), BTreeSet::new(), BTreeMap::new()));
        let s_trim = entry.subheading.trim();
        if s_trim.is_empty() {
            slot.1.insert(entry.page_number);
        } else {
            let s_key = s_trim.to_ascii_lowercase();
            let sub = slot
                .2
                .entry(s_key)
                .or_insert_with(|| (s_trim.to_string(), BTreeSet::new()));
            sub.1.insert(entry.page_number);
        }
    }

    let mut out = Vec::new();
    let mut count = 0usize;
    for (_hk, (heading, direct_pages, subs)) in groups {
        push_str_tokens(&mut out, &heading);
        if !direct_pages.is_empty() {
            let pg_text = collapse_page_ranges(&direct_pages);
            push_page_number_suffix(&mut out, fmt, &pg_text);
            count += 1;
        }
        out.push(Token::HardReturn);
        for (_sk, (subhead, sub_pages)) in subs {
            out.push(Token::Tab);
            push_str_tokens(&mut out, &subhead);
            let pg_text = collapse_page_ranges(&sub_pages);
            push_page_number_suffix(&mut out, fmt, &pg_text);
            out.push(Token::HardReturn);
            count += 1;
        }
    }
    (out, count)
}

fn build_toa_tokens(def: &DefToa, index: &LayoutIndexData) -> (Vec<Token>, usize) {
    let mut groups: BTreeMap<String, (String, BTreeSet<u32>)> = BTreeMap::new();
    for entry in &index.toa_entries {
        if entry.section != def.section {
            continue;
        }
        let key_src = if !entry.short_form.trim().is_empty() {
            entry.short_form.trim()
        } else {
            entry.full_text.trim()
        };
        if key_src.is_empty() {
            continue;
        }
        let key = key_src.to_ascii_lowercase();
        let slot = groups.entry(key).or_insert_with(|| {
            let display = if !entry.full_text.trim().is_empty() {
                entry.full_text.trim().to_string()
            } else {
                key_src.to_string()
            };
            (display, BTreeSet::new())
        });
        if !entry.full_text.trim().is_empty() && slot.0.len() < entry.full_text.trim().len() {
            slot.0 = entry.full_text.trim().to_string();
        }
        slot.1.insert(entry.page_number);
    }

    let mut items: Vec<(String, BTreeSet<u32>)> = groups.into_values().collect();
    items.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));

    let mut out = Vec::new();
    let count = items.len();
    for (idx, (display, pages)) in items.into_iter().enumerate() {
        push_str_tokens(&mut out, &display);
        let pg_text = if def.use_passim && pages.len() >= 5 {
            "passim".to_string()
        } else {
            collapse_page_ranges(&pages)
        };
        push_page_number_suffix(&mut out, def.format, &pg_text);
        out.push(Token::HardReturn);
        if def.blank_line_between && idx + 1 < count {
            out.push(Token::HardReturn);
        }
    }
    (out, count)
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
        CrossRefKind::Counter(name) => val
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

    for pass in 1..=MAX_GENERATE_PASSES {
        let min = doc.min_cursor();
        let prev_body: Vec<Token> = doc.tokens().iter_range(min..doc.tokens().len()).cloned().collect();
        let index = collect_layout_index(doc, metrics, options);

        let mut next_body = Vec::with_capacity(prev_body.len());
        let mut gen_depth = 0usize;
        let mut i = 0usize;
        let mut toc_total = 0usize;
        let mut index_total = 0usize;
        let mut toa_total = 0usize;
        let mut xrefs_ok = 0usize;
        let mut xrefs_missing = 0usize;

        while i < prev_body.len() {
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
                    continue;
                }
                if gen_depth > 0 {
                    i += 1;
                    continue;
                }

                if let Some((kind, target)) = rv.cross_ref_begin() {
                    // Replace contents between CrossRefBegin and CrossRefEnd.
                    let mut end_idx = i + 1;
                    while end_idx < prev_body.len() {
                        if matches!(
                            &prev_body[end_idx],
                            Token::RawVariable(r) if r.is_cross_ref_end()
                        ) {
                            break;
                        }
                        end_idx += 1;
                    }
                    next_body.push(tok.clone());
                    let resolved = match resolve_xref_value(&kind, &target, &index) {
                        Some(v) if v != "?" => {
                            xrefs_ok += 1;
                            v
                        }
                        _ => {
                            xrefs_missing += 1;
                            "?".to_string()
                        }
                    };
                    push_str_tokens(&mut next_body, &resolved);
                    if end_idx < prev_body.len() {
                        next_body.push(prev_body[end_idx].clone());
                        i = end_idx + 1;
                    } else {
                        next_body.push(Token::RawVariable(RawVariableFunction::cross_ref_end_code()));
                        i = end_idx;
                    }
                    continue;
                }

                if let Some(def) = rv.def_toc() {
                    next_body.push(tok.clone());
                    let (gen, n) = build_toc_tokens(&def, &index);
                    toc_total += n;
                    next_body.push(Token::RawVariable(RawVariableFunction::gen_txt_begin_code()));
                    next_body.extend(gen);
                    next_body.push(Token::RawVariable(RawVariableFunction::gen_txt_end_code()));
                    i += 1;
                    continue;
                }
                if let Some(fmt) = rv.def_index() {
                    next_body.push(tok.clone());
                    let (gen, n) = build_index_tokens(fmt, &index);
                    index_total += n;
                    next_body.push(Token::RawVariable(RawVariableFunction::gen_txt_begin_code()));
                    next_body.extend(gen);
                    next_body.push(Token::RawVariable(RawVariableFunction::gen_txt_end_code()));
                    i += 1;
                    continue;
                }
                if let Some(def) = rv.def_toa() {
                    next_body.push(tok.clone());
                    let (gen, n) = build_toa_tokens(&def, &index);
                    toa_total += n;
                    next_body.push(Token::RawVariable(RawVariableFunction::gen_txt_begin_code()));
                    next_body.extend(gen);
                    next_body.push(Token::RawVariable(RawVariableFunction::gen_txt_end_code()));
                    i += 1;
                    continue;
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
    for tok in input {
        let sub_path = match tok {
            Token::RawVariable(rv) => rv.subdoc_link(),
            _ => None,
        };
        let Some(rel_str) = sub_path else {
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
        out.push(Token::RawVariable(
            RawVariableFunction::subdoc_expanded_begin_code(&rel_str),
        ));
        out.extend(expanded_child);
        out.push(Token::RawVariable(
            RawVariableFunction::subdoc_expanded_end_code(&rel_str),
        ));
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
            Token::RawVariable(rv) if rv.subdoc_link().is_some()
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
        let begin_path = match &body[i] {
            Token::RawVariable(rv) => rv.subdoc_expanded_begin(),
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
                if rv.subdoc_expanded_begin().is_some() {
                    depth += 1;
                } else if rv.subdoc_expanded_end().is_some() {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
            }
            j += 1;
        }
        let inner = &body[i + 1..j.min(body.len())];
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
        out.push(Token::RawVariable(RawVariableFunction::subdoc_link_code(
            &path_str,
        )));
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
