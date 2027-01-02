//! Selections other than a run of text: whole cells of a table, a rectangle, tabular columns. What
//! WP 8.1 does with them is in `docs/re/39-editing-selections.md`.

use super::{AppState, PageRenderer};
use wp_core::selection::{copy_rows, delete_rows, paste_rows, CopiedRows};
use wp_core::{
    Attribute, CellBlock, CellCopy, CellJustify, CopiedCells, DeleteTable, Document, DocumentLayout, Justification,
    SelectKind, SelectShape,
};
use std::sync::Arc;

/// How near to the left or upper side of a cell the mouse has to be to take the cell itself, in
/// pixels of a page at 100%.
const CELL_EDGE_PX: i32 = 6;

/// The parts of the text that are selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedArea {
    pub kind: SelectKind,
    /// Whole cells of a table.
    pub block: Option<CellBlock>,
    /// In the order of the text.
    pub spans: Vec<(usize, usize)>,
}

/// What the clipboard holds besides text.
#[derive(Debug, Clone)]
pub(super) enum ClipShape {
    Cells(CopiedCells),
    Rows(CopiedRows),
}

/// What was copied: its text, with codes, and what it was made of if not of a run of text.
pub(super) struct Copied {
    pub(super) plain: String,
    pub(super) codes: wp_core::CopiedText,
    pub(super) shape: Option<ClipShape>,
}

/// Take out what is selected, as typing over it does. `true` if something was selected.
pub(super) fn take_out(area: &Option<SelectedArea>, doc: &mut Document, sel: &mut Option<usize>) -> bool {
    *sel = None;
    let Some(area) = area else { return false };
    match (&area.block, area.spans.as_slice()) {
        (Some(block), _) => _ = doc.clear_cells(block),
        (None, &[(lo, hi)]) => doc.delete_range_quietly(lo, hi),
        (None, spans) => delete_rows(doc, spans),
    }
    true
}

/// Cut or delete what is selected. A word takes the space beside it along.
pub(super) fn cut_out(area: &Option<SelectedArea>, doc: &mut Document, sel: &mut Option<usize>) -> bool {
    match area {
        Some(SelectedArea { block: None, spans, kind: SelectKind::Text, .. }) if spans.len() == 1 => {
            *sel = None;
            wp_core::delete_words(doc, spans[0].0, spans[0].1);
            true
        }
        _ => take_out(area, doc, sel),
    }
}

impl AppState {
    /// What was copied last: its text, with codes, and the packets they need.
    pub fn clipboard(&self) -> Option<&(String, wp_core::CopiedText, Option<wp_core::WpdPrefix>)> {
        self.internal_clipboard.as_ref()
    }

    /// Another window has copied this.
    pub fn set_clipboard(&mut self, text: String, codes: wp_core::CopiedText, prefix: Option<wp_core::WpdPrefix>) {
        self.internal_clipboard = Some((text, codes, prefix));
        self.clip_shape = None;
    }

    fn select_kind(&self) -> SelectKind {
        let s = self.active();
        let (kind, anchor) = s.select_kind;
        if s.selection_anchor.is_some() && s.selection_anchor == anchor {
            kind
        } else {
            SelectKind::Text
        }
    }

    /// Whether whole cells are selected, even if it is one without text.
    pub(super) fn selects_cells(&self) -> bool {
        self.select_kind() == SelectKind::Cells
    }

    /// The lines of the whole document, where the window does not hold all of them.
    fn lines_from_to(&self, a: usize, b: usize) -> Arc<DocumentLayout> {
        let shown = &self.rendered().document_layout;
        let (from, _) = shown.page_and_line_for_cursor(a);
        let (to, _) = shown.page_and_line_for_cursor(b);
        let (from, to) = (from.min(to), from.max(to));
        let whole = self.rendered().shows(self.document())
            && shown.pages.get(from..=to).is_some_and(|p| p.iter().all(|p| !p.lines.is_empty()))
            && shown.pages.get(from).is_some_and(|p| p.lines[0].start_token <= a.min(b));
        if whole {
            return Arc::new(shown.clone());
        }
        Arc::new(self.renderer.layout_document_with_options(
            self.document(),
            &PageRenderer::layout_options(&self.config),
        ))
    }

    /// The selection as the window draws it.
    pub(super) fn selection_shape(&self) -> SelectShape {
        let Some((a, b)) = self.selection_pair() else { return SelectShape::Text };
        match self.select_kind() {
            SelectKind::Text if self.document().cells_of_selection(a, b).is_some() => SelectShape::Cells,
            SelectKind::Text => SelectShape::Text,
            SelectKind::Cells => SelectShape::Cells,
            kind => wp_core::selection::select_shape(self.document(), &self.lines_from_to(a, b), kind, a, b),
        }
    }

    pub fn selected_area(&self) -> Option<SelectedArea> {
        let (a, b) = self.selection_pair()?;
        let doc = self.document();
        let kind = self.select_kind();
        let block = match kind {
            SelectKind::Text => doc.cells_of_selection(a, b),
            SelectKind::Cells => doc.cells_between(a, b),
            SelectKind::Rectangle | SelectKind::TabularColumn => None,
        };
        let spans = match (&block, kind) {
            (Some(block), _) => doc.cell_ranges(block),
            (None, SelectKind::Rectangle | SelectKind::TabularColumn) => {
                let layout = self.lines_from_to(a, b);
                wp_core::selection::select_shape(doc, &layout, kind, a, b).ranges(doc, &layout, a, b)
            }
            _ if a == b => return None,
            _ => vec![(a.min(b), a.max(b))],
        };
        Some(SelectedArea { kind, block, spans })
    }

    /// The pieces of text a command on the selection works on, from the last to the first, so that a change does not
    /// move those that are still to come: each cell of a block with text in it, each line of a rectangle.
    pub fn selected_pieces(&self) -> Option<Vec<(usize, usize)>> {
        let area = self.selected_area()?;
        let mut spans = area.spans;
        if area.block.is_some() || spans.len() > 1 {
            spans.retain(|(lo, hi)| (*lo..*hi).any(|i| self.document().tokens()[i].to_plain_text().is_some()));
        }
        spans.reverse();
        Some(spans)
    }

    /// The selected cells of a table.
    pub fn selected_cells(&self) -> Option<CellBlock> {
        self.selected_area()?.block
    }

    /// Select from `a` to `b` as `kind`.
    fn select_as(&mut self, kind: SelectKind, a: usize, b: usize) {
        let s = self.active_mut();
        s.select_kind = (kind, Some(a));
        s.selection_anchor = Some(a);
        s.document.set_cursor(b);
        s.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
    }

    /// Edit > Select > Rectangle and Tabular Column: what is selected becomes one. `false` without a
    /// selection in text.
    pub fn select_shape_of_lines(&mut self, kind: SelectKind) -> bool {
        let Some((a, b)) = self.selection_pair() else { return false };
        if self.selected_cells().is_some() {
            return false;
        }
        self.select_as(kind, a, b);
        true
    }

    /// Edit > Select > Table, and the cells, rows and columns the mouse takes at the side of a cell.
    pub fn select_cells_at(&mut self, pos: usize, whole_row: bool, whole_column: bool) -> bool {
        let doc = self.document();
        let Some(at) = doc.cells_between(pos, pos) else { return false };
        let mut block = at;
        if whole_row {
            (block.first_col, block.last_col) = (0, block.cols - 1);
        }
        if whole_column {
            (block.first_row, block.last_row) = (0, block.rows - 1);
        }
        let ranges = doc.cell_ranges(&block);
        let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else { return false };
        self.select_as(SelectKind::Cells, first.0, last.1);
        true
    }

    /// The cell whose left or upper side is at a place of the window: a token in it, and whether it is
    /// the upper side.
    pub fn cell_side_at_px(&self, x: i32, y: i32) -> Option<(usize, bool)> {
        let rv = self.rendered();
        if y >= rv.split_y_px as i32 {
            return None;
        }
        let rect = rv.page_rects.iter().find(|r| (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y))?;
        let page = rv.document_layout.pages.get(rect.page_index)?;
        let px = |wpu: i32| rv.scale.wpu_to_px(wpu, self.config.dpi);
        let near = (rv.scale.wpu_to_px(CELL_EDGE_PX * 12, 100)).max(3);
        page.cells().find_map(|(at, [x0, y0, x1, y1])| {
            let (left, right) = (rect.x + px(x0), rect.x + px(x1));
            let (top, bottom) = (rect.y + px(y0 - rect.content_y_offset_wpu), rect.y + px(y1 - rect.content_y_offset_wpu));
            if !(left..right).contains(&x) || !(top..bottom).contains(&y) {
                return None;
            }
            let upper = y - top <= near;
            (upper || x - left <= near).then_some((at, upper))
        })
    }

    /// Shift+Right and Shift+Left with whole cells selected go from cell to cell. `false` if none are.
    pub(super) fn extend_by_cell(&mut self, forward: bool) -> bool {
        let Some(area) = self.selected_area().filter(|a| a.block.is_some()) else { return false };
        let doc = self.document();
        let cursor = doc.cursor();
        let Some(block) = area.block else { return false };
        let whole = CellBlock {
            first_row: 0,
            first_col: 0,
            last_row: block.rows - 1,
            last_col: block.cols - 1,
            ..block
        };
        let cells = doc.cell_ranges(&whole);
        let Some(now) = cells.iter().position(|&(lo, hi)| (lo..=hi).contains(&cursor)) else { return false };
        let to = match (forward, now) {
            (true, _) => cells.get(now + 1).map(|c| c.0),
            (false, 0) => None,
            (false, _) => cells.get(now - 1).map(|c| c.0),
        };
        match to {
            Some(to) => self.active_mut().document.set_cursor(to),
            None => return false,
        };
        true
    }

    /// Dragging the mouse from one word into another takes whole words, as in WP 8.1.
    pub(super) fn whole_words(&self, anchor: usize, target: usize) -> (usize, usize) {
        let doc = self.document();
        let inside = |pos: usize| {
            let (lo, hi) = doc.word_bounds_at(pos);
            (lo < pos && pos < hi && doc.tokens().get(lo).is_some_and(|t| t.to_plain_text().is_some_and(|c| c != ' ')))
                .then_some((lo, hi))
        };
        let (from, to) = doc.word_bounds_at(anchor);
        if (from..=to).contains(&target) || doc.cells_of_selection(anchor, target).is_some() {
            return (anchor, target);
        }
        let (a, t) = (inside(anchor), inside(target));
        if target > anchor {
            (a.map_or(anchor, |w| w.0), t.map_or(target, |w| w.1))
        } else {
            (a.map_or(anchor, |w| w.1), t.map_or(target, |w| w.0))
        }
    }

    /// Whether the selection has more than one part: cells, a rectangle or tabular columns.
    pub(crate) fn selects_parts(&self) -> bool {
        self.selected_area().is_some_and(|a| a.block.is_some() || a.kind != SelectKind::Text)
    }

    /// Carry out `command`, which changes selected text, on each part of the selection. All of it is
    /// one step for Undo and is recorded once.
    pub(crate) fn on_every_part(&mut self, command: impl Fn(&mut Self)) {
        let Some(area) = self.selected_area() else { return };
        self.edit_group(|s| {
            let paused = s.macro_recorder.is_paused();
            for (i, &(lo, hi)) in area.spans.iter().rev().filter(|(lo, hi)| lo < hi).enumerate() {
                let to = s.active_mut();
                to.select_kind = (SelectKind::Text, Some(lo));
                to.selection_anchor = Some(lo);
                to.document.set_cursor(hi);
                if i == 1 && !paused {
                    s.macro_recorder.pause();
                }
                command(s);
            }
            if !paused && s.macro_recorder.is_paused() {
                s.macro_recorder.resume();
            }
            s.active_mut().selection_anchor = None;
            if let Some(block) = &area.block {
                s.keep_cells(block);
            }
        });
        self.re_render_at_caret();
    }

    /// Run several commands as one step for Undo.
    pub(crate) fn edit_group(&mut self, f: impl FnOnce(&mut Self)) {
        if self.undo_group {
            return f(self);
        }
        let index = self.active_session;
        let before = self.active().selection_anchor;
        self.active_mut().document.begin_undo_capture();
        self.undo_group = true;
        f(self);
        self.undo_group = false;
        let s = &mut self.sessions[index];
        let after = s.selection_anchor;
        if let Some(entry) = s.document.finish_undo_capture(before, after) {
            s.undo_log.push(entry);
        }
    }

    // ---- Clipboard ----

    /// A copy of `area`. Nothing outside of it is taken along.
    pub(super) fn copy_area(&self, area: &SelectedArea, cells: CellCopy) -> Option<Copied> {
        let doc = self.document();
        let (plain, codes, shape) = match (&area.block, area.spans.as_slice()) {
            (Some(block), _) => {
                let plain = doc.cells_plain_text(block);
                let copied = doc.copy_cells(block, cells)?;
                (plain, copied.table_tokens().iter().cloned().collect(), Some(ClipShape::Cells(copied)))
            }
            (None, &[(lo, hi)]) if area.kind == SelectKind::Text => {
                (doc.plain_text_range(lo, hi), doc.copied_range(lo, hi), None)
            }
            (None, spans) => {
                let rows = copy_rows(doc, area.kind == SelectKind::TabularColumn, spans);
                let plain: Vec<String> = spans.iter().map(|&(lo, hi)| doc.plain_text_range(lo, hi)).collect();
                let mut all = wp_core::CopiedText::default();
                for (i, row) in rows.rows.iter().enumerate() {
                    if i > 0 {
                        all.push(wp_core::Token::HardReturn);
                    }
                    row.iter().for_each(|t| all.push(t));
                }
                (plain.join("\n"), all, Some(ClipShape::Rows(rows)))
            }
        };
        Some(Copied { plain, codes, shape })
    }

    /// Cut or copy the selection, whatever it is made of. `cells` is the answer of WP's Table Cut/Copy
    /// dialog. Returns the text for the clipboard of the system.
    pub fn take_selection(&mut self, cut: bool, cells: CellCopy) -> Option<String> {
        let area = self.selected_area()?;
        let Copied { plain, codes, shape } = self.copy_area(&area, cells)?;
        self.internal_clipboard = Some((plain.clone(), codes, self.document().wpd_prefix().cloned()));
        self.clip_shape = shape;
        if !cut {
            self.set_status_message("Copied selection");
            return Some(plain);
        }
        self.edit_with_undo(|doc, sel| match &area.block {
            Some(block) => {
                doc.cut_cells(block, cells);
                *sel = None;
            }
            None => _ = cut_out(&Some(area.clone()), doc, sel),
        });
        self.after_command("Cut selection");
        Some(plain)
    }

    fn after_command(&mut self, message: &str) {
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(message);
        self.re_render_at_caret();
    }

    /// Paste cells, a rectangle or tabular columns. `false` if the clipboard holds none of them.
    pub(super) fn paste_shape(&mut self) -> bool {
        let Some(shape) = self.clip_shape.clone() else { return false };
        let source = self.internal_clipboard.as_ref().and_then(|c| c.2.clone());
        let area = self.selected_area();
        match shape {
            ClipShape::Cells(cells) => {
                self.edit_with_undo(|doc, sel| {
                    // Cells go over those that are selected; text makes room for them.
                    let first = area.as_ref().filter(|a| a.block.is_some()).and_then(|a| a.spans.first().copied());
                    match first {
                        Some((at, _)) => {
                            *sel = None;
                            doc.set_cursor(at);
                        }
                        None => _ = take_out(&area, doc, sel),
                    }
                    doc.paste_cells(source.as_ref(), &cells)
                });
            }
            ClipShape::Rows(rows) => {
                if area.is_some() {
                    self.edit_with_undo(|doc, sel| take_out(&area, doc, sel));
                    self.re_render_at_caret();
                }
                let at = self.document().cursor();
                let layout = self.lines_from_to(at, self.document().tokens().len());
                let sessions = &mut self.sessions[self.active_session];
                let before = sessions.selection_anchor;
                sessions.document.begin_undo_capture();
                paste_rows(&mut sessions.document, &layout, source.as_ref(), &rows);
                if let Some(entry) = sessions.document.finish_undo_capture(before, None) {
                    sessions.undo_log.push(entry);
                }
            }
        }
        self.after_command("Pasted");
        true
    }

    // ---- Commands of toolbars ----

    /// Find the next or previous place of the selected text or of the word at the cursor.
    pub fn find_word_at_cursor(&mut self, backward: bool) -> bool {
        let doc = self.document();
        let (lo, hi) = self.normalized_selection().unwrap_or_else(|| doc.word_bounds_at(doc.cursor()));
        let word = doc.plain_text_range(lo, hi);
        if word.trim().is_empty() {
            return false;
        }
        self.select_as(SelectKind::Text, lo, hi);
        self.find_next(&word, wp_core::FindOptions { backward, ..Default::default() })
    }

    /// Put the cursor in front of the next or previous hyperlink.
    pub fn find_hyperlink(&mut self, backward: bool) -> bool {
        let doc = self.document();
        let cursor = doc.cursor();
        let starts: Vec<usize> = doc.hyperlinks().iter().map(|h| h.0).collect();
        let found = match backward {
            true => starts.iter().rev().find(|&&at| at + 1 < cursor),
            false => starts.iter().find(|&&at| at >= cursor),
        };
        let Some(&at) = found else {
            self.set_status_message("No more hyperlinks");
            return false;
        };
        let s = self.active_mut();
        s.selection_anchor = None;
        s.document.set_cursor(at + 1);
        self.note_activity();
        self.re_render_at_caret();
        true
    }

    // ---- Commands of the cells ----

    /// Delete key with whole rows, columns or the whole table selected, after WP's question.
    pub fn delete_cells(&mut self, what: DeleteCells) {
        let Some(block) = self.selected_cells() else { return };
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            match what {
                DeleteCells::Contents => doc.clear_cells(&block),
                DeleteCells::Rows => doc.delete_cell_rows(&block),
                DeleteCells::Columns => doc.delete_cell_columns(&block),
                DeleteCells::Table(how) => doc.delete_table(block.table, how),
            }
        });
        self.after_command("Deleted");
    }

    /// The Cell choice of the Table Cut/Copy dialog: the one selected cell goes into the cells below
    /// it or to its right. Cut empties it.
    pub fn spread_cell(&mut self, cut: bool, down: usize, right: usize) {
        let Some(block) = self.selected_cells() else { return };
        let Some(copied) = self.document().copy_cells(&block, CellCopy::Selection) else { return };
        let prefix = self.document().wpd_prefix().cloned();
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            let (rows, cols) = (down.min(block.rows), right.min(block.cols));
            let targets = (1..=rows).map(|i| (i, 0)).chain((1..=cols).map(|i| (0, i)));
            for (r, c) in targets {
                let to = CellBlock {
                    first_row: block.first_row + r,
                    last_row: block.first_row + r,
                    first_col: block.first_col + c,
                    last_col: block.first_col + c,
                    ..block
                };
                if let Some(&(at, _)) = doc.cell_ranges(&to).first() {
                    doc.set_cursor(at);
                    doc.paste_cells(prefix.as_ref(), &copied);
                }
            }
            if cut {
                doc.clear_cells(&block);
            }
        });
        self.after_command("Copied cell");
    }

    /// An attribute for selected cells. `false` if no cells are selected.
    pub(super) fn toggle_attribute_of_cells(&mut self, attr: Attribute) -> bool {
        let Some(block) = self.selected_cells() else { return false };
        self.edit_with_undo(|doc, _| doc.toggle_cell_attribute(&block, attr));
        self.keep_cells(&block);
        self.after_command("");
        true
    }

    /// Justification for selected cells. `false` if no cells are selected.
    pub(super) fn justify_cells(&mut self, just: Justification) -> bool {
        let Some(block) = self.selected_cells() else { return false };
        let just = match just {
            Justification::Left => CellJustify::Left,
            Justification::Right => CellJustify::Right,
            Justification::Center => CellJustify::Center,
            Justification::Full => CellJustify::Full,
            Justification::All => CellJustify::FullAll,
        };
        self.edit_with_undo(|doc, _| doc.set_cells_justification(&block, just));
        self.keep_cells(&block);
        self.after_command("");
        true
    }

    /// WP keeps cells selected after it has changed their look.
    fn keep_cells(&mut self, block: &CellBlock) {
        let ranges = self.document().cell_ranges(block);
        if let (Some(first), Some(last)) = (ranges.first(), ranges.last()) {
            let s = self.active_mut();
            s.select_kind = (SelectKind::Cells, Some(first.0));
            s.selection_anchor = Some(first.0);
            s.document.set_cursor(last.1);
        }
    }
}

/// The choices of WP's two dialogs for the Delete key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteCells {
    Contents,
    Rows,
    Columns,
    Table(DeleteTable),
}

#[cfg(test)]
mod tests {
    use super::*;
    use wp_render::RenderConfig;

    /// Undelete and Append take the letters of the rectangle, not the text between its corners.
    #[test]
    fn a_rectangle_is_undeleted_and_appended_as_it_was_selected() {
        let mut doc = Document::new();
        doc.insert_font_face("Courier 10cpi", None);
        let first = doc.cursor();
        doc.insert_str("abcd\nefgh\nijkl");
        let mut s = AppState::new(doc, RenderConfig { width_px: 900, height_px: 700, ..RenderConfig::default() });
        let select = |s: &mut AppState| {
            s.select_as(SelectKind::Text, first + 1, first + 13);
            assert!(s.select_shape_of_lines(SelectKind::Rectangle));
        };
        select(&mut s);
        assert_eq!(s.append_to_clipboard().as_deref(), Some("bc\nfg\njk"));
        select(&mut s);
        s.delete_forward();
        assert_eq!(s.document().plain_text(), "ad\neh\nil");
        assert!(s.undelete_show(0));
        s.undelete_keep();
        assert!(s.document().plain_text().contains("bc\nfg\njk"), "{}", s.document().plain_text());
    }

    /// The keys of a list with Reveal Codes closed, where Backspace comes from behind the last letter. The codes are
    /// those live WP 8.1 wrote for these keys.
    #[test]
    fn a_number_follows_a_bullet_that_was_taken_away() {
        let mut s = AppState::new(Document::new(), RenderConfig { width_px: 900, height_px: 700, ..RenderConfig::default() });
        for key in "*\tone\n\tsub\n#1.\tfirst\nsecond".chars() {
            match key {
                '\t' => s.insert_token(wp_core::Token::Tab),
                '\n' => s.insert_token(wp_core::Token::HardReturn),
                '#' => s.delete_backward(),
                key => s.insert_text(key.encode_utf8(&mut [0; 4])),
            }
        }
        let lines: Vec<String> = s.rendered().document_layout.pages[0].lines.iter().map(|l| l.text()).collect();
        assert_eq!(lines, ["\u{2219}one", "\u{2219}sub", "1.First", "2.Second"]);
    }
}
