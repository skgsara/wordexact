//! Commands for selected cells, rectangles and tabular columns in `wp-cli json`
//! (docs/re/39-editing-selections.md).

use crate::json_session::JsonSession;
use serde::{Deserialize, Serialize};
use wp_core::selection::{copy_rows, delete_rows, paste_rows, select_shape, CopiedRows};
use wp_core::wpd::WpdPrefix;
use wp_core::{CellBlock, CellCopy, CellJustify, CopiedCells, DeleteTable, SelectKind, SelectShape};

/// Cells or lines that were cut or copied.
pub enum BlockClip {
    Cells(CopiedCells, Option<WpdPrefix>),
    Rows(CopiedRows, Option<WpdPrefix>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum EditCommand {
    /// Edit > Select > Table, Rectangle and Tabular Column. Without places the selection stays
    /// where it is; for `cells` the whole table is taken then.
    SelectBlock {
        kind: SelectKind,
        #[serde(default)]
        anchor: Option<usize>,
        #[serde(default)]
        cursor: Option<usize>,
    },
    /// Cut (or copy) what is selected; for cells also as whole rows or columns.
    CutBlock {
        #[serde(default)]
        cells: CellCopy,
        /// Leave the original.
        #[serde(default)]
        copy: bool,
    },
    PasteBlock,
    DeleteBlock,
    /// WP's Delete Table dialog for the table of the cursor.
    DeleteTable { what: DeleteTable },
    /// View > Web Page.
    SetWebPage { on: bool },
    /// An attribute and a justification for the selected cells.
    FormatCells {
        #[serde(default)]
        attribute: Option<u8>,
        #[serde(default)]
        justify: Option<CellJustify>,
    },
}

enum Parts {
    Cells(CellBlock),
    Lines(bool, Vec<(usize, usize)>),
}

impl JsonSession {
    fn parts(&self) -> Result<Parts, String> {
        let nothing = || "nothing is selected".to_string();
        let (a, b) = (self.selection_anchor.ok_or_else(nothing)?, self.doc.cursor());
        let kind = match self.config.selection_shape {
            SelectShape::Rectangle(..) => SelectKind::Rectangle,
            SelectShape::TabularColumn(..) => SelectKind::TabularColumn,
            SelectShape::Cells => SelectKind::Cells,
            SelectShape::Text => SelectKind::Text,
        };
        match kind {
            SelectKind::Cells => self.doc.cells_between(a, b).map(Parts::Cells).ok_or_else(nothing),
            SelectKind::Text => Ok(match self.doc.cells_of_selection(a, b) {
                Some(block) => Parts::Cells(block),
                None => Parts::Lines(false, vec![(a.min(b), a.max(b))]),
            }),
            _ => {
                let layout = self.renderer.layout_document(&self.doc, self.config.enable_kerning);
                let ranges = self.config.selection_shape.ranges(&self.doc, &layout, a, b);
                Ok(Parts::Lines(kind == SelectKind::TabularColumn, ranges))
            }
        }
    }

    fn end_block(&mut self) {
        self.selection_anchor = None;
        self.preferred_x_wpu = None;
        self.config.selection = None;
        self.config.selection_shape = SelectShape::Text;
    }

    pub fn run_edit(&mut self, command: EditCommand) -> Result<serde_json::Value, String> {
        let done = match command {
            EditCommand::SelectBlock { kind, anchor, cursor } => {
                let anchor = anchor.or(self.selection_anchor).unwrap_or(self.doc.cursor());
                self.doc.set_cursor(cursor.unwrap_or(self.doc.cursor()));
                let (mut a, mut b) = (anchor, self.doc.cursor());
                if kind == SelectKind::Cells && cursor.is_none() {
                    let at = self.doc.cells_between(b, b).ok_or("the cursor is not in a table")?;
                    let all = CellBlock { first_row: 0, last_row: at.rows - 1, first_col: 0, last_col: at.cols - 1, ..at };
                    let ranges = self.doc.cell_ranges(&all);
                    (a, b) = (ranges[0].0, ranges[ranges.len() - 1].1);
                    self.doc.set_cursor(b);
                }
                let layout = self.renderer.layout_document(&self.doc, self.config.enable_kerning);
                self.selection_anchor = Some(a);
                self.config.selection = Some((a, b));
                self.config.selection_shape = match kind {
                    SelectKind::Text if self.doc.cells_of_selection(a, b).is_some() => SelectShape::Cells,
                    _ => select_shape(&self.doc, &layout, kind, a, b),
                };
                let ranges = match self.parts()? {
                    Parts::Cells(block) => self.doc.cell_ranges(&block),
                    Parts::Lines(_, ranges) => ranges,
                };
                return Ok(serde_json::json!({ "ok": true, "cursor": b, "ranges": ranges }));
            }
            EditCommand::CutBlock { cells, copy } => {
                let prefix = self.doc.wpd_prefix().cloned();
                match self.parts()? {
                    Parts::Cells(block) => {
                        let copied = self.doc.copy_cells(&block, cells).ok_or("no cells to copy")?;
                        self.clipboard = self.doc.cells_plain_text(&block);
                        self.block_clip = Some(BlockClip::Cells(copied, prefix));
                        copy || self.doc.cut_cells(&block, cells)
                    }
                    Parts::Lines(tabular, ranges) => {
                        let text = ranges.iter().map(|&(lo, hi)| self.doc.plain_text_range(lo, hi));
                        self.clipboard = text.collect::<Vec<_>>().join("\n");
                        self.block_clip = Some(BlockClip::Rows(copy_rows(&self.doc, tabular, &ranges), prefix));
                        if !copy {
                            delete_rows(&mut self.doc, &ranges);
                        }
                        true
                    }
                }
            }
            EditCommand::PasteBlock => match &self.block_clip {
                Some(BlockClip::Cells(cells, prefix)) => self.doc.paste_cells(prefix.as_ref(), cells),
                Some(BlockClip::Rows(rows, prefix)) => {
                    let layout = self.renderer.layout_document(&self.doc, self.config.enable_kerning);
                    paste_rows(&mut self.doc, &layout, prefix.as_ref(), rows);
                    true
                }
                None => return Err("no block was cut or copied".into()),
            },
            EditCommand::DeleteBlock => match self.parts()? {
                Parts::Cells(block) => self.doc.clear_cells(&block),
                Parts::Lines(_, ranges) => {
                    delete_rows(&mut self.doc, &ranges);
                    true
                }
            },
            EditCommand::DeleteTable { what } => {
                let table = self.doc.table_context_at_cursor().ok_or("the cursor is not in a table")?;
                self.doc.delete_table(table.table_index, what)
            }
            EditCommand::SetWebPage { on } => {
                self.doc.set_web_page(on);
                true
            }
            EditCommand::FormatCells { attribute, justify } => {
                let Parts::Cells(block) = self.parts()? else { return Err("no cells are selected".into()) };
                let attribute = attribute.map(|a| wp_core::Attribute::from_wpd_code(a).ok_or("no such attribute"));
                let bold = attribute.transpose()?.is_none_or(|a| self.doc.toggle_cell_attribute(&block, a));
                bold && justify.is_none_or(|j| self.doc.set_cells_justification(&block, j))
            }
        };
        if !done {
            return Err("not done".into());
        }
        self.end_block();
        Ok(serde_json::json!({ "ok": true, "cursor": self.doc.cursor(), "token_count": self.doc.tokens().len() }))
    }
}

#[cfg(test)]
mod tests {
    use crate::json_session::{Command, JsonSession};

    fn run(session: &mut JsonSession, json: &str) -> serde_json::Value {
        let command = Command::parse(json).unwrap_or_else(|e| panic!("{json}: {e}"));
        session.execute(command).unwrap_or_else(|e| panic!("{json}: {e}"))
    }

    #[test]
    fn blocks_are_cut_and_pasted() {
        let mut s = JsonSession::new(Default::default(), wp_render::PageRenderer::new());
        run(&mut s, r#"{"cmd":"insert_font_face","family":"Courier 10cpi"}"#);
        run(&mut s, r#"{"cmd":"type_text","text":"abcdef\nABCDEF\n012345"}"#);
        let end = s.doc.tokens().len();
        let block = format!(r#"{{"cmd":"select_block","kind":"rectangle","anchor":{},"cursor":{}}}"#, end - 19, end - 3);
        run(&mut s, &block);
        run(&mut s, r#"{"cmd":"cut_block"}"#);
        assert_eq!(s.doc.plain_text(), "adef\nADEF\n0345");
        s.doc.move_cursor_doc_start();
        run(&mut s, r#"{"cmd":"paste_block"}"#);
        assert!(s.doc.plain_text().starts_with("bcadef\nBCADEF\n120345"));
    }

    #[test]
    fn a_whole_table_is_selected_and_formatted() {
        let mut s = JsonSession::new(Default::default(), wp_render::PageRenderer::new());
        run(&mut s, r#"{"cmd":"insert_table","cols":2,"rows":2}"#);
        s.doc.move_cursor_left();
        run(&mut s, r#"{"cmd":"select_block","kind":"cells"}"#);
        run(&mut s, r#"{"cmd":"format_cells","attribute":12,"justify":"center"}"#);
        run(&mut s, r#"{"cmd":"delete_table","what":"entire"}"#);
        assert!(!s.doc.reveal_codes_string().contains("Tbl"));
    }
}
