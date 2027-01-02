//! Going to places, and what the dialogs about the document change (docs/re/42-menu-gate.md).

use super::{AppState, DocumentSession};
use wp_core::Document;

impl AppState {
    /// Go To > Last Position leads back to where the cursor is now.
    pub fn remember_position(&mut self) {
        self.last_place = Some((self.document().doc_id(), self.document().cursor()));
    }

    pub fn last_position(&self) -> Option<usize> {
        self.last_place.filter(|p| p.0 == self.document().doc_id()).map(|p| p.1)
    }

    /// The Bookmark dialog's Go to QuickMark on file open.
    pub(super) fn find_quickmark_on_open(&mut self) {
        if self.preferences.file_menu.quickmark_on_open && self.document().find_quickmark().is_some() {
            self.find_quickmark();
        }
    }

    /// The file of a macro that a link names: as it stands, or in the folder of the macros.
    pub fn macro_path(&self, name: &str) -> std::path::PathBuf {
        let mut path = std::path::PathBuf::from(name);
        if path.extension().is_none() {
            path.set_extension("wcm");
        }
        if path.is_absolute() { path } else { self.macro_folder().join(path) }
    }

    /// Put the cursor to a token.
    pub fn jump_to(&mut self, at: usize) {
        self.remember_position();
        let s = self.active_mut();
        s.selection_anchor = None;
        let at = at.clamp(s.document.min_cursor(), s.document.tokens().len());
        s.document.set_cursor(at);
        s.preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    /// Put the cursor to a token on behalf of a command; Go To does not come back to the old place.
    pub(crate) fn move_quietly(&mut self, at: usize) {
        self.active_mut().document.set_cursor(at);
        self.re_render_at_caret();
    }

    /// Fonts chosen in this window, the last one first.
    pub fn recent_fonts(&self) -> &[(String, f64)] {
        &self.recent_fonts
    }

    pub(super) fn note_font(&mut self, family: &str, size: f64) {
        self.recent_fonts.retain(|f| !(f.0 == family && f.1 == size));
        self.recent_fonts.insert(0, (family.to_string(), size));
        self.recent_fonts.truncate(10);
    }

    pub fn change_outline(&mut self, step: crate::edit_actions::OutlineStep) -> bool {
        use crate::edit_actions::OutlineStep as S;
        let mut done = false;
        self.apply_m1_edit("Outline", |doc, sel| {
            *sel = None;
            done = match step {
                S::Up => doc.move_outline_family(true),
                S::Down => doc.move_outline_family(false),
                S::ShowFamily => doc.show_outline_family(),
                S::HideFamily => doc.hide_outline_family(),
                S::BodyText => doc.toggle_outline_body_text(),
                S::Levels(n) => doc.show_outline_levels(n),
            };
        });
        if !done {
            self.set_status_message("There is nothing to change in the outline here.");
        }
        true
    }

    /// The Tables toolbar's QuickSum.
    pub fn quick_sum(&mut self) -> bool {
        let Some(formula) = self.document().quick_sum_formula() else {
            self.set_status_message("There are no numbers above or to the left.");
            return true;
        };
        self.table_set_formula(&formula, wp_core::CellNumberFormat::General);
        true
    }

    /// Select what lies between two tokens.
    pub fn select_between(&mut self, from: usize, to: usize) {
        self.remember_position();
        let s = self.active_mut();
        s.selection_anchor = Some(from);
        s.document.set_cursor(to);
        s.preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    /// Where the text of the page of the cursor begins and ends.
    pub fn ends_of_page(&self) -> Option<(usize, usize)> {
        let pages = &self.rendered().document_layout;
        let page = pages.pages.get(pages.cursor?.page_index)?;
        let (first, last) = (page.lines.first()?, page.lines.last()?);
        let end = last.end_token;
        let tokens = self.document().tokens();
        // In front of the code that ends the last line.
        let ends = end > last.start_token && tokens.get(end - 1).is_some_and(|t| t.is_line_break());
        Some((first.start_token.max(self.document().min_cursor()), end - usize::from(ends)))
    }

    /// The tokens of `n` pages from that of the cursor on.
    pub fn pages_from_cursor(&self, n: usize) -> Option<std::ops::Range<usize>> {
        let layout = &self.rendered().document_layout;
        let first = layout.cursor?.page_index;
        let last = (first + n - 1).min(layout.pages.len().checked_sub(1)?);
        Some(layout.pages.get(first)?.lines.first()?.start_token..layout.pages.get(last)?.lines.last()?.end_token)
    }

    pub fn delete_document_summary(&mut self) {
        self.apply_m1_edit("Deleted Document Summary", |doc, _| doc.delete_document_summary());
    }

    pub fn insert_bullet(&mut self, which: usize, start: Option<u16>, level: u8, go_on: bool) {
        let name = wp_core::bullets::BULLETS.get(which).map_or("Bullet", |b| b.0);
        self.apply_m1_edit(name, |doc, sel| {
            *sel = None;
            doc.insert_bullet_style(which, start, level, go_on);
        });
    }

    /// Show a document without a file in front.
    pub fn open_new_document(&mut self, document: Document) {
        self.new_document_tab();
        let config = self.config;
        let number = self.active().untitled_num;
        let mut session = DocumentSession::new(number, document, &config);
        session.dirty = true;
        let at = self.active_session;
        self.sessions[at] = session;
        if let Some(ref mut view) = self.rendered_opt {
            view.invalidate_pixel_cache();
        }
        self.re_render();
    }
}
