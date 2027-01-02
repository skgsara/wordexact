//! What the dialogs of [`crate::document_forms`] ask for, done to the document. Every function says whether the
//! window is to be drawn again.

use wp_core::table_looks::TABLE_LOOKS;
use crate::canvas::UiAction;
use crate::dialogs::{self, show_error_dialog};
use crate::document_forms::{self as forms, BookmarkAct, BulletAnswer, Counts, DateAnswer, Destination, LinkAnswer, SummaryWish, TableAnswer};
use crate::file_actions::{self, set_prefs};
use crate::state::AppState;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use wp_core::{CompareOptions, Document, DocumentSummary, Token};

type State = Rc<RefCell<AppState>>;

/// The bookmarks that have a name, and whether they hold a selection.
fn named_bookmarks(st: &AppState) -> Vec<(String, bool)> {
    let all = st.document().bookmarks().into_iter().map(|b| b.2);
    all.filter(|b| !b.is_quickmark && !b.is_selected_end && !b.generated).map(|b| (b.name, b.is_selected)).collect()
}

pub fn summary(state: &State) -> bool {
    let (now, mut fields, text) = {
        let st = state.borrow();
        let fields: Vec<String> = st.preferences().file_menu.summary_fields.lines().map(str::to_string).collect();
        let mut now = st.document_summary().unwrap_or_default();
        let user = st.preferences().environment.user_name.trim().to_string();
        // As in WP the person who works here stands there at first.
        if st.document_summary().is_none() && !user.is_empty() {
            (now.author, now.typist) = (user.clone(), user);
        }
        (now, if fields.is_empty() { forms::standard_summary_fields() } else { fields }, st.document().plain_text())
    };
    let before = fields.clone();
    let subject = state.borrow().preferences().summary.default_subject_text.clone();
    let extract = move |s: &DocumentSummary| extract_summary(s, &text, &subject);
    let answer = forms::summary(&now, &mut fields, extract);
    if fields != before {
        set_prefs(state, |p| p.summary_fields = fields.join("\n"));
    }
    let Some(answer) = answer else { return false };
    if answer.wish == Some(SummaryWish::Delete) {
        let sure = dialogs::button_dialog("Document Summary", "Delete the summary from the document?", ["&Yes", "&No"]);
        if sure == Some(0) {
            state.borrow_mut().delete_document_summary();
        }
        return true;
    }
    state.borrow_mut().set_document_summary(&answer.summary);
    match answer.wish {
        Some(SummaryWish::Print) => file_actions::print_summary(state),
        Some(SummaryWish::SaveAs) => {
            let page = file_actions::summary_page(&answer.summary);
            state.borrow_mut().open_new_document(page);
        }
        _ => {}
    }
    true
}

/// WP takes the subject from behind the word set in the preferences, and the first text as the abstract.
fn extract_summary(now: &DocumentSummary, text: &str, word: &str) -> DocumentSummary {
    let mut out = now.clone();
    let word = word.trim();
    if !word.is_empty() {
        let found = text.lines().find_map(|l| {
            let at = l.to_lowercase().find(&word.to_lowercase())?;
            l.get(at + word.len()..).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
        });
        if let Some(subject) = found {
            out.subject = subject;
        }
    }
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !words.is_empty() {
        out.abstract_text = words.chars().take(400).collect();
    }
    out
}

pub fn information(state: &State) -> bool {
    let (counts, more) = {
        let st = state.borrow();
        let text = st.document().count_text();
        let stats = st.word_count_stats();
        let page = st.document().page();
        let counts = Counts {
            characters: text.characters,
            words: text.words,
            lines: stats.lines,
            sentences: text.sentences,
            paragraphs: text.paragraphs,
            pages: stats.pages,
            word_length: text.characters / text.words.max(1),
            words_per_sentence: text.words / text.sentences.max(1),
            most_words_per_sentence: text.most_words,
        };
        let inches = |w: wp_core::Wpu| dialogs::wpu_to_inches(w.0);
        let file = st.file_path().map_or_else(|| "not saved yet".to_string(), |p| p.display().to_string());
        let more = format!("File: {file}\nPage: {} x {}    Codes: {}", inches(page.width), inches(page.height), stats.formatting_codes);
        (counts, more)
    };
    forms::information(&counts, &more);
    false
}

pub fn add_compare(state: &State) -> bool {
    let current = state.borrow().file_path().map(Path::to_path_buf);
    let Some((path, granularity)) = forms::add_compare(current.as_deref()) else { return false };
    let result = state.borrow_mut().compare_with_file(&path, CompareOptions { granularity, ..CompareOptions::default() });
    if let Err(e) = result {
        show_error_dialog(&e);
    }
    true
}

pub fn remove_compare(state: &State) -> bool {
    let Some(mode) = forms::remove_compare() else { return false };
    state.borrow_mut().remove_compare_markings(mode);
    true
}

pub fn go_to(state: &State) -> bool {
    state.borrow_mut().finish_layout();
    let (page, marks, tables, here) = {
        let st = state.borrow();
        let tables = st.document().table_places();
        let at = st.document().cursor();
        let here = tables.iter().find(|t| (t.start..t.end).contains(&at)).map(|t| t.name.clone());
        let page = st.rendered().document_layout.cursor.map_or(1, |c| c.displayed_page_number);
        let marks: Vec<String> = named_bookmarks(&st).into_iter().map(|m| m.0).collect();
        (page as usize, marks, tables, here)
    };
    let names: Vec<String> = tables.iter().map(|t| t.name.clone()).collect();
    let Some(to) = forms::go_to(page, &marks, &names, here.as_deref()) else { return false };
    let mut st = state.borrow_mut();
    let at = st.document().cursor();
    let start_of = |t: &wp_core::document::TablePlace| t.cell("A1").unwrap_or(t.start);
    let target = match to {
        Destination::Page(n) => {
            st.remember_position();
            st.go_to_page(n);
            return true;
        }
        Destination::Bookmark(name) => {
            st.remember_position();
            st.goto_bookmark(&name);
            return true;
        }
        Destination::LastPosition => st.last_position(),
        Destination::PreviousTable => tables.iter().rev().find(|t| t.end <= at).map(start_of),
        Destination::NextTable => tables.iter().find(|t| t.start >= at).map(start_of),
        Destination::TopOfPage => st.ends_of_page().map(|p| p.0),
        Destination::BottomOfPage => st.ends_of_page().map(|p| p.1),
        Destination::Table(name, cell) => {
            let table = tables.iter().find(|t| t.name == name);
            let found = table.and_then(|t| t.cell(if cell.is_empty() { "A1" } else { &cell }));
            if found.is_none() {
                drop(st);
                show_error_dialog(&format!("The table has no cell {cell}."));
                return false;
            }
            found
        }
    };
    match target {
        Some(to) => st.jump_to(to),
        None => {
            drop(st);
            show_error_dialog("There is no such place in this document.");
            return false;
        }
    }
    true
}

pub fn bookmarks(state: &State) -> bool {
    let (marks, suggested, mut quick, has) = {
        let st = state.borrow();
        let text = match st.normalized_selection() {
            Some((a, b)) => st.document().plain_text_range(a, b),
            None => {
                let at = st.document().cursor();
                st.document().plain_text_range(at, (at + 40).min(st.document().tokens().len()))
            }
        };
        let text: String = text.lines().next().unwrap_or("").chars().take(24).collect();
        let p = &st.preferences().file_menu;
        (named_bookmarks(&st), text.trim().to_string(), [p.quickmark_on_save, p.quickmark_on_open], st.document().find_quickmark().is_some())
    };
    let act = forms::bookmarks(&marks, &suggested, &mut quick, has);
    set_prefs(state, |p| [p.quickmark_on_save, p.quickmark_on_open] = quick);
    let Some(act) = act else { return false };
    let mut st = state.borrow_mut();
    match act {
        BookmarkAct::GoTo(name) => {
            st.remember_position();
            st.goto_bookmark(&name);
        }
        BookmarkAct::GoToAndSelect(name) => {
            if let Some((a, b)) = st.document().bookmark_range(&name) {
                st.select_between(a, b);
            }
        }
        BookmarkAct::Create(name) => st.insert_bookmark(&name),
        BookmarkAct::Move(name) => {
            let selection = st.normalized_selection();
            st.apply_m1_edit(format!("Moved Bookmark: {name}"), |doc, sel| {
                *sel = None;
                doc.move_bookmark(&name, selection);
            });
        }
        BookmarkAct::Rename(old, new) => st.apply_m1_edit(format!("Renamed Bookmark: {new}"), |doc, sel| {
            *sel = None;
            doc.rename_bookmark(&old, &new);
        }),
        BookmarkAct::Delete(name) => _ = st.delete_bookmark(&name),
        BookmarkAct::SetQuickMark => st.set_quickmark(),
        BookmarkAct::FindQuickMark => {
            st.remember_position();
            st.find_quickmark();
        }
    }
    true
}

pub fn hypertext_link(state: &State) -> bool {
    let (now, marks, mut active) = {
        let st = state.borrow();
        let at = st.document().cursor();
        let now = st.document().hyperlinks().into_iter().find(|l| (l.0..=l.1).contains(&at)).map(|l| l.2);
        let marks: Vec<String> = named_bookmarks(&st).into_iter().map(|m| m.0).collect();
        (now, marks, st.preferences().file_menu.links_active)
    };
    let was = active;
    let answer = forms::hypertext_link(now.as_ref(), &marks, &mut active);
    if active != was {
        set_prefs(state, |p| p.links_active = active);
    }
    let mut st = state.borrow_mut();
    match answer {
        None => return active != was,
        Some(LinkAnswer::Remove) => _ = st.remove_hyperlink_at_cursor(),
        Some(LinkAnswer::Apply(def)) if now.is_some() => st.apply_m1_edit("Changed Hyperlink", |doc, sel| {
            *sel = None;
            doc.change_hyperlink_at_cursor(&def);
        }),
        Some(LinkAnswer::Apply(def)) => st.insert_or_apply_hyperlink(&def, ""),
    }
    true
}

pub fn date_time(state: &State) -> bool {
    let format = state.borrow().document().date_format_at_cursor();
    match forms::date_time(&format) {
        None => return false,
        Some(DateAnswer::Insert(request)) => state.borrow_mut().insert_date(&request),
        Some(DateAnswer::Format(items)) => state.borrow_mut().apply_m1_edit("Date Format", |doc, sel| {
            *sel = None;
            doc.insert_date_format(&items);
        }),
    }
    true
}

thread_local! {
    /// The entry of Bullets & Numbers chosen last, for the dialog and Shift+Ctrl+B.
    static LAST_BULLET: RefCell<(usize, u8, bool)> = const { RefCell::new((0, 1, true)) };
}

pub fn bullets(state: &State) -> bool {
    let (last, _, go_on) = LAST_BULLET.with_borrow(|b| *b);
    match forms::bullets(last, go_on) {
        None => return false,
        Some(BulletAnswer::None) => state.borrow_mut().apply_m1_edit("Bullets Off", |doc, sel| {
            *sel = None;
            doc.end_list_style();
        }),
        Some(BulletAnswer::Style { which, start, level, go_on }) => {
            LAST_BULLET.set((which, level, go_on));
            state.borrow_mut().insert_bullet(which, start, level, go_on);
        }
        Some(BulletAnswer::Edit(which)) => {
            // The style has to be there to be edited; a paragraph gets it as with OK.
            LAST_BULLET.set((which, 1, go_on));
            state.borrow_mut().insert_bullet(which, None, 1, go_on);
            let pid = state.borrow().document().list_style_at_cursor();
            if let Some(pid) = pid {
                let style = wp_core::style_contents::EditedStyle::Style(pid);
                crate::tools_actions::run(crate::tools_actions::ToolsAction::EditStyle(style), state);
            }
        }
    }
    true
}

/// Shift+Ctrl+B: the bullet or number that was inserted last.
pub fn last_bullet(state: &State) -> bool {
    let (which, level, go_on) = LAST_BULLET.with_borrow(|b| *b);
    state.borrow_mut().insert_bullet(which, None, level, go_on);
    true
}

pub fn create_table(state: &State) -> bool {
    match forms::create_table() {
        None => false,
        Some(TableAnswer::FloatingCell) => {
            let Some(res) = dialogs::show_floating_cell_dialog() else { return false };
            state.borrow_mut().insert_floating_cell(&res.name, &res.formula, res.num_format);
            true
        }
        Some(TableAnswer::Table { columns, rows, look }) => {
            let mut st = state.borrow_mut();
            st.insert_table(columns, rows);
            if let Some(look) = look.and_then(|i| TABLE_LOOKS.get(i)) {
                st.set_table_look(look, false);
            }
            true
        }
    }
}

/// Format > Table > SpeedFormat for the table of the cursor.
pub fn speed_format(state: &State) -> bool {
    if state.borrow().document().table_context_at_cursor().is_none() {
        dialogs::show_error_dialog("The cursor is in no table.");
        return false;
    }
    let Some((look, clear)) = forms::speed_format(None, true) else { return false };
    // No style: plain single lines without a fill.
    let look = look.and_then(|i| TABLE_LOOKS.get(i)).unwrap_or(&TABLE_LOOKS[6]);
    state.borrow_mut().set_table_look(look, clear);
    true
}

pub fn endnote_placement(state: &State) -> bool {
    let Some(restart) = forms::endnote_placement() else { return false };
    state.borrow_mut().insert_endnote_placement(restart);
    true
}

pub fn repeat(state: &State) -> bool {
    let now = state.borrow().preferences().file_menu.repeat_times;
    let answer = forms::repeat(now);
    if let Some(n) = answer.default {
        set_prefs(state, |p| p.repeat_times = n);
    }
    if let Some(n) = answer.times {
        state.borrow_mut().set_repeat_next(n);
    }
    true
}

pub fn sort(state: &State) -> bool {
    let (in_table, merge) = {
        let st = state.borrow();
        (st.document().table_context_at_cursor().is_some(), matches!(st.document().merge_file_kind(), Some(k) if k != wp_core::merge_codes::MergeFileKind::Form))
    };
    let Some(request) = forms::sort(in_table, merge) else { return false };
    let mut options = request.options.clone();
    if request.select_only {
        options.keys.clear();
    }
    if request.input.is_none() && request.output.is_none() {
        if let Err(e) = state.borrow_mut().sort_active_document(&options) {
            show_error_dialog(&e);
        }
        return true;
    }
    let sorted = (|| -> Result<Document, String> {
        let mut doc = match &request.input {
            None => state.borrow().document().clone(),
            Some(path) => {
                let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
                wp_core::import_document(&bytes, None, Some(path), None).map_err(|e| format!("{}: {e}", path.display()))?.0
            }
        };
        wp_core::sort_document(&mut doc, &options).map_err(|e| format!("Sort failed: {e}"))?;
        Ok(doc)
    })();
    match (sorted, &request.output) {
        (Err(e), _) => show_error_dialog(&e),
        (Ok(doc), Some(path)) => {
            if path.exists() && !crate::file_dialog::may_replace(path) {
                return false;
            }
            if let Err(e) = crate::file_lock::write_unopened(path, &doc.to_wpd_bytes()) {
                show_error_dialog(&format!("{}: {e}", path.display()));
            }
        }
        (Ok(doc), None) => {
            let tokens: Vec<Token> = doc.tokens().iter().cloned().collect();
            state.borrow_mut().apply_m1_edit("Sort", |now, sel| {
                *sel = None;
                match doc.wpd_prefix().cloned() {
                    Some(p) => now.replace_wpd_prefix_and_body(p, tokens),
                    None => now.replace_body_tokens_preserving_prefix(tokens),
                }
            });
        }
    }
    true
}

/// The link under a click: a place, a document, a page of the Web or a macro.
pub fn macro_of_link(target: &str) -> Option<&str> {
    target.strip_prefix(wp_core::refs::MACRO_LINK)
}

/// The command behind an action, for those of this module.
pub fn run(action: &UiAction, state: &State) -> Option<bool> {
    Some(match action {
        UiAction::ShowDocumentSummaryDialog => summary(state),
        UiAction::ShowDocumentInfo => information(state),
        UiAction::ShowCompareDialog => add_compare(state),
        UiAction::ShowRemoveCompareDialog => remove_compare(state),
        UiAction::ShowGoToDialog => go_to(state),
        UiAction::ShowBookmarkDialog => bookmarks(state),
        UiAction::ShowHyperlinkDialog => hypertext_link(state),
        UiAction::ShowDateDialog => date_time(state),
        UiAction::ShowOutlineBulletsDialog => bullets(state),
        UiAction::InsertLastBullet => last_bullet(state),
        UiAction::ShowCreateTableDialog => create_table(state),
        UiAction::ShowSpeedFormat => speed_format(state),
        UiAction::InsertEndnotePlacement => endnote_placement(state),
        UiAction::ShowRepeatDialog => repeat(state),
        UiAction::ShowSortDialog => sort(state),
        _ => return None,
    })
}
