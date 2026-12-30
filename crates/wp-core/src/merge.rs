//! Mail Merge, Envelopes (with USPS POSTNET WPG 2.0 barcode), Labels, and Multi-Key Sort.
//!
//! Pure safe Rust, zero external dependencies beyond existing workspace crates, and
//! deterministic `LF`-only output with optional `fixed_date` overrides for CI parity.

use crate::chart::{VectorScene, VectorShape};
use crate::codes::{
    AdvanceKind, BorderEdgeStyle, BoxAnchor, BoxHorizAlign, BoxVertAlign, BoxWrapType,
    GraphicsBoxDef, GraphicsBoxKind, RawVariableFunction, TableProMeta, Token,
};
use crate::document::Document;
use crate::prefs::ConvertPrefs;
use crate::units::Wpu;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

/// Errors raised by Mail Merge, Envelopes, Labels, or Sort operations.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum MergeError {
    #[error("merge data source has zero records")]
    EmptyDataSource,
    #[error("invalid merge filter expression: {0}")]
    InvalidFilter(String),
    #[error("record range {start}..={end} matched zero records")]
    EmptyRange { start: usize, end: usize },
    #[error("no table found at cursor for table row sort")]
    NoTableAtCursor,
    #[error("invalid label geometry: {0}")]
    InvalidLabelSpec(String),
}

/// A single record inside a `MergeDataSource`, preserving rich token streams per field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeRecord {
    pub fields: Vec<Vec<Token>>,
}

impl MergeRecord {
    pub fn field_text(&self, idx: usize) -> String {
        self.fields
            .get(idx)
            .map(|toks| {
                toks.iter()
                    .filter_map(Token::to_plain_text)
                    .collect::<String>()
            })
            .unwrap_or_default()
    }

    pub fn from_strings(values: Vec<String>) -> Self {
        let fields = values
            .into_iter()
            .map(|s| s.chars().map(char_to_token).collect())
            .collect();
        Self { fields }
    }
}

/// Tabular mail-merge data source loaded from a WP `.wpd` data doc, table, or delimited text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeDataSource {
    pub field_names: Vec<String>,
    pub records: Vec<MergeRecord>,
}

impl MergeDataSource {
    /// Resolve a field name or 1-based numeric field index to a 0-based column index.
    pub fn field_index(&self, name_or_num: &str) -> Option<usize> {
        let trimmed = name_or_num.trim();
        if let Some(idx) = self
            .field_names
            .iter()
            .position(|f| f.eq_ignore_ascii_case(trimmed))
        {
            return Some(idx);
        }
        if let Ok(one_based) = trimmed.parse::<usize>() {
            if one_based >= 1 {
                return Some(one_based - 1);
            }
        }
        None
    }

    /// Look up a field's rich tokens in `record`.
    pub fn get_tokens<'a>(&self, record: &'a MergeRecord, name_or_num: &str) -> &'a [Token] {
        self.field_index(name_or_num)
            .and_then(|idx| record.fields.get(idx))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Look up a field's plain text in `record`.
    pub fn get_text(&self, record: &MergeRecord, name_or_num: &str) -> String {
        self.field_index(name_or_num)
            .map(|idx| record.field_text(idx))
            .unwrap_or_default()
    }

    /// Parse a WP `.wpd` data file (`FIELDNAMES` + `ENDFIELD`/`ENDRECORD`, or first WP Table).
    pub fn from_wpd_data_doc(doc: &Document) -> Self {
        let tokens = doc.tokens();
        let min_c = doc.min_cursor();
        let mut field_names: Vec<String> = Vec::new();
        let mut records: Vec<MergeRecord> = Vec::new();
        let mut cur_fields: Vec<Vec<Token>> = Vec::new();
        let mut cur_toks: Vec<Token> = Vec::new();
        let mut saw_merge_markers = false;

        for idx in min_c..tokens.len() {
            let Some(tok) = tokens.get(idx) else {
                break;
            };
            if let Token::RawVariable(rv) = tok {
                if let Some(names) = rv.merge_field_names() {
                    field_names = names;
                    saw_merge_markers = true;
                    continue;
                }
                if rv.is_merge_end_field() {
                    saw_merge_markers = true;
                    trim_trailing_breaks(&mut cur_toks);
                    cur_fields.push(std::mem::take(&mut cur_toks));
                    continue;
                }
                if rv.is_merge_end_record() {
                    saw_merge_markers = true;
                    trim_trailing_breaks(&mut cur_toks);
                    if !cur_toks.is_empty() {
                        cur_fields.push(std::mem::take(&mut cur_toks));
                    }
                    if !cur_fields.is_empty() {
                        records.push(MergeRecord {
                            fields: std::mem::take(&mut cur_fields),
                        });
                    }
                    continue;
                }
            }
            cur_toks.push(tok.clone());
        }

        if saw_merge_markers {
            trim_trailing_breaks(&mut cur_toks);
            if !cur_toks.is_empty() {
                cur_fields.push(cur_toks);
            }
            if !cur_fields.is_empty() {
                records.push(MergeRecord { fields: cur_fields });
            }
            return Self {
                field_names,
                records,
            };
        }

        // Fallback: read first table in document (row 0 = headers, rows 1.. = records).
        if let Some(grid) = doc.first_table_grid_text() {
            if let Some((header, rows)) = grid.split_first() {
                field_names = header.iter().map(|s| s.trim().to_string()).collect();
                for row in rows {
                    records.push(MergeRecord::from_strings(
                        row.iter().map(|s| s.trim().to_string()).collect(),
                    ));
                }
            }
        }

        Self {
            field_names,
            records,
        }
    }

    /// Parse delimited text (CSV/TSV/custom) honoring `ConvertPrefs`.
    pub fn from_delimited_text(text: &str, prefs: &ConvertPrefs) -> Self {
        let delim = decode_delim_token(&prefs.field_delimiter, ",");
        let quote = prefs.encapsulated_char.chars().next().unwrap_or('"');
        let use_quote = !prefs.encapsulated_char.is_empty();
        let rec_sep = decode_record_delim(&prefs.record_delimiter);

        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let raw_rows = split_delimited_records(&normalized, &delim, &rec_sep, quote, use_quote);
        let mut iter = raw_rows.into_iter().filter(|r| !(r.len() == 1 && r[0].is_empty()));
        let Some(first) = iter.next() else {
            return Self::default();
        };
        let field_names: Vec<String> = first
            .into_iter()
            .map(|s| strip_chars_str(&s, &prefs.strip_chars).trim().to_string())
            .collect();
        let records = iter
            .map(|row| {
                let vals = row
                    .into_iter()
                    .map(|s| strip_chars_str(&s, &prefs.strip_chars))
                    .collect();
                MergeRecord::from_strings(vals)
            })
            .collect();
        Self {
            field_names,
            records,
        }
    }
}

/// Options controlling Mail Merge execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeOptions {
    pub separate_pages: bool,
    pub remove_blank_lines_from_empty_fields: bool,
    pub record_range: Option<(usize, usize)>,
    pub filter: Option<String>,
    pub copies_per_record: usize,
    /// Optional fixed date string (e.g., `"December 30, 2026"`) for deterministic CI output.
    pub fixed_date: Option<String>,
}

impl Default for MergeOptions {
    fn default() -> Self {
        Self {
            separate_pages: true,
            remove_blank_lines_from_empty_fields: true,
            record_range: None,
            filter: None,
            copies_per_record: 1,
            fixed_date: None,
        }
    }
}

/// Summary statistics returned by `execute_mail_merge`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeReport {
    pub total_records: usize,
    pub records_merged: usize,
    pub copies_emitted: usize,
    pub blank_lines_removed: usize,
    pub fields_substituted: usize,
}

/// Execute a WP Mail Merge combining a Form `Document` with a `MergeDataSource`.
pub fn execute_mail_merge(
    form: &Document,
    data: &MergeDataSource,
    opts: &MergeOptions,
) -> Result<(Document, MergeReport), MergeError> {
    if data.records.is_empty() {
        return Err(MergeError::EmptyDataSource);
    }

    let filter_ast = if let Some(ref expr) = opts.filter {
        let trimmed = expr.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    } else {
        None
    };

    let mut selected: Vec<usize> = Vec::new();
    for (idx, rec) in data.records.iter().enumerate() {
        let one_based = idx + 1;
        if let Some((lo, hi)) = opts.record_range {
            if one_based < lo || one_based > hi {
                continue;
            }
        }
        if let Some(ref expr) = filter_ast {
            if !eval_merge_condition(expr, data, rec)? {
                continue;
            }
        }
        selected.push(idx);
    }

    if let Some((start, end)) = opts.record_range {
        if selected.is_empty() {
            return Err(MergeError::EmptyRange { start, end });
        }
    }

    let date_str = opts
        .fixed_date
        .clone()
        .unwrap_or_else(|| "January 1, 2026".to_string());

    let mut out_doc = form.clone_shell_for_output();
    let copies = opts.copies_per_record.max(1);
    let form_tokens: Vec<Token> = form
        .tokens()
        .iter()
        .skip(form.min_cursor())
        .cloned()
        .collect();

    let mut report = MergeReport {
        total_records: data.records.len(),
        records_merged: 0,
        copies_emitted: 0,
        blank_lines_removed: 0,
        fields_substituted: 0,
    };

    let mut pos = 0usize;
    let mut emitted_any = false;
    while pos < selected.len() {
        let rec_idx = selected[pos];
        let mut cursor_pos = pos;
        for _copy in 0..copies {
            if emitted_any && opts.separate_pages {
                out_doc.insert_token(Token::HardPage);
            } else if emitted_any {
                out_doc.insert_token(Token::HardReturn);
            }

            let mut cond_stack: Vec<(bool, bool)> = Vec::new(); // (parent_active, branch_active)
            let mut line_buf: Vec<Token> = Vec::new();
            let mut line_had_empty_field = false;
            let mut line_had_visible_content = false;
            let mut local_pos = pos;

            let flush_line = |doc: &mut Document,
                              buf: &mut Vec<Token>,
                              had_empty: &mut bool,
                              had_visible: &mut bool,
                              removed: &mut usize,
                              break_tok: Option<Token>| {
                let suppress = opts.remove_blank_lines_from_empty_fields
                    && *had_empty
                    && !*had_visible
                    && buf.iter().all(|t| t.is_tab() || matches!(t, Token::Char(' ')));
                if suppress {
                    *removed += 1;
                    buf.clear();
                } else {
                    if !buf.is_empty() {
                        doc.insert_tokens(buf);
                        buf.clear();
                    }
                    if let Some(bt) = break_tok {
                        doc.insert_token(bt);
                    }
                }
                *had_empty = false;
                *had_visible = false;
            };

            for tok in &form_tokens {
                let active = cond_stack.iter().all(|&(_, b)| b);
                if let Token::RawVariable(rv) = tok {
                    if rv.is_merge_code() {
                        if let Some(expr) = rv.merge_if_expr() {
                            let parent = active;
                            let cond = if parent {
                                let rec = &data.records[selected[local_pos]];
                                eval_merge_condition(&expr, data, rec)?
                            } else {
                                false
                            };
                            cond_stack.push((parent, cond));
                            continue;
                        }
                        if let Some(fld) = rv.merge_if_blank_field() {
                            let parent = active;
                            let cond = if parent {
                                let rec = &data.records[selected[local_pos]];
                                data.get_text(rec, &fld).trim().is_empty()
                            } else {
                                false
                            };
                            cond_stack.push((parent, cond));
                            continue;
                        }
                        if let Some(fld) = rv.merge_if_not_blank_field() {
                            let parent = active;
                            let cond = if parent {
                                let rec = &data.records[selected[local_pos]];
                                !data.get_text(rec, &fld).trim().is_empty()
                            } else {
                                false
                            };
                            cond_stack.push((parent, cond));
                            continue;
                        }
                        if rv.is_merge_else() {
                            if let Some((parent, branch)) = cond_stack.last_mut() {
                                *branch = *parent && !*branch;
                            }
                            continue;
                        }
                        if rv.is_merge_endif() {
                            cond_stack.pop();
                            continue;
                        }
                        if !active {
                            continue;
                        }
                        if let Some(name) = rv.merge_field_name() {
                            let rec = &data.records[selected[local_pos]];
                            let toks = data.get_tokens(rec, &name);
                            if toks.is_empty()
                                || toks
                                    .iter()
                                    .filter_map(Token::to_plain_text)
                                    .all(|c| c.is_whitespace())
                            {
                                line_had_empty_field = true;
                            } else {
                                line_had_visible_content = true;
                                line_buf.extend_from_slice(toks);
                            }
                            report.fields_substituted += 1;
                            continue;
                        }
                        if rv.is_merge_date() {
                            for ch in date_str.chars() {
                                line_buf.push(Token::Char(ch));
                            }
                            line_had_visible_content = true;
                            report.fields_substituted += 1;
                            continue;
                        }
                        if rv.is_merge_next_record() {
                            if local_pos + 1 < selected.len() {
                                local_pos += 1;
                            }
                            continue;
                        }
                        // Ignore FIELDNAMES, COMMENT, ENDFIELD, ENDRECORD in form output.
                        continue;
                    }
                }
                if !active {
                    continue;
                }
                match &*tok.typed() {
                    Token::HardReturn => flush_line(
                        &mut out_doc,
                        &mut line_buf,
                        &mut line_had_empty_field,
                        &mut line_had_visible_content,
                        &mut report.blank_lines_removed,
                        Some(Token::HardReturn),
                    ),
                    Token::HardPage => flush_line(
                        &mut out_doc,
                        &mut line_buf,
                        &mut line_had_empty_field,
                        &mut line_had_visible_content,
                        &mut report.blank_lines_removed,
                        Some(Token::HardPage),
                    ),
                    _ => {
                        if let Some(ch) = tok.to_plain_text() {
                            if !ch.is_whitespace() {
                                line_had_visible_content = true;
                            }
                        } else {
                            // Keep formatting codes without counting as visible text on blank-field lines.
                        }
                        line_buf.push(tok.clone());
                    }
                }
            }
            flush_line(
                &mut out_doc,
                &mut line_buf,
                &mut line_had_empty_field,
                &mut line_had_visible_content,
                &mut report.blank_lines_removed,
                None,
            );

            emitted_any = true;
            report.copies_emitted += 1;
            cursor_pos = local_pos;
        }
        let _ = rec_idx;
        report.records_merged += 1;
        pos = cursor_pos + 1;
    }

    out_doc.move_cursor_doc_start();
    Ok((out_doc, report))
}

/// Evaluate a boolean merge condition (`field="val"`, `num>=10`, `state!="NY"`, `city CONTAINS "San"`).
fn eval_merge_condition(
    expr: &str,
    data: &MergeDataSource,
    record: &MergeRecord,
) -> Result<bool, MergeError> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Ok(false);
    }
    if let Some((lhs, rhs)) = split_top_level_bool(trimmed, '|') {
        return Ok(eval_merge_condition(lhs, data, record)?
            || eval_merge_condition(rhs, data, record)?);
    }
    if let Some((lhs, rhs)) = split_top_level_bool(trimmed, '&') {
        return Ok(eval_merge_condition(lhs, data, record)?
            && eval_merge_condition(rhs, data, record)?);
    }
    if let Some(rest) = trimmed.strip_prefix('!') {
        return Ok(!eval_merge_condition(rest, data, record)?);
    }

    let upper = trimmed.to_ascii_uppercase();
    if let Some(pos) = upper.find(" CONTAINS ") {
        let lhs = resolve_operand(&trimmed[..pos], data, record);
        let rhs = resolve_operand(&trimmed[pos + 10..], data, record);
        return Ok(lhs.to_ascii_lowercase().contains(&rhs.to_ascii_lowercase()));
    }

    for op in ["!=", "<>", "<=", ">=", "=", "<", ">"] {
        if let Some(pos) = find_outside_quotes(trimmed, op) {
            let lhs = resolve_operand(&trimmed[..pos], data, record);
            let rhs = resolve_operand(&trimmed[pos + op.len()..], data, record);
            return Ok(compare_merge_values(&lhs, &rhs, op));
        }
    }

    // Bare field name evaluates true when non-empty.
    Ok(!data.get_text(record, trimmed).trim().is_empty())
}

fn resolve_operand(raw: &str, data: &MergeDataSource, record: &MergeRecord) -> String {
    let t = raw.trim();
    if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
        || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
    {
        return t[1..t.len() - 1].to_string();
    }
    if t.parse::<f64>().is_ok() {
        return t.to_string();
    }
    if let Some(idx) = data.field_index(t) {
        return record.field_text(idx).trim().to_string();
    }
    t.to_string()
}

fn compare_merge_values(lhs: &str, rhs: &str, op: &str) -> bool {
    if let (Ok(a), Ok(b)) = (
        lhs.trim().replace(',', "").parse::<f64>(),
        rhs.trim().replace(',', "").parse::<f64>(),
    ) {
        return match op {
            "=" => (a - b).abs() < 1e-9,
            "!=" | "<>" => (a - b).abs() >= 1e-9,
            "<" => a < b,
            "<=" => a <= b,
            ">" => a > b,
            ">=" => a >= b,
            _ => false,
        };
    }
    let la = lhs.to_ascii_lowercase();
    let lb = rhs.to_ascii_lowercase();
    match op {
        "=" => la == lb,
        "!=" | "<>" => la != lb,
        "<" => la < lb,
        "<=" => la <= lb,
        ">" => la > lb,
        ">=" => la >= lb,
        _ => false,
    }
}

fn split_top_level_bool(s: &str, sep: char) -> Option<(&str, &str)> {
    let mut in_quote = false;
    let mut qch = '\0';
    for (idx, ch) in s.char_indices() {
        if in_quote {
            if ch == qch {
                in_quote = false;
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            in_quote = true;
            qch = ch;
        } else if ch == sep {
            return Some((&s[..idx], &s[idx + ch.len_utf8()..]));
        }
    }
    None
}

fn find_outside_quotes(s: &str, needle: &str) -> Option<usize> {
    let mut in_quote = false;
    let mut qch = '\0';
    let bytes = s.as_bytes();
    let nbytes = needle.as_bytes();
    let mut i = 0usize;
    while i + nbytes.len() <= bytes.len() {
        let ch = bytes[i] as char;
        if in_quote {
            if ch == qch {
                in_quote = false;
            }
            i += 1;
            continue;
        }
        if ch == '"' || ch == '\'' {
            in_quote = true;
            qch = ch;
            i += 1;
            continue;
        }
        if &bytes[i..i + nbytes.len()] == nbytes {
            return Some(i);
        }
        i += 1;
    }
    None
}

// ---- Envelopes & USPS POSTNET Barcode ----

/// Standard WordPerfect Envelope sizes (width × height in WPU, landscape orientation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvelopeSize {
    /// US #10 Commercial (9.5" × 4.125").
    Com10,
    /// US #9 Commercial (8.875" × 3.875").
    Com9,
    /// US Monarch (7.5" × 3.875").
    Monarch,
    /// ISO DL (220mm × 110mm).
    Dl,
    /// ISO C5 (229mm × 162mm).
    C5,
    Custom { width_wpu: i32, height_wpu: i32 },
}

impl Default for EnvelopeSize {
    fn default() -> Self {
        Self::Com10
    }
}

impl EnvelopeSize {
    pub fn dimensions_wpu(self) -> (i32, i32) {
        match self {
            EnvelopeSize::Com10 => (11_400, 4_950),
            EnvelopeSize::Com9 => (10_650, 4_650),
            EnvelopeSize::Monarch => (9_000, 4_650),
            EnvelopeSize::Dl => (10_394, 5_197),
            EnvelopeSize::C5 => (10_819, 7_654),
            EnvelopeSize::Custom {
                width_wpu,
                height_wpu,
            } => (width_wpu.max(2400), height_wpu.max(1200)),
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "com9" | "#9" | "9" => Self::Com9,
            "monarch" => Self::Monarch,
            "dl" => Self::Dl,
            "c5" => Self::C5,
            _ => Self::Com10,
        }
    }
}

/// Parameters for generating an Envelope document or prepending/appending to a letter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvelopeSpec {
    pub size: EnvelopeSize,
    pub return_address: String,
    pub mailing_address: String,
    pub include_postnet: bool,
    pub postnet_zip: Option<String>,
}

impl Default for EnvelopeSpec {
    fn default() -> Self {
        Self {
            size: EnvelopeSize::Com10,
            return_address: String::new(),
            mailing_address: String::new(),
            include_postnet: true,
            postnet_zip: None,
        }
    }
}

/// Heuristically detect the mailing address block from a letter `Document`.
pub fn detect_mailing_address(doc: &Document) -> Option<String> {
    let text = doc.plain_text();
    let lines: Vec<&str> = text.lines().collect();
    let mut best: Vec<String> = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    for line in lines {
        let t = line.trim();
        if t.is_empty() {
            if cur.len() >= 2 && cur.len() <= 6 {
                if cur.iter().any(|l| extract_zip_digits(l).is_some()) {
                    return Some(cur.join("\n"));
                }
                if best.is_empty() {
                    best = cur.clone();
                }
            }
            cur.clear();
        } else if t.to_ascii_lowercase().starts_with("dear ") {
            break;
        } else {
            cur.push(t.to_string());
        }
    }
    if cur.len() >= 2 && cur.len() <= 6 {
        if cur.iter().any(|l| extract_zip_digits(l).is_some()) || best.is_empty() {
            best = cur;
        }
    }
    if best.is_empty() {
        None
    } else {
        Some(best.join("\n"))
    }
}

/// Extract a 5, 9, or 11-digit USPS ZIP code from an address string.
pub fn extract_zip_digits(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    let mut best: Option<String> = None;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let mut digits = String::new();
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '-') {
                if chars[j].is_ascii_digit() {
                    digits.push(chars[j]);
                }
                j += 1;
            }
            if matches!(digits.len(), 5 | 9 | 11) {
                best = Some(digits);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    best
}

/// Encode a USPS POSTNET barcode into pure-integer WPG 2.0 vector bytes.
pub fn encode_postnet_wpg2(zip_raw: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = zip_raw
        .bytes()
        .filter(|b| b.is_ascii_digit())
        .map(|b| b - b'0')
        .collect();
    let payload: Vec<u8> = match digits.len() {
        5 | 9 | 11 => digits,
        n if n > 11 => digits[..11].to_vec(),
        n if n >= 5 => digits[..5].to_vec(),
        _ => return None,
    };
    let sum: u32 = payload.iter().map(|&d| d as u32).sum();
    let check = ((10 - (sum % 10)) % 10) as u8;
    let mut full = payload;
    full.push(check);

    const PATTERNS: [[u8; 5]; 10] = [
        [1, 1, 0, 0, 0], // 0
        [0, 0, 0, 1, 1], // 1
        [0, 0, 1, 0, 1], // 2
        [0, 0, 1, 1, 0], // 3
        [0, 1, 0, 0, 1], // 4
        [0, 1, 0, 1, 0], // 5
        [0, 1, 1, 0, 0], // 6
        [1, 0, 0, 0, 1], // 7
        [1, 0, 0, 1, 0], // 8
        [1, 0, 1, 0, 0], // 9
    ];

    let mut bars: Vec<u8> = Vec::with_capacity(full.len() * 5 + 2);
    bars.push(1); // Start frame bar (tall)
    for d in full {
        bars.extend_from_slice(&PATTERNS[d as usize]);
    }
    bars.push(1); // Stop frame bar (tall)

    // Standard USPS POSTNET dimensions in WPU (1200 WPU/in):
    // bar width ≈ 0.020" (24 WPU), pitch ≈ 0.045" (54 WPU), tall ≈ 0.125" (150 WPU), short ≈ 0.050" (60 WPU).
    let pitch = 54i32;
    let bar_w = 24i32;
    let tall_h = 150i32;
    let short_h = 60i32;
    let total_w = (bars.len() as i32) * pitch + bar_w;
    let mut shapes = Vec::with_capacity(bars.len());
    for (i, &tall) in bars.iter().enumerate() {
        let h = if tall == 1 { tall_h } else { short_h };
        let x = (i as i32) * pitch;
        let y = tall_h - h;
        shapes.push(VectorShape::Rect {
            x,
            y,
            w: bar_w,
            h,
            radius_wpu: 0,
            fill_rgb: Some([0, 0, 0]),
            stroke_rgb: None,
            stroke_wpu: 0,
        });
    }
    let scene = VectorScene {
        width_wpu: total_w,
        height_wpu: tall_h,
        bg_rgb: Some([255, 255, 255]),
        shapes,
    };
    Some(scene.to_wpg2_bytes())
}

/// Build a standalone envelope `Document` formatted with exact paper size, advances, and optional POSTNET barcode.
pub fn build_envelope_document(spec: &EnvelopeSpec) -> Document {
    let (w, h) = spec.size.dimensions_wpu();
    let mut doc = Document::new();
    doc.insert_paper_size(Wpu(w), Wpu(h));
    doc.insert_token(Token::MarginLeft(Wpu(300)));
    doc.insert_token(Token::MarginRight(Wpu(300)));
    doc.insert_token(Token::MarginTop(Wpu(300)));
    doc.insert_token(Token::MarginBottom(Wpu(300)));

    if !spec.return_address.trim().is_empty() {
        for (i, line) in spec.return_address.lines().enumerate() {
            if i > 0 {
                doc.insert_token(Token::HardReturn);
            }
            doc.insert_str(line.trim_end());
        }
    }

    let mail_x = (w * 42) / 100; // ~4.0" on #10 envelope
    let mail_y = (h * 45) / 100; // ~1.85"–2.0" on #10 envelope
    doc.insert_token(Token::HardReturn);
    doc.insert_advance(AdvanceKind::FromTopEdge, mail_y);
    doc.insert_token(Token::MarginLeft(Wpu(mail_x)));

    if spec.include_postnet {
        let zip = spec
            .postnet_zip
            .clone()
            .or_else(|| extract_zip_digits(&spec.mailing_address));
        if let Some(z) = zip {
            if let Some(wpg) = encode_postnet_wpg2(&z) {
                let mut bdef = GraphicsBoxDef::default();
                bdef.kind = GraphicsBoxKind::Image;
                bdef.anchor = BoxAnchor::Paragraph;
                bdef.horiz_align = BoxHorizAlign::Left;
                bdef.vert_align = BoxVertAlign::Top;
                bdef.wrap = BoxWrapType::NeitherSide;
                bdef.width_wpu = 3400;
                bdef.height_wpu = 190;
                bdef.outside_space_wpu = 40;
                bdef.inside_pad_wpu = 0;
                bdef.border = BorderEdgeStyle::none();
                let _ = doc.insert_image_box(&wpg, bdef, None);
                doc.insert_token(Token::HardReturn);
            }
        }
    }

    for (i, line) in spec.mailing_address.lines().enumerate() {
        if i > 0 {
            doc.insert_token(Token::HardReturn);
        }
        doc.insert_str(line.trim_end());
    }

    doc.move_cursor_doc_start();
    doc
}

/// Append an envelope page to an existing `Document` (after a hard page break).
pub fn append_envelope_to_document(doc: &mut Document, spec: &EnvelopeSpec) {
    let env = build_envelope_document(spec);
    doc.move_cursor_doc_end();
    doc.insert_token(Token::HardPage);
    let toks: Vec<Token> = env.tokens().iter().skip(env.min_cursor()).cloned().collect();
    // Copy graphics data packets if present, remapping PIDs inside 0xDB 0x80.
    let mut pid_map: BTreeMap<u16, u16> = BTreeMap::new();
    for tok in &toks {
        if let Token::RawVariable(rv) = tok {
            if let Some((bdef, cpid, cap_pid)) = rv.graphics_box_full() {
                if cpid > 0 {
                    if let Some(bytes) = env
                        .wpd_prefix()
                        .and_then(|p| p.graphics_data_bytes(cpid))
                    {
                        let new_pid = *pid_map
                            .entry(cpid)
                            .or_insert_with(|| doc.add_graphics_data_packet_public(bytes));
                        let mut updated = bdef;
                        updated.kind = GraphicsBoxKind::Image;
                        doc.insert_token(Token::RawVariable(
                            RawVariableFunction::graphics_box_code(&updated, new_pid, cap_pid),
                        ));
                        continue;
                    }
                }
            }
        }
        doc.insert_token(tok.clone());
    }
}

// ---- Labels ----

/// Built-in Avery label sheet presets (dimensions in WPU, 1200 WPU/in).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelPreset {
    Avery5160,
    Avery5161,
    Avery5162,
    Avery5163,
    Avery5164,
    Avery5167,
    Avery5371,
    Custom,
}

impl Default for LabelPreset {
    fn default() -> Self {
        Self::Avery5160
    }
}

impl LabelPreset {
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "5161" | "avery5161" | "avery_5161" => Self::Avery5161,
            "5162" | "avery5162" | "avery_5162" => Self::Avery5162,
            "5163" | "avery5163" | "avery_5163" => Self::Avery5163,
            "5164" | "avery5164" | "avery_5164" => Self::Avery5164,
            "5167" | "avery5167" | "avery_5167" => Self::Avery5167,
            "5371" | "avery5371" | "avery_5371" => Self::Avery5371,
            "custom" => Self::Custom,
            _ => Self::Avery5160,
        }
    }

    pub fn spec(self) -> LabelSpec {
        match self {
            LabelPreset::Avery5160 => LabelSpec {
                preset: self,
                cols: 3,
                rows: 10,
                label_width_wpu: 3150,
                label_height_wpu: 1200,
                margin_left_wpu: 225,
                margin_top_wpu: 600,
                col_gap_wpu: 150,
                row_gap_wpu: 0,
                page_width_wpu: 10_200,
                page_height_wpu: 13_200,
            },
            LabelPreset::Avery5161 => LabelSpec {
                preset: self,
                cols: 2,
                rows: 10,
                label_width_wpu: 4800,
                label_height_wpu: 1200,
                margin_left_wpu: 188,
                margin_top_wpu: 600,
                col_gap_wpu: 225,
                row_gap_wpu: 0,
                page_width_wpu: 10_200,
                page_height_wpu: 13_200,
            },
            LabelPreset::Avery5162 => LabelSpec {
                preset: self,
                cols: 2,
                rows: 7,
                label_width_wpu: 4800,
                label_height_wpu: 1600,
                margin_left_wpu: 188,
                margin_top_wpu: 1000,
                col_gap_wpu: 225,
                row_gap_wpu: 0,
                page_width_wpu: 10_200,
                page_height_wpu: 13_200,
            },
            LabelPreset::Avery5163 => LabelSpec {
                preset: self,
                cols: 2,
                rows: 5,
                label_width_wpu: 4800,
                label_height_wpu: 2400,
                margin_left_wpu: 188,
                margin_top_wpu: 600,
                col_gap_wpu: 225,
                row_gap_wpu: 0,
                page_width_wpu: 10_200,
                page_height_wpu: 13_200,
            },
            LabelPreset::Avery5164 => LabelSpec {
                preset: self,
                cols: 2,
                rows: 3,
                label_width_wpu: 4800,
                label_height_wpu: 3996,
                margin_left_wpu: 188,
                margin_top_wpu: 600,
                col_gap_wpu: 225,
                row_gap_wpu: 0,
                page_width_wpu: 10_200,
                page_height_wpu: 13_200,
            },
            LabelPreset::Avery5167 => LabelSpec {
                preset: self,
                cols: 4,
                rows: 20,
                label_width_wpu: 2100,
                label_height_wpu: 600,
                margin_left_wpu: 360,
                margin_top_wpu: 600,
                col_gap_wpu: 360,
                row_gap_wpu: 0,
                page_width_wpu: 10_200,
                page_height_wpu: 13_200,
            },
            LabelPreset::Avery5371 | LabelPreset::Custom => LabelSpec {
                preset: self,
                cols: 2,
                rows: 5,
                label_width_wpu: 4200,
                label_height_wpu: 2400,
                margin_left_wpu: 900,
                margin_top_wpu: 600,
                col_gap_wpu: 0,
                row_gap_wpu: 0,
                page_width_wpu: 10_200,
                page_height_wpu: 13_200,
            },
        }
    }
}

/// Label sheet physical geometry in WPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelSpec {
    pub preset: LabelPreset,
    pub cols: usize,
    pub rows: usize,
    pub label_width_wpu: i32,
    pub label_height_wpu: i32,
    pub margin_left_wpu: i32,
    pub margin_top_wpu: i32,
    pub col_gap_wpu: i32,
    pub row_gap_wpu: i32,
    pub page_width_wpu: i32,
    pub page_height_wpu: i32,
}

impl Default for LabelSpec {
    fn default() -> Self {
        LabelPreset::Avery5160.spec()
    }
}

/// Build a multi-page label sheet `Document` using borderless WP tables (`0xD4 0x2A`).
pub fn build_labels_document(
    spec: &LabelSpec,
    labels: &[String],
) -> Result<Document, MergeError> {
    if spec.cols == 0 || spec.rows == 0 || spec.label_width_wpu < 120 {
        return Err(MergeError::InvalidLabelSpec(
            "cols, rows, and label width must be positive".to_string(),
        ));
    }
    let mut doc = Document::new();
    doc.insert_paper_size(Wpu(spec.page_width_wpu), Wpu(spec.page_height_wpu));
    doc.insert_token(Token::MarginLeft(Wpu(spec.margin_left_wpu)));
    let right_m = (spec.page_width_wpu
        - spec.margin_left_wpu
        - (spec.cols as i32) * spec.label_width_wpu
        - (spec.cols.saturating_sub(1) as i32) * spec.col_gap_wpu)
        .max(120);
    doc.insert_token(Token::MarginRight(Wpu(right_m)));
    doc.insert_token(Token::MarginTop(Wpu(spec.margin_top_wpu)));
    doc.insert_token(Token::MarginBottom(Wpu(300)));

    let per_page = spec.cols * spec.rows;
    let items: Vec<String> = if labels.is_empty() {
        vec![String::new(); per_page]
    } else {
        labels.to_vec()
    };

    let widths: Vec<i32> = vec![spec.label_width_wpu; spec.cols];
    for (page_idx, chunk) in items.chunks(per_page).enumerate() {
        if page_idx > 0 {
            doc.insert_token(Token::HardPage);
        }
        let rows_needed = chunk.len().div_ceil(spec.cols).min(spec.rows).max(1);
        let mut cells = Vec::with_capacity(rows_needed * spec.cols);
        for i in 0..(rows_needed * spec.cols) {
            let txt = chunk.get(i).map(String::as_str).unwrap_or("");
            let mut toks = Vec::new();
            for (li, line) in txt.lines().enumerate() {
                if li > 0 {
                    toks.push(Token::HardReturn);
                }
                for ch in line.chars() {
                    toks.push(char_to_token(ch));
                }
            }
            cells.push(toks);
        }
        let meta = TableProMeta {
            name: format!("Labels{}", page_idx + 1),
            header_rows: 0,
            default_border: BorderEdgeStyle::none(),
            ..TableProMeta::default()
        };
        doc.insert_token(Token::RawVariable(RawVariableFunction::table_pro_meta_code(
            &meta,
        )));
        doc.insert_table(spec.cols, rows_needed, Some(&widths), &cells, None);
    }

    doc.move_cursor_doc_start();
    Ok(doc)
}

// ---- Multi-Key Sort ----

/// Record granularity for `sort_document`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortRecordType {
    #[default]
    Line,
    Paragraph,
    MergeRecord,
    TableRow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortKeyType {
    #[default]
    Alpha,
    Numeric,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    #[default]
    Ascending,
    Descending,
}

/// One sort key definition (1-based `field`, `line`, `word`; negative `word` indexes from end).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortKey {
    pub key_type: SortKeyType,
    pub order: SortOrder,
    pub field: usize,
    pub line: usize,
    pub word: i32,
}

impl Default for SortKey {
    fn default() -> Self {
        Self {
            key_type: SortKeyType::Alpha,
            order: SortOrder::Ascending,
            field: 1,
            line: 1,
            word: 1,
        }
    }
}

/// Options controlling `sort_document`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortOptions {
    pub record_type: SortRecordType,
    pub keys: Vec<SortKey>,
    pub case_sensitive: bool,
    pub select_expr: Option<String>,
    pub field_separator: char,
}

impl Default for SortOptions {
    fn default() -> Self {
        Self {
            record_type: SortRecordType::Line,
            keys: vec![SortKey::default()],
            case_sensitive: false,
            select_expr: None,
            field_separator: '\t',
        }
    }
}

/// Stably sort lines, paragraphs, merge records, or table rows in a `Document`.
pub fn sort_document(doc: &mut Document, opts: &SortOptions) -> Result<usize, MergeError> {
    let keys = if opts.keys.is_empty() {
        vec![SortKey::default()]
    } else {
        opts.keys.clone()
    };

    match opts.record_type {
        SortRecordType::TableRow => {
            let count = doc
                .sort_table_rows_at_cursor(|row_cells| {
                    let keep = if let Some(ref expr) = opts.select_expr {
                        if expr.trim().is_empty() {
                            true
                        } else {
                            eval_sort_select(expr, row_cells, &keys, opts)
                        }
                    } else {
                        true
                    };
                    keep
                }, |a_cells, b_cells| {
                    compare_record_cells(a_cells, b_cells, &keys, opts)
                })
                .ok_or(MergeError::NoTableAtCursor)?;
            Ok(count)
        }
        SortRecordType::Line => {
            let min_c = doc.min_cursor();
            let toks: Vec<Token> = doc.tokens().iter().skip(min_c).cloned().collect();
            let mut records: Vec<Vec<Token>> = Vec::new();
            let mut cur = Vec::new();
            for t in toks {
                if matches!(t, Token::HardReturn) {
                    records.push(std::mem::take(&mut cur));
                } else {
                    cur.push(t);
                }
            }
            if !cur.is_empty() {
                records.push(cur);
            }
            let count = sort_token_records(&mut records, &keys, opts);
            let mut rebuilt = Vec::new();
            for (i, rec) in records.into_iter().enumerate() {
                if i > 0 {
                    rebuilt.push(Token::HardReturn);
                }
                rebuilt.extend(rec);
            }
            let end_len = doc.tokens().len();
            doc.replace_range_with_tokens(min_c, end_len, &rebuilt);
            doc.move_cursor_doc_start();
            Ok(count)
        }
        SortRecordType::Paragraph => {
            let min_c = doc.min_cursor();
            let toks: Vec<Token> = doc.tokens().iter().skip(min_c).cloned().collect();
            let mut records: Vec<Vec<Token>> = Vec::new();
            let mut cur = Vec::new();
            let mut prev_hr = false;
            for t in toks {
                let is_hr = matches!(t, Token::HardReturn);
                if is_hr && prev_hr {
                    if cur.last() == Some(&Token::HardReturn) {
                        cur.pop();
                    }
                    if !cur.is_empty() {
                        records.push(std::mem::take(&mut cur));
                    }
                    prev_hr = false;
                } else {
                    prev_hr = is_hr;
                    cur.push(t);
                }
            }
            if !cur.is_empty() {
                records.push(cur);
            }
            let count = sort_token_records(&mut records, &keys, opts);
            let mut rebuilt = Vec::new();
            for (i, rec) in records.into_iter().enumerate() {
                if i > 0 {
                    rebuilt.push(Token::HardReturn);
                    rebuilt.push(Token::HardReturn);
                }
                rebuilt.extend(rec);
            }
            let end_len = doc.tokens().len();
            doc.replace_range_with_tokens(min_c, end_len, &rebuilt);
            doc.move_cursor_doc_start();
            Ok(count)
        }
        SortRecordType::MergeRecord => {
            let min_c = doc.min_cursor();
            let toks: Vec<Token> = doc.tokens().iter().skip(min_c).cloned().collect();
            let mut header: Vec<Token> = Vec::new();
            let mut records: Vec<Vec<Token>> = Vec::new();
            let mut cur = Vec::new();
            for t in toks {
                if let Token::RawVariable(ref rv) = t {
                    if rv.merge_field_names().is_some() {
                        header.push(t);
                        continue;
                    }
                    if rv.is_merge_end_record() {
                        cur.push(t);
                        records.push(std::mem::take(&mut cur));
                        continue;
                    }
                }
                cur.push(t);
            }
            let tail = if !cur.is_empty() && cur.iter().any(|t| t.to_plain_text().is_some_and(|c| !c.is_whitespace())) {
                Some(cur)
            } else {
                None
            };
            let count = sort_token_records(&mut records, &keys, opts);
            let mut rebuilt = header;
            for rec in records {
                rebuilt.extend(rec);
            }
            if let Some(t) = tail {
                rebuilt.extend(t);
            }
            let end_len = doc.tokens().len();
            doc.replace_range_with_tokens(min_c, end_len, &rebuilt);
            doc.move_cursor_doc_start();
            Ok(count)
        }
    }
}

fn sort_token_records(
    records: &mut Vec<Vec<Token>>,
    keys: &[SortKey],
    opts: &SortOptions,
) -> usize {
    if let Some(ref expr) = opts.select_expr {
        let trimmed = expr.trim();
        if !trimmed.is_empty() {
            records.retain(|rec| {
                let fields = split_record_into_fields(rec, opts);
                eval_sort_select(trimmed, &fields, keys, opts)
            });
        }
    }
    records.sort_by(|a, b| {
        let fa = split_record_into_fields(a, opts);
        let fb = split_record_into_fields(b, opts);
        compare_record_cells(&fa, &fb, keys, opts)
    });
    records.len()
}

fn split_record_into_fields(rec: &[Token], opts: &SortOptions) -> Vec<String> {
    if opts.record_type == SortRecordType::MergeRecord {
        let mut fields = Vec::new();
        let mut cur = String::new();
        for t in rec {
            if let Token::RawVariable(rv) = t {
                if rv.is_merge_end_field() {
                    fields.push(std::mem::take(&mut cur));
                    continue;
                }
                if rv.is_merge_end_record() {
                    continue;
                }
            }
            if let Some(ch) = t.to_plain_text() {
                cur.push(ch);
            }
        }
        if !cur.is_empty() {
            fields.push(cur);
        }
        return fields;
    }
    let plain: String = rec.iter().filter_map(Token::to_plain_text).collect();
    if opts.field_separator == '\0' {
        vec![plain]
    } else {
        plain
            .split(opts.field_separator)
            .map(str::to_string)
            .collect()
    }
}

fn extract_sort_key_value(fields: &[String], key: &SortKey) -> String {
    let field_idx = key.field.saturating_sub(1);
    let field_txt = fields.get(field_idx).map(String::as_str).unwrap_or("");
    let line_idx = key.line.saturating_sub(1);
    let line_txt = field_txt.lines().nth(line_idx).unwrap_or("");
    if key.word == 0 {
        return line_txt.trim().to_string();
    }
    let words: Vec<&str> = line_txt.split_whitespace().collect();
    if words.is_empty() {
        return String::new();
    }
    let w_opt = if key.word > 0 {
        words.get((key.word - 1) as usize).copied()
    } else {
        let from_end = (-key.word) as usize;
        if from_end <= words.len() {
            words.get(words.len() - from_end).copied()
        } else {
            None
        }
    };
    w_opt.unwrap_or("").to_string()
}

fn compare_record_cells(
    a_fields: &[String],
    b_fields: &[String],
    keys: &[SortKey],
    opts: &SortOptions,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    for key in keys {
        let va = extract_sort_key_value(a_fields, key);
        let vb = extract_sort_key_value(b_fields, key);
        let ord = match key.key_type {
            SortKeyType::Numeric => {
                let na = parse_loose_number(&va);
                let nb = parse_loose_number(&vb);
                na.partial_cmp(&nb).unwrap_or(Ordering::Equal)
            }
            SortKeyType::Alpha => {
                if opts.case_sensitive {
                    va.cmp(&vb)
                } else {
                    va.to_ascii_lowercase().cmp(&vb.to_ascii_lowercase())
                }
            }
        };
        let ord = if key.order == SortOrder::Descending {
            ord.reverse()
        } else {
            ord
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    Ordering::Equal
}

fn parse_loose_number(s: &str) -> f64 {
    let cleaned: String = s
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | '-'))
        .collect();
    cleaned.parse::<f64>().unwrap_or(0.0)
}

fn eval_sort_select(expr: &str, fields: &[String], keys: &[SortKey], opts: &SortOptions) -> bool {
    let trimmed = expr.trim();
    if let Some((lhs, rhs)) = split_top_level_bool(trimmed, '|') {
        return eval_sort_select(lhs, fields, keys, opts)
            || eval_sort_select(rhs, fields, keys, opts);
    }
    if let Some((lhs, rhs)) = split_top_level_bool(trimmed, '&') {
        return eval_sort_select(lhs, fields, keys, opts)
            && eval_sort_select(rhs, fields, keys, opts);
    }
    if let Some(rest) = trimmed.strip_prefix('!') {
        return !eval_sort_select(rest, fields, keys, opts);
    }
    let resolve = |raw: &str| -> String {
        let t = raw.trim();
        if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
            || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
        {
            return t[1..t.len() - 1].to_string();
        }
        let low = t.to_ascii_lowercase();
        if let Some(num) = low.strip_prefix("key") {
            if let Ok(k_idx) = num.parse::<usize>() {
                if let Some(k) = keys.get(k_idx.saturating_sub(1)) {
                    return extract_sort_key_value(fields, k);
                }
            }
        }
        let _ = opts;
        t.to_string()
    };
    for op in ["!=", "<>", "<=", ">=", "=", "<", ">"] {
        if let Some(pos) = find_outside_quotes(trimmed, op) {
            let lhs = resolve(&trimmed[..pos]);
            let rhs = resolve(&trimmed[pos + op.len()..]);
            return compare_merge_values(&lhs, &rhs, op);
        }
    }
    true
}

// ---- Helpers ----

fn char_to_token(ch: char) -> Token {
    match ch {
        '\n' => Token::HardReturn,
        '\t' => Token::Tab,
        '\u{00A0}' => Token::HardSpace,
        '\u{000C}' => Token::HardPage,
        other => Token::Char(other),
    }
}

fn trim_trailing_breaks(toks: &mut Vec<Token>) {
    while matches!(toks.last(), Some(Token::HardReturn | Token::SoftReturn)) {
        toks.pop();
    }
}

fn decode_delim_token(raw: &str, fallback: &str) -> String {
    if raw.is_empty() {
        return fallback.to_string();
    }
    raw.replace("[TAB]", "\t")
        .replace("\\t", "\t")
        .replace("[SPACE]", " ")
}

fn decode_record_delim(raw: &str) -> String {
    if raw.is_empty() || raw.eq_ignore_ascii_case("[LF]") || raw.eq_ignore_ascii_case("[HRt]") {
        "\n".to_string()
    } else {
        raw.replace("[LF]", "\n")
            .replace("[CR]", "\n")
            .replace("[CRLF]", "\n")
            .replace("\\n", "\n")
    }
}

fn strip_chars_str(s: &str, strip: &str) -> String {
    if strip.is_empty() {
        return s.to_string();
    }
    s.chars().filter(|c| !strip.contains(*c)).collect()
}

fn split_delimited_records(
    input: &str,
    field_delim: &str,
    rec_delim: &str,
    quote: char,
    use_quote: bool,
) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut cur_row = Vec::new();
    let mut cur_field = String::new();
    let mut in_quote = false;
    let chars: Vec<char> = input.chars().collect();
    let fd: Vec<char> = field_delim.chars().collect();
    let rd: Vec<char> = rec_delim.chars().collect();
    let mut i = 0usize;

    while i < chars.len() {
        if use_quote && chars[i] == quote {
            if in_quote && i + 1 < chars.len() && chars[i + 1] == quote {
                cur_field.push(quote);
                i += 2;
                continue;
            }
            in_quote = !in_quote;
            i += 1;
            continue;
        }
        if !in_quote && !fd.is_empty() && chars[i..].starts_with(&fd) {
            cur_row.push(std::mem::take(&mut cur_field));
            i += fd.len();
            continue;
        }
        if !in_quote && !rd.is_empty() && chars[i..].starts_with(&rd) {
            cur_row.push(std::mem::take(&mut cur_field));
            rows.push(std::mem::take(&mut cur_row));
            i += rd.len();
            continue;
        }
        cur_field.push(chars[i]);
        i += 1;
    }
    if !cur_field.is_empty() || !cur_row.is_empty() {
        cur_row.push(cur_field);
        rows.push(cur_row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::Attribute;

    #[test]
    fn mail_merge_evaluates_fields_if_blank_next_record_and_formatting() {
        let mut data = Document::new();
        data.insert_merge_field_names(&["First", "Last", "Title", "City", "Amount"]);
        data.insert_str("Alice");
        data.insert_merge_end_field();
        data.insert_str("Smith");
        data.insert_merge_end_field();
        data.insert_str("VP");
        data.insert_merge_end_field();
        data.insert_str("Boston");
        data.insert_merge_end_field();
        data.insert_str("1200");
        data.insert_merge_end_field();
        data.insert_merge_end_record();
        data.insert_str("Bob");
        data.insert_merge_end_field();
        data.insert_str("Jones");
        data.insert_merge_end_field();
        data.insert_str("");
        data.insert_merge_end_field();
        data.insert_str("Denver");
        data.insert_merge_end_field();
        data.insert_str("250");
        data.insert_merge_end_field();
        data.insert_merge_end_record();

        let ds = MergeDataSource::from_wpd_data_doc(&data);
        assert_eq!(ds.field_names, vec!["First", "Last", "Title", "City", "Amount"]);
        assert_eq!(ds.records.len(), 2);

        let mut form = Document::new();
        form.insert_merge_code(RawVariableFunction::merge_date());
        form.insert_str("\nDear ");
        form.toggle_attribute(Attribute::Bold);
        form.insert_merge_field("First");
        form.toggle_attribute(Attribute::Bold);
        form.insert_str(" ");
        form.insert_merge_field("Last");
        form.insert_str(",\n");
        form.insert_merge_field("Title");
        form.insert_str("\n");
        form.insert_merge_code(RawVariableFunction::merge_if("Amount>=1000"));
        form.insert_str("Priority Member");
        form.insert_merge_code(RawVariableFunction::merge_else());
        form.insert_str("Standard Member");
        form.insert_merge_code(RawVariableFunction::merge_endif());
        form.insert_str("\n");
        form.insert_merge_code(RawVariableFunction::merge_if_blank("Title"));
        form.insert_str("(No title)");
        form.insert_merge_code(RawVariableFunction::merge_endif());

        let (merged, rep) = execute_mail_merge(
            &form,
            &ds,
            &MergeOptions {
                fixed_date: Some("December 30, 2026".to_string()),
                ..MergeOptions::default()
            },
        )
        .expect("merge should succeed");
        assert_eq!(rep.records_merged, 2);
        assert_eq!(rep.blank_lines_removed, 1);
        let text = merged.plain_text();
        assert!(text.contains("December 30, 2026"));
        assert!(text.contains("Dear Alice Smith,\nVP\nPriority Member"));
        assert!(text.contains("Dear Bob Jones,\nStandard Member\n(No title)"));
        assert!(merged.reveal_codes_string().contains("[Bold On]Alice[Bold Off]"));
    }

    #[test]
    fn postnet_envelope_labels_and_sort_work() {
        let wpg = encode_postnet_wpg2("84057-1234").expect("postnet WPG2");
        let decoded = crate::graphics::decode_wpg2(&wpg).expect("decode postnet WPG2");
        // Start + (9 + 1 check) * 5 + Stop = 52 bars
        assert_eq!(decoded.primitives.len(), 52);

        let env = build_envelope_document(&EnvelopeSpec {
            size: EnvelopeSize::Com10,
            return_address: "wordexact Labs\nOrem, UT 84057".to_string(),
            mailing_address: "Alice Smith\n100 Main St\nBoston, MA 02110".to_string(),
            include_postnet: true,
            postnet_zip: None,
        });
        assert_eq!(env.page().width, Wpu(11_400));
        assert!(env.reveal_codes_string().contains("[Box:Image]"));

        let labels = build_labels_document(
            &LabelPreset::Avery5160.spec(),
            &vec!["Alice\nBoston".to_string(); 32],
        )
        .expect("build labels");
        assert!(labels.plain_text().contains("Alice"));
        assert!(labels.tokens().contains(&Token::HardPage));

        let mut list_doc = Document::new();
        list_doc.insert_str("Bob Jones\t200\nAlice Smith\t50\nCarol Adams\t100");
        let n = sort_document(
            &mut list_doc,
            &SortOptions {
                record_type: SortRecordType::Line,
                keys: vec![SortKey {
                    key_type: SortKeyType::Numeric,
                    order: SortOrder::Ascending,
                    field: 2,
                    line: 1,
                    word: 1,
                }],
                ..SortOptions::default()
            },
        )
        .expect("sort lines");
        assert_eq!(n, 3);
        assert_eq!(
            list_doc.plain_text(),
            "Alice Smith\t50\nCarol Adams\t100\nBob Jones\t200"
        );
    }
}
