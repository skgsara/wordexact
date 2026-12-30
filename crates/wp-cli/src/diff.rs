//! Structural and canonical `.wpd` comparison for automated differential testing.

use serde::Serialize;
use std::fs;
use std::path::Path;
use wp_core::{
    encode_document_area, parse_wpd, sha256_hex, Attribute, RawVariableFunction, Token,
};

/// Counts of WP 8.1 runtime/formatter volatile codes stripped or normalized during canonical diff.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct VolatileCounts {
    pub f1_deleted_markers: usize,
    pub f1_inserted_markers: usize,
    pub f1_other_markers: usize,
    pub deleted_tokens_skipped: usize,
    pub d4_5f_spellcheck: usize,
    pub open_style_markers: usize,
    pub bc_isrt: usize,
    pub d0_hard_page_normalized: usize,
    pub d0_hard_eol_normalized: usize,
    pub soft_return_normalized: usize,
    pub d3_05_deletable_stripped: usize,
    pub d3_01_deletable_stripped: usize,
    pub e0_30_deletable_stripped: usize,
    pub d1_02_deletable_stripped: usize,
    pub d1_1a_1b_deletable_stripped: usize,
    pub d8_02_deletable_stripped: usize,
    pub d9_02_deletable_stripped: usize,
    pub d0_boundary_canonicalized: usize,
    pub d2_02_deletable_stripped: usize,
    pub d4_18_deletable_stripped: usize,
    pub d1_11_deletable_stripped: usize,
    pub d4_1a_1b_deletable_stripped: usize,
    pub d3_04_deletable_stripped: usize,
    pub d4_04_05_deletable_stripped: usize,
    pub d4_26_27_deletable_stripped: usize,
    pub d1_15_opaque_id_normalized: usize,
    pub e0_tab_action_stripped: usize,
    pub db_80_86_canonicalized: usize,
    pub db_90_9b_canonicalized: usize,
    pub tab_margin_tail_stripped: usize,
}

/// Strip accounted-for WP 8.1 runtime/formatter volatile codes and normalize equivalent EOL/formatting tokens.
///
/// Verified empirically against live WP 8.1 (`xwp`) saves:
/// - `0xF1 00 <id> 00 0xF1` .. `0xF1 01 <id> 00 0xF1` wraps **deleted** undo spans (contents skipped).
/// - `0xF1 02 <id> 00 0xF1` .. `0xF1 03 <id> 00 0xF1` wraps **inserted** spans (markers stripped, contents kept).
/// - `0xD4 0x5F` is volatile Check As You Go spellcheck state.
/// - Leading `[Open Style: InitialStyle]` (`0xDD 0x0A` .. `0xDD 0x0B`) is implicit wrapper boilerplate.
/// - `0xBC` (`ISRt`) is reflowable invisible soft break inside overlong words.
/// - `0xD0 0x09`/`0x1C` normalizes to `HardPage` (`0xC7`); `0xD0 0x04..0x06`/`0x17..0x19` to `HardReturn` (`0xCC`).
/// - `SoftReturn` (`0xCF`) and `0xD0` soft EOL normalize to soft space `' '` (`0x80`).
/// - `0xD3 0x05` (Justification), `0xD3 0x01` (Line Spacing), `0xD1 0x02` (Suppress),
///   `0xD1 0x1A`/`0x1B` (Header/Footer Distance), `0xD8 0x02` (New Page Number), and
///   `0xD9 0x02` (Page Number Method) strip trailing deletable history byte(s).
pub fn canonicalize_tokens(tokens: &[Token]) -> (Vec<Token>, VolatileCounts) {
    let mut out = Vec::with_capacity(tokens.len());
    let mut counts = VolatileCounts::default();
    let mut deleted_depth = 0usize;
    let mut open_style_depth = 0usize;
    let mut at_leading_open_style = true;

    for tok in tokens {
        // Handle 0xF1 undo markers (5-byte fixed function => 3-byte payload).
        if let Token::RawFixed {
            code: 0xF1,
            payload,
        } = tok
        {
            if payload.len() == 3 && payload[2] == 0x00 {
                match payload[0] {
                    0x00 => {
                        deleted_depth = deleted_depth.saturating_add(1);
                        counts.f1_deleted_markers += 1;
                    }
                    0x01 => {
                        deleted_depth = deleted_depth.saturating_sub(1);
                        counts.f1_deleted_markers += 1;
                    }
                    0x02 | 0x03 => {
                        counts.f1_inserted_markers += 1;
                    }
                    _ => {
                        counts.f1_other_markers += 1;
                    }
                }
            } else {
                counts.f1_other_markers += 1;
            }
            continue;
        }

        if deleted_depth > 0 {
            counts.deleted_tokens_skipped += 1;
            continue;
        }

        // Strip leading [Open Style: InitialStyle] pair (0xDD 0x0A ... 0xDD 0x0B).
        if at_leading_open_style {
            if let Token::RawVariable(v) = tok {
                if v.is_open_style_on() {
                    open_style_depth += 1;
                    counts.open_style_markers += 1;
                    continue;
                } else if v.is_open_style_off() && open_style_depth > 0 {
                    open_style_depth -= 1;
                    counts.open_style_markers += 1;
                    if open_style_depth == 0 {
                        at_leading_open_style = false;
                    }
                    continue;
                }
            }
            if open_style_depth == 0 {
                at_leading_open_style = false;
            }
        }

        // Tabs and margins: compare the meaning, not the stored position or previous value.
        let typed = tok.typed();
        if let (Token::RawVariable(_), Token::Tab | Token::MarginLeft(_) | Token::MarginRight(_) | Token::MarginTop(_) | Token::MarginBottom(_)) = (tok, &*typed) {
            counts.tab_margin_tail_stripped += 1;
            out.push(typed.into_owned());
            continue;
        }
        match tok {
            Token::RawVariable(v) if v.group == 0xD4 && v.subgroup == 0x5F => {
                counts.d4_5f_spellcheck += 1;
            }
            Token::RawSingleByte(0xBC) => {
                counts.bc_isrt += 1;
            }
            Token::RawVariable(v) if v.is_hard_page() => {
                counts.d0_hard_page_normalized += 1;
                out.push(Token::HardPage);
            }
            Token::RawVariable(v) if v.is_hard_eol() => {
                counts.d0_hard_eol_normalized += 1;
                out.push(Token::HardReturn);
            }
            Token::SoftReturn => {
                counts.soft_return_normalized += 1;
                out.push(Token::Char(' '));
            }
            Token::RawVariable(v) if v.is_soft_eol() => {
                counts.soft_return_normalized += 1;
                out.push(Token::Char(' '));
            }
            Token::RawVariable(v)
                if v.group == 0xD3 && v.subgroup == 0x05 && v.flags() == Some(0) =>
            {
                if let Some((non_del, del)) = v.non_deletable_and_deletable() {
                    if non_del.len() == 1 {
                        if !del.is_empty() {
                            counts.d3_05_deletable_stripped += 1;
                        }
                        out.push(Token::RawVariable(RawVariableFunction::justification(
                            non_del[0],
                        )));
                        continue;
                    }
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v) if v.group == 0xE0 && v.flags() == Some(0) => {
                if let Some(action) = v.tab_action() {
                    if let Some((_, del)) = v.non_deletable_and_deletable() {
                        if !del.is_empty() {
                            counts.e0_tab_action_stripped += 1;
                            if v.subgroup == 0x30 {
                                counts.e0_30_deletable_stripped += 1;
                            }
                        }
                        out.push(Token::RawVariable(RawVariableFunction::tab_action_code(
                            action,
                        )));
                        continue;
                    }
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v)
                if v.group == 0xD3 && v.subgroup == 0x01 && v.flags() == Some(0) =>
            {
                if let Some((non_del, del)) = v.non_deletable_and_deletable() {
                    if non_del.len() == 4 {
                        let fp16 =
                            u32::from_le_bytes([non_del[0], non_del[1], non_del[2], non_del[3]]);
                        if !del.is_empty() {
                            counts.d3_01_deletable_stripped += 1;
                        }
                        out.push(Token::RawVariable(RawVariableFunction::line_spacing(fp16)));
                        continue;
                    }
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v)
                if v.group == 0xD1 && v.subgroup == 0x02 && v.flags() == Some(0) =>
            {
                if let (Some(mask), Some((_, del))) =
                    (v.suppress_mask(), v.non_deletable_and_deletable())
                {
                    if !del.is_empty() {
                        counts.d1_02_deletable_stripped += 1;
                    }
                    out.push(Token::RawVariable(RawVariableFunction::suppress(mask)));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v)
                if v.group == 0xD1 && v.subgroup == 0x1A && v.flags() == Some(0) =>
            {
                if let (Some(wpu), Some((_, del))) =
                    (v.header_distance_wpu(), v.non_deletable_and_deletable())
                {
                    if !del.is_empty() {
                        counts.d1_1a_1b_deletable_stripped += 1;
                    }
                    out.push(Token::RawVariable(RawVariableFunction::header_distance(
                        wp_core::Wpu(wpu),
                    )));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v)
                if v.group == 0xD1 && v.subgroup == 0x1B && v.flags() == Some(0) =>
            {
                if let (Some(wpu), Some((_, del))) =
                    (v.footer_distance_wpu(), v.non_deletable_and_deletable())
                {
                    if !del.is_empty() {
                        counts.d1_1a_1b_deletable_stripped += 1;
                    }
                    out.push(Token::RawVariable(RawVariableFunction::footer_distance(
                        wp_core::Wpu(wpu),
                    )));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v)
                if v.group == 0xD8 && v.subgroup == 0x02 && v.flags() == Some(0) =>
            {
                if let (Some(val), Some((_, del))) =
                    (v.new_page_number(), v.non_deletable_and_deletable())
                {
                    if !del.is_empty() {
                        counts.d8_02_deletable_stripped += 1;
                    }
                    out.push(Token::RawVariable(RawVariableFunction::new_page_number_code(
                        val.min(u16::MAX as u32) as u16,
                    )));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v)
                if v.group == 0xD9 && v.subgroup == 0x02 && v.flags() == Some(0) =>
            {
                if let (Some(method), Some((_, del))) =
                    (v.page_number_method(), v.non_deletable_and_deletable())
                {
                    if !del.is_empty() {
                        counts.d9_02_deletable_stripped += 1;
                    }
                    out.push(Token::RawVariable(
                        RawVariableFunction::page_number_method_code(method),
                    ));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v)
                if v.group == 0xD0
                    && matches!(v.subgroup, 0x0A..=0x13 | 0x07 | 0x1A) =>
            {
                counts.d0_boundary_canonicalized += 1;
                let normalized = if v.is_table_cell() {
                    let sp = v.table_cell_meta().span;
                    let opt = (sp.col_span > 1 || sp.row_span > 1 || sp.covered_from_above)
                        .then_some(sp);
                    RawVariableFunction::table_cell(opt)
                } else if v.is_table_row() {
                    let sp = v.table_cell_meta().span;
                    let opt = (sp.col_span > 1 || sp.row_span > 1 || sp.covered_from_above)
                        .then_some(sp);
                    let mut row = RawVariableFunction::table_row(opt);
                    if v.is_table_row_hard_page() {
                        // A hard page break before the row is content, not cached layout.
                        row.subgroup = v.subgroup;
                    }
                    row
                } else if v.is_table_off() {
                    RawVariableFunction::table_off()
                } else if v.subgroup == 0x07 {
                    RawVariableFunction::hard_column()
                } else {
                    RawVariableFunction::terminating_hard_column()
                };
                out.push(Token::RawVariable(normalized));
            }
            Token::RawVariable(v) if v.group == 0xD2 && v.subgroup == 0x02 => {
                if let Some(opt_def) = v.column_def_info() {
                    if let Some((_, del)) = v.non_deletable_and_deletable() {
                        if !del.is_empty() {
                            counts.d2_02_deletable_stripped += 1;
                        }
                    }
                    let normalized = match opt_def {
                        Some(def) => RawVariableFunction::column_define(&def),
                        None => RawVariableFunction::column_off(),
                    };
                    out.push(Token::RawVariable(normalized));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v) if v.group == 0xD4 && v.subgroup == 0x18 => {
                if let (Some([r, g, b]), Some((_, del))) =
                    (v.text_color_rgb(), v.non_deletable_and_deletable())
                {
                    if !del.is_empty() || v.flags() == Some(0) {
                        counts.d4_18_deletable_stripped += 1;
                    }
                    out.push(Token::RawVariable(RawVariableFunction::text_color(r, g, b)));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v) if v.group == 0xD1 && v.subgroup == 0x11 => {
                if let Some((w, h)) = v.paper_size_wpu() {
                    counts.d1_11_deletable_stripped += 1;
                    out.push(Token::RawVariable(RawVariableFunction::paper_size(w, h)));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v) if v.group == 0xD4 && v.subgroup == 0x1A => {
                if let (Some(pid), Some(sz)) = (v.font_face_pid(), v.font_size_50pt()) {
                    counts.d4_1a_1b_deletable_stripped += 1;
                    out.push(Token::RawVariable(RawVariableFunction::font_face(pid, sz)));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v) if v.group == 0xD4 && v.subgroup == 0x1B => {
                if let Some(sz) = v.font_size_50pt() {
                    counts.d4_1a_1b_deletable_stripped += 1;
                    out.push(Token::RawVariable(RawVariableFunction::font_size(sz)));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v) if v.group == 0xD3 && v.subgroup == 0x04 => {
                if let Some(def) = v.tab_set_def() {
                    if let Some((_, del)) = v.non_deletable_and_deletable() {
                        if !del.is_empty() {
                            counts.d3_04_deletable_stripped += 1;
                        }
                    }
                    out.push(Token::RawVariable(RawVariableFunction::tab_set(&def)));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v) if v.group == 0xD4 && matches!(v.subgroup, 0x04 | 0x05) => {
                if let Some((kind, amt)) = v.advance_spec() {
                    if let Some((_, del)) = v.non_deletable_and_deletable() {
                        if !del.is_empty() {
                            counts.d4_04_05_deletable_stripped += 1;
                        }
                    }
                    out.push(Token::RawVariable(RawVariableFunction::advance_code(
                        kind, amt,
                    )));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v) if v.group == 0xD4 && matches!(v.subgroup, 0x26 | 0x27) => {
                if let Some(on) = v.block_protect() {
                    if let Some((_, del)) = v.non_deletable_and_deletable() {
                        if !del.is_empty() {
                            counts.d4_26_27_deletable_stripped += 1;
                        }
                    }
                    out.push(Token::RawVariable(RawVariableFunction::block_protect_code(
                        on,
                    )));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v) if v.group == 0xD1 && v.subgroup == 0x15 => {
                if let Some(spec) = v.delay_codes_spec() {
                    let [p0, p1] = spec.subdoc_pid.to_le_bytes();
                    let [d0, d1] = spec.pages_to_delay.max(1).to_le_bytes();
                    counts.d1_15_opaque_id_normalized += 1;
                    out.push(Token::RawVariable(RawVariableFunction {
                        group: 0xD1,
                        subgroup: 0x15,
                        body: vec![0x80, 0x01, p0, p1, 0x04, 0x00, 0x00, 0x00, d0, d1],
                    }));
                    continue;
                }
                out.push(tok.clone());
            }
            Token::RawVariable(v) if v.group == 0xDB && (0x80..=0x86).contains(&v.subgroup) => {
                let canon = match v.subgroup {
                    0x80 => v
                        .graphics_box_full()
                        .map(|(def, cpid, cap_pid)| RawVariableFunction::graphics_box_code(&def, cpid, cap_pid)),
                    0x82 => v
                        .table_pro_meta()
                        .map(|m| RawVariableFunction::table_pro_meta_code(&m)),
                    0x83 => v
                        .table_row_meta()
                        .map(|m| RawVariableFunction::table_row_meta_code(&m)),
                    0x84 => v
                        .table_cell_style()
                        .map(|s| RawVariableFunction::table_cell_style_code(&s)),
                    0x85 => v
                        .floating_cell_begin()
                        .map(|f| RawVariableFunction::floating_cell_begin_code(&f)),
                    0x86 => Some(RawVariableFunction::floating_cell_end_code()),
                    _ => None,
                };
                if let Some(c) = canon {
                    counts.db_80_86_canonicalized += 1;
                    out.push(Token::RawVariable(c));
                } else {
                    out.push(tok.clone());
                }
            }
            Token::RawVariable(v) if v.group == 0xDB && (0x90..=0x9B).contains(&v.subgroup) => {
                let canon = match v.subgroup {
                    0x90 => v.merge_field_name().map(|n| RawVariableFunction::merge_field(&n)),
                    0x91 => Some(RawVariableFunction::merge_end_field()),
                    0x92 => Some(RawVariableFunction::merge_end_record()),
                    0x93 => Some(RawVariableFunction::merge_date()),
                    0x94 => v.merge_if_expr().map(|e| RawVariableFunction::merge_if(&e)),
                    0x95 => Some(RawVariableFunction::merge_else()),
                    0x96 => Some(RawVariableFunction::merge_endif()),
                    0x97 => v.merge_if_blank_field().map(|f| RawVariableFunction::merge_if_blank(&f)),
                    0x98 => v
                        .merge_if_not_blank_field()
                        .map(|f| RawVariableFunction::merge_if_not_blank(&f)),
                    0x99 => v
                        .merge_field_names()
                        .map(|ns| RawVariableFunction::merge_field_names_code(&ns)),
                    0x9A => Some(RawVariableFunction::merge_next_record()),
                    0x9B => v.merge_comment_text().map(|t| RawVariableFunction::merge_comment(&t)),
                    _ => None,
                };
                if let Some(c) = canon {
                    counts.db_90_9b_canonicalized += 1;
                    out.push(Token::RawVariable(c));
                } else {
                    out.push(tok.clone());
                }
            }
            other => out.push(other.clone()),
        }
    }

    (out, counts)
}

/// Extract persisted visual lines from raw `.wpd` tokens (skipping `0xF1 00..01` deleted spans).
pub fn extract_visual_lines(tokens: &[Token]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut deleted_depth = 0usize;
    let mut small_caps_depth = 0usize;

    for tok in tokens {
        if let Token::RawFixed {
            code: 0xF1,
            payload,
        } = tok
        {
            if payload.len() == 3 && payload[2] == 0x00 {
                match payload[0] {
                    0x00 => deleted_depth = deleted_depth.saturating_add(1),
                    0x01 => deleted_depth = deleted_depth.saturating_sub(1),
                    _ => {}
                }
            }
            continue;
        }
        if deleted_depth > 0 {
            continue;
        }
        match &*tok.typed() {
            Token::AttrOn(Attribute::SmallCaps) => {
                small_caps_depth = small_caps_depth.saturating_add(1);
            }
            Token::AttrOff(Attribute::SmallCaps) => {
                small_caps_depth = small_caps_depth.saturating_sub(1);
            }
            Token::HardReturn | Token::SoftReturn | Token::HardPage | Token::RawSingleByte(0xBC) => {
                lines.push(std::mem::take(&mut cur));
            }
            Token::RawVariable(v) if v.is_hard_page() || v.is_hard_eol() || v.is_soft_eol() => {
                lines.push(std::mem::take(&mut cur));
            }
            Token::Tab => {
                // LayoutLine::text() excludes tab placeholders.
            }
            Token::HardSpace => cur.push(' '),
            Token::RawSingleByte(0x84) => cur.push('-'),
            other => {
                if let Some(ch) = other.to_plain_text() {
                    if small_caps_depth > 0 && ch.is_lowercase() {
                        for uc in ch.to_uppercase() {
                            cur.push(uc);
                        }
                    } else {
                        cur.push(ch);
                    }
                }
            }
        }
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    while lines.last().is_some_and(|s| s.is_empty()) {
        lines.pop();
    }
    lines
}

fn plain_text_of(tokens: &[Token]) -> String {
    let mut out = String::new();
    for tok in tokens {
        if let Some(ch) = tok.to_plain_text() {
            out.push(ch);
        }
    }
    out
}

fn reveal_codes_of(tokens: &[Token]) -> String {
    let mut out = String::new();
    for tok in tokens {
        out.push_str(&tok.to_string());
    }
    out
}

fn first_diff_info(a: &[u8], b: &[u8]) -> Option<serde_json::Value> {
    let min_len = a.len().min(b.len());
    let mut offset = None;
    for i in 0..min_len {
        if a[i] != b[i] {
            offset = Some(i);
            break;
        }
    }
    if offset.is_none() && a.len() != b.len() {
        offset = Some(min_len);
    }
    let off = offset?;
    let end_a = (off + 16).min(a.len());
    let end_b = (off + 16).min(b.len());
    Some(serde_json::json!({
        "offset": off,
        "a_hex": hex_slice(&a[off..end_a]),
        "b_hex": hex_slice(&b[off..end_b]),
    }))
}

fn hex_slice(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Compare two `.wpd` files structurally and canonically, returning a JSON report.
pub fn diff_wpd(path_a: &Path, path_b: &Path) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let bytes_a = fs::read(path_a)?;
    let bytes_b = fs::read(path_b)?;

    let file_a = parse_wpd(&bytes_a)?;
    let file_b = parse_wpd(&bytes_b)?;

    let ha = &file_a.prefix.header;
    let hb = &file_b.prefix.header;
    let header_equal = ha.product_type == hb.product_type
        && ha.file_type == hb.file_type
        && ha.major_version == hb.major_version
        && ha.minor_version == hb.minor_version
        && ha.encryption_key == hb.encryption_key
        && ha.index_area_ptr == hb.index_area_ptr;

    let raw_da_a = file_a.prefix.doc_area_slice(&bytes_a)?;
    let raw_da_b = file_b.prefix.doc_area_slice(&bytes_b)?;
    let doc_area_raw_equal = raw_da_a == raw_da_b;
    let first_raw_diff = first_diff_info(raw_da_a, raw_da_b);

    let (canon_a, counts_a) = canonicalize_tokens(&file_a.tokens);
    let (canon_b, counts_b) = canonicalize_tokens(&file_b.tokens);
    let canon_bytes_a = encode_document_area(&canon_a);
    let canon_bytes_b = encode_document_area(&canon_b);
    let canonical_doc_area_equal = canon_bytes_a == canon_bytes_b;
    let first_canonical_diff = first_diff_info(&canon_bytes_a, &canon_bytes_b);

    let plain_a = plain_text_of(&canon_a);
    let plain_b = plain_text_of(&canon_b);
    let reveal_a = reveal_codes_of(&canon_a);
    let reveal_b = reveal_codes_of(&canon_b);

    let visual_lines_a = extract_visual_lines(&file_a.tokens);
    let visual_lines_b = extract_visual_lines(&file_b.tokens);

    Ok(serde_json::json!({
        "ok": true,
        "a": path_a,
        "b": path_b,
        "raw_bytes_equal": bytes_a == bytes_b,
        "size_a": bytes_a.len(),
        "size_b": bytes_b.len(),
        "sha256_a": sha256_hex(&bytes_a),
        "sha256_b": sha256_hex(&bytes_b),
        "header_equal": header_equal,
        "header_comparison": {
            "product_type": [ha.product_type, hb.product_type],
            "file_type": [ha.file_type, hb.file_type],
            "major_version": [ha.major_version, hb.major_version],
            "minor_version": [ha.minor_version, hb.minor_version],
            "encryption_key": [ha.encryption_key, hb.encryption_key],
            "index_area_ptr": [ha.index_area_ptr, hb.index_area_ptr],
            "doc_area_ptr": [ha.doc_area_ptr, hb.doc_area_ptr],
        },
        "doc_area_raw_equal": doc_area_raw_equal,
        "doc_area_raw_len_a": raw_da_a.len(),
        "doc_area_raw_len_b": raw_da_b.len(),
        "first_raw_diff": first_raw_diff,
        "canonical_doc_area_equal": canonical_doc_area_equal,
        "canonical_doc_area_len_a": canon_bytes_a.len(),
        "canonical_doc_area_len_b": canon_bytes_b.len(),
        "first_canonical_diff": first_canonical_diff,
        "plain_text_equal": plain_a == plain_b,
        "plain_text_a": plain_a,
        "plain_text_b": plain_b,
        "canonical_reveal_codes_equal": reveal_a == reveal_b,
        "canonical_reveal_codes_a": reveal_a,
        "canonical_reveal_codes_b": reveal_b,
        "visual_lines_a": visual_lines_a,
        "visual_lines_b": visual_lines_b,
        "stripped_volatile_counts": {
            "a": counts_a,
            "b": counts_b,
        },
    }))
}
