//! Selected cells of a table: what WP 8.1 deletes, cuts, copies, pastes and formats when whole
//! cells are selected (`docs/re/39-editing-selections.md`).

use super::{
    scan_doc_tables, shift_table_formulas, tokens_plain_text_slice, Document, EditableCell, EditableTable, ScannedCell,
    ScannedTable,
};
use crate::codes::{Attribute, RawVariableFunction, Token};
use crate::native_table::{CellCode, CellJustify, ColumnFormat};
use crate::wpd::WpdPrefix;
use serde::{Deserialize, Serialize};

/// A rectangle of cells of one table. Joined cells belong to it as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellBlock {
    /// Number of the table in the document, from 0.
    pub table: usize,
    pub first_row: usize,
    pub last_row: usize,
    /// Grid columns.
    pub first_col: usize,
    pub last_col: usize,
    /// Size of the whole table.
    pub rows: usize,
    pub cols: usize,
}

impl CellBlock {
    pub fn is_whole_rows(&self) -> bool {
        self.first_col == 0 && self.last_col + 1 >= self.cols
    }

    pub fn is_whole_columns(&self) -> bool {
        self.first_row == 0 && self.last_row + 1 >= self.rows
    }

    pub fn is_whole_table(&self) -> bool {
        self.is_whole_rows() && self.is_whole_columns()
    }

    /// One row and one column.
    pub fn is_one_cell(&self) -> bool {
        self.first_row == self.last_row && self.first_col == self.last_col
    }

    fn holds_column(&self, cell: &ScannedCell) -> bool {
        cell.col_idx <= self.last_col && cell.col_idx + usize::from(cell.col_span.max(1)) > self.first_col
    }
}

/// What the Table Cut/Copy dialog of WP asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellCopy {
    /// The contents and the look of the selected cells.
    #[default]
    Selection,
    Row,
    Column,
}

/// Cells on the clipboard: a table of their own, and what they were cut or copied as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedCells {
    pub what: CellCopy,
    table: Vec<Token>,
}

impl CopiedCells {
    /// The cells as a table, for a place outside of tables.
    pub fn table_tokens(&self) -> &[Token] {
        &self.table
    }
}

/// Choices of WP's Delete Table dialog, which comes up when the whole table is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteTable {
    Entire,
    Contents,
    /// The text stays: cells become tabs, rows hard returns.
    Structure,
    MergeData,
    /// As `MergeData`; the first row holds the names of the fields.
    MergeDataWithNames,
}

impl Document {
    fn block_of(tables: &[ScannedTable], a: usize, b: usize) -> Option<CellBlock> {
        let holding = |t: &ScannedTable, pos: usize| {
            t.rows.iter().enumerate().find_map(|(r, row)| {
                let cell = row.cells.iter().find(|c| (c.body_start..=c.end_tok).contains(&pos))?;
                Some((r, cell.col_idx, cell.col_idx + usize::from(cell.col_span.max(1)) - 1))
            })
        };
        let (ti, t, a, b) = tables
            .iter()
            .enumerate()
            .find_map(|(ti, t)| Some((ti, t, holding(t, a)?, holding(t, b)?)))?;
        let mut block = CellBlock {
            table: ti,
            first_row: a.0.min(b.0),
            last_row: a.0.max(b.0),
            first_col: a.1.min(b.1),
            last_col: a.2.max(b.2),
            rows: t.rows.len(),
            cols: t.col_widths.len().max(a.2 + 1).max(b.2 + 1),
        };
        // Joined cells that stand partly in the rectangle make it larger.
        loop {
            let old = block;
            for (r, row) in t.rows.iter().enumerate() {
                for c in row.cells.iter().filter(|c| !c.covered_from_above) {
                    let last_row = r + usize::from(c.row_span.max(1)) - 1;
                    if r <= block.last_row && last_row >= block.first_row && block.holds_column(c) {
                        block.first_row = block.first_row.min(r);
                        block.last_row = block.last_row.max(last_row.min(t.rows.len() - 1));
                        block.first_col = block.first_col.min(c.col_idx);
                        block.last_col = block.last_col.max(c.col_idx + usize::from(c.col_span.max(1)) - 1);
                    }
                }
            }
            if block == old {
                return Some(block);
            }
        }
    }

    /// The cells from the one that holds `a` to the one that holds `b`, if both are in one table.
    pub fn cells_between(&self, a: usize, b: usize) -> Option<CellBlock> {
        Self::block_of(&scan_doc_tables(&self.tokens), a, b)
    }

    /// As [`Self::cells_between`], but only when a selection from `a` to `b` leaves a cell: as in WP,
    /// it is then made of whole cells.
    pub fn cells_of_selection(&self, a: usize, b: usize) -> Option<CellBlock> {
        let (lo, hi) = (a.min(b), a.max(b).min(self.tokens.len()));
        let crosses = |t: &Token| matches!(t, Token::RawVariable(v) if v.is_table_row() || v.is_table_cell());
        if lo >= hi || !self.tokens.iter_range(lo..hi).any(crosses) {
            return None;
        }
        self.cells_between(a, b)
    }

    /// Where the text of each cell of `block` starts and ends, row by row.
    pub fn cell_ranges(&self, block: &CellBlock) -> Vec<(usize, usize)> {
        let tables = scan_doc_tables(&self.tokens);
        let Some(t) = tables.get(block.table) else { return Vec::new() };
        let rows = t.rows.iter().take(block.last_row + 1).skip(block.first_row);
        rows.flat_map(|r| r.cells.iter().filter(|c| !c.covered_from_above && block.holds_column(c)))
            .map(|c| (c.body_start, c.end_tok))
            .collect()
    }

    /// The text of the cells of `block`: tabs between the cells of a row, each row on its line.
    pub fn cells_plain_text(&self, block: &CellBlock) -> String {
        let tables = scan_doc_tables(&self.tokens);
        let Some(t) = tables.get(block.table) else { return String::new() };
        let rows = t.rows.iter().take(block.last_row + 1).skip(block.first_row);
        rows.map(|r| {
            let cells = r.cells.iter().filter(|c| block.holds_column(c));
            cells
                .map(|c| tokens_plain_text_slice(&self.tokens, c.body_start, c.end_tok))
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect::<Vec<_>>()
        .join("\n")
    }

    /// Change the table of `block`, and put the cursor at the start of cell `cursor` (row and grid
    /// column), or where it was among the cells.
    fn edit_table(
        &mut self,
        table: usize,
        cursor: Option<(usize, usize)>,
        f: impl FnOnce(&mut EditableTable, &mut WpdPrefix) -> bool,
    ) -> bool {
        let tables = scan_doc_tables(&self.tokens);
        let Some(t) = tables.get(table).filter(|t| !t.rows.is_empty()) else { return false };
        let (start, end) = (t.table_start, t.table_end);
        let at = cursor.or_else(|| self.table_cell_at(self.cursor).map(|(_, r, c)| (r, c))).unwrap_or((0, 0));
        let mut ed = t.clone().into_editable(&self.tokens);
        if !f(&mut ed, self.ensure_wpd_prefix_mut()) {
            return false;
        }
        let rebuilt = ed.to_tokens();
        self.replace_tok_span(start, end, &rebuilt);
        let tables = scan_doc_tables(&self.tokens);
        if let Some(t) = tables.get(table) {
            let row = at.0.min(t.rows.len().saturating_sub(1));
            let index = t.rows[row].cells.iter().rposition(|c| c.col_idx <= at.1).unwrap_or(0);
            self.restore_table_cursor(table, row, index);
        }
        true
    }

    /// Delete key with cells selected: they become empty and keep their look.
    pub fn clear_cells(&mut self, block: &CellBlock) -> bool {
        let block = *block;
        self.edit_table(block.table, None, |t, _| {
            for (row, index) in cells_in(t, &block) {
                let cell = &mut t.rows[row].cells[index];
                cell.content.clear();
                if cell.formula.is_some() {
                    t.edit_cell(row, index, |c, col| c.set_formula(None, row, col));
                }
            }
            true
        })
    }

    /// Delete the rows of `block`; the whole table when no other row is left.
    pub fn delete_cell_rows(&mut self, block: &CellBlock) -> bool {
        if block.is_whole_columns() {
            return self.remove_table(block.table);
        }
        let block = *block;
        self.edit_table(block.table, Some((block.first_row, 0)), |t, _| {
            for row in (block.first_row..=block.last_row).rev() {
                shift_table_formulas(t, true, row, -1);
                t.delete_row(row);
            }
            true
        })
    }

    /// Delete the columns of `block`; the whole table when no other column is left.
    pub fn delete_cell_columns(&mut self, block: &CellBlock) -> bool {
        if block.is_whole_rows() {
            return self.remove_table(block.table);
        }
        let block = *block;
        self.edit_table(block.table, Some((0, block.first_col)), |t, _| {
            for col in (block.first_col..=block.last_col).rev().filter(|&c| c < t.col_widths.len()).collect::<Vec<_>>() {
                shift_table_formulas(t, false, col, -1);
                t.delete_column(col);
            }
            true
        })
    }

    fn remove_table(&mut self, table: usize) -> bool {
        let tables = scan_doc_tables(&self.tokens);
        let Some((start, end)) = tables.get(table).map(|t| (t.table_start, t.table_end)) else { return false };
        self.replace_tok_span(start, end, &[]);
        self.cursor = start.clamp(self.min_cursor(), self.tokens.len());
        true
    }

    /// WP's Delete Table dialog for table number `table`.
    pub fn delete_table(&mut self, table: usize, what: DeleteTable) -> bool {
        let tables = scan_doc_tables(&self.tokens);
        let Some(t) = tables.get(table).filter(|t| !t.rows.is_empty()) else { return false };
        let (start, end) = (t.table_start, t.table_end);
        let ed = t.clone().into_editable(&self.tokens);
        let (rows, cols) = (ed.rows.len(), ed.col_widths.len());
        match what {
            DeleteTable::Entire => return self.remove_table(table),
            DeleteTable::Contents => {
                return self.clear_cells(&CellBlock {
                    table,
                    first_row: 0,
                    last_row: rows - 1,
                    first_col: 0,
                    last_col: cols.saturating_sub(1),
                    rows,
                    cols,
                })
            }
            DeleteTable::Structure => {
                let mut text = Vec::new();
                for (r, row) in ed.rows.iter().enumerate() {
                    if r > 0 {
                        text.push(Token::HardReturn);
                    }
                    for (i, cell) in row.cells.iter().enumerate() {
                        if i > 0 {
                            text.push(Token::Tab);
                        }
                        text.extend(cell.content.iter().cloned());
                    }
                }
                self.replace_tok_span(start, end, &text);
            }
            DeleteTable::MergeData | DeleteTable::MergeDataWithNames => {
                let named = what == DeleteTable::MergeDataWithNames;
                self.replace_tok_span(start, end, &[]);
                self.cursor = start.clamp(self.min_cursor(), self.tokens.len());
                if named {
                    let text = |c: &EditableCell| c.content.iter().filter_map(Token::to_plain_text).collect::<String>();
                    let names: Vec<String> = ed.rows[0].cells.iter().map(text).collect();
                    self.insert_merge_field_names(&names.iter().map(String::as_str).collect::<Vec<_>>());
                }
                for row in ed.rows.iter().skip(usize::from(named)) {
                    for cell in &row.cells {
                        self.insert_owned_tokens(cell.content.clone());
                        self.insert_merge_end_field();
                    }
                    self.insert_merge_end_record();
                }
            }
        }
        self.cursor = start.clamp(self.min_cursor(), self.tokens.len());
        true
    }

    /// Copy cells, the rows they stand in or their columns.
    pub fn copy_cells(&self, block: &CellBlock, what: CellCopy) -> Option<CopiedCells> {
        let tables = scan_doc_tables(&self.tokens);
        let mut t = tables.get(block.table).filter(|t| !t.rows.is_empty())?.clone().into_editable(&self.tokens);
        if what != CellCopy::Column {
            for row in (0..t.rows.len()).rev().filter(|r| !(block.first_row..=block.last_row).contains(r)) {
                shift_table_formulas(&mut t, true, row, -1);
                t.delete_row(row);
            }
        }
        if what != CellCopy::Row {
            for col in (0..t.col_widths.len()).rev().filter(|c| !(block.first_col..=block.last_col).contains(c)) {
                shift_table_formulas(&mut t, false, col, -1);
                t.delete_column(col);
            }
        }
        (!t.rows.is_empty() && !t.col_widths.is_empty()).then(|| CopiedCells { what, table: t.to_tokens() })
    }

    /// Take the cells out after they were copied: a selection becomes empty, rows and columns go.
    pub fn cut_cells(&mut self, block: &CellBlock, what: CellCopy) -> bool {
        match what {
            CellCopy::Selection => self.clear_cells(block),
            CellCopy::Row => self.delete_cell_rows(block),
            CellCopy::Column => self.delete_cell_columns(block),
        }
    }

    /// Paste cells. In a table, a selection goes over the cells from the cursor's on, as far as there
    /// are any; rows are put above the cursor's row, and columns to the left of its column, where
    /// those on the right give up their width. Outside of a table the cells become a table.
    pub fn paste_cells(&mut self, source: Option<&WpdPrefix>, cells: &CopiedCells) -> bool {
        let Some((table, row, col)) = self.table_cell_at(self.cursor) else {
            self.insert_tokens_from(source, &cells.table);
            // WP leaves the cursor in the first cell.
            let tables = scan_doc_tables(&self.tokens);
            if let Some(i) = tables.iter().position(|t| t.table_end == self.cursor) {
                self.restore_table_cursor(i, 0, 0);
            }
            return true;
        };
        let mut tokens = cells.table.clone();
        if let Some(source) = source {
            let prefix = self.ensure_wpd_prefix_mut();
            if !prefix.holds_packets_of(source, &tokens) {
                self.snapshot_prefix_replace_if_capturing();
                self.ensure_wpd_prefix_mut().adopt_packets(source, &mut tokens);
            }
        }
        let scratch = Document::of_part(None, tokens, *self.page());
        let scanned = scan_doc_tables(&scratch.tokens);
        let Some(from) = scanned.first().filter(|t| !t.rows.is_empty()) else { return false };
        let from = from.clone().into_editable(&scratch.tokens);
        let width = self.text_width();
        self.edit_table(table, Some((row, if cells.what == CellCopy::Row { 0 } else { col })), |t, _| match cells.what {
            CellCopy::Selection => {
                paste_over(t, &from, row, col);
                true
            }
            CellCopy::Row => {
                // Cells of the rows above that go on below also go on through the new rows.
                let goes_on: Vec<EditableCell> =
                    t.rows.get(row).map(|l| l.cells.iter().filter(|c| c.covered_from_above).cloned().collect()).unwrap_or_default();
                for (i, line) in from.rows.iter().enumerate() {
                    shift_table_formulas(t, true, row + i, 1);
                    let mut line = line.clone();
                    fit_row(&mut line.cells, t.col_widths.len());
                    for c in &goes_on {
                        let meets = |o: &EditableCell| o.col_idx < c.columns().end && c.col_idx < o.columns().end;
                        if line.cells.iter().filter(|o| meets(o)).all(|o| {
                            c.col_idx <= o.col_idx && o.columns().end <= c.columns().end
                        }) {
                            line.cells.retain(|o| !meets(o));
                            let at = line.cells.iter().position(|o| o.col_idx > c.col_idx).unwrap_or(line.cells.len());
                            line.cells.insert(at, c.clone());
                            if let Some(owner) = t.covering_cell(row + i, c.col_idx) {
                                owner.row_span = owner.row_span.saturating_add(1).min(0x7F);
                            }
                        }
                    }
                    t.rows.insert((row + i).min(t.rows.len()), line);
                }
                mend_joined_cells(t);
                true
            }
            CellCopy::Column => paste_columns(t, &from, col, width) && mend_joined_cells(t),
        })
    }

    /// Width between the margins at the cursor.
    fn text_width(&self) -> i32 {
        let p = self.page();
        p.width.0 - p.margin_left.0 - p.margin_right.0
    }

    /// Ctrl+B and the like with cells selected: the attribute belongs to the cells, not to their
    /// text. It is taken off when every cell has it.
    pub fn toggle_cell_attribute(&mut self, block: &CellBlock, attr: Attribute) -> bool {
        let (block, bit) = (*block, 1u32 << attr.to_wpd_code());
        self.edit_table(block.table, None, |t, _| {
            let cells = cells_in(t, &block);
            let now = |t: &EditableTable, (row, index): (usize, usize)| {
                let cell = &t.rows[row].cells[index];
                let code = cell.code.as_ref().and_then(CellCode::parse);
                code.and_then(|c| c.text_format().attributes).unwrap_or_else(|| {
                    let column = t.col_codes.get(cell.col_idx).cloned().flatten();
                    let column = column.as_ref().and_then(ColumnFormat::parse);
                    column.map_or(0, |f| crate::native_table::attribute_bits(&f.attributes))
                })
            };
            let on = !cells.iter().all(|&at| now(t, at) & bit != 0);
            for at in cells {
                let bits = now(t, at);
                let bits = if on { bits | bit } else { bits & !bit };
                t.edit_cell(at.0, at.1, |c, _| {
                    let format = c.text_format();
                    c.set_text_format(&crate::native_table::CellText { attributes: Some(bits), ..format });
                });
            }
            true
        })
    }

    /// Justification with cells selected.
    pub fn set_cells_justification(&mut self, block: &CellBlock, justify: CellJustify) -> bool {
        let block = *block;
        self.edit_table(block.table, None, |t, _| {
            for (row, index) in cells_in(t, &block) {
                t.edit_cell(row, index, |c, _| {
                    let format = c.text_format();
                    c.set_text_format(&crate::native_table::CellText { justify: Some(justify), ..format });
                });
            }
            true
        })
    }
}

/// Row and index of every cell of `block` that shows something.
fn cells_in(t: &EditableTable, block: &CellBlock) -> Vec<(usize, usize)> {
    let inside = |c: &EditableCell| {
        !c.covered_from_above
            && c.col_idx <= block.last_col
            && c.col_idx + usize::from(c.col_span.max(1)) > block.first_col
    };
    let rows = (block.first_row..=block.last_row).filter(|&r| r < t.rows.len());
    rows.flat_map(|r| (0..t.rows[r].cells.len()).filter(move |&i| inside(&t.rows[r].cells[i])).map(move |i| (r, i)))
        .collect()
}

/// Make the cells joined over rows agree with the cells below them: what was pasted can be lower or higher
/// than the table, or stand in the middle of a joined cell. Always `true`.
fn mend_joined_cells(t: &mut EditableTable) -> bool {
    let mut covered = Vec::new();
    for row in 0..t.rows.len() {
        for index in 0..t.rows[row].cells.len() {
            let (col, span) = (t.rows[row].cells[index].col_idx, t.rows[row].cells[index].col_span);
            let high = usize::from(t.rows[row].cells[index].row_span);
            if t.rows[row].cells[index].covered_from_above {
                if !covered.contains(&(row, col)) {
                    let cell = &mut t.rows[row].cells[index];
                    (cell.covered_from_above, cell.row_span) = (false, 1);
                }
                continue;
            }
            let goes_on = |r: &usize| {
                let below = t.rows.get(*r).and_then(|l| l.cells.iter().find(|c| c.col_idx == col));
                below.is_some_and(|c| c.covered_from_above && c.col_span == span)
            };
            let last = (row + 1..row + high.max(1)).take_while(goes_on).last().unwrap_or(row);
            covered.extend((row + 1..=last).map(|r| (r, col)));
            t.rows[row].cells[index].row_span = (last - row + 1) as u8;
        }
        covered.retain(|c| c.0 > row);
    }
    true
}

/// Make a row have exactly `cols` columns.
fn fit_row(cells: &mut Vec<EditableCell>, cols: usize) {
    cells.retain(|c| c.col_idx < cols);
    if let Some(last) = cells.last_mut() {
        last.col_span = last.col_span.min((cols - last.col_idx).min(0x7F) as u8).max(1);
    }
    let mut end = cells.last().map_or(0, |c| c.col_idx + usize::from(c.col_span.max(1)));
    while end < cols {
        cells.push(new_cell(end));
        end += 1;
    }
}

fn new_cell(col_idx: usize) -> EditableCell {
    EditableCell {
        col_idx,
        col_span: 1,
        row_span: 1,
        covered_from_above: false,
        formula: None,
        content: Vec::new(),
        code: None,
    }
}

fn paste_over(t: &mut EditableTable, from: &EditableTable, row: usize, col: usize) {
    for (r, line) in from.rows.iter().enumerate() {
        for cell in line.cells.iter().filter(|c| !c.covered_from_above) {
            let (row, col) = (row + r, col + cell.col_idx);
            let Some(index) = t.rows.get(row).and_then(|l| l.cells.iter().position(|c| c.col_idx == col)) else {
                continue;
            };
            if t.rows[row].cells[index].covered_from_above {
                continue;
            }
            // The first cell of a row has its attributes in the Row code.
            let code = cell.code.as_ref().or(line.code.as_ref().filter(|_| cell.col_idx == 0));
            let look = code.and_then(CellCode::parse);
            t.edit_cell(row, index, |c, _| c.take_cell_from(look.as_ref()));
            let to = &mut t.rows[row].cells[index];
            to.content = cell.content.clone();
            to.formula = cell.formula.clone();
        }
    }
}

fn paste_columns(t: &mut EditableTable, from: &EditableTable, col: usize, width: i32) -> bool {
    let n = from.col_widths.len();
    if t.col_widths.len() + n > usize::from(u8::MAX) {
        return false;
    }
    for i in 0..n {
        shift_table_formulas(t, false, col + i, 1);
    }
    t.col_codes.resize(t.col_widths.len(), None);
    t.col_widths.splice(col..col, from.col_widths.iter().copied());
    t.col_codes.splice(col..col, (0..n).map(|i| from.col_codes.get(i).cloned().flatten()));
    for (r, line) in t.rows.iter_mut().enumerate() {
        let joined = line.cells.iter_mut().find(|c| {
            c.col_idx < col && c.col_idx + usize::from(c.col_span.max(1)) > col
        });
        let in_joined = joined.is_some_and(|c| {
            c.col_span = c.col_span.saturating_add(n as u8).min(0x7F);
            true
        });
        line.cells.iter_mut().filter(|c| c.col_idx >= col).for_each(|c| c.col_idx += n);
        if in_joined {
            continue;
        }
        let mut new: Vec<EditableCell> = from.rows.get(r).map(|l| l.cells.clone()).unwrap_or_default();
        fit_row(&mut new, n);
        for c in &mut new {
            // A Row code cannot stand in the middle of a row.
            c.code = c.code.take().and_then(|code| as_cell_code(&code));
            c.col_idx += col;
            c.row_span = c.row_span.min((from.rows.len() - r.min(from.rows.len() - 1)).min(0x7F) as u8).max(1);
        }
        let at = line.cells.iter().position(|c| c.col_idx >= col + n).unwrap_or(line.cells.len());
        if at == 0 {
            // The cell that was first loses the code of the row to the new first cell.
            let old = line.code.take();
            if let Some(first) = line.cells.first_mut() {
                first.code = first.code.take().or_else(|| old.clone()).and_then(|code| as_cell_code(&code));
            }
            line.code = Some(row_code(old.as_ref(), new.first().and_then(|c| c.code.as_ref())));
            if let Some(first) = new.first_mut() {
                first.code = None;
            }
        }
        line.cells.splice(at..at, new);
    }
    // Columns on the right give up what stands beyond the margin.
    let mut over = t.col_widths.iter().sum::<i32>() - width.max(1);
    for w in t.col_widths[col + n..].iter_mut().rev() {
        if over <= 0 {
            break;
        }
        let less = over.min(*w - 1).max(0);
        *w -= less;
        over -= less;
    }
    true
}

/// A Row or Cell code as the code of a cell inside a row.
fn as_cell_code(code: &RawVariableFunction) -> Option<RawVariableFunction> {
    let mut attrs = CellCode::parse(code)?;
    attrs.drop_row_info();
    Some(attrs.to_code(&RawVariableFunction::table_cell(None)))
}

/// A Row code with the row's format of `row` and the look of `cell`.
fn row_code(row: Option<&RawVariableFunction>, cell: Option<&RawVariableFunction>) -> RawVariableFunction {
    let blank = RawVariableFunction::table_row(None);
    let mut attrs = CellCode::parse(&blank).unwrap_or_default();
    if let Some(row) = row {
        attrs.set_row_format(&crate::native_table::row_format(row));
    }
    attrs.take_cell_from(cell.and_then(CellCode::parse).as_ref());
    attrs.to_code(&blank)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{layout_document_pages, FallbackMetrics};

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }
    }

    /// Every row fills the table without holes, and cells joined over rows agree with the cells below them.
    fn check(doc: &Document) {
        let bytes = doc.to_wpd_bytes();
        assert!(Document::from_wpd_bytes(&bytes).unwrap().to_wpd_bytes() == bytes);
        for t in scan_doc_tables(&doc.tokens) {
            for (r, row) in t.rows.iter().enumerate() {
                let mut at = 0;
                for c in &row.cells {
                    assert_eq!(c.col_idx, at, "row {r}: a hole in front of a cell");
                    at += usize::from(c.col_span.max(1));
                    assert!(r + usize::from(c.row_span.max(1)) <= t.rows.len(), "row {r}: a cell reaches below the table");
                    let covers = |k: usize, m: &ScannedCell| {
                        !m.covered_from_above
                            && m.col_idx == c.col_idx
                            && m.col_span == c.col_span
                            && k + usize::from(m.row_span.max(1)) > r
                    };
                    let mut above = t.rows[..r].iter().enumerate();
                    let covered = above.any(|(k, row)| row.cells.iter().any(|m| covers(k, m)));
                    assert_eq!(covered, c.covered_from_above, "row {r}: joined cells");
                }
                assert_eq!(at, t.col_widths.len(), "row {r}");
            }
        }
    }

    /// Cut, copy, paste, delete and join at random, also rows and columns between tables of other sizes.
    #[test]
    fn tables_stay_whole() {
        for seed in 1..400u64 {
            let mut r = Rng(seed * 104_729 + 3);
            let mut doc = Document::new();
            doc.insert_str("x\n");
            for _ in 0..2 {
                let (cols, rows) = (1 + r.below(5), 1 + r.below(5));
                let cells: Vec<Vec<Token>> = (0..cols * rows).map(|_| vec![Token::Char('c')]).collect();
                doc.insert_table(cols, rows, None, &cells, None);
                doc.insert_str("\ny\n");
            }
            let mut clip = None;
            let mut done = Vec::new();
            let run = || {
                for _ in 0..12 {
                    let (min, len) = (doc.min_cursor(), doc.tokens.len());
                    let (a, b) = (min + r.below(len - min + 1), min + r.below(len - min + 1));
                    let what = [CellCopy::Selection, CellCopy::Row, CellCopy::Column][r.below(3)];
                    let op = r.below(11);
                    done.push((op, what, a, b));
                    doc.set_cursor(a);
                    match (op, doc.cells_between(a, b), &clip) {
                        (0, Some(k), _) => _ = doc.clear_cells(&k),
                        (1, Some(k), _) => _ = doc.delete_cell_rows(&k),
                        (2, Some(k), _) => _ = doc.delete_cell_columns(&k),
                        (3 | 4, Some(k), _) => clip = doc.copy_cells(&k, what),
                        (5, Some(k), _) => {
                            clip = doc.copy_cells(&k, what);
                            doc.cut_cells(&k, what);
                        }
                        (6, Some(k), _) => _ = doc.toggle_cell_attribute(&k, Attribute::ReverseVideo),
                        (7, Some(k), _) => _ = doc.merge_table_cells(k.first_row, k.first_col, k.last_row, k.last_col),
                        (8.., _, Some(cells)) => _ = doc.paste_cells(None, cells),
                        _ => {}
                    }
                    check(&doc);
                }
                layout_document_pages(&doc, &FallbackMetrics, &Default::default());
            };
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).is_err() {
                panic!("seed {seed}: {done:?}");
            }
        }
    }
}
