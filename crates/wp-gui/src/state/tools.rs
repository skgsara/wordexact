//! What the window keeps for the Tools menu: the bar that is shown, windows in which a style or
//! a macro is edited (docs/re/40-tools-menu.md).

use super::*;
use crate::tool_bar::{BarKind, BarNames};
use wp_core::refs::RefCode;
use wp_core::style_contents::EditedStyle;

/// A document and a count of commands, the bar, and the names it offers.
type KeptNames = ((u64, u64), BarKind, BarNames);

#[derive(Default)]
pub(super) struct ToolsState {
    /// The macro being recorded, if it is to be edited afterwards.
    edit_after: Option<PathBuf>,
    bar: Option<BarKind>,
    epoch: u64,
    names: Option<KeptNames>,
    merge: Option<crate::merge_forms::MergeSettings>,
    /// Documents whose merge bar was removed.
    no_merge_bar: Vec<u64>,
}

impl AppState {
    pub fn set_tool_bar(&mut self, kind: Option<BarKind>) {
        self.tools.bar = kind;
    }

    pub(crate) fn chosen_bar(&self) -> Option<&BarKind> {
        self.tools.bar.as_ref()
    }

    /// A command may have brought new names.
    pub(crate) fn next_bar_epoch(&mut self) {
        self.tools.epoch += 1;
    }

    pub(crate) fn bar_epoch(&self) -> u64 {
        self.tools.epoch
    }

    pub(crate) fn bar_names(&self) -> Option<&KeptNames> {
        self.tools.names.as_ref()
    }

    pub(crate) fn keep_bar_names(&mut self, names: KeptNames) {
        self.tools.names = Some(names);
    }

    /// The bar that belongs to the window in front: that of a full form, a style or a macro.
    pub(crate) fn window_bar(&self) -> Option<BarKind> {
        let session = self.active();
        if session.macro_window.is_some() {
            return Some(BarKind::Macro);
        }
        let Some(part) = session.part.as_ref() else { return self.merge_bar() };
        let parent = self.sessions.iter().find(|s| s.document.doc_id() == part.parent)?;
        if let Some(style) = part.style {
            return Some(BarKind::Style { name: parent.document.edited_style_name(style) });
        }
        let Some(Token::RawVariable(rv)) = parent.document.tokens().get(part.at).map(|t| t.clone()) else { return None };
        match parent.document.ref_code(&rv)? {
            RefCode::ToaFull { section, short_form, .. } => Some(BarKind::FullForm { short_form, section }),
            _ => None,
        }
    }

    /// The bar of a form or data file, unless a tool's bar was asked for or this one was removed.
    fn merge_bar(&self) -> Option<BarKind> {
        use wp_core::merge_codes::MergeFileKind as Kind;
        if self.tools.bar.is_some() || self.tools.no_merge_bar.contains(&self.document().doc_id()) {
            return None;
        }
        Some(match self.document().merge_file_kind()? {
            Kind::Form => BarKind::Form,
            Kind::TextData => BarKind::Data { table: false },
            Kind::TableData => BarKind::Data { table: true },
        })
    }

    pub fn remove_merge_bar(&mut self) {
        let id = self.document().doc_id();
        self.tools.no_merge_bar.push(id);
    }

    pub(crate) fn merge_settings(&self) -> crate::merge_forms::MergeSettings {
        self.tools.merge.clone().unwrap_or_default()
    }

    pub(crate) fn keep_merge_settings(&mut self, now: crate::merge_forms::MergeSettings) {
        self.tools.merge = Some(now);
    }

    pub(crate) fn folder_of_document(&self) -> Option<PathBuf> {
        self.file_path().and_then(Path::parent).map(Path::to_path_buf)
    }

    /// Show the window of `path`, or open it in one.
    pub(crate) fn show_file(&mut self, path: &Path) -> Result<(), String> {
        let open = self.sessions.iter().position(|s| s.file_path.as_deref() == Some(path));
        match open {
            Some(i) => drop(self.switch_document(i)),
            None => match self.open_document_file(path, true, None) {
                Ok(_) => {}
                Err(OpenDocError::Message(m) | OpenDocError::NeedPassword(m)) => return Err(m),
            },
        }
        Ok(())
    }

    /// Where the code of the part edited in window `index` stands in its document.
    pub(crate) fn part_place(&self, index: usize) -> Option<usize> {
        let part = self.sessions.get(index)?.part.as_ref()?;
        let parent = self.sessions.iter().find(|s| s.document.doc_id() == part.parent)?;
        parent.document.part_code_of(part.pid, part.at)
    }

    /// Open the contents of a style in a window of its own, with Reveal Codes.
    pub fn open_style_view(&mut self, style: EditedStyle) -> bool {
        let parent = self.document().doc_id();
        let open = self.sessions.iter().position(|s| s.part.as_ref().is_some_and(|p| p.parent == parent && p.style == Some(style)));
        if let Some(open) = open {
            return self.switch_document(open) || open == self.active_session;
        }
        let Some(doc) = self.document().style_document(style) else { return false };
        let title = format!("{} - Styles Editor", self.active().display_name());
        let mut base_cfg = self.config;
        base_cfg.scroll_x_px = 0;
        base_cfg.scroll_y_px = 0;
        base_cfg.page_index = None;
        let mut session = DocumentSession::new(1, doc, &base_cfg);
        // Nearly everything in a style is a code.
        session.show_reveal_codes = true;
        let stored_rev = session.document.revision();
        session.part = Some(PartLink { parent, pid: 0, at: 0, caption: false, style: Some(style), title, stored_rev });
        self.show_new_session(session);
        true
    }

    fn show_new_session(&mut self, session: DocumentSession) {
        self.sessions.push(session);
        self.active_session = self.sessions.len() - 1;
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
        self.note_activity();
        self.re_render();
    }

    /// Close the window of a style; `keep` puts its codes into the style first. Returns what went wrong.
    pub fn close_style_view(&mut self, keep: bool) -> Option<String> {
        let index = self.active_session;
        self.sessions[index].part.as_ref()?.style?;
        if !keep {
            let now = self.sessions[index].document.revision();
            if let Some(part) = self.sessions[index].part.as_mut() {
                part.stored_rev = now;
            }
        }
        let problem = self.store_part_views();
        if problem.is_none() {
            self.close_document_at(index);
        }
        problem
    }

    // ---- Macros edited as text ----

    /// The folder macros are looked for in: that of the preferences, or that of the document.
    pub fn macro_folder(&self) -> PathBuf {
        let set = self.preferences.files.macros_dir.trim();
        if !set.is_empty() {
            return PathBuf::from(set);
        }
        self.file_path().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."))
    }

    /// Open a macro as text in a window of its own, under WP's macro bar.
    pub fn open_macro_window(&mut self, path: &Path) -> Result<(), String> {
        let open = self.sessions.iter().position(|s| s.macro_window.as_ref().is_some_and(|m| m.as_deref() == Some(path)));
        if let Some(open) = open {
            self.switch_document(open);
            return Ok(());
        }
        let source = match fs::read(path) {
            Ok(bytes) => decode_wcm_source(&bytes).map_err(|e| format!("{}: {e}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => "Application (A1; \"WordPerfect\"; Default; \"US\")\n".to_string(),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let mut doc = Document::new();
        doc.insert_str(source.trim_end_matches('\n'));
        doc.move_cursor_doc_start();
        let mut base_cfg = self.config;
        base_cfg.scroll_x_px = 0;
        base_cfg.scroll_y_px = 0;
        base_cfg.page_index = None;
        base_cfg.show_reveal_codes = false;
        let mut session = DocumentSession::new(self.next_untitled_num, doc, &base_cfg);
        session.macro_window = Some(Some(path.to_path_buf()));
        session.show_reveal_codes = false;
        session.dirty = false;
        self.show_new_session(session);
        self.last_macro_path = Some(path.to_path_buf());
        Ok(())
    }

    /// Whether the text of window `index` is the source of a macro.
    pub fn is_macro_window(&self, index: usize) -> bool {
        self.sessions.get(index).is_some_and(|s| s.macro_window.is_some())
    }

    pub fn macro_window_path(&self) -> Option<PathBuf> {
        self.active().macro_window.clone().flatten()
    }

    pub fn macro_window_saved(&mut self, path: PathBuf) {
        let s = self.active_mut();
        s.macro_window = Some(Some(path));
        s.dirty = false;
    }

    pub fn edit_after_recording(&mut self, path: Option<PathBuf>) {
        self.tools.edit_after = path;
    }

    pub fn take_macro_to_edit(&mut self) -> Option<PathBuf> {
        self.tools.edit_after.take().filter(|p| p.is_file())
    }

    /// Play the macro in the window in the document used before it, or in a new one.
    pub fn play_macro_window(&mut self, source: &str) -> Result<MacroRunResult, String> {
        wp_core::parse_macro(source).map_err(|e| e.to_string())?;
        let target = (0..self.sessions.len()).rev().find(|&i| self.sessions[i].macro_window.is_none() && self.sessions[i].part.is_none());
        match target {
            Some(i) => drop(self.switch_document(i)),
            None => drop(self.new_document_tab()),
        }
        self.play_macro_source(source)
    }

    /// Run `make` on the document as Tools > Generate does: one step for Undo, all pages laid out again.
    pub(crate) fn generate_with<T>(&mut self, make: impl FnOnce(&mut Document, &wp_render::FontCatalog, &LayoutOptions) -> (GenerateReport, T)) -> (GenerateReport, T) {
        let layout_opts = LayoutOptions {
            enable_kerning: self.config.enable_kerning,
            size_ratios: self.config.size_ratios,
            ..LayoutOptions::default()
        };
        let idx = self.active_session;
        let (report, rest) = {
            let s = &mut self.sessions[idx];
            let catalog = self.renderer.catalog();
            let sel_before = s.selection_anchor;
            s.document.begin_undo_capture();
            s.selection_anchor = None;
            let done = make(&mut s.document, catalog, &layout_opts);
            if let Some(entry) = s.document.finish_undo_capture(sel_before, None) {
                s.undo_log.push(entry);
            }
            done
        };
        let s = self.active_mut();
        s.dirty = true;
        s.preferred_x_wpu = None;
        s.layout_cache.invalidate();
        self.note_activity();
        self.set_status_message(format!(
            "Generated ({} pass): TOC={} List={} Idx={} TOA={} XRef={}/{}",
            report.passes,
            report.toc_entries,
            report.list_entries,
            report.index_entries,
            report.toa_entries,
            report.xrefs_resolved,
            report.xrefs_resolved + report.xrefs_unresolved
        ));
        self.re_render_at_caret();
        (report, rest)
    }
}
