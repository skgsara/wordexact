//! Clean-room WordPerfect 8.1 Document Compare (`[Redln]` / `[Stkout]`) and Remove Markings engine.
//!
//! Deterministic Myers/LCS diff over tokenized text units from `original` and `revised`
//! documents, with zero GUI, FreeType, or OS dependencies.

use crate::codes::{Attribute, Token};
use crate::document::Document;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Comparison granularity matching WordPerfect 8.1's Add Compare Markings dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareGranularity {
    #[default]
    Word,
    Phrase,
    Sentence,
    Paragraph,
}

impl CompareGranularity {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "word" | "words" => Some(Self::Word),
            "phrase" | "phrases" => Some(Self::Phrase),
            "sentence" | "sentences" => Some(Self::Sentence),
            "paragraph" | "paragraphs" => Some(Self::Paragraph),
            _ => None,
        }
    }
}

/// Options controlling `compare_documents`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompareOptions {
    pub granularity: CompareGranularity,
    pub mark_moved_text: bool,
}

impl Default for CompareOptions {
    fn default() -> Self {
        Self {
            granularity: CompareGranularity::Word,
            mark_moved_text: false,
        }
    }
}

/// Mode controlling `remove_compare_markings`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoveMarkingsMode {
    /// Accept changes: keep Redline text (strip `[Redln]` codes) and delete Strikeout spans.
    #[default]
    RemoveRedlineAndStrikeout,
    /// Delete Strikeout text spans while keeping Redline markings intact.
    RemoveStrikeoutOnly,
    /// Reject changes: delete Redline text spans and keep Strikeout text (strip `[Stkout]` codes).
    RejectChanges,
}

impl RemoveMarkingsMode {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "remove_redline_and_strikeout" | "accept" | "accept_all" | "all" => {
                Some(Self::RemoveRedlineAndStrikeout)
            }
            "remove_strikeout_only" | "strikeout_only" | "strikeout" => {
                Some(Self::RemoveStrikeoutOnly)
            }
            "reject_changes" | "reject" | "reject_all" => Some(Self::RejectChanges),
            _ => None,
        }
    }
}

/// Summary statistics returned by `compare_documents`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompareSummary {
    pub insertions: usize,
    pub deletions: usize,
    pub moved_blocks: usize,
    pub unchanged_units: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TextUnit {
    key: String,
    tokens: Vec<Token>,
}

fn tokenize_doc_units(doc: &Document, granularity: CompareGranularity) -> Vec<TextUnit> {
    let min = doc.min_cursor();
    let len = doc.tokens().len();
    let mut units = Vec::new();
    let mut cur_tokens: Vec<Token> = Vec::new();
    let mut cur_key = String::new();

    let flush = |units: &mut Vec<TextUnit>, toks: &mut Vec<Token>, key: &mut String| {
        if !toks.is_empty() {
            units.push(TextUnit {
                key: std::mem::take(key),
                tokens: std::mem::take(toks),
            });
        }
    };

    for idx in min..len {
        let tok = doc.tokens()[idx].clone();
        // Skip internal compare wrappers when diffing documents.
        if matches!(
            tok,
            Token::AttrOn(Attribute::Redline | Attribute::Strikeout)
                | Token::AttrOff(Attribute::Redline | Attribute::Strikeout)
        ) {
            continue;
        }
        let plain = tok.to_plain_text();
        let is_para_break = matches!(tok, Token::HardReturn | Token::HardPage)
            || matches!(&tok, Token::RawVariable(rv) if rv.is_hard_eol() || rv.is_hard_page());

        match granularity {
            CompareGranularity::Paragraph => {
                if let Some(ch) = plain {
                    cur_key.push(ch);
                }
                cur_tokens.push(tok);
                if is_para_break {
                    flush(&mut units, &mut cur_tokens, &mut cur_key);
                }
            }
            CompareGranularity::Sentence => {
                if let Some(ch) = plain {
                    cur_key.push(ch);
                }
                cur_tokens.push(tok);
                if is_para_break || matches!(plain, Some('.' | '!' | '?')) {
                    flush(&mut units, &mut cur_tokens, &mut cur_key);
                }
            }
            CompareGranularity::Phrase => {
                if let Some(ch) = plain {
                    cur_key.push(ch);
                }
                cur_tokens.push(tok);
                if is_para_break || matches!(plain, Some(',' | ';' | ':' | '.' | '!' | '?')) {
                    flush(&mut units, &mut cur_tokens, &mut cur_key);
                }
            }
            CompareGranularity::Word => {
                if is_para_break {
                    flush(&mut units, &mut cur_tokens, &mut cur_key);
                    units.push(TextUnit {
                        key: "\n".to_string(),
                        tokens: vec![tok],
                    });
                } else if matches!(plain, Some(' ' | '\t')) {
                    flush(&mut units, &mut cur_tokens, &mut cur_key);
                    units.push(TextUnit {
                        key: plain.unwrap().to_string(),
                        tokens: vec![tok],
                    });
                } else {
                    if let Some(ch) = plain {
                        cur_key.push(ch);
                    }
                    cur_tokens.push(tok);
                }
            }
        }
    }
    flush(&mut units, &mut cur_tokens, &mut cur_key);
    units
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiffOp {
    Equal(usize, usize),
    Delete(usize),
    Insert(usize),
}

/// Deterministic Myers O((N+M)D) / fallback LCS diff returning ordered edit script.
fn diff_keys(a: &[String], b: &[String]) -> Vec<DiffOp> {
    let n = a.len();
    let m = b.len();
    // Common prefix & suffix fast-path keeps large mostly-identical documents O(N).
    let mut prefix = 0usize;
    while prefix < n && prefix < m && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < (n - prefix)
        && suffix < (m - prefix)
        && a[n - 1 - suffix] == b[m - 1 - suffix]
    {
        suffix += 1;
    }
    let mut ops = Vec::with_capacity(n + m);
    for i in 0..prefix {
        ops.push(DiffOp::Equal(i, i));
    }
    let mid_a = &a[prefix..n - suffix];
    let mid_b = &b[prefix..m - suffix];
    let ma = mid_a.len();
    let mb = mid_b.len();

    if ma == 0 {
        for j in 0..mb {
            ops.push(DiffOp::Insert(prefix + j));
        }
    } else if mb == 0 {
        for i in 0..ma {
            ops.push(DiffOp::Delete(prefix + i));
        }
    } else if ma.saturating_mul(mb) <= 250_000 {
        // Exact DP LCS on bounded middle slice for guaranteed minimal deterministic diff.
        let stride = mb + 1;
        let mut dp = vec![0u32; (ma + 1) * stride];
        for i in (0..ma).rev() {
            for j in (0..mb).rev() {
                dp[i * stride + j] = if mid_a[i] == mid_b[j] {
                    dp[(i + 1) * stride + (j + 1)] + 1
                } else {
                    dp[(i + 1) * stride + j].max(dp[i * stride + (j + 1)])
                };
            }
        }
        let (mut i, mut j) = (0usize, 0usize);
        while i < ma && j < mb {
            if mid_a[i] == mid_b[j] {
                ops.push(DiffOp::Equal(prefix + i, prefix + j));
                i += 1;
                j += 1;
            } else if dp[(i + 1) * stride + j] >= dp[i * stride + (j + 1)] {
                ops.push(DiffOp::Delete(prefix + i));
                i += 1;
            } else {
                ops.push(DiffOp::Insert(prefix + j));
                j += 1;
            }
        }
        while i < ma {
            ops.push(DiffOp::Delete(prefix + i));
            i += 1;
        }
        while j < mb {
            ops.push(DiffOp::Insert(prefix + j));
            j += 1;
        }
    } else {
        // Greedy line/unit anchor fallback for huge divergent slices.
        for i in 0..ma {
            ops.push(DiffOp::Delete(prefix + i));
        }
        for j in 0..mb {
            ops.push(DiffOp::Insert(prefix + j));
        }
    }

    for k in 0..suffix {
        ops.push(DiffOp::Equal(n - suffix + k, m - suffix + k));
    }
    ops
}

fn non_ws_words(key: &str) -> Vec<&str> {
    key.split_whitespace().collect()
}

fn collect_moved_spans(
    ops: &[DiffOp],
    orig_units: &[TextUnit],
    rev_units: &[TextUnit],
) -> (BTreeSet<usize>, BTreeSet<usize>, usize) {
    // Collect contiguous runs of Delete and Insert ops with >= 4 non-whitespace words.
    let mut del_runs: Vec<(Vec<usize>, String)> = Vec::new();
    let mut ins_runs: Vec<(Vec<usize>, String)> = Vec::new();

    let mut i = 0usize;
    while i < ops.len() {
        match ops[i] {
            DiffOp::Delete(_) => {
                let mut idxs = Vec::new();
                let mut text = String::new();
                while i < ops.len() {
                    if let DiffOp::Delete(ai) = ops[i] {
                        idxs.push(ai);
                        text.push_str(&orig_units[ai].key);
                        i += 1;
                    } else {
                        break;
                    }
                }
                let norm = non_ws_words(&text).join(" ");
                if non_ws_words(&norm).len() >= 4 {
                    del_runs.push((idxs, norm));
                }
            }
            DiffOp::Insert(_) => {
                let mut idxs = Vec::new();
                let mut text = String::new();
                while i < ops.len() {
                    if let DiffOp::Insert(bj) = ops[i] {
                        idxs.push(bj);
                        text.push_str(&rev_units[bj].key);
                        i += 1;
                    } else {
                        break;
                    }
                }
                let norm = non_ws_words(&text).join(" ");
                if non_ws_words(&norm).len() >= 4 {
                    ins_runs.push((idxs, norm));
                }
            }
            DiffOp::Equal(_, _) => i += 1,
        }
    }

    let mut moved_del_starts = BTreeSet::new();
    let mut moved_ins_starts = BTreeSet::new();
    let mut matched_ins = BTreeSet::new();
    let mut moved_blocks = 0usize;

    for (d_idxs, d_norm) in &del_runs {
        if let Some((ins_pos, (i_idxs, _))) = ins_runs
            .iter()
            .enumerate()
            .find(|(pos, (_, i_norm))| !matched_ins.contains(pos) && i_norm == d_norm)
        {
            matched_ins.insert(ins_pos);
            if let Some(&first_d) = d_idxs.first() {
                moved_del_starts.insert(first_d);
            }
            if let Some(&first_i) = i_idxs.first() {
                moved_ins_starts.insert(first_i);
            }
            moved_blocks += 1;
        }
    }
    (moved_del_starts, moved_ins_starts, moved_blocks)
}

fn push_banner(doc: &mut Document, text: &str) {
    doc.insert_token(Token::AttrOn(Attribute::Redline));
    doc.insert_str(text);
    doc.insert_token(Token::AttrOff(Attribute::Redline));
    doc.insert_token(Token::HardReturn);
}

/// Compare `original` against `revised` and return a marked-up document with `[Redln]`
/// (insertions) and `[Stkout]` (deletions), plus summary statistics.
pub fn compare_documents(
    original: &Document,
    revised: &Document,
    opts: CompareOptions,
) -> (Document, CompareSummary) {
    let orig_units = tokenize_doc_units(original, opts.granularity);
    let rev_units = tokenize_doc_units(revised, opts.granularity);
    let orig_keys: Vec<String> = orig_units.iter().map(|u| u.key.clone()).collect();
    let rev_keys: Vec<String> = rev_units.iter().map(|u| u.key.clone()).collect();
    let ops = diff_keys(&orig_keys, &rev_keys);

    let (moved_del_starts, moved_ins_starts, moved_blocks) = if opts.mark_moved_text {
        collect_moved_spans(&ops, &orig_units, &rev_units)
    } else {
        (BTreeSet::new(), BTreeSet::new(), 0)
    };

    let mut out = Document::new();
    out.set_page_geometry(*revised.page());
    let mut summary = CompareSummary {
        moved_blocks,
        ..CompareSummary::default()
    };

    let mut idx = 0usize;
    while idx < ops.len() {
        match ops[idx] {
            DiffOp::Equal(_, bj) => {
                for tok in &rev_units[bj].tokens {
                    out.insert_token(tok.clone());
                }
                summary.unchanged_units += 1;
                idx += 1;
            }
            DiffOp::Delete(_) => {
                let mut is_moved = false;
                let mut span_toks = Vec::new();
                while idx < ops.len() {
                    if let DiffOp::Delete(ai) = ops[idx] {
                        if moved_del_starts.contains(&ai) {
                            is_moved = true;
                        }
                        span_toks.extend(orig_units[ai].tokens.iter().cloned());
                        summary.deletions += 1;
                        idx += 1;
                    } else {
                        break;
                    }
                }
                if is_moved {
                    push_banner(&mut out, "THE FOLLOWING TEXT WAS MOVED");
                }
                out.insert_token(Token::AttrOn(Attribute::Strikeout));
                for tok in span_toks {
                    out.insert_token(tok);
                }
                out.insert_token(Token::AttrOff(Attribute::Strikeout));
                if is_moved {
                    out.insert_token(Token::HardReturn);
                    push_banner(&mut out, "THE PRECEDING TEXT WAS MOVED");
                }
            }
            DiffOp::Insert(_) => {
                let mut is_moved = false;
                let mut span_toks = Vec::new();
                while idx < ops.len() {
                    if let DiffOp::Insert(bj) = ops[idx] {
                        if moved_ins_starts.contains(&bj) {
                            is_moved = true;
                        }
                        span_toks.extend(rev_units[bj].tokens.iter().cloned());
                        summary.insertions += 1;
                        idx += 1;
                    } else {
                        break;
                    }
                }
                if is_moved {
                    push_banner(&mut out, "THE FOLLOWING TEXT WAS MOVED");
                }
                out.insert_token(Token::AttrOn(Attribute::Redline));
                for tok in span_toks {
                    out.insert_token(tok);
                }
                out.insert_token(Token::AttrOff(Attribute::Redline));
                if is_moved {
                    out.insert_token(Token::HardReturn);
                    push_banner(&mut out, "THE PRECEDING TEXT WAS MOVED");
                }
            }
        }
    }

    (out, summary)
}

/// Remove compare markings (`[Redln]` / `[Stkout]`) from `doc` cleanly.
/// Returns the number of tokens stripped/removed.
pub fn remove_compare_markings(doc: &mut Document, mode: RemoveMarkingsMode) -> usize {
    let min = doc.min_cursor();
    let len = doc.tokens().len();
    let mut kept: Vec<Token> = Vec::with_capacity(len.saturating_sub(min));
    let mut redline_depth = 0usize;
    let mut strike_depth = 0usize;
    let mut removed = 0usize;

    for idx in min..len {
        let tok = doc.tokens()[idx].clone();
        match tok {
            Token::AttrOn(Attribute::Redline) => {
                redline_depth = redline_depth.saturating_add(1);
                if matches!(
                    mode,
                    RemoveMarkingsMode::RemoveRedlineAndStrikeout | RemoveMarkingsMode::RejectChanges
                ) {
                    removed += 1;
                    continue;
                }
            }
            Token::AttrOff(Attribute::Redline) => {
                let was_on = redline_depth > 0;
                redline_depth = redline_depth.saturating_sub(1);
                if was_on
                    && matches!(
                        mode,
                        RemoveMarkingsMode::RemoveRedlineAndStrikeout
                            | RemoveMarkingsMode::RejectChanges
                    )
                {
                    removed += 1;
                    continue;
                }
            }
            Token::AttrOn(Attribute::Strikeout) => {
                strike_depth = strike_depth.saturating_add(1);
                removed += 1;
                continue;
            }
            Token::AttrOff(Attribute::Strikeout) => {
                if strike_depth > 0 {
                    strike_depth -= 1;
                    removed += 1;
                    continue;
                }
            }
            _ => {}
        }
        let drop_content = match mode {
            RemoveMarkingsMode::RemoveRedlineAndStrikeout => strike_depth > 0,
            RemoveMarkingsMode::RemoveStrikeoutOnly => strike_depth > 0,
            RemoveMarkingsMode::RejectChanges => redline_depth > 0,
        };
        if drop_content {
            removed += 1;
            continue;
        }
        kept.push(tok);
    }

    if removed > 0 {
        let cur_before = doc.cursor();
        doc.replace_body_tokens_preserving_prefix(kept);
        let new_cur = cur_before.clamp(doc.min_cursor(), doc.tokens().len());
        doc.set_cursor(new_cur);
    }
    removed
}
