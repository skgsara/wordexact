//! Number types, copies of cells and splitting, as the table commands of WP 8.1's macros do them.

use super::*;
use crate::native_table::ColumnFormat;

/// Which cells a number type is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NumbersOf {
    Cell,
    Column,
    Table,
}

impl Document {
    /// The cursor goes from behind a table that was just made into its first cell, as in WP 8.1.
    pub fn enter_new_table(&mut self) {
        let end = self.cursor;
        let off = (self.min_cursor()..end).rev().find(|&i| matches!(&self.tokens[i], Token::RawVariable(rv) if rv.is_table_def_off()));
        if let Some(i) = off {
            self.set_cursor((i + 2).min(end));
        }
    }

    /// Change WP's three-byte number type of the cursor's cell, its column or all columns.
    pub(crate) fn change_number_type(&mut self, of: NumbersOf, change: impl Fn(&mut NumberType)) -> bool {
        let done = self.edit_table_at_cursor(|t, ctx, _| {
            if of == NumbersOf::Cell {
                let col = t.rows.get(ctx.row).and_then(|r| r.cells.get(ctx.col)).map_or(0, |c| c.col_idx);
                let column = t.col_codes.get(col).and_then(|c| c.as_ref()).map(ColumnFormat::number_type).unwrap_or_default();
                return t.edit_cell(ctx.row, ctx.col, |c, _| {
                    let mut number = c.number_type().unwrap_or(column);
                    change(&mut number);
                    c.set_number_type(number);
                });
            }
            let here = t.rows.get(ctx.row).and_then(|r| r.cells.get(ctx.col)).map(|c| c.col_idx);
            for col in 0..t.col_codes.len() {
                if of == NumbersOf::Table || Some(col) == here {
                    let width = t.col_widths[col];
                    let code = t.col_codes[col].get_or_insert_with(|| RawVariableFunction::table_col_def_fn(width, 100, 100));
                    let mut number = ColumnFormat::number_type(code);
                    change(&mut number);
                    ColumnFormat::set_number_type(code, number);
                }
            }
            true
        });
        if done {
            self.write_numbers_again();
        }
        done
    }

    /// The same for the floating cell the cursor stands in or behind.
    pub(crate) fn change_floating_number(&mut self, change: impl Fn(&mut NumberType)) -> bool {
        let begin = |i: &usize| matches!(&self.tokens[*i], Token::RawVariable(v) if crate::native_table::FloatingCell::parse(v).is_some());
        let Some(at) = (0..self.cursor.min(self.tokens.len())).rev().find(begin) else { return false };
        let Some(Token::RawVariable(rv)) = self.tokens.get(at) else { return false };
        let mut rv = rv.clone();
        let Some(mut number) = crate::native_table::FloatingCell::parse(&rv).map(|c| c.number()) else { return false };
        change(&mut number);
        rv.patch_non_deletable(0, &number.0);
        let cursor = self.cursor;
        self.replace_tok_span(at, at + 1, &[Token::RawVariable(rv)]);
        self.cursor = cursor.min(self.tokens.len());
        let _ = self.recalculate_tables();
        true
    }

    /// Copy the cursor's cell to the `count` cells below it or to its right: its formula, whose
    /// references move along, or all of it.
    pub(crate) fn copy_table_cell(&mut self, down: bool, count: usize, only_formula: bool) -> bool {
        let done = self.edit_table_at_cursor(|t, ctx, _| {
            let Some(from) = t.rows.get(ctx.row).and_then(|r| r.cells.get(ctx.col)).cloned() else { return false };
            let Some(code) = from.code.as_ref().and_then(CellCode::parse) else { return false };
            let mut any = false;
            for k in 1..=count {
                let (row, index) = if down { (ctx.row + k, ctx.col) } else { (ctx.row, ctx.col + k) };
                if t.rows.get(row).and_then(|r| r.cells.get(index)).is_none_or(|c| c.covered_from_above) {
                    break;
                }
                t.edit_cell(row, index, |c, _| c.take_content_of(&code));
                let to = &mut t.rows[row].cells[index];
                if !only_formula || from.formula.is_some() {
                    to.content = from.content.clone();
                }
                any = true;
            }
            any
        });
        if done {
            let _ = self.recalculate_tables();
        }
        done
    }

    /// Make the row of the cursor the first one of a new table with the same columns.
    pub(crate) fn split_table(&mut self) -> bool {
        let Some(ctx) = self.table_context_at_cursor().filter(|c| c.row > 0) else { return false };
        let tables = scan_doc_tables(&self.tokens);
        let Some(row) = tables[ctx.table_index].rows.get(ctx.row).and_then(|r| r.cells.first()).map(|c| c.marker_tok) else { return false };
        let first = tables[ctx.table_index].rows[0].cells[0].marker_tok;
        let mut codes = vec![Token::RawVariable(RawVariableFunction::table_off())];
        codes.extend(self.tokens.iter_range(ctx.table_def_tok..first).cloned());
        let at = self.cursor;
        let len = codes.len();
        self.splice_tokens_raw(row, row, codes);
        self.cursor = at + len;
        let name = self.free_table_name();
        self.set_table_format(&TableFormat { name: Some(name), ..TableFormat::default() })
    }

    /// `TableQuickSum`: the formula for the numbers above the cell, or where there is none, for those on its left.
    pub(crate) fn quick_sum(&mut self) -> bool {
        let (Some(ctx), Some(grid)) = (self.table_context_at_cursor(), self.current_table_grid_text()) else { return false };
        let number = |r: usize, c: usize| grid.get(r).and_then(|row| row.get(c)).is_some_and(|t| crate::table_formula::parse_numeric_cell_text(t).is_some());
        let above = (0..ctx.row).rev().take_while(|&r| number(r, ctx.col)).last();
        let left = (0..ctx.col).rev().take_while(|&c| number(ctx.row, c)).last();
        let name = |r: usize, c: usize| format!("{}{}", crate::macro_engine::col_idx_to_letters(c), r + 1);
        let range = match (above, left) {
            (Some(first), _) => [name(first, ctx.col), name(ctx.row - 1, ctx.col)],
            (None, Some(first)) => [name(ctx.row, first), name(ctx.row, ctx.col - 1)],
            _ => return false,
        };
        let format = self.table_cell_style(None, None).map(|s| s.num_format).unwrap_or_default();
        self.set_table_cell_formula(None, None, &format!("SUM({}:{})", range[0], range[1]), format)
    }

    /// Lines of text with tabs become the rows of a table.
    pub(crate) fn tabular_to_table(&mut self, start: usize, end: usize) -> bool {
        let is_tab = |t: &Token| matches!(t, Token::Tab) || matches!(t, Token::RawVariable(v) if v.group == 0xE0 && !matches!(v.subgroup, 0x40 | 0x80));
        let mut rows: Vec<Vec<Vec<Token>>> = vec![vec![Vec::new()]];
        let text: Vec<Token> = self.tokens.iter_range(start..end).cloned().collect();
        for t in text {
            let row = rows.last_mut().expect("there is a row");
            if t.is_paragraph_end() {
                rows.push(vec![Vec::new()]);
            } else if is_tab(&t) {
                row.push(Vec::new());
            } else if let Some(cell) = row.last_mut() {
                cell.push(t);
            }
        }
        if rows.len() > 1 && rows.last().is_some_and(|r| r.iter().all(Vec::is_empty)) {
            rows.pop();
        }
        let cols = rows.iter().map(Vec::len).max().unwrap_or(1);
        if cols > 64 {
            return false;
        }
        let count = rows.len();
        let cells: Vec<Vec<Token>> = rows.into_iter().flat_map(|mut r| {
            r.resize(cols, Vec::new());
            r
        }).collect();
        self.delete_range(start, end);
        self.insert_table(cols, count, None, &cells, None)
    }

    fn free_table_name(&self) -> String {
        let taken: Vec<String> = (0..scan_doc_tables(&self.tokens).len())
            .filter_map(|ti| Some(self.table_name_at(scan_doc_tables(&self.tokens).get(ti)?.table_start, ti)))
            .collect();
        ('A'..='Z').map(|c| format!("Table {c}")).find(|n| !taken.contains(n)).unwrap_or_else(|| "Table".into())
    }

    /// Numbers that were typed are shown in the form their cell now has.
    fn write_numbers_again(&mut self) {
        let Some(ctx) = self.table_context_at_cursor() else { return };
        let marks = NumberMarks::all_of(&self.tokens);
        let tables = scan_doc_tables(&self.tokens);
        let table = &tables[ctx.table_index];
        let mut new = Vec::new();
        for (r, row) in table.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                let Some(code) = self.table_code_at(ctx.table_index, r, c).and_then(CellCode::parse) else { continue };
                let kind = code.number_type().or(table.number_types.get(cell.col_idx).copied()).unwrap_or_default();
                let now: Option<String> = self.tokens.iter_range(cell.body_start..cell.end_tok).map(|t| t.to_plain_text()).collect();
                let value = now.and_then(|t| crate::table_formula::parse_numeric_cell_text(&t)).filter(|_| !code.has_formula());
                if let Some(text) = value.and_then(|v| kind.format(v)) {
                    new.push((cell.body_start, cell.end_tok, NumberMarks::at(&marks, cell.end_tok).write(text)));
                }
            }
        }
        for (from, to, text) in new.into_iter().rev() {
            self.replace_cell_text(from, to, &text);
        }
        let _ = self.recalculate_tables();
        self.restore_table_cursor(ctx.table_index, ctx.row, ctx.col);
    }
}
