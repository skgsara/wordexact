//! Macro commands for selected cells, rectangles and tabular columns (docs/re/39-editing-selections.md).

use crate::document::{CellBlock, CellCopy, CopiedCells, DeleteTable, Document};
use crate::macro_engine::{MacroHost, MacroValue};
use crate::selection::{copy_rows, delete_rows, paste_rows, select_shape, CopiedRows, SelectKind};
use crate::wpd::WpdPrefix;

type Args<'a> = &'a [(Option<String>, MacroValue)];

/// What was cut or copied, if it was not a run of text.
enum Clip {
    Cells(CopiedCells),
    Rows(CopiedRows),
}

/// The selection of a running macro, as far as it is more than an anchor and the cursor.
#[derive(Default)]
pub(crate) struct Selection {
    /// Holds while the selection starts at the place kept with it.
    kind: (SelectKind, Option<usize>),
    /// With the text the clipboard had then.
    clip: Option<(String, Clip, Option<WpdPrefix>)>,
    /// `TableCopy` or `TableMove`, for `TableMoveModeEnd`.
    moving: Option<(CopiedCells, Option<WpdPrefix>)>,
}

/// What is selected.
enum Parts {
    Cells(CellBlock),
    Lines { tabular: bool, ranges: Vec<(usize, usize)> },
}

impl Selection {
    /// Cells or lines that are selected. `None` for a run of text or nothing.
    fn parts(&self, host: &dyn MacroHost) -> Option<Parts> {
        let anchor = host.selection_anchor()?;
        let doc = host.document();
        let cursor = doc.cursor();
        let kind = if self.kind.1 == Some(anchor) { self.kind.0 } else { SelectKind::Text };
        match kind {
            SelectKind::Text => doc.cells_of_selection(anchor, cursor).map(Parts::Cells),
            SelectKind::Cells => doc.cells_between(anchor, cursor).map(Parts::Cells),
            SelectKind::Rectangle | SelectKind::TabularColumn => {
                let layout = host.laid_out()?;
                let ranges = select_shape(doc, &layout, kind, anchor, cursor).ranges(doc, &layout, anchor, cursor);
                Some(Parts::Lines { tabular: kind == SelectKind::TabularColumn, ranges })
            }
        }
    }

    /// Delete the selection if it is made of cells or parts of lines. `false` if it is not.
    pub(crate) fn delete(&self, host: &mut dyn MacroHost) -> bool {
        match self.parts(host) {
            Some(Parts::Cells(block)) => _ = host.document_mut().clear_cells(&block),
            Some(Parts::Lines { ranges, .. }) => delete_rows(host.document_mut(), &ranges),
            None => return false,
        }
        host.set_selection_anchor(None);
        true
    }

    /// `EditCopy` and `EditCut` for cells and parts of lines.
    pub(crate) fn copy(&mut self, host: &mut dyn MacroHost, cut: bool) -> bool {
        let Some(parts) = self.parts(host) else {
            self.clip = None;
            return false;
        };
        let doc = host.document();
        let (text, clip) = match &parts {
            Parts::Cells(block) => {
                let Some(cells) = doc.copy_cells(block, CellCopy::Selection) else { return false };
                (doc.cells_plain_text(block), Clip::Cells(cells))
            }
            Parts::Lines { tabular, ranges } => {
                let lines: Vec<String> = ranges.iter().map(|&(lo, hi)| doc.plain_text_range(lo, hi)).collect();
                (lines.join("\n"), Clip::Rows(copy_rows(doc, *tabular, ranges)))
            }
        };
        let prefix = doc.wpd_prefix().cloned();
        host.clipboard_set(&text);
        self.clip = Some((text, clip, prefix));
        if cut {
            self.delete(host);
        }
        true
    }

    /// `EditPaste` of cells or parts of lines. `false` if the clipboard holds something else.
    pub(crate) fn paste(&self, host: &mut dyn MacroHost) -> bool {
        let Some((text, clip, prefix)) = self.clip.as_ref().filter(|c| c.0 == host.clipboard_get()) else {
            return false;
        };
        let _ = text;
        match clip {
            Clip::Cells(cells) => _ = host.document_mut().paste_cells(prefix.as_ref(), cells),
            Clip::Rows(rows) => {
                let Some(layout) = host.laid_out() else { return false };
                paste_rows(host.document_mut(), &layout, prefix.as_ref(), rows);
            }
        }
        true
    }

    fn select(&mut self, host: &mut dyn MacroHost, kind: SelectKind, from: usize, to: usize) {
        self.kind = (kind, Some(from));
        host.set_selection_anchor(Some(from));
        host.document_mut().set_cursor(to);
    }

    fn select_block(&mut self, host: &mut dyn MacroHost, block: &CellBlock) {
        let ranges = host.document().cell_ranges(block);
        if let (Some(first), Some(last)) = (ranges.first(), ranges.last()) {
            self.select(host, SelectKind::Cells, first.0, last.1);
        }
    }

    /// Run `name` (in lower case) if it is one of these commands.
    pub(crate) fn run(&mut self, name: &str, args: Args, host: &mut dyn MacroHost) -> bool {
        let cursor = host.document().cursor();
        let here = |doc: &Document| doc.cells_between(cursor, cursor);
        match name {
            "selecttable" | "selecttablerow" | "selecttablecolumn" | "selectcell" | "selecttablecolumnextendleft"
            | "selecttablecolumnextendright" => {
                let Some(mut b) = here(host.document()) else { return true };
                match name {
                    "selecttable" => {
                        (b.first_row, b.last_row, b.first_col, b.last_col) = (0, b.rows - 1, 0, b.cols - 1);
                    }
                    "selecttablerow" => (b.first_col, b.last_col) = (0, b.cols - 1),
                    "selecttablecolumn" => (b.first_row, b.last_row) = (0, b.rows - 1),
                    "selecttablecolumnextendleft" => b.first_col = 0,
                    "selecttablecolumnextendright" => b.last_col = b.cols - 1,
                    _ => {}
                }
                self.select_block(host, &b);
            }
            "selectcelldown" | "selectcellup" | "selectcellleft" | "selectcellright" | "selectcelldownarrow"
            | "selectcelluparrow" => {
                let Some(mut b) = here(host.document()) else { return true };
                let to = match name {
                    "selectcellup" | "selectcelluparrow" => (b.first_row.checked_sub(1), Some(b.first_col)),
                    "selectcellleft" => (Some(b.first_row), b.first_col.checked_sub(1)),
                    "selectcellright" => (Some(b.first_row), Some(b.last_col + 1)),
                    _ => (Some(b.last_row + 1), Some(b.first_col)),
                };
                let (Some(row), Some(col)) = to else { return true };
                (b.first_row, b.last_row, b.first_col, b.last_col) = (row, row, col, col);
                let Some(&(at, _)) = host.document().cell_ranges(&b).first() else { return true };
                let anchor = host.selection_anchor().unwrap_or(cursor);
                self.select(host, SelectKind::Cells, anchor, at);
            }
            "selectrectangle" | "selecttabularcolumn" => {
                let kind = if name == "selectrectangle" { SelectKind::Rectangle } else { SelectKind::TabularColumn };
                let anchor = host.selection_anchor().unwrap_or(cursor);
                self.kind = (kind, Some(anchor));
                host.set_selection_anchor(Some(anchor));
            }
            "tablecopy" | "tablemove" => {
                let what = match args.first().map(|(_, v)| v.as_string().trim_end_matches('!').to_ascii_lowercase()) {
                    Some(w) if w == "row" || w == "2" => CellCopy::Row,
                    Some(w) if w == "column" || w == "3" => CellCopy::Column,
                    _ => CellCopy::Selection,
                };
                let block = match self.parts(host) {
                    Some(Parts::Cells(block)) => Some(block),
                    _ => here(host.document()),
                };
                let Some(block) = block else { return true };
                let prefix = host.document().wpd_prefix().cloned();
                self.moving = host.document().copy_cells(&block, what).map(|cells| (cells, prefix));
                host.set_selection_anchor(None);
                if name == "tablemove" {
                    host.document_mut().cut_cells(&block, what);
                }
            }
            "tablemovemodeend" => {
                if let Some((cells, prefix)) = self.moving.take() {
                    host.document_mut().paste_cells(prefix.as_ref(), &cells);
                }
            }
            "tablemovemodecancel" => self.moving = None,
            "tabledeleteblock" => {
                let block = match self.parts(host) {
                    Some(Parts::Cells(block)) => Some(block),
                    _ => here(host.document()),
                };
                if let Some(block) = block {
                    host.document_mut().clear_cells(&block);
                    host.set_selection_anchor(None);
                }
            }
            "tabledeletetable" => {
                let what = match args.first().map(|(_, v)| v.as_string().trim_end_matches('!').to_ascii_lowercase()) {
                    Some(w) if w == "convertonly" || w == "1" => DeleteTable::Contents,
                    Some(w) if w == "converttotabs" || w == "2" => DeleteTable::Structure,
                    Some(w) if w == "converttomerge" || w == "3" => DeleteTable::MergeData,
                    Some(w) if w == "converttomergenames" || w == "4" => DeleteTable::MergeDataWithNames,
                    _ => DeleteTable::Entire,
                };
                if let Some(block) = here(host.document()) {
                    host.document_mut().delete_table(block.table, what);
                    host.set_selection_anchor(None);
                }
            }
            _ => return false,
        }
        true
    }
}
