//! Changes to the grid of a table: inserting, deleting and splitting rows and columns.
//!
//! Follows WP 8.1 (`docs/re/25-native-tables.md`): a new column takes half the width of its
//! neighbour, cells joined across the change grow or shrink with it, and new cells look like the
//! cell they were made from.

use crate::codes::RawVariableFunction;
use crate::document::{EditableCell, EditableRow, EditableTable};
use crate::native_table::{row_format, CellCode};

/// Largest number of columns or rows one cell can span (`0x85` block).
const MAX_SPAN: usize = 0x7F;

fn span(n: usize) -> u8 {
    n.clamp(1, MAX_SPAN) as u8
}

impl EditableCell {
    pub(crate) fn columns(&self) -> std::ops::Range<usize> {
        self.col_idx..self.col_idx + usize::from(self.col_span.max(1))
    }

    /// An empty cell at `col_idx` with the look of `self`.
    fn like(&self, col_idx: usize, col_span: u8) -> Self {
        Self {
            col_idx,
            col_span,
            row_span: 1,
            covered_from_above: false,
            formula: None,
            content: Vec::new(),
            code: self.code.as_ref().and_then(|code| look_of(code, false)),
        }
    }
}

/// Code of a new cell (or row, with the row's format) that looks like the one of `code`.
fn look_of(code: &RawVariableFunction, row: bool) -> Option<RawVariableFunction> {
    let mut attrs = CellCode::parse(code)?;
    attrs.keep_only_look();
    if !row {
        attrs.drop_row_info();
    }
    let blank = if row { RawVariableFunction::table_row(None) } else { RawVariableFunction::table_cell(None) };
    Some(attrs.to_code(&blank))
}

impl EditableTable {
    /// Grid column where cell `index` of `row` begins, or that of its last column.
    pub(crate) fn grid_column(&self, row: usize, index: usize, last: bool) -> Option<usize> {
        let columns = self.rows.get(row)?.cells.get(index)?.columns();
        let col = if last { columns.end - 1 } else { columns.start };
        Some(col.min(self.col_widths.len().saturating_sub(1)))
    }

    /// Replace column `col` by `parts` columns that share its width.
    fn divide_column(&mut self, col: usize, parts: usize) -> bool {
        let Some(&width) = self.col_widths.get(col) else { return false };
        if parts < 2 || self.col_widths.len() + parts - 1 > usize::from(u8::MAX) {
            return false;
        }
        let part = (width / parts as i32).max(crate::native_table::MIN_COLUMN_WPU);
        self.col_widths.splice(col..=col, std::iter::repeat_n(part, parts));
        let code = self.col_codes.get(col).cloned().flatten();
        let at = col.min(self.col_codes.len());
        let end = (col + 1).min(self.col_codes.len());
        self.col_codes.splice(at..end, std::iter::repeat_n(code, parts));
        true
    }

    /// Insert an empty column before or after column `col`.
    pub(crate) fn insert_column(&mut self, col: usize, before: bool) -> bool {
        if !self.divide_column(col, 2) {
            return false;
        }
        let at = if before { col } else { col + 1 };
        for row in &mut self.rows {
            let joined = row.cells.iter_mut().find(|c| c.columns().start < at && c.columns().contains(&at));
            let new = match joined {
                Some(c) => {
                    c.col_span = span(c.columns().len() + 1);
                    None
                }
                None => row.cells.iter().find(|c| c.columns().contains(&col)).map(|c| c.like(at, 1)),
            };
            for c in row.cells.iter_mut().filter(|c| c.col_idx >= at) {
                c.col_idx += 1;
            }
            if let Some(new) = new {
                let i = row.cells.iter().position(|c| c.col_idx > at).unwrap_or(row.cells.len());
                row.cells.insert(i, new);
            }
        }
        true
    }

    pub(crate) fn delete_column(&mut self, col: usize) {
        self.col_widths.remove(col);
        if col < self.col_codes.len() {
            self.col_codes.remove(col);
        }
        for row in &mut self.rows {
            if let Some(i) = row.cells.iter().position(|c| c.columns().contains(&col)) {
                if row.cells[i].col_span > 1 {
                    row.cells[i].col_span -= 1;
                } else {
                    row.cells.remove(i);
                }
            }
            for c in row.cells.iter_mut().filter(|c| c.col_idx > col) {
                c.col_idx -= 1;
            }
        }
    }

    /// The cell that covers column `col` of `row` from above.
    pub(crate) fn covering_cell(&mut self, row: usize, col: usize) -> Option<&mut EditableCell> {
        self.rows[..row]
            .iter_mut()
            .rev()
            .filter_map(|r| r.cells.iter_mut().find(|c| c.col_idx == col))
            .find(|c| !c.covered_from_above)
    }

    /// Insert an empty row before row `at` that looks like row `like`.
    pub(crate) fn insert_row(&mut self, at: usize, like: usize) {
        let at = at.min(self.rows.len());
        let Some(model) = self.rows.get(like).cloned() else { return };
        // Cells that the row below continues also span the new row.
        let covered: Vec<(usize, u8)> = (self.rows.get(at).into_iter().flat_map(|r| &r.cells))
            .filter(|c| c.covered_from_above)
            .map(|c| (c.col_idx, c.col_span))
            .collect();
        let mut cells: Vec<EditableCell> = Vec::new();
        for c in &model.cells {
            for col in c.columns() {
                if covered.iter().any(|&(start, n)| (start..start + usize::from(n)).contains(&col)) {
                    continue;
                }
                match cells.last_mut() {
                    // Cells joined within the row stay joined in the new one.
                    Some(last) if col > c.col_idx && last.columns().end == col => {
                        last.col_span = span(last.columns().len() + 1);
                    }
                    _ => cells.push(c.like(col, 1)),
                }
            }
        }
        for &(col, col_span) in &covered {
            cells.push(EditableCell { covered_from_above: true, code: None, ..blank_cell(col, col_span) });
            if let Some(owner) = self.covering_cell(at, col) {
                owner.row_span = owner.row_span.saturating_add(1);
            }
        }
        cells.sort_by_key(|c| c.col_idx);
        let mut code = model.code.as_ref().and_then(|c| look_of(c, true));
        if cells.first().is_some_and(|c| c.covered_from_above) {
            code = code.as_ref().and_then(row_format_only);
        }
        if let Some(first) = cells.first_mut() {
            first.code = None;
        }
        self.rows.insert(at, EditableRow { code, cells });
    }

    pub(crate) fn delete_row(&mut self, at: usize) {
        for c in &self.rows[at].cells.clone() {
            if c.covered_from_above {
                if let Some(owner) = self.covering_cell(at, c.col_idx) {
                    owner.row_span = owner.row_span.saturating_sub(1).max(1);
                }
            } else if c.row_span > 1 {
                // The rest of a joined cell keeps its text, as in WP.
                let below = self.rows.get_mut(at + 1).and_then(|r| r.cells.iter_mut().find(|b| b.col_idx == c.col_idx));
                if let Some(below) = below.filter(|b| b.covered_from_above) {
                    below.covered_from_above = false;
                    below.row_span = c.row_span - 1;
                }
            }
        }
        self.rows.remove(at);
    }

    /// Split cell `index` of `row` into `extra + 1` columns.
    pub(crate) fn split_column(&mut self, row: usize, index: usize, extra: usize) -> bool {
        let Some(col) = self.grid_column(row, index, false) else { return false };
        if !self.divide_column(col, extra + 1) {
            return false;
        }
        for (r, line) in self.rows.iter_mut().enumerate() {
            for c in line.cells.iter_mut().filter(|c| c.col_idx > col) {
                c.col_idx += extra;
            }
            if r == row {
                let model = line.cells[index].clone();
                line.cells.splice(index + 1..index + 1, (1..=extra).map(|i| model.like(col + i, 1)));
            } else if let Some(c) = line.cells.iter_mut().find(|c| c.columns().contains(&col)) {
                c.col_span = span(c.columns().len() + extra);
            }
        }
        true
    }

    /// Split cell `index` of `row` into `extra + 1` rows.
    pub(crate) fn split_row(&mut self, row: usize, index: usize, extra: usize) {
        let Some(model) = self.rows.get(row).cloned() else { return };
        let extra = extra.min(MAX_SPAN);
        for (i, c) in model.cells.iter().enumerate().filter(|(i, _)| *i != index) {
            if !c.covered_from_above {
                let grown = &mut self.rows[row].cells[i].row_span;
                *grown = span(usize::from(*grown) + extra);
            } else if let Some(owner) = self.covering_cell(row, c.col_idx) {
                owner.row_span = span(usize::from(owner.row_span) + extra);
            }
        }
        let cells: Vec<EditableCell> = (model.cells.iter().enumerate())
            .map(|(i, c)| match i == index {
                true => c.like(c.col_idx, c.col_span),
                false => EditableCell { covered_from_above: true, ..blank_cell(c.col_idx, c.col_span) },
            })
            .collect();
        let look = model.code.as_ref().and_then(|c| look_of(c, true));
        let code = if index == 0 { look } else { look.as_ref().and_then(row_format_only) };
        let mut new = EditableRow { code, cells };
        if let Some(first) = new.cells.first_mut() {
            first.code = None;
        }
        self.rows.splice(row + 1..row + 1, std::iter::repeat_n(new, extra));
    }
}

fn blank_cell(col_idx: usize, col_span: u8) -> EditableCell {
    EditableCell {
        col_idx,
        col_span,
        row_span: 1,
        covered_from_above: false,
        formula: None,
        content: Vec::new(),
        code: None,
    }
}

/// `code` without the look of the first cell of the row.
fn row_format_only(code: &RawVariableFunction) -> Option<RawVariableFunction> {
    let format = row_format(code);
    let blank = RawVariableFunction::table_row(None);
    let mut attrs = CellCode::parse(&blank)?;
    attrs.set_row_format(&format);
    Some(attrs.to_code(&blank))
}
