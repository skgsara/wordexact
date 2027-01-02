//! Commands for selections of cells, rectangles and tabular columns, with WP 8.1's dialogs for
//! them (docs/re/39-editing-selections.md).

use crate::format_forms::{whole, Form};
use crate::state::{AppState, DeleteCells};
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::{CellBlock, CellCopy, DeleteTable, SelectKind};

/// Commands of the Edit menu that are carried out here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditAction {
    SelectTable,
    SelectRectangle,
    SelectTabularColumn,
    /// The buttons of the Tables toolbar.
    SelectRow,
    SelectColumn,
    /// Find the word at the cursor again (Font toolbar).
    FindWord { backward: bool },
    /// Go to another link, and take the one at the cursor away (Hyperlink Tools toolbar).
    FindHyperlink { backward: bool },
    RemoveHyperlink,
    /// Points to add to the size of the text (Shipping Macros toolbar).
    FontSizeBy(i8),
    /// All notes of this kind, or the selected ones, become notes of the other kind.
    ConvertNotes(wp_core::NoteKind),
    /// Outline Tools toolbar.
    Outline(OutlineStep),
    /// A menu with the levels that are shown.
    OutlineLevels,
    /// The sum of the cells above, or to the left (Tables toolbar).
    QuickSum,
    /// Back to where a link or Go To was used.
    GoBack,
    /// A click on a link goes to its target, or only puts the cursor there.
    ToggleLinks,
    HyperlinkStyle,
    /// A menu with the fonts chosen last (Font toolbar).
    RecentFonts,
    /// A menu with the shapes of Insert > Shape.
    DrawObject,
    /// From Web Page view to Page view and back.
    SwitchWebView,
    /// View > Shadow Cursor.
    ToggleShadowCursor,
    /// Window > New Window: a document window of its own.
    NewWindow,
    /// Window > Open Window: the same with a document to choose.
    OpenWindow,
}

/// What the buttons for an outline do with the item at the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutlineStep {
    Up,
    Down,
    ShowFamily,
    HideFamily,
    BodyText,
    /// Items of so many levels; 0 none.
    Levels(u8),
}

/// A menu at the mouse. Returns the number of the line that was chosen.
pub fn choose_from_menu(names: &[String]) -> Option<usize> {
    // FLTK keeps the lines of such a menu as long as the program runs: they are few and short.
    let lines: Vec<&'static str> = names.iter().map(|n| &*Box::leak(crate::format_forms::menu_text(n).into_boxed_str())).collect();
    let menu = fltk::menu::MenuItem::new(&lines);
    let chosen = menu.popup(fltk::app::event_x(), fltk::app::event_y())?.label()?;
    names.iter().position(|n| *n == chosen || crate::format_forms::menu_text(n) == chosen)
}

/// Commands that ask with a menu or a dialog before they change something.
fn run_asking(action: EditAction, state: &Rc<RefCell<AppState>>) -> Option<bool> {
    Some(match action {
        EditAction::OutlineLevels => {
            let names = ["One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "<None>"].map(String::from);
            let Some(n) = choose_from_menu(&names) else { return Some(false) };
            return Some(run(EditAction::Outline(OutlineStep::Levels(if n == 8 { 0 } else { n as u8 + 1 })), state));
        }
        EditAction::DrawObject => {
            let shapes = crate::toolbars::SHAPES;
            let Some(n) = choose_from_menu(&shapes.map(|s| s.0.to_string())) else { return Some(false) };
            crate::graphics_actions::run(crate::graphics_actions::GraphicsAction::Draw(shapes[n].1), state)
        }
        EditAction::RecentFonts => {
            let fonts = state.borrow().recent_fonts().to_vec();
            if fonts.is_empty() {
                state.borrow_mut().set_status_message("No font was chosen yet.");
                return Some(true);
            }
            let names: Vec<String> = fonts.iter().map(|f| format!("{} {}", f.0, crate::wp_dialogs::size_text((f.1 * 50.0) as u32))).collect();
            let Some(n) = choose_from_menu(&names) else { return Some(false) };
            state.borrow_mut().apply_font_selection(&fonts[n].0, fonts[n].1, None, &[]);
            true
        }
        EditAction::ToggleLinks => {
            crate::file_actions::set_prefs(state, |p| p.links_active = !p.links_active);
            let on = state.borrow().preferences().file_menu.links_active;
            let what = if on { "A click on a link goes to its target." } else { "A click on a link puts the cursor there." };
            state.borrow_mut().set_status_message(what);
            true
        }
        EditAction::HyperlinkStyle => {
            let style = state.borrow().document().hyperlink_style();
            let Some(pid) = style else {
                crate::dialogs::show_error_dialog("The document has no hyperlink yet.");
                return Some(false);
            };
            if !state.borrow_mut().open_style_view(wp_core::style_contents::EditedStyle::Style(pid)) {
                crate::dialogs::show_error_dialog("This style cannot be edited here.");
            }
            true
        }
        _ => return None,
    })
}

/// Carry out `action`. `true` if the window has to be drawn again.
pub fn run(action: EditAction, state: &Rc<RefCell<AppState>>) -> bool {
    if let Some(done) = run_asking(action, state) {
        return done;
    }
    let mut st = state.borrow_mut();
    match action {
        EditAction::OutlineLevels | EditAction::RecentFonts | EditAction::ToggleLinks | EditAction::HyperlinkStyle => false,
        EditAction::Outline(step) => st.change_outline(step),
        EditAction::QuickSum => st.quick_sum(),
        EditAction::GoBack => match st.last_position() {
            Some(at) => {
                st.jump_to(at);
                true
            }
            None => false,
        },
        EditAction::SelectTable => {
            let at = st.document().cursor();
            st.select_cells_at(at, true, true)
        }
        EditAction::SelectRow | EditAction::SelectColumn => {
            let at = st.document().cursor();
            st.select_cells_at(at, action == EditAction::SelectRow, action == EditAction::SelectColumn)
        }
        EditAction::FindWord { backward } => st.find_word_at_cursor(backward),
        EditAction::FindHyperlink { backward } => st.find_hyperlink(backward),
        EditAction::RemoveHyperlink => st.remove_hyperlink_at_cursor(),
        EditAction::FontSizeBy(points) => {
            let (_, size, ..) = st.font_and_layout_at_cursor();
            st.set_font_size_only((f64::from(size) / 50.0 + f64::from(points)).clamp(4.0, 144.0));
            true
        }
        EditAction::ConvertNotes(from) => {
            let range = st.normalized_selection();
            st.apply_m1_edit("Converted notes", |doc, sel| {
                *sel = None;
                doc.convert_notes(from, range);
            });
            true
        }
        // Carried out where the other commands for files are.
        EditAction::NewWindow | EditAction::OpenWindow | EditAction::SwitchWebView | EditAction::DrawObject => false,
        EditAction::ToggleShadowCursor => {
            st.toggle_shadow_cursor();
            true
        }
        EditAction::SelectRectangle => st.select_shape_of_lines(SelectKind::Rectangle),
        EditAction::SelectTabularColumn => st.select_shape_of_lines(SelectKind::TabularColumn),
    }
}

/// What the Table Cut/Copy dialog answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CutCopy {
    Cells(CellCopy),
    /// The one selected cell goes into this many cells below it, or to its right.
    Spread { down: usize, right: usize },
}

/// WP's Table Cut/Copy dialog.
fn table_cut_copy(one_cell: bool) -> Option<CutCopy> {
    let form = Form::new("Table Cut/Copy", 196, 280);
    form.frame(6, 18, 184, 208, "Cut/Copy");
    let rows = [
        (12, 22, "Selection"),
        (12, 46, "Row"),
        (12, 70, "Column"),
        (12, 94, "Cell"),
        (28, 120, "To Cell"),
        (28, 148, "Down"),
        (28, 176, "Right"),
    ];
    let what = form.radios(&rows, 0);
    let mut down = form.number(110, 148, 44, "", 1);
    let mut right = form.number(110, 176, 44, "", 1);
    if !one_cell {
        (3..7).for_each(|i| what.enable(i, false));
        fltk::prelude::WidgetExt::deactivate(&mut down);
        fltk::prelude::WidgetExt::deactivate(&mut right);
    }
    if !form.run(234) {
        return None;
    }
    let count = |field| whole(field, 1, 1000, 1) as usize;
    Some(match what.chosen() {
        1 => CutCopy::Cells(CellCopy::Row),
        2 => CutCopy::Cells(CellCopy::Column),
        5 => CutCopy::Spread { down: count(&down), right: 0 },
        6 => CutCopy::Spread { down: 0, right: count(&right) },
        _ => CutCopy::Cells(CellCopy::Selection),
    })
}

/// WP's Delete dialog for whole rows or columns.
fn delete_rows_or_columns(block: &CellBlock) -> Option<DeleteCells> {
    let form = Form::new("Delete", 196, 238);
    form.frame(6, 18, 184, 52, "Table Size");
    form.note(12, 22, 170, 20, &format!("Columns: {}", block.cols));
    form.note(12, 44, 170, 20, &format!("Rows: {}", block.rows));
    form.frame(6, 90, 184, 84, "Delete");
    let what = form.radios(
        &[(12, 94, "Columns"), (12, 120, "Rows"), (12, 146, "Cell Contents")],
        usize::from(block.is_whole_rows()),
    );
    what.enable(0, block.is_whole_columns());
    what.enable(1, block.is_whole_rows());
    form.run(184).then(|| match what.chosen() {
        0 => DeleteCells::Columns,
        1 => DeleteCells::Rows,
        _ => DeleteCells::Contents,
    })
}

/// WP's Delete Table dialog.
fn delete_table() -> Option<DeleteCells> {
    let form = Form::new("Delete Table", 372, 218);
    form.frame(6, 18, 360, 140, "Delete");
    let what = form.radios(
        &[
            (12, 22, "Entire Table"),
            (12, 48, "Table Contents"),
            (12, 74, "Table Structure (leave text)"),
            (12, 100, "Convert to Merge Data File"),
            (12, 126, "Convert to Merge Data File (first row becomes field names)"),
        ],
        0,
    );
    form.run(168).then(|| {
        DeleteCells::Table(match what.chosen() {
            0 => DeleteTable::Entire,
            1 => DeleteTable::Contents,
            2 => DeleteTable::Structure,
            3 => DeleteTable::MergeData,
            _ => DeleteTable::MergeDataWithNames,
        })
    })
}

/// Cut or Copy. With whole cells selected WP asks what to take. Returns the text for the clipboard
/// of the system.
pub fn cut_or_copy(state: &Rc<RefCell<AppState>>, cut: bool) -> Option<String> {
    let block = state.borrow().selected_cells();
    let Some(block) = block else {
        let mut st = state.borrow_mut();
        return if cut { st.cut() } else { st.copy() };
    };
    match table_cut_copy(block.is_one_cell())? {
        CutCopy::Cells(what) => state.borrow_mut().take_selection(cut, what),
        CutCopy::Spread { down, right } => {
            state.borrow_mut().spread_cell(cut, down, right);
            None
        }
    }
}

/// The Delete and Backspace keys. WP asks when whole rows, columns or the table are selected.
pub fn delete(state: &Rc<RefCell<AppState>>, forward: bool) {
    let block = state.borrow().selected_cells();
    let answer = match block {
        Some(b) if b.is_whole_table() => delete_table(),
        Some(b) if b.is_whole_rows() || b.is_whole_columns() => delete_rows_or_columns(&b),
        Some(_) => Some(DeleteCells::Contents),
        None => {
            let mut st = state.borrow_mut();
            return if forward { st.delete_forward() } else { st.delete_backward() };
        }
    };
    if let Some(what) = answer {
        state.borrow_mut().delete_cells(what);
    }
}
