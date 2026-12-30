//! Upgrade of the private table codes `0xDB 0x82..=0x86` of early wordexact versions to WP 8.1's
//! own table attributes and floating cells. See `docs/re/25-native-tables.md`.

use super::prefix::WpdPrefix;
use crate::codes::{RawVariableFunction, TableCellStyle, Token};
use crate::native_formula::wp_argument_order;
use crate::native_table::{self, CellCode, RowFormat};

/// `true` if `rv` is one of the private codes.
pub(super) fn is_legacy_table_code(rv: &RawVariableFunction) -> bool {
    rv.table_pro_meta().is_some()
        || rv.table_row_meta().is_some()
        || rv.table_cell_style().is_some()
        || rv.floating_cell_begin().is_some()
        || rv.is_floating_cell_end()
}

pub(super) fn upgrade_table_codes(prefix: &mut WpdPrefix, tokens: Vec<Token>) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut metas = Vec::new();
    let mut pending_meta = None;
    let mut tables = 0;
    let mut floating_open = false;
    // The current Row or Cell code: its place in `out`, row and column.
    let mut cell: Option<(usize, usize, usize)> = None;
    let mut next_row = 0;
    for tok in tokens {
        let Token::RawVariable(rv) = &tok else {
            out.push(tok);
            continue;
        };
        if let Some(meta) = rv.table_pro_meta() {
            pending_meta = Some(meta);
            continue;
        }
        if let Some(meta) = rv.table_row_meta() {
            let format = match cell.map(|(at, ..)| &out[at]) {
                Some(Token::RawVariable(v)) => native_table::row_format(v),
                _ => RowFormat::default(),
            };
            change_cell(&mut out, cell, |c, _, _| {
                c.set_row_format(&RowFormat { is_header: meta.is_header, ..format });
            });
            continue;
        }
        if let Some(style) = rv.table_cell_style() {
            let style = TableCellStyle {
                formula: style.formula.as_deref().map(wp_argument_order),
                ..style
            };
            change_cell(&mut out, cell, |c, row, col| c.set_style(&style, prefix, row, col));
            continue;
        }
        if let Some(mut def) = rv.floating_cell_begin() {
            def.formula = wp_argument_order(&def.formula);
            out.push(Token::RawVariable(native_table::floating_cell_begin(&def, prefix)));
            floating_open = true;
            continue;
        }
        if rv.is_floating_cell_end() {
            if std::mem::take(&mut floating_open) {
                out.push(Token::RawVariable(native_table::floating_cell_end()));
            }
            continue;
        }
        if rv.is_table_def_on() {
            metas.extend(pending_meta.take().map(|m| (tables, m)));
            tables += 1;
            next_row = 0;
            cell = None;
        } else if rv.is_table_row() {
            cell = Some((out.len(), next_row, 0));
            next_row += 1;
        } else if rv.is_table_cell() {
            cell = cell.map(|(at, row, col)| {
                let width = match &out[at] {
                    Token::RawVariable(v) => usize::from(v.table_cell_meta().span.col_span.max(1)),
                    _ => 1,
                };
                (out.len(), row, col + width)
            });
        } else if rv.is_table_off() {
            cell = None;
        }
        out.push(tok);
    }
    if floating_open {
        out.push(Token::RawVariable(native_table::floating_cell_end()));
    }
    // The formulas know a table without a name as `Table1`, `Table2`, ...; WP needs the name.
    let mut number = 0;
    for tok in &mut out {
        let Token::RawVariable(rv) = tok else { continue };
        if rv.is_table_def_on() {
            number += 1;
            if prefix.table_name(rv).is_none() {
                let name = Some(format!("Table{number}"));
                native_table::TableFormat { name, ..Default::default() }.apply(rv, prefix);
            }
        }
    }
    if metas.is_empty() {
        return out;
    }
    crate::document::apply_legacy_table_meta(out, &metas, prefix)
}

fn change_cell(
    out: &mut [Token],
    cell: Option<(usize, usize, usize)>,
    change: impl FnOnce(&mut CellCode, usize, usize),
) {
    let Some((at, row, col)) = cell else { return };
    if let Some(Token::RawVariable(rv)) = out.get_mut(at) {
        if let Some(mut code) = CellCode::parse(rv) {
            change(&mut code, row, col);
            *rv = code.to_code(rv);
        }
    }
}
