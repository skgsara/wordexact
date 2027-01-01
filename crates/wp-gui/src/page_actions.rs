//! What the dialogs of [`crate::page_forms`] and [`crate::number_forms`] ask for, done to the document.
//! Every function says whether the window is to be drawn again.

use crate::dialogs::HyphenationDialogResult;
use crate::file_actions;
use crate::number_forms::{self, PageNumbering};
use crate::page_forms::{self as forms, Columns, ColumnsAnswer};
use crate::state::AppState;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::paper::Paper;
use wp_core::{
    AdvanceKind, CenterPageMode, ColumnType, ColumnWidthSpec, PartNumber, PartNumberOp,
    RawVariableFunction, Token,
};

type State = Rc<RefCell<AppState>>;

/// Width between the margins at the cursor.
fn room(st: &AppState) -> i32 {
    let page = st.document().page();
    (page.width.0 - page.margin_left.0 - page.margin_right.0).max(1200)
}

pub fn margins(state: &State) -> bool {
    let page = *state.borrow().document().page();
    let now = [page.margin_left.0, page.margin_right.0, page.margin_top.0, page.margin_bottom.0];
    let Some(new) = forms::margins(now, (page.width.0, page.height.0)) else { return false };
    let [l, r, t, b] = new.map(|v| f64::from(v) / 1200.0);
    state.borrow_mut().insert_margins(l, r, t, b);
    true
}

pub fn subdivide(state: &State) -> bool {
    let (_, old) = state.borrow().document().sheet_at_cursor();
    let Some((cols, rows)) = forms::subdivide(old) else { return false };
    if (cols, rows) != old {
        state.borrow_mut().subdivide_page(cols, rows);
    }
    true
}

pub fn line_spacing(state: &State) -> bool {
    let now = state.borrow().document().line_spacing_at_cursor();
    let Some(new) = forms::line_spacing(now) else { return false };
    if (new - now).abs() > 1e-4 {
        state.borrow_mut().insert_line_spacing(new);
    }
    true
}

pub fn hyphenation(state: &State) -> bool {
    let (enabled, left_pct, right_pct) = state.borrow().document().hyphenation_at_cursor();
    let Some(new) = forms::hyphenation(HyphenationDialogResult { enabled, left_pct, right_pct }) else { return false };
    let mut st = state.borrow_mut();
    if (new.left_pct, new.right_pct) != (left_pct, right_pct) {
        st.insert_hzone(new.left_pct, new.right_pct);
    }
    if new.enabled != enabled {
        st.insert_hyphenation(new.enabled);
    }
    true
}

pub fn keep_together(state: &State) -> bool {
    let (widow_orphan, selected) = {
        let st = state.borrow();
        (st.document().widow_orphan_at_cursor(), st.normalized_selection())
    };
    let Some(new) = forms::keep_together(widow_orphan, selected.is_some()) else { return false };
    let mut st = state.borrow_mut();
    if new.block_protect == Some(true) {
        match selected {
            Some((from, to)) => st.protect_block(from, to),
            None => st.insert_block_protect(true),
        }
    }
    if let Some(on) = new.widow_orphan {
        st.insert_widow_orphan(on);
    }
    if let Some(lines) = new.cond_eop_lines {
        st.insert_cond_eop(lines);
    }
    true
}

pub fn center_page(state: &State) -> bool {
    let now = state.borrow().document().centered_pages_at_cursor();
    let Some(mode) = forms::center_page(now) else { return false };
    let mode = match (mode, now) {
        (CenterPageMode::CurrentOn, 1) | (CenterPageMode::PagesOn, 2) | (CenterPageMode::PagesOff, 0) => return true,
        (CenterPageMode::PagesOff, 1) => CenterPageMode::CurrentOff,
        (mode, _) => mode,
    };
    state.borrow_mut().insert_center_page(mode);
    true
}

pub fn suppress(state: &State) -> bool {
    let now = state.borrow().document().suppressed_at_cursor();
    let Some(mask) = forms::suppress(now) else { return false };
    if mask != now {
        state.borrow_mut().suppress_current_page(mask);
    }
    true
}

pub fn advance(state: &State) -> bool {
    let Some(ways) = forms::advance() else { return false };
    let mut st = state.borrow_mut();
    st.finish_layout();
    let line = st.rendered().document_layout.cursor.map_or(224, |c| c.cursor.line_height_wpu);
    for way in ways {
        // With Text Above Position the line stands on the place: WP takes the height of the line off.
        let up = if way.text_above && way.kind == AdvanceKind::FromTopEdge { line } else { 0 };
        st.insert_advance(way.kind, (way.amount_wpu - up).max(0));
    }
    true
}

pub fn tab_set(state: &State) -> bool {
    let (now, align, leader) = {
        let st = state.borrow();
        (st.active_tab_set_at_cursor(), st.document().align_character_at_cursor(), st.document().dot_leader_at_cursor())
    };
    let Some(new) = forms::tab_set(&now, align, leader) else { return false };
    let mut st = state.borrow_mut();
    if new.tab_set != now {
        st.insert_tab_set(&new.tab_set);
    }
    if let Some(c) = new.decimal_char {
        st.insert_decimal_align_char(c);
    }
    if let Some((c, spaces)) = new.dot_leader {
        st.insert_dot_leader(c, spaces);
    }
    true
}

pub fn columns(state: &State) -> bool {
    let (now, active, room) = {
        let st = state.borrow();
        let room = room(&st);
        let def = st.document().columns_at_cursor();
        let shown = def.as_ref().map(|d| {
            let page = st.document().page();
            let places = d.resolve_columns(page.margin_left.0, page.margin_right.0, page.width.0);
            let fixed = |i: usize| matches!(d.specs.get(i), Some(ColumnWidthSpec::FixedWpu(_)));
            Columns {
                kind: d.col_type,
                widths: places.iter().enumerate().map(|(i, p)| (p.1, fixed(i * 2))).collect(),
                spaces: places.windows(2).enumerate().map(|(i, w)| (w[1].0 - w[0].0 - w[0].1, fixed(i * 2 + 1))).collect(),
                row_lines: f64::from(d.row_spacing_fp16) / 65536.0,
            }
        });
        (shown.unwrap_or_else(|| Columns::even(ColumnType::Newspaper, 2, 600, room, 1.0)), def.is_some(), room)
    };
    match forms::columns(&now, active, room) {
        None => return false,
        Some(ColumnsAnswer::Discontinue) => state.borrow_mut().discontinue_columns(),
        Some(ColumnsAnswer::Define(new)) => state.borrow_mut().define_columns(&new),
        Some(ColumnsAnswer::Border(new)) => {
            let now = state.borrow().document().column_border_at_cursor();
            // Cancel in the second dialog leaves the document as it was, as in WP.
            let Some(choice) = crate::border_forms::border_fill("Column", &now) else { return false };
            let mut st = state.borrow_mut();
            st.define_columns(&new);
            st.set_column_border(&choice);
        }
    }
    true
}

/// WP's Paper Size dialog: its own definitions and those the user made.
pub fn page_size(state: &State) -> bool {
    let (named, size, chosen) = choose_paper(state);
    let Some(paper) = chosen else { return false };
    if named.as_deref() != Some(&paper.name) || (paper.width_wpu, paper.height_wpu) != size {
        state.borrow_mut().insert_paper(&paper);
    }
    true
}

/// The Paper Size dialog, which keeps the definitions the user makes: name and size of the paper of this page,
/// and the one that was chosen.
pub fn choose_paper(state: &State) -> (Option<String>, (i32, i32), Option<Paper>) {
    let (page, mut own) = {
        let st = state.borrow();
        let own = st.preferences().file_menu.paper_sizes.lines().filter_map(Paper::from_line).collect::<Vec<_>>();
        (*st.document().page(), own)
    };
    let size = (page.width.0, page.height.0);
    let named = state.borrow().document().paper_name_at_cursor();
    let before = own.clone();
    let chosen = crate::paper_forms::paper_size(size, named.as_deref(), &mut own);
    if own != before {
        let lines: Vec<String> = own.iter().map(Paper::to_line).collect();
        file_actions::set_prefs(state, |p| p.paper_sizes = lines.join("\n"));
    }
    (named, size, chosen)
}

pub fn page_numbering(state: &State) -> bool {
    let parts = [None, Some(PartNumber::SecondaryPage), Some(PartNumber::Chapter), Some(PartNumber::Volume)];
    let (now, faces, body) = {
        let st = state.borrow();
        let doc = st.document();
        let m = parts.map(|p| doc.number_method_at_cursor(p));
        let now = PageNumbering {
            position: doc.page_number_position_at_cursor(),
            format: doc.page_number_format_at_cursor(),
            methods: [m[0], m[1], m[2], m[3], doc.total_pages_method_at_cursor()],
            font: None,
            insert_format: false,
            values: Vec::new(),
        };
        let (family, size, _) = st.active_font_info();
        (now, st.font_faces(), (family, size))
    };
    let Some(new) = number_forms::page_numbering(&now, &faces, (&body.0, body.1)) else { return false };
    let mut codes: Vec<Token> = Vec::new();
    for (i, part) in parts.into_iter().enumerate() {
        if new.methods[i] != now.methods[i] {
            codes.push(Token::RawVariable(match part {
                None => RawVariableFunction::page_number_method_code(new.methods[i]),
                _ => RawVariableFunction::part_number_code(part, PartNumberOp::Method(new.methods[i])),
            }));
        }
    }
    if new.methods[4] != now.methods[4] {
        codes.push(Token::RawVariable(RawVariableFunction::total_pages_method_code(new.methods[4])));
    }
    codes.extend(new.values.iter().cloned());
    state.borrow_mut().change_page_numbering(&codes, &now, &new);
    true
}

/// WP's Delay Codes: asks for the number of pages, then opens the window for the codes.
pub fn delay_codes(state: &State) -> bool {
    let Some(pages) = forms::delay_codes() else { return false };
    let mut st = state.borrow_mut();
    st.insert_delay_codes(pages, &[]);
    st.open_part_before_cursor();
    true
}
