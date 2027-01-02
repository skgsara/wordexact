//! Headless GUI state backing the FLTK shell (zero FLTK deps; testable without X11).
//!
//! Uses a shared single `PageRenderer` + single `RenderedView` framebuffer across all
//! open MDI `DocumentSession` buffers (inactive sessions own zero pixel buffers), compact
//! delta undo (`UndoLog`), page-at-a-time layout (`PagedLayout`), and
//! dirty-rect caret blinking.

mod tools;

use crate::backup::{self, BackupSlot, BackupStore, LeftoverBackup};
use crate::file_lock::FileLock;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use wp_core::dates::DateTime;
#[cfg(test)]
use wp_core::DefToc;
use wp_core::{
    compare_documents, decode_wcm_source, encode_wcm_bytes,
    execute_macro, remove_compare_markings, AdvanceKind,
    Attribute, CaseMode, CenterPageMode, CompareOptions, CompareSummary, CounterAction,
    CopiedText, CrossRefKind, Document, DocumentSummary, ExportOptions,
    FindOptions, FontEmbedMode, GenerateReport, HeaderFooterKind,
    HeaderFooterOccurrence, HyperlinkDef, PagedLayout, InlineNumberKind, Justification,
    LayoutOptions, MacroHost, MacroRecorder, MacroRunResult,
    Preferences,
    RawVariableFunction, RecordedAction, RemoveMarkingsMode, StyleKind, TabAction, TabSetDef,
    Token, UndoLog, WatermarkKind, WpdPrefix, Wpu, DEFAULT_MAX_MACRO_STEPS,
};
#[cfg(test)]
use wp_core::{ColumnType, OutlinePreset, PageNumberMethod, PageNumberPosition};
use wp_render::{
    CanvasHit, DirtyRect, PageRenderer, PixelBuffer, RenderConfig, RenderedView, ViewMode,
};

/// Error returned when opening a document file from disk (distinguishing password prompts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenDocError {
    NeedPassword(String),
    Message(String),
}

/// What a plain "Save" has to ask before it may write the active document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveNeed {
    /// The document has no file yet.
    FileName,
    /// The file on disk is not a WordPerfect 6/7/8 file: ask which format to write.
    Format(wp_core::DocumentFormat),
    Nothing,
}

/// A file's path in full, as a file name code shows it.
mod on_page;
mod page;
mod places;
mod select;
mod shadow;
pub use shadow::{ShadowAlign, ShadowPlace};
pub use select::DeleteCells;
use wp_core::CellCopy;

fn full_path_text(path: &Path) -> String {
    std::path::absolute(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

const BLINK_IDLE_GRACE: Duration = Duration::from_millis(400);

/// A choice of the Zoom dialog, named as in WP's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomChoice {
    Percent(u16),
    MarginWidth,
    PageWidth,
    FullPage,
}

/// MDI workspace presentation mode inside the desktop shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MdiMode {
    /// Active document fills 100% of the workspace with zero extra chrome overhead.
    #[default]
    Maximized,
    /// Classic Motif cascaded child frames over a `#808080` MDI backdrop.
    Cascaded,
    /// Window > Tile Top to Bottom: one frame per document, stacked.
    TiledRows,
    /// Window > Tile Side by Side: one frame per document, next to each other.
    TiledColumns,
    /// Window > Minimize All: every document is a title at the bottom of the backdrop.
    Minimized,
}

/// Summary statistics displayed in the Word Count / Document Info dialogs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentStats {
    pub pages: usize,
    pub words: usize,
    pub characters: usize,
    pub lines: usize,
    pub tokens: usize,
    pub formatting_codes: usize,
    pub packet_count: usize,
}

/// Scrollbar bounds in viewport pixels for the document canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollMetrics {
    pub scroll_x: i32,
    pub max_x: i32,
    pub viewport_w: i32,
    pub page_w: i32,
    pub scroll_y: i32,
    pub max_y: i32,
    pub viewport_h: i32,
    pub page_h: i32,
}

/// Per-document state for an open MDI tab/window. Inactive sessions hold zero pixel buffers.
pub struct DocumentSession {
    pub untitled_num: usize,
    document: Document,
    file_path: Option<PathBuf>,
    /// Format of the file at `file_path` (what "Save" would overwrite).
    disk_format: wp_core::DocumentFormat,
    /// Lock on the file at `file_path`.
    file_lock: FileLock,
    /// So many letters without a place in the format may become question marks: that was asked.
    lost_letters: usize,
    /// Password of an encrypted file, so that saving it again keeps it encrypted.
    password: Option<String>,
    /// Name (and original location) of a document reopened from a Timed Backup.
    recovered: Option<(String, Option<PathBuf>)>,
    backup_slot: Option<BackupSlot>,
    backed_up_rev: Option<(u64, u64)>,
    dirty: bool,
    selection_anchor: Option<usize>,
    /// What the selection is made of, as long as it starts at the place kept with it.
    select_kind: (wp_core::SelectKind, Option<usize>),
    preferred_x_wpu: Option<i32>,
    undo_log: UndoLog,
    layout_cache: PagedLayout,
    view_mode: ViewMode,
    zoom_percent: u16,
    show_reveal_codes: bool,
    reveal_codes_ratio_bps: u16,
    show_margin_guides: bool,
    show_comments: bool,
    show_symbols: bool,
    scroll_x_px: i32,
    scroll_y_px: i32,
    page_index: Option<usize>,
    /// Set for an editing window of a header, a note or another part of a document.
    part: Option<PartLink>,
    /// The text is the source of a macro, kept in this file.
    macro_window: Option<Option<PathBuf>>,
}

impl DocumentSession {
    fn new(untitled_num: usize, document: Document, cfg: &RenderConfig) -> Self {
        Self {
            untitled_num,
            document,
            file_path: None,
            disk_format: wp_core::DocumentFormat::Wpd68,
            file_lock: FileLock::None,
            password: None,
            recovered: None,
            backup_slot: None,
            backed_up_rev: None,
            dirty: false,
            lost_letters: 0,
            selection_anchor: None,
            select_kind: Default::default(),
            preferred_x_wpu: None,
            undo_log: UndoLog::default(),
            layout_cache: PagedLayout::new(),
            view_mode: if cfg.view_mode == ViewMode::WebPage { ViewMode::PageDirect } else { cfg.view_mode },
            zoom_percent: cfg.zoom_percent,
            show_reveal_codes: cfg.show_reveal_codes,
            reveal_codes_ratio_bps: cfg.reveal_codes_ratio_bps,
            show_margin_guides: cfg.show_margin_guides,
            show_comments: cfg.show_comments,
            show_symbols: cfg.show_symbols,
            scroll_x_px: cfg.scroll_x_px,
            scroll_y_px: cfg.scroll_y_px,
            page_index: cfg.page_index,
            part: None,
            macro_window: None,
        }
    }

    fn display_name(&self) -> String {
        if let Some(part) = &self.part {
            return part.title.clone();
        }
        let macro_file = self.macro_window.as_ref().and_then(|m| m.as_deref());
        self.file_path
            .as_deref()
            .or(macro_file)
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(|s| s.to_string())
            .or_else(|| {
                self.recovered
                    .as_ref()
                    .map(|(title, _)| format!("{title} (recovered)"))
            })
            .unwrap_or_else(|| format!("Document{}", self.untitled_num))
    }

    /// Lock the file at `path`, which this document was just read from or saved to.
    fn lock_file(&mut self, path: &Path) {
        // The document can have that very file already.
        self.file_lock = FileLock::None;
        self.file_lock = FileLock::take(path);
    }

    /// The name as windows show it. WP 8.1 marks a file that somebody else has open.
    fn shown_name(&self) -> String {
        let mark = if self.file_lock.is_read_only() { " (Read Only)" } else { "" };
        self.display_name() + mark
    }

    fn tab_label(&self) -> String {
        let base = self.shown_name();
        if self.dirty {
            format!("{base} *")
        } else {
            base
        }
    }

    /// How the window shows the document. A page of the Web is always shown as one.
    fn view(&self) -> ViewMode {
        if self.part.is_none() && self.document.is_web_page() { ViewMode::WebPage } else { self.view_mode }
    }

    fn apply_view_to_config(&self, cfg: &mut RenderConfig) {
        cfg.view_mode = self.view();
        if let Some(c) = self.document.web_colors().filter(|_| cfg.view_mode == ViewMode::WebPage) {
            cfg.web_ground = [c.background[0], c.background[1], c.background[2], 255];
            cfg.web_ink = c.text;
        }
        cfg.zoom_percent = self.zoom_percent;
        cfg.show_reveal_codes = self.show_reveal_codes;
        cfg.reveal_codes_ratio_bps = self.reveal_codes_ratio_bps;
        cfg.show_margin_guides = self.show_margin_guides;
        cfg.show_comments = self.show_comments;
        cfg.show_symbols = self.show_symbols;
        cfg.scroll_x_px = self.scroll_x_px;
        cfg.scroll_y_px = self.scroll_y_px;
        cfg.page_index = self.page_index;
    }
}

/// Text taken out with Backspace, Delete or by typing over a selection.
#[derive(Debug, Clone)]
struct Deletion {
    tokens: Vec<Token>,
    prefix: Option<WpdPrefix>,
    /// Document, revision and cursor after the deletion: the next Backspace or Delete in this
    /// state adds to it instead of starting a new one.
    after: (u64, u64, usize),
}

/// How many deletions Undelete offers.
const UNDELETE_DEPTH: usize = 3;

/// What an editing window of a part belongs to.
#[derive(Debug, Clone)]
struct PartLink {
    /// `Document::doc_id` of the document the part belongs to.
    parent: u64,
    /// Packet of the part, and where its code stood when the window opened.
    pid: u16,
    at: usize,
    caption: bool,
    /// The window shows the contents of this style and not a part of the text.
    style: Option<wp_core::style_contents::EditedStyle>,
    /// As WP names the window: "Document1 - Header A".
    title: String,
    /// Revision of the window's document that the parent holds.
    stored_rev: u64,
    /// Edited on the page and not in a window.
    live: Option<on_page::Live>,
}

/// Shown on the canvas and status bar when a document cannot be drawn.
const RENDER_FAILURE_NOTICE: &str =
    "This document could not be displayed. Its contents are still loaded and have not been changed.";

#[cfg(test)]
thread_local! {
    static FORCE_RENDER_PANIC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Render `session` into the view shared by all tabs.
///
/// FLTK swallows panics raised inside its callbacks, so without this a document that makes the
/// renderer panic would leave the previously shown document's pixels under the new tab. The view is
/// replaced by a notice page instead, and the failure text is returned for the status bar.
fn render_or_notice(
    renderer: &PageRenderer,
    session: &mut DocumentSession,
    config: &RenderConfig,
    view: &mut Option<RenderedView>,
) -> (DirtyRect, Option<&'static str>) {
    let attempt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        #[cfg(test)]
        assert!(!FORCE_RENDER_PANIC.get(), "forced render failure");
        renderer.render_with_cache_into(&session.document, config, &mut session.layout_cache, view)
    }));
    if let Ok(dirty) = attempt {
        return (dirty, None);
    }
    session.layout_cache.invalidate();
    *view = None;
    let mut notice = Document::new();
    notice.insert_str(RENDER_FAILURE_NOTICE);
    let notice_config = RenderConfig {
        show_reveal_codes: false,
        show_cursor: false,
        selection: None,
        scroll_x_px: 0,
        scroll_y_px: 0,
        page_index: None,
        ..*config
    };
    let dirty =
        renderer.render_with_cache_into(&notice, &notice_config, &mut PagedLayout::new(), view);
    (dirty, Some(RENDER_FAILURE_NOTICE))
}

/// Owns open MDI document sessions, shared renderer + single RGBA view, and UI chrome state.
pub struct AppState {
    sessions: Vec<DocumentSession>,
    active_session: usize,
    next_untitled_num: usize,
    mdi_mode: MdiMode,
    show_tabs_override: bool,
    /// Copied plain text and tokens, with the prefix of the document they came from.
    internal_clipboard: Option<(String, CopiedText, Option<WpdPrefix>)>,
    /// The cells or lines the clipboard was cut or copied from, if it was not a run of text.
    clip_shape: Option<select::ClipShape>,
    /// Edits belong to one entry of the history, which is made when the group ends.
    undo_group: bool,
    /// The last deletions, the newest last, for Undelete (Shift+Ctrl+Z). WP keeps three.
    deletions: Vec<Deletion>,
    config: RenderConfig,
    renderer: PageRenderer,
    rendered_opt: Option<RenderedView>,
    last_dirty_rect: Option<DirtyRect>,
    /// The one frame since the last draw was made by moving the rows of the frame before, so the
    /// window can move what it shows instead of being sent every row.
    frame_move: Option<wp_render::RowsMoved>,
    has_focus: bool,
    cursor_blink_on: bool,
    suppress_cursor: bool,
    last_activity: Instant,
    status_message: Option<String>,
    preferences: Preferences,
    /// Color and shading in percent for Tools > Highlight.
    pub highlight_color: ([u8; 3], u8),
    /// File given with `--prefs`, used instead of the usual one.
    pub prefs_path: Option<PathBuf>,
    /// A person sits at the window: macros can show their dialogs.
    pub interactive: bool,
    /// Dialogs of the program that the last macro asked for; they open when it has ended.
    pub after_macro: Vec<crate::canvas::UiAction>,
    /// The preferences as they were last read or written.
    kept_preferences: Preferences,
    /// The graphics box with handles: document, its revision, and the token of the box.
    pub(crate) selected_box: Option<(u64, u64, usize)>,
    /// The shape that is being drawn with the mouse.
    pub(crate) drawing: Option<crate::graphics_actions::Drawing>,
    macro_recorder: MacroRecorder,
    pub(crate) quick_format: Option<crate::format_actions::QuickFormat>,
    /// Document and place of the cursor before the last jump.
    last_place: Option<(u64, usize)>,
    last_find: String,
    last_replace: String,
    last_macro_path: Option<PathBuf>,
    typeover_mode: bool,
    /// F8 in WP: cursor keys extend the selection until it is switched off.
    select_mode: bool,
    mdi_before_minimize: MdiMode,
    /// Edit > Paste Special chose unformatted text for the paste that is on its way.
    paste_plain_next: bool,
    /// Edit > Repeat Next Action: how often the next action is carried out.
    repeat_next: Option<u32>,
    /// The view Shift+F5 returns to from the full page.
    view_before_full_page: Option<ViewMode>,
    quick_correct: wp_core::QuickCorrectEngine,
    /// Made when a word is looked up: 0.4 MiB that most sessions never use.
    thesaurus: std::cell::LazyCell<wp_core::Thesaurus>,
    /// `None` until the interactive shell enables Timed Backup.
    backup: Option<BackupStore>,
    last_timed_backup: Instant,
    save_warning: Option<String>,
    /// Letters that a note, header or box lost when its window was left.
    part_warning: Option<String>,
    /// Typing only marks the view stale; the window draws it once per frame.
    pub defer: bool,
    pending: bool,
    tools: tools::ToolsState,
    recent_fonts: Vec<(String, f64)>,
}

/// The lines of a word list with some words added and others taken out. All other lines stay as they are.
fn changed_words(now: &str, added: &[String], gone: &[String]) -> String {
    let key = |w: &str| w.trim().to_lowercase().replace('\u{2019}', "'");
    let mut lines: Vec<&str> = now.lines().filter(|l| !gone.iter().any(|w| key(l) == key(w))).collect();
    for w in added {
        if !w.trim().is_empty() && !lines.iter().any(|l| key(l) == key(w)) {
            lines.push(w.trim());
        }
    }
    lines.iter().map(|l| format!("{l}\n")).collect()
}

impl AppState {
    #[cfg(test)]
    pub fn new(document: Document, config: RenderConfig) -> Self {
        Self::with_renderer(document, config, PageRenderer::new())
    }

    pub fn with_renderer(
        document: Document,
        mut config: RenderConfig,
        renderer: PageRenderer,
    ) -> Self {
        let suppress_cursor = !config.show_cursor;
        config.selection = None;
        let preferences = Preferences::default();
        let mut quick_correct = wp_core::QuickCorrectEngine::new();
        Self::sync_quick_correct_from_prefs(&mut quick_correct, &preferences.proofing);
        let mut initial = DocumentSession::new(1, document, &config);
        let mut rendered_opt: Option<RenderedView> = None;
        let (initial_dirty, failure) =
            render_or_notice(&renderer, &mut initial, &config, &mut rendered_opt);
        Self {
            sessions: vec![initial],
            active_session: 0,
            next_untitled_num: 2,
            mdi_mode: MdiMode::Maximized,
            show_tabs_override: false,
            internal_clipboard: None,
            clip_shape: None,
            undo_group: false,
            deletions: Vec::new(),
            config,
            renderer,
            rendered_opt,
            last_dirty_rect: Some(initial_dirty),
            frame_move: None,
            has_focus: true,
            cursor_blink_on: true,
            suppress_cursor,
            last_activity: Instant::now(),
            status_message: failure.map(str::to_string),
            preferences,
            highlight_color: wp_core::DEFAULT_HIGHLIGHT,
            prefs_path: None,
            interactive: false,
            after_macro: Vec::new(),
            kept_preferences: Preferences::default(),
            selected_box: None,
            drawing: None,
            macro_recorder: MacroRecorder::new(),
            quick_format: None,
            last_place: None,
            last_find: String::new(),
            last_replace: String::new(),
            last_macro_path: None,
            typeover_mode: false,
            select_mode: false,
            mdi_before_minimize: MdiMode::Maximized,
            paste_plain_next: false,
            repeat_next: None,
            view_before_full_page: None,
            quick_correct,
            thesaurus: std::cell::LazyCell::new(wp_core::Thesaurus::new),
            backup: None,
            last_timed_backup: Instant::now(),
            save_warning: None,
            part_warning: None,
            defer: false,
            pending: false,
            tools: tools::ToolsState::default(),
            recent_fonts: Vec::new(),
        }
    }

    fn sync_quick_correct_from_prefs(
        qc: &mut wp_core::QuickCorrectEngine,
        prefs: &wp_core::ProofingPrefs,
    ) {
        qc.options = prefs.quick_correct_options();
        prefs.apply_quick_correct_words(qc);
    }

    #[inline]
    fn active(&self) -> &DocumentSession {
        &self.sessions[self.active_session]
    }

    #[inline]
    fn active_mut(&mut self) -> &mut DocumentSession {
        &mut self.sessions[self.active_session]
    }

    fn record_dirty(&mut self, rect: DirtyRect) {
        if rect.is_empty() {
            return;
        }
        // Whatever else changed is not part of a move of rows.
        self.frame_move = None;
        self.last_dirty_rect = Some(match self.last_dirty_rect {
            Some(prev) => prev.union(rect),
            None => rect,
        });
    }

    /// Consume and return the accumulated pixel `DirtyRect` since the last draw.
    pub fn take_last_dirty_rect(&mut self) -> Option<DirtyRect> {
        self.frame_move = None;
        self.last_dirty_rect.take()
    }

    /// If the window shows the frame of the last draw and exactly one frame was made since, by
    /// moving rows: how to make the new frame out of what the window shows. Consumes the dirty
    /// rectangle too.
    pub fn take_frame_move(&mut self) -> Option<wp_render::RowsMoved> {
        let moved = self.frame_move.take();
        if moved.is_some() {
            self.last_dirty_rect = None;
        }
        moved
    }

    /// Inspect the pending pixel `DirtyRect` without clearing it.
    #[cfg(test)]
    pub fn peek_last_dirty_rect(&self) -> Option<DirtyRect> {
        self.last_dirty_rect
    }

    pub(crate) fn edit_with_undo<R>(
        &mut self,
        f: impl FnOnce(&mut Document, &mut Option<usize>) -> R,
    ) -> (R, bool) {
        let most = self.preferences.file_menu.undo_items as usize;
        let s = &mut self.sessions[self.active_session];
        if self.undo_group {
            return (f(&mut s.document, &mut s.selection_anchor), true);
        }
        let sel_before = s.selection_anchor;
        s.document.begin_undo_capture();
        let ret = f(&mut s.document, &mut s.selection_anchor);
        let sel_after = s.selection_anchor;
        if let Some(entry) = s.document.finish_undo_capture(sel_before, sel_after) {
            s.undo_log.set_max_entries(most);
            s.undo_log.push(entry);
            (ret, true)
        } else {
            (ret, false)
        }
    }

    fn sync_config_from_active(&mut self) {
        self.sessions[self.active_session].apply_view_to_config(&mut self.config);
    }

    // ---- MDI Multi-Document APIs ----

    pub fn document_count(&self) -> usize {
        self.windows()
    }

    pub fn active_document_index(&self) -> usize {
        self.page_session()
    }

    pub fn document_tab_labels(&self) -> Vec<String> {
        self.sessions.iter().take(self.windows()).map(DocumentSession::tab_label).collect()
    }

    pub fn document_display_name(&self, index: usize) -> String {
        self.sessions
            .get(index)
            .map(DocumentSession::display_name)
            .unwrap_or_else(|| "Document1".to_string())
    }

    /// Name for the "Save changes to ...?" prompt: the full path when there is one, as in WP.
    pub fn document_prompt_name(&self, index: usize) -> String {
        self.sessions
            .get(index)
            .and_then(|s| s.file_path.as_deref())
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| self.document_display_name(index))
    }

    pub fn dirty_document_indices(&self) -> Vec<usize> {
        self.sessions
            .iter()
            .enumerate()
            .filter_map(|(i, s)| if s.dirty && s.part.is_none() { Some(i) } else { None })
            .collect()
    }

    pub fn tab_bar_visible(&self) -> bool {
        self.windows() > 1 || self.show_tabs_override
    }

    pub fn show_tabs_override(&self) -> bool {
        self.show_tabs_override
    }

    pub fn set_show_tabs_override(&mut self, show: bool) {
        self.show_tabs_override = show;
    }

    pub fn mdi_mode(&self) -> MdiMode {
        self.mdi_mode
    }

    pub fn set_mdi_mode(&mut self, mode: MdiMode) {
        if mode == MdiMode::Minimized && self.mdi_mode != MdiMode::Minimized {
            self.mdi_before_minimize = self.mdi_mode;
        }
        self.mdi_mode = mode;
    }

    /// Bring a minimized document back, in the arrangement the documents had before.
    pub fn restore_document(&mut self, index: usize) {
        self.switch_document(index);
        if self.mdi_mode == MdiMode::Minimized {
            self.mdi_mode = self.mdi_before_minimize;
        }
        self.re_render();
    }

    pub fn is_single_empty_untitled(&self) -> bool {
        if self.sessions.len() != 1 {
            return false;
        }
        let s = &self.sessions[0];
        !s.dirty
            && s.file_path.is_none()
            && s.document.tokens().len() <= s.document.min_cursor()
    }

    /// Open a new untitled MDI tab, switch to it, and return its 0-based index.
    pub fn new_document_tab(&mut self) -> usize {
        self.leave_part();
        let mut base_cfg = self.config;
        self.preferences.display.default_view.apply_to_render_view(&mut base_cfg.view_mode);
        base_cfg.zoom_percent = self.preferences.display.default_zoom.percent();
        base_cfg.show_margin_guides = self.preferences.display.show_margin_guides;
        base_cfg.reveal_codes_ratio_bps =
            u16::from(self.preferences.display.reveal_codes_ratio_pct.clamp(12, 70)) * 100;
        base_cfg.scroll_x_px = 0;
        base_cfg.scroll_y_px = 0;
        base_cfg.page_index = None;

        let untitled_num = self.next_untitled_num;
        self.next_untitled_num += 1;
        let session = DocumentSession::new(untitled_num, self.blank_document(), &base_cfg);
        self.sessions.push(session);
        self.active_session = self.sessions.len() - 1;
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
        self.note_activity();
        self.set_status_message("New document");
        self.re_render();
        self.active_session
    }

    /// Load a `.wpd` file into a brand-new MDI tab without touching existing open tabs on error.
    pub fn open_wpd_in_new_tab(&mut self, path: &Path) -> Result<usize, String> {
        self.leave_part();
        let bytes = fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        let mut doc = Document::from_wpd_bytes(&bytes)
            .map_err(|e| format!("Failed to parse {}: {e}", path.display()))?;
        doc.refresh_dates(&DateTime::now());
        doc.refresh_styles();
        doc.refresh_filenames(&full_path_text(path));
        wp_core::note_subdocument_files(&mut doc, path.parent().unwrap_or(Path::new("")));
        let mut base_cfg = self.config;
        base_cfg.scroll_x_px = 0;
        base_cfg.scroll_y_px = 0;
        base_cfg.page_index = None;
        let mut session = DocumentSession::new(1, doc, &base_cfg);
        session.file_path = Some(path.to_path_buf());
        session.lock_file(path);
        self.sessions.push(session);
        self.active_session = self.sessions.len() - 1;
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
        self.note_activity();
        self.re_render();
        self.find_quickmark_on_open();
        Ok(self.active_session)
    }

    /// Document, revision and scroll position of the document in window `index`: what its
    /// picture in a tiled or cascaded frame depends on.
    pub fn document_stamp(&self, index: usize) -> Option<(u64, u64, i32, i32)> {
        let s = self.sessions.get(index)?;
        Some((s.document.doc_id(), s.document.revision(), s.scroll_x_px, s.scroll_y_px))
    }

    /// The document in window `index` drawn by wp-render as its own frame shows it, without a
    /// caret or selection: what a tiled or cascaded frame that is not the active one holds.
    pub fn render_inactive_view(&self, index: usize, width_px: u32, height_px: u32) -> Option<PixelBuffer> {
        let s = self.sessions.get(index)?;
        if width_px < 8 || height_px < 8 {
            return None;
        }
        let mut cfg = self.config;
        s.apply_view_to_config(&mut cfg);
        cfg.width_px = width_px;
        cfg.height_px = height_px;
        cfg.show_cursor = false;
        cfg.selection = None;
        Some(self.renderer.render(&s.document, &cfg))
    }

    // ---- Editing windows of headers, footers, watermarks, notes and comments ----

    /// Whether the active window edits a part of another document.
    pub fn in_part_view(&self) -> bool {
        self.active().part.is_some()
    }

    /// Index of the document that the part edited in window `index` belongs to.
    pub fn part_parent_index(&self, index: usize) -> Option<usize> {
        let parent = self.sessions.get(index)?.part.as_ref()?.parent;
        self.sessions.iter().position(|s| s.document.doc_id() == parent)
    }

    /// Open the part whose code is at `at` of the active document in an editing window of its
    /// own, as WP does for a comment and a watermark ("Document1 - Comment"). The window of a
    /// part that is open already comes to the front.
    pub fn open_part_view(&mut self, at: usize, caption: bool) -> bool {
        use wp_core::part_text::PartKind as K;
        let parent_index = self.active_session;
        let parent = self.document().doc_id();
        let Some((kind, pid, mut doc)) = self.document().part_document(at, caption) else { return false };
        if let Some(open) = self.sessions.iter().position(|s| s.part.as_ref().is_some_and(|p| p.parent == parent && p.pid == pid)) {
            self.switch_document(open);
            return true;
        }
        let subgroup = match self.document().tokens().get(at) {
            Some(Token::RawVariable(v)) => v.subgroup,
            _ => 0,
        };
        let live = self.begin_on_page(kind, pid, at);
        let letter = if subgroup % 2 == 0 { "A" } else { "B" };
        let what = match kind {
            K::Header => format!("Header {letter}"),
            K::Footer => format!("Footer {letter}"),
            K::Watermark => format!("Watermark {letter}"),
            K::Footnote => "Footnote".to_string(),
            K::Endnote => "Endnote".to_string(),
            K::Comment => "Comment".to_string(),
            K::BoxText => "Text Box Editor".to_string(),
            K::Caption => "Caption".to_string(),
            K::FullForm => "Table of Authorities".to_string(),
            K::DelayCodes => "Delay Codes".to_string(),
        };
        let title = format!("{} - {what}", self.sessions[parent_index].display_name());
        doc.refresh_dates(&DateTime::now());
        let mut base_cfg = self.config;
        if live.is_none() {
            base_cfg.scroll_x_px = 0;
            base_cfg.scroll_y_px = 0;
            base_cfg.page_index = None;
        }
        let mut session = DocumentSession::new(1, doc, &base_cfg);
        if live.is_some() {
            let from = self.active();
            (session.scroll_x_px, session.scroll_y_px) = (from.scroll_x_px, from.scroll_y_px);
            session.page_index = from.page_index;
        }
        let stored_rev = session.document.revision();
        session.part = Some(PartLink { parent, pid, at, caption, style: None, title, stored_rev, live });
        self.sessions.push(session);
        self.active_session = self.sessions.len() - 1;
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
        self.note_activity();
        self.set_status_message(match live {
            Some(_) => format!("Editing {what}: click in the text to go back"),
            None => format!("Editing {what}: File > Close puts it back"),
        });
        // A part that is not in the window comes into it with the cursor.
        self.re_render();
        self.re_render_at_caret();
        true
    }

    /// Open the editing window of the part whose code was just inserted in front of the cursor.
    pub fn open_part_before_cursor(&mut self) -> bool {
        let cursor = self.document().cursor();
        let found = (cursor.saturating_sub(64)..cursor).rev().find(|&i| self.document().part_at(i, false).is_some());
        found.is_some_and(|at| self.open_part_view(at, false))
    }

    /// Put the text of every editing window into the document it belongs to. Called before a
    /// document is saved, closed, printed or left. Returns what could not be stored.
    pub fn store_part_views(&mut self) -> Option<String> {
        let mut problem = None;
        let mut stored = false;
        self.keep_part();
        let back = self.active_session;
        for i in 0..self.sessions.len() {
            let Some(link) = self.sessions[i].part.clone() else { continue };
            if self.sessions[i].document.revision() == link.stored_rev {
                continue;
            }
            let parent = self.sessions.iter().position(|s| s.document.doc_id() == link.parent);
            let place = parent.and_then(|p| match link.style {
                Some(_) => Some((p, 0)),
                None => Some((p, self.sessions[p].document.part_code_of(link.pid, link.at)?)),
            });
            let Some((parent, at)) = place else {
                problem = Some(format!("{}: the document no longer holds this part.", link.title));
                continue;
            };
            let edited = self.sessions[i].document.clone();
            self.tell_lost_letters(i);
            self.active_session = parent;
            let mut kept = true;
            self.apply_m1_edit("Changed text", |doc, sel| {
                *sel = None;
                kept = match link.style {
                    Some(style) => doc.set_style_document(style, &edited),
                    None => {
                        doc.set_part_document(at, link.caption, &edited);
                        true
                    }
                };
            });
            if !kept {
                self.active_session = back;
                problem = Some("This style needs the number of the note. Put it back with Undo, or choose Cancel.".into());
                continue;
            }
            let now = self.sessions[parent].document.part_at(at, link.caption).map_or(link.pid, |p| p.1);
            self.active_session = back;
            let s = &mut self.sessions[i];
            s.dirty = false;
            let rev = s.document.revision();
            if let Some(part) = s.part.as_mut() {
                part.pid = now;
                part.at = at;
                part.stored_rev = rev;
            }
            stored = true;
        }
        if stored {
            if let Some(ref mut rv) = self.rendered_opt {
                rv.invalidate_pixel_cache();
            }
            self.re_render();
        }
        problem
    }

    /// Close the editing windows that belong to the document in window `index`.
    fn close_part_views_of(&mut self, index: usize) {
        let Some(id) = self.sessions.get(index).map(|s| s.document.doc_id()) else { return };
        let mut i = self.sessions.len();
        while i > 0 {
            i -= 1;
            if i != index && self.sessions[i].part.as_ref().is_some_and(|p| p.parent == id) {
                self.sessions.remove(i);
                if self.active_session > i {
                    self.active_session -= 1;
                }
            }
        }
    }

    /// Switch the active MDI tab, reusing the single shared `PixelBuffer`.
    pub fn switch_document(&mut self, index: usize) -> bool {
        self.leave_part();
        if index >= self.sessions.len() || index == self.active_session {
            return false;
        }
        self.active_session = index;
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
        self.note_activity();
        self.re_render();
        true
    }

    pub fn next_document(&mut self) -> bool {
        self.leave_part();
        if self.sessions.len() <= 1 {
            return false;
        }
        let next = (self.active_session + 1) % self.sessions.len();
        self.switch_document(next)
    }

    pub fn prev_document(&mut self) -> bool {
        self.leave_part();
        if self.sessions.len() <= 1 {
            return false;
        }
        let prev = (self.active_session + self.sessions.len() - 1) % self.sessions.len();
        self.switch_document(prev)
    }

    /// Close the tab at `index`. If closing the last tab, replaces it with a fresh `Document1`.
    pub fn close_document_at(&mut self, index: usize) -> bool {
        if index >= self.sessions.len() {
            return false;
        }
        if let Some(problem) = self.store_part_views() {
            self.set_status_message(problem);
        }
        if self.sessions[index].part.is_some() && self.sessions.len() > 1 {
            // An editing window: its text is in the document now, which comes to the front.
            let parent = self.part_parent_index(index);
            self.sessions.remove(index);
            self.active_session = match parent {
                Some(p) if p > index => p - 1,
                Some(p) => p,
                None => self.active_session.min(self.sessions.len() - 1),
            };
            if let Some(ref mut rv) = self.rendered_opt {
                rv.invalidate_pixel_cache();
            }
            self.note_activity();
            self.re_render();
            return true;
        }
        let id = self.sessions[index].document.doc_id();
        self.close_part_views_of(index);
        let Some(index) = self.sessions.iter().position(|s| s.document.doc_id() == id) else { return false };
        self.drop_backup(index);
        if self.sessions.len() == 1 {
            let mut base_cfg = self.config;
            base_cfg.scroll_x_px = 0;
            base_cfg.scroll_y_px = 0;
            base_cfg.page_index = None;
            self.sessions[0] = DocumentSession::new(1, self.blank_document(), &base_cfg);
            self.active_session = 0;
            self.next_untitled_num = 2;
        } else {
            self.sessions.remove(index);
            if self.active_session >= self.sessions.len() {
                self.active_session = self.sessions.len() - 1;
            } else if index < self.active_session {
                self.active_session -= 1;
            }
        }
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
        self.note_activity();
        self.re_render();
        true
    }

    #[cfg(test)]
    pub fn close_active_document(&mut self) -> bool {
        self.close_document_at(self.active_session)
    }

    #[cfg(test)]
    pub fn undo_log_bytes(&self) -> usize {
        self.active().undo_log.estimated_bytes()
    }

    // ---- Active Document Accessors ----

    pub fn document(&self) -> &Document {
        &self.active().document
    }

    pub fn config(&self) -> &RenderConfig {
        &self.config
    }

    pub fn renderer(&self) -> &PageRenderer {
        &self.renderer
    }

    pub fn file_path(&self) -> Option<&Path> {
        self.active().file_path.as_deref()
    }

    #[cfg(test)]
    pub fn set_file_path(&mut self, path: Option<PathBuf>) {
        self.active_mut().file_path = path;
    }

    /// Whether another program has the file at `path` open, or a window of ours that is not its owner.
    pub fn in_use_elsewhere(&self, path: &Path) -> bool {
        self.sessions.iter().all(|s| s.file_lock.refuses(s.file_path.as_deref(), path))
    }

    /// Record which file (and format) the active document was loaded from.
    pub fn set_opened_file(
        &mut self,
        path: PathBuf,
        format: wp_core::DocumentFormat,
    ) {
        let s = self.active_mut();
        s.lock_file(&path);
        s.file_path = Some(path);
        s.disk_format = format;
        self.find_quickmark_on_open();
        release_freed_memory();
    }

    pub fn is_dirty(&self) -> bool {
        self.active().dirty
    }

    #[cfg(test)]
    pub fn is_cursor_visible(&self) -> bool {
        self.config.show_cursor
    }

    pub fn framebuffer(&self) -> &PixelBuffer {
        &self.rendered().buffer
    }

    pub fn rendered(&self) -> &RenderedView {
        self.rendered_opt
            .as_ref()
            .expect("AppState always maintains an active RenderedView")
    }

    pub fn selection_pair(&self) -> Option<(usize, usize)> {
        let s = self.active();
        let anchor = s.selection_anchor?;
        let cursor = s.document.cursor();
        if anchor == cursor && !self.selects_cells() {
            None
        } else {
            Some((anchor, cursor))
        }
    }

    pub fn normalized_selection(&self) -> Option<(usize, usize)> {
        let (a, b) = self.selection_pair()?;
        Some((a.min(b), a.max(b)))
    }

    pub fn clear_selection(&mut self) -> bool {
        let s = self.active_mut();
        if s.selection_anchor.take().is_some() {
            self.note_activity();
            self.re_render();
            true
        } else {
            false
        }
    }

    fn select_range(&mut self, start: usize, end: usize) {
        let s = self.active_mut();
        let min = s.document.min_cursor();
        let len = s.document.tokens().len();
        let (start, end) = (start.clamp(min, len), end.clamp(min, len));
        s.selection_anchor = (start != end).then_some(start);
        s.document.set_cursor(end);
        s.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
    }

    /// Start of the paragraph at `pos`, and the place after the code that ends it.
    fn paragraph_bounds(&self, pos: usize) -> (usize, usize) {
        let doc = &self.active().document;
        let toks = doc.tokens();
        let (min, len) = (doc.min_cursor(), toks.len());
        let pos = pos.clamp(min, len);
        let mut start = pos;
        while start > min && !toks[start - 1].is_paragraph_end() {
            start -= 1;
        }
        let mut end = pos;
        while end < len && !toks[end].is_paragraph_end() {
            end += 1;
        }
        (start, (end + 1).min(len))
    }

    /// Edit > Select > Sentence. As in WP 8.1 the selection runs from the first letter of the
    /// sentence over its end mark and the spaces after it (pressed live: "Ccc ddd? " was
    /// selected with the cursor in "Ccc").
    pub fn select_sentence(&mut self) {
        let cursor = self.active().document.cursor();
        let (para_start, para_after) = self.paragraph_bounds(cursor);
        let (start, end) = {
            let toks = self.active().document.tokens();
            let text_end = if para_after > para_start && toks[para_after - 1].is_paragraph_end() {
                para_after - 1
            } else {
                para_after
            };
            let ch = |i: usize| toks[i].to_plain_text();
            let is_stop = |i: usize| matches!(ch(i), Some('.' | '?' | '!'));
            let is_space = |i: usize| matches!(ch(i), Some(' ' | '\t')) || ch(i).is_none();
            let (mut start, mut end) = (para_start, text_end);
            let mut i = para_start;
            while i < text_end {
                if is_stop(i) {
                    let mut after = i + 1;
                    while after < text_end && (is_stop(after) || is_space(after)) {
                        after += 1;
                    }
                    // The cursor at the end of the paragraph belongs to its last sentence.
                    if cursor < after || after == text_end {
                        end = after;
                        break;
                    }
                    start = after;
                    i = after;
                } else {
                    i += 1;
                }
            }
            (start.min(end), end)
        };
        self.select_range(start, end);
    }

    /// Edit > Select > Paragraph: the paragraph with the code that ends it, as in WP 8.1.
    pub fn select_paragraph(&mut self) {
        let (start, end) = self.paragraph_bounds(self.active().document.cursor());
        self.select_range(start, end);
    }

    /// Edit > Select > Page: everything the page of the cursor shows.
    pub fn select_page(&mut self) {
        self.flush_render();
        let page = self.current_page_index();
        let s = &mut self.sessions[self.active_session];
        let start = s.layout_cache.page_start(page, &s.document, self.renderer.catalog());
        let next = s.layout_cache.page_start(page + 1, &s.document, self.renderer.catalog());
        let len = s.document.tokens().len();
        let start = start.unwrap_or(s.document.min_cursor());
        self.select_range(start, next.filter(|&n| n > start).unwrap_or(len));
    }

    pub fn select_all(&mut self) {
        let s = self.active_mut();
        let min = s.document.min_cursor();
        let len = s.document.tokens().len();
        if len > min {
            s.selection_anchor = Some(min);
            s.document.set_cursor(len);
        } else {
            s.selection_anchor = None;
            s.document.set_cursor(min);
        }
        s.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
    }

    /// Formatting at the caret; costs the tokens of one page at most.
    pub fn caret_format(&self) -> Option<wp_core::CaretFormat> {
        self.format_at(self.active().document.cursor())
    }

    pub(crate) fn format_at(&self, at: usize) -> Option<wp_core::CaretFormat> {
        let s = self.active();
        s.layout_cache.format_at(at, &s.document)
    }

    /// Return `(family, size_50pt, justification, line_spacing)` active at the current cursor.
    pub fn font_and_layout_at_cursor(&self) -> (String, u32, Justification, f64) {
        if let Some(f) = self.caret_format() {
            let spacing = f64::from(f.line_spacing_fp16()) / 65_536.0;
            return (
                f.family().to_string(),
                f.size_50pt(),
                f.justification(),
                spacing.clamp(0.5, 8.0),
            );
        }
        let mut family = self.rendered().layout.initial_font_family.clone();
        let mut size_50pt = self.rendered().layout.initial_size_50pt;
        let mut just = Justification::Left;
        let mut spacing = 1.0f64;
        let doc = &self.active().document;
        let end = doc.cursor().min(doc.tokens().len());
        for tok in doc.tokens().iter_range(0..end) {
            if let Token::RawVariable(rv) = tok {
                if let Some(pid) = rv.font_face_pid() {
                    if let Some(name) = doc
                        .wpd_prefix()
                        .and_then(|p| p.packet_by_id(pid))
                        .and_then(|pkt| pkt.desired_font_name())
                    {
                        family = name;
                    }
                }
                if let Some(sz) = rv.font_size_50pt() {
                    size_50pt = sz.max(50);
                }
                if let Some(jcode) = rv.justification_code() {
                    if let Some(j) = Justification::from_wpd_code(jcode) {
                        just = j;
                    }
                }
                if let Some(fp16) = rv.line_spacing_fp16() {
                    spacing = (fp16 as f64 / 65_536.0).clamp(0.5, 8.0);
                }
            }
        }
        (family, size_50pt, just, spacing)
    }

    pub fn freetype_version_string(&self) -> String {
        self.renderer
            .freetype_version()
            .map(|(ma, mi, pa)| format!("{ma}.{mi}.{pa}"))
            .unwrap_or_default()
    }

    /// Spaces and letters in an inch at WP's optimal spacing, for Set Pitch. Measured in live WP 8.1: a
    /// space is a third of the size of the font (Galliard, Charter), a letter of a fixed width is itself
    /// (Courier). What WP takes for the letters of other fonts is not known: 0.410 of the size in Galliard,
    /// 0.4155 in Charter. Here it is 0.413, which can be one percent off.
    pub fn pitch_at_cursor(&self) -> [f64; 2] {
        use wp_core::layout::FontMetricsProvider;
        let (family, size_50pt, _, _) = self.font_and_layout_at_cursor();
        let style = wp_core::FontStyle { family: family.as_str().into(), bold: false, italic: false, size_50pt };
        let catalog = self.renderer.catalog();
        let [i, m] = ['i', 'M'].map(|c| catalog.char_width_em(&style, c));
        let em = if i == m { [f64::from(m) / 1000.0; 2] } else { [1.0 / 3.0, 0.413] };
        em.map(|w| 72.0 * 50.0 / (w * f64::from(size_50pt.max(1))))
    }

    pub fn active_font_info(&self) -> (String, u32, Option<String>) {
        let (family, size_50pt, _, _) = self.font_and_layout_at_cursor();
        let doc = &self.active().document;
        let fmt = self.caret_format();
        let has = |a| {
            fmt.as_ref()
                .map_or_else(|| doc.is_attribute_active(a), |f| f.has(a))
        };
        let style = wp_core::FontStyle {
            family: family.as_str().into(),
            bold: has(Attribute::Bold),
            italic: has(Attribute::Italic),
            size_50pt,
        };
        let resolved = self.renderer.catalog().resolved_font_name(&style);
        (family, size_50pt, resolved)
    }

    #[cfg(test)]
    pub fn is_typeover(&self) -> bool {
        self.typeover_mode
    }

    /// F8: start selecting at the cursor, or stop and drop the selection.
    pub fn toggle_select_mode(&mut self) {
        self.select_mode = !self.select_mode;
        let on = self.select_mode;
        let s = self.active_mut();
        s.selection_anchor = if on {
            Some(s.document.cursor())
        } else {
            None
        };
        self.note_activity();
        self.set_status_message(if self.select_mode {
            "Select mode"
        } else {
            "Select mode off"
        });
        self.re_render();
    }

    /// Leave select mode and keep what is selected; every command but a cursor move does this.
    pub fn end_select_mode(&mut self) {
        self.select_mode = false;
    }

    /// Shift+F5: show the whole page, or go back to the view before.
    pub fn toggle_full_page_zoom(&mut self) {
        let now = self.active().view();
        if now == ViewMode::FitPage {
            let back = self.view_before_full_page.take().unwrap_or(ViewMode::PageDirect);
            self.set_view_mode(back);
        } else {
            self.view_before_full_page = Some(now);
            self.set_view_mode(ViewMode::FitPage);
        }
    }

    /// Insert > Other > Filename (or Path and Filename): WP's own code, which follows the name
    /// the document is saved under.
    pub fn insert_filename(&mut self, with_path: bool) {
        let path = self.active().file_path.as_deref().map(full_path_text);
        let area = self.selected_area();
        self.apply_m1_edit("Filename", |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_filename(with_path, path.as_deref());
        });
    }

    /// Insert > File: the text and codes of another document at the cursor.
    pub fn insert_file(&mut self, path: &Path) -> Result<usize, String> {
        let bytes = fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        let (other, _) = wp_core::import_document(&bytes, None, Some(path), None)
            .map_err(|e| format!("Failed to open {}: {e}", path.display()))?;
        Ok(self.insert_document(&other, "Insert File"))
    }

    /// Put the text and codes of `other` at the cursor. Returns how many there were.
    pub(crate) fn insert_document(&mut self, other: &Document, title: &str) -> usize {
        let from = other.min_cursor();
        let tokens: Vec<Token> = other.tokens().iter_range(from..other.tokens().len()).cloned().collect();
        let area = self.selected_area();
        self.apply_m1_edit(title, |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_tokens_from(other.wpd_prefix(), &tokens);
        });
        tokens.len()
    }

    /// Format > Line > Height: `0` automatic, else fixed in WPU (WP's `0xD3 0x00`).
    pub fn set_line_height(&mut self, wpu: u16) {
        self.apply_m1_edit("Line Height", |doc, _| doc.set_line_height(wpu));
    }

    /// Format > Page > Force Page (WP's `0xD3 0x13`).
    pub fn insert_force_page(&mut self, force: wp_core::codes::ForcedPage) {
        self.apply_m1_edit("Force Page", |doc, _| doc.insert_force_page(force));
    }

    /// Format > Paragraph > Format (WP's `0xD3 0x0A` to `0x0D`).
    pub fn set_paragraph_format(&mut self, spec: &wp_core::format_codes::ParagraphFormatSpec) {
        self.apply_m1_edit("Paragraph Format", |doc, _| doc.set_paragraph_format(spec));
    }

    /// Format > Make It Fit: font size, line spacing and margins at the start of the document
    /// are scaled until it has `desired` pages. Returns the factor in thousandths.
    pub fn make_it_fit(&mut self, desired: usize, items: &wp_core::fit::FitItems) -> Result<u32, String> {
        let size = self.rendered().document_layout.pages.first().map_or(600, |p| p.initial_size_50pt);
        let fitted = {
            let renderer = &self.renderer;
            let pages = |doc: &Document| renderer.layout_document(doc, false).page_count();
            wp_core::fit::make_it_fit(self.document(), desired, items, size, 0x1_0000, &pages)
        };
        match fitted {
            Ok((_, 1000)) => Ok(1000),
            Ok((_, permille)) => {
                let items = *items;
                self.apply_m1_edit("Make It Fit", |doc, sel| {
                    *sel = None;
                    doc.apply_fit(permille, &items, size, 0x1_0000);
                });
                Ok(permille)
            }
            Err(wp_core::fit::FitError::NothingToAdjust) => Err("Choose at least one item to adjust.".to_string()),
            Err(wp_core::fit::FitError::OutOfRange) => {
                Err(format!("The document cannot be made to fill {desired} page(s) with the chosen items."))
            }
        }
    }

    /// The font faces the Font dialog lists: WP's three printer faces and every family the
    /// renderer has found, sorted.
    pub fn font_faces(&self) -> Vec<String> {
        let mut faces: Vec<String> = ["Roman-WP", "Helve-WP", "Courier-WP"].map(String::from).to_vec();
        faces.extend(self.renderer.catalog().families());
        faces.sort_by_key(|f| f.to_lowercase());
        faces.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        faces
    }

    /// Ctrl+D: today's date as text, in the date format at the cursor.
    pub fn insert_date_text(&mut self) {
        let format = self.active().document.date_format_at_cursor();
        self.insert_date(&crate::dialogs::DateDialogResult {
            format,
            automatic: false,
        });
    }

    pub fn toggle_typeover(&mut self) {
        self.typeover_mode = !self.typeover_mode;
        self.note_activity();
        self.set_status_message(if self.typeover_mode {
            "Typeover mode"
        } else {
            "Insert mode"
        });
        self.re_render();
    }

    pub fn can_undo(&self) -> bool {
        self.active().undo_log.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.active().undo_log.can_redo()
    }

    pub fn set_status_message(&mut self, msg: impl Into<String>) {
        self.status_message = Some(msg.into());
    }

    pub fn set_focus(&mut self, focused: bool) {
        if self.has_focus != focused {
            self.has_focus = focused;
            if focused {
                self.cursor_blink_on = true;
                self.last_activity = Instant::now();
            }
            self.re_render();
        }
    }

    /// Toggle cursor blink state using saved underlay pixels without repainting the document.
    /// Returns `true` if the framebuffer changed and needs a dirty-rect blit.
    pub fn tick_cursor_blink(&mut self) -> bool {
        if self.pending {
            return false;
        }
        if self.suppress_cursor || !self.has_focus || self.selection_pair().is_some() {
            let changed = !self.cursor_blink_on && !self.suppress_cursor && self.has_focus;
            self.cursor_blink_on = true;
            let show = !self.suppress_cursor
                && self.has_focus
                && self.selection_pair().is_none();
            self.config.show_cursor = show;
            if let Some(ref mut rv) = self.rendered_opt {
                if let Some(d) = rv.set_caret_visible(show) {
                    self.record_dirty(d);
                    return true;
                }
            }
            return changed;
        }
        if !self.preferences.display.blinking_cursor {
            let changed = !self.cursor_blink_on;
            self.cursor_blink_on = true;
            self.config.show_cursor = true;
            if changed {
                if let Some(ref mut rv) = self.rendered_opt {
                    if let Some(d) = rv.set_caret_visible(true) {
                        self.record_dirty(d);
                    }
                }
            }
            return changed;
        }
        if self.last_activity.elapsed() < BLINK_IDLE_GRACE {
            return false;
        }
        self.cursor_blink_on = !self.cursor_blink_on;
        let show = self.cursor_blink_on;
        self.config.show_cursor = show;
        if let Some(ref mut rv) = self.rendered_opt {
            if let Some(d) = rv.set_caret_visible(show) {
                self.record_dirty(d);
                return true;
            }
        }
        false
    }

    fn note_activity(&mut self) {
        self.cursor_blink_on = true;
        self.last_activity = Instant::now();
        self.status_message = None;
    }

    pub fn insert_text(&mut self, text: &str) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        if normalized.is_empty() && self.normalized_selection().is_none() {
            return;
        }
        let typeover = self.typeover_mode;
        // The source of a macro stays as it is typed: curly quotation marks would spoil it.
        let qc_on = normalized.chars().count() == 1 && self.active().macro_window.is_none();
        let trigger_ch = normalized.chars().next();
        let qc = std::mem::take(&mut self.quick_correct);
        let area = self.selected_area();
        self.edit_with_undo(|doc, sel| {
            let had_selection = select::take_out(&area, doc, sel);
            if typeover && !had_selection && !normalized.contains('\n') {
                for ch in normalized.chars() {
                    if matches!(doc.tokens().get(doc.cursor()), Some(Token::Char(_))) {
                        doc.delete_forward();
                    }
                    doc.insert_char(ch);
                }
            } else {
                doc.insert_str(&normalized);
            }
            if let (true, Some(ch)) = (qc_on, trigger_ch) {
                qc.after_typing(doc, ch);
            }
        });
        self.quick_correct = qc;
        for seg in normalized.split_inclusive('\n') {
            if let Some(body) = seg.strip_suffix('\n') {
                if !body.is_empty() {
                    self.macro_recorder
                        .record(RecordedAction::Type(body.to_string()));
                }
                self.macro_recorder.record(RecordedAction::HardReturn);
            } else if !seg.is_empty() {
                self.macro_recorder
                    .record(RecordedAction::Type(seg.to_string()));
            }
        }
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.render_after_edit();
    }

    pub fn insert_token(&mut self, token: Token) {
        let typed = match &token {
            Token::HardReturn => {
                self.macro_recorder.record(RecordedAction::HardReturn);
                None
            }
            Token::Tab => {
                self.macro_recorder.record(RecordedAction::Tab);
                None
            }
            Token::HardSpace => {
                self.macro_recorder.record(RecordedAction::HardSpace);
                None
            }
            Token::HardPage => {
                self.macro_recorder.record(RecordedAction::HardPageBreak);
                None
            }
            // The same command inserts it inside columns.
            Token::RawVariable(rv) if rv.is_hard_column() => {
                self.macro_recorder.record(RecordedAction::HardPageBreak);
                None
            }
            Token::Char(c) => {
                self.macro_recorder.record(RecordedAction::Type(c.to_string()));
                Some(*c)
            }
            _ => None,
        };
        // The Tab key writes a tab or an indent, depending on the line.
        let tab = (token == Token::Tab).then(|| match self.selection_pair() {
            None => wp_core::TabKeyPlace::of(self.document(), &self.rendered().document_layout),
            Some(_) => wp_core::TabKeyPlace::default(),
        });
        let qc = std::mem::take(&mut self.quick_correct);
        let area = self.selected_area();
        let corrects = self.active().macro_window.is_none();
        self.edit_with_undo(|doc, sel| {
            select::take_out(&area, doc, sel);
            let is_list = corrects && tab.is_some() && qc.before_tab(doc);
            if corrects && !is_list && tab.is_some() {
                qc.apply_to_word_before(doc);
            }
            if corrects && token == Token::HardReturn {
                qc.before_return(doc);
            }
            match tab {
                _ if is_list => {}
                Some(place) if qc.options.quick_indent => doc.press_tab_key(place),
                None if token == Token::HardReturn => doc.press_enter_key(),
                _ => doc.insert_token(token),
            }
            if let Some(ch) = typed.filter(|_| corrects) {
                qc.after_typing(doc, ch);
            }
        });
        self.quick_correct = qc;
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.render_after_edit();
    }

    // ---- Undelete (Shift+Ctrl+Z) ----

    fn selected_tokens(&self) -> Vec<Token> {
        self.selected_area().and_then(|area| self.copy_area(&area, CellCopy::Selection)).map_or_else(Vec::new, |c| c.codes.tokens())
    }

    /// The token Backspace (`before`) or Delete is about to take out.
    fn tokens_at_cursor(&self, before: bool) -> (usize, Vec<Token>) {
        let doc = self.document();
        let (c, len) = (doc.cursor(), doc.tokens().len());
        let range = if before { c.saturating_sub(1)..c } else { c..(c + 1).min(len) };
        (len, doc.copied_range(range.start, range.end).tokens())
    }

    fn deletion_state(&self) -> (u64, u64, usize) {
        let doc = self.document();
        (doc.doc_id(), doc.revision(), doc.cursor())
    }

    fn note_selection_deleted(&mut self, tokens: Vec<Token>) {
        if tokens.is_empty() {
            return;
        }
        let (prefix, after) = (self.document().wpd_prefix().cloned(), self.deletion_state());
        self.deletions.push(Deletion { tokens, prefix, after });
        let extra = self.deletions.len().saturating_sub(UNDELETE_DEPTH);
        self.deletions.drain(..extra);
    }

    /// Remember what one Backspace or Delete took out. A run of them is one deletion.
    fn note_deletion(&mut self, (len_before, tokens): (usize, Vec<Token>), backward: bool) {
        // Only when exactly that token went: paired codes go together and are not kept.
        if tokens.len() != 1 || self.document().tokens().len() + 1 != len_before {
            return;
        }
        let now = self.deletion_state();
        // The state the run was in before this key: one revision and, backwards, one token ago.
        let before = (now.0, now.1.wrapping_sub(1), now.2 + usize::from(backward));
        match self.deletions.last_mut().filter(|d| d.after == before) {
            Some(last) => {
                if backward {
                    last.tokens.splice(0..0, tokens);
                } else {
                    last.tokens.extend(tokens);
                }
                last.after = now;
            }
            None => self.note_selection_deleted(tokens),
        }
    }

    /// How many deletions Undelete can show.
    pub fn undelete_count(&self) -> usize {
        self.deletions.len()
    }

    /// Put deletion `n` (0 is the newest) at the cursor and select it, as WP shows it while
    /// its Undelete bar is open.
    pub fn undelete_show(&mut self, n: usize) -> bool {
        let Some(d) = self.deletions.iter().rev().nth(n).cloned() else { return false };
        self.edit_with_undo(|doc, sel| {
            let start = doc.cursor();
            doc.insert_tokens_from(d.prefix.as_ref(), &d.tokens);
            *sel = Some(start);
        });
        self.active_mut().preferred_x_wpu = None;
        self.re_render_at_caret();
        true
    }

    /// Take the shown deletion out again (Cancel, Next and Previous of the bar).
    pub fn undelete_hide(&mut self) {
        self.undo();
    }

    /// Restore: the shown deletion stays.
    pub fn undelete_keep(&mut self) {
        self.active_mut().selection_anchor = None;
        self.active_mut().dirty = true;
        self.note_activity();
        self.set_status_message("Undelete");
        self.re_render_at_caret();
    }

    pub fn delete_backward(&mut self) {
        if self.normalized_selection().is_some() {
            let gone = self.selected_tokens();
            let area = self.selected_area();
            self.edit_with_undo(|doc, sel| {
                select::cut_out(&area, doc, sel);
            });
            self.note_selection_deleted(gone);
            self.macro_recorder.record(RecordedAction::DeleteBackward);
            self.active_mut().dirty = true;
            self.active_mut().preferred_x_wpu = None;
            self.note_activity();
            self.re_render_at_caret();
            return;
        }
        if self.active().document.cursor() <= self.active().document.min_cursor() {
            self.active_mut().selection_anchor = None;
            self.note_activity();
            self.re_render();
            return;
        }
        // With Reveal Codes closed the keys pass the codes, as in WP 8.1.
        if !self.active().show_reveal_codes && !wp_core::step_to_letter(&mut self.active_mut().document, false) {
            return;
        }
        let gone = self.tokens_at_cursor(true);
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.delete_backward();
        });
        self.note_deletion(gone, true);
        self.macro_recorder.record(RecordedAction::DeleteBackward);
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.render_after_edit();
    }

    pub fn delete_forward(&mut self) {
        if self.normalized_selection().is_some() {
            let gone = self.selected_tokens();
            let area = self.selected_area();
            self.edit_with_undo(|doc, sel| {
                select::cut_out(&area, doc, sel);
            });
            self.note_selection_deleted(gone);
            self.macro_recorder.record(RecordedAction::DeleteForward);
            self.active_mut().dirty = true;
            self.active_mut().preferred_x_wpu = None;
            self.note_activity();
            self.re_render_at_caret();
            return;
        }
        if self.active().document.cursor() >= self.active().document.tokens().len() {
            self.active_mut().selection_anchor = None;
            self.note_activity();
            self.re_render();
            return;
        }
        if !self.active().show_reveal_codes && !wp_core::step_to_letter(&mut self.active_mut().document, true) {
            return;
        }
        let gone = self.tokens_at_cursor(false);
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.delete_forward();
        });
        self.note_deletion(gone, false);
        self.macro_recorder.record(RecordedAction::DeleteForward);
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.render_after_edit();
    }

    pub fn toggle_attribute(&mut self, attr: Attribute) {
        if self.toggle_attribute_of_cells(attr) {
            self.macro_recorder.record(RecordedAction::ToggleAttr(attr));
            return;
        }
        let area = self.selected_area();
        let in_style = area.is_none() && self.active().part.as_ref().is_some_and(|p| p.style.is_some());
        self.edit_with_undo(|doc, sel| {
            if in_style {
                doc.switch_in_style(attr);
                return;
            }
            // In a heading whose style is automatic WP changes the style, block or not.
            let whole = match &area {
                None => Some((doc.cursor(), doc.cursor())),
                Some(area) => <[_; 1]>::try_from(area.spans.clone()).ok().map(|[span]| span),
            };
            if whole.is_some_and(|(lo, hi)| doc.switch_in_automatic_style(attr, lo, hi)) {
                *sel = None;
                return;
            }
            if let Some(area) = &area {
                for &(lo, hi) in area.spans.iter().rev().filter(|(lo, hi)| lo < hi) {
                    doc.toggle_attribute_over(attr, lo, hi);
                }
                *sel = None;
            } else {
                doc.toggle_attribute(attr);
            }
        });
        self.macro_recorder.record(RecordedAction::ToggleAttr(attr));
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    /// Highlight the selected text. Returns `false` when nothing is selected.
    pub fn highlight_selection(&mut self) -> bool {
        if self.selects_parts() {
            self.on_every_part(|s| _ = s.highlight_selection());
            return true;
        }
        let Some((lo, hi)) = self.normalized_selection() else { return false };
        let color = self.highlight_color;
        self.set_highlight(lo, hi, Some(color));
        self.macro_recorder.record(RecordedAction::Highlight { rgb: color.0, shade: color.1 });
        true
    }

    /// Take highlighting from the selected text, or from all of the highlighted text at the cursor.
    pub fn remove_highlight(&mut self) {
        if self.selects_parts() {
            return self.on_every_part(|s| s.remove_highlight());
        }
        let doc = &self.active().document;
        let at_cursor = || doc.highlight_at(doc.cursor()).map(|r| (r.start, r.end));
        let Some((lo, hi)) = self.normalized_selection().or_else(at_cursor) else { return };
        self.set_highlight(lo, hi, None);
        self.macro_recorder.record(RecordedAction::RemoveHighlight);
    }

    fn set_highlight(&mut self, lo: usize, hi: usize, color: Option<([u8; 3], u8)>) {
        self.edit_with_undo(|doc, sel| {
            doc.set_highlight(lo, hi, color);
            *sel = None;
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
    }

    pub fn insert_margins(&mut self, left_in: f64, right_in: f64, top_in: f64, bottom_in: f64) {
        let l = Wpu::from_inches(left_in.clamp(0.1, 4.0));
        let r = Wpu::from_inches(right_in.clamp(0.1, 4.0));
        let t = Wpu::from_inches(top_in.clamp(0.1, 4.5));
        let b = Wpu::from_inches(bottom_in.clamp(0.1, 4.5));

        let old = *self.active().document.page();
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            if l != old.margin_left {
                doc.insert_margin(Token::MarginLeft(l));
            }
            if r != old.margin_right {
                doc.insert_margin(Token::MarginRight(r));
            }
            if t != old.margin_top {
                doc.insert_margin(Token::MarginTop(t));
            }
            if b != old.margin_bottom {
                doc.insert_margin(Token::MarginBottom(b));
            }
        });
        if l != old.margin_left {
            self.macro_recorder.record(RecordedAction::Margin {
                side: 'l',
                inches: l.to_inches(),
            });
        }
        if r != old.margin_right {
            self.macro_recorder.record(RecordedAction::Margin {
                side: 'r',
                inches: r.to_inches(),
            });
        }
        if t != old.margin_top {
            self.macro_recorder.record(RecordedAction::Margin {
                side: 't',
                inches: t.to_inches(),
            });
        }
        if b != old.margin_bottom {
            self.macro_recorder.record(RecordedAction::Margin {
                side: 'b',
                inches: b.to_inches(),
            });
        }
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    pub fn insert_header_footer(
        &mut self,
        kind: HeaderFooterKind,
        occ: HeaderFooterOccurrence,
        text: &str,
    ) {
        let tokens = wp_core::text_with_numbers(text);
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.insert_header_footer(kind, occ, &tokens);
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    pub fn discontinue_header_footer(&mut self, kind: HeaderFooterKind) {
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.discontinue_header_footer(kind);
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    #[cfg(test)]
    pub fn set_page_numbering(
        &mut self,
        pos: PageNumberPosition,
        method: PageNumberMethod,
        new_page_num: Option<u16>,
        fmt: Option<&str>,
    ) {
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.insert_page_number_method(method);
            if let Some(num) = new_page_num.filter(|&v| v >= 1) {
                doc.insert_new_page_number(num);
            }
            if let Some(f) = fmt {
                if !f.is_empty() && f != "[Pg #]" {
                    doc.insert_page_number_format(f);
                }
            }
            doc.insert_page_number_position(pos);
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    /// Insert codes that change the page, chapter or volume number or how it is written.
    pub fn change_numbers(&mut self, codes: &[Token]) {
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.insert_tokens(codes);
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    /// Show a page, chapter or volume number at the cursor.
    pub fn insert_number(&mut self, kind: InlineNumberKind) {
        self.change_numbers(&kind.tokens());
    }

    pub fn suppress_current_page(&mut self, mask: u8) {
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.insert_suppress(mask);
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    /// SpeedFormat for the table of the cursor.
    pub fn set_table_look(&mut self, look: &wp_core::table_looks::TableLook, clear: bool) {
        self.apply_m1_edit("SpeedFormat", |doc, sel| {
            *sel = None;
            doc.set_table_look(look, clear);
        });
    }

    pub fn insert_table(&mut self, cols: usize, rows: usize) {
        let c = cols.clamp(1, 64);
        let r = rows.clamp(1, 32_766);
        let area = self.selected_area();
        let (inserted, changed) = self.edit_with_undo(|doc, sel| {
            select::take_out(&area, doc, sel);
            let cells = vec![Vec::new(); c * r];
            doc.insert_table(c, r, None, &cells, None)
        });
        if !inserted {
            self.active_mut().dirty |= changed;
            self.set_status_message("A table cannot be created inside a table");
            self.re_render();
            return;
        }
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(format!("Inserted {c}x{r} table"));
        self.re_render_at_caret();
    }

    pub fn insert_graphics_line(&mut self, vertical: bool) {
        let area = self.selected_area();
        self.apply_m1_edit("Inserted graphics line", |doc, sel| {
            select::take_out(&area, doc, sel);
            let line = wp_core::native_graphics::LineSpec::new(vertical, (None, None), None, None, [0; 3]);
            doc.insert_graphics_line(&line);
        });
    }

    pub fn table_next_cell(&mut self) {
        let before_len = self.document().tokens().len();
        let moved = self.active_mut().document.table_move_next_cell(true);
        if moved {
            self.active_mut().selection_anchor = None;
            if self.document().tokens().len() != before_len {
                self.active_mut().dirty = true;
                self.set_status_message("Appended table row");
            }
            self.active_mut().preferred_x_wpu = None;
            self.note_activity();
            self.re_render_at_caret();
        }
    }

    pub fn table_prev_cell(&mut self) {
        if self.active_mut().document.table_move_prev_cell() {
            self.active_mut().selection_anchor = None;
            self.active_mut().preferred_x_wpu = None;
            self.note_activity();
            self.re_render_at_caret();
        }
    }

    pub fn table_insert_row(&mut self, above: bool) {
        if !self.document().is_in_table() {
            self.set_status_message("Cursor is not inside a table");
            return;
        }
        self.apply_m1_edit("Inserted table row", |doc, sel| {
            *sel = None;
            doc.insert_table_row(above);
        });
    }

    pub fn table_delete_row(&mut self) {
        if !self.document().is_in_table() {
            self.set_status_message("Cursor is not inside a table");
            return;
        }
        self.apply_m1_edit("Deleted table row", |doc, sel| {
            *sel = None;
            doc.delete_table_row();
        });
    }

    pub fn table_insert_col(&mut self, left: bool) {
        if !self.document().is_in_table() {
            self.set_status_message("Cursor is not inside a table");
            return;
        }
        self.apply_m1_edit("Inserted table column", |doc, sel| {
            *sel = None;
            doc.insert_table_col(left);
        });
    }

    pub fn table_delete_col(&mut self) {
        if !self.document().is_in_table() {
            self.set_status_message("Cursor is not inside a table");
            return;
        }
        self.apply_m1_edit("Deleted table column", |doc, sel| {
            *sel = None;
            doc.delete_table_col();
        });
    }

    pub fn table_merge_cells(&mut self) {
        let Some(ctx) = self.document().table_context_at_cursor() else {
            self.set_status_message("Cursor is not inside a table");
            return;
        };
        let r1 = ctx.row;
        let c1 = ctx.col + 1;
        let mut ok = false;
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            ok = doc.merge_table_cells(ctx.row, ctx.col, r1, c1);
        });
        if ok {
            self.active_mut().dirty = true;
            self.set_status_message("Merged adjacent table cells");
            self.re_render_at_caret();
        } else {
            self.set_status_message("Cannot merge cell at end of row");
        }
    }

    pub fn table_split_cell(&mut self, split_cols: usize, split_rows: usize) {
        if !self.document().is_in_table() {
            self.set_status_message("Cursor is not inside a table");
            return;
        }
        let mut ok = false;
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            ok = doc.split_table_cell(split_cols, split_rows);
        });
        if ok {
            self.active_mut().dirty = true;
            self.set_status_message("Split table cell");
            self.re_render_at_caret();
        } else {
            self.set_status_message("Cell cannot be split further");
        }
    }

    pub fn table_toggle_header_row(&mut self) {
        let Some(ctx) = self.document().table_context_at_cursor() else {
            self.set_status_message("Cursor is not inside a table");
            return;
        };
        let is_hdr = ctx.row == 0;
        self.apply_m1_edit(
            if is_hdr {
                "Marked repeating header row"
            } else {
                "Updated row header flag"
            },
            |doc, sel| {
                *sel = None;
                doc.set_table_row_header(is_hdr);
            },
        );
    }

    /// Formats at the cursor for the Table Format dialog.
    pub fn table_formats(&mut self) -> Option<crate::table_dialogs::TableFormats> {
        let doc = self.document();
        let formats = doc.table_cell_style(None, None).map(|cell| crate::table_dialogs::TableFormats {
            cell,
            column: doc.table_column_format(None).unwrap_or_default(),
            row: doc.table_row_format(None).unwrap_or_default(),
            table: wp_core::TableFormat::default(),
        });
        if formats.is_none() {
            self.set_status_message("Cursor is not inside a table");
        }
        formats
    }

    pub fn table_set_formats(&mut self, new: &crate::table_dialogs::TableFormats) {
        let Some(old) = self.table_formats() else { return };
        self.apply_m1_edit("Changed table format", |doc, sel| {
            *sel = None;
            if new.table != old.table {
                doc.set_table_format(&new.table);
            }
            if new.column != old.column {
                doc.set_table_column_format(None, &new.column);
            }
            if new.row != old.row {
                doc.set_table_row_format(None, &new.row);
            }
            if new.cell != old.cell {
                doc.set_table_cell_style(None, None, new.cell.clone());
            }
        });
    }

    pub fn table_set_borders_shading(
        &mut self,
        meta: wp_core::TableProMeta,
        cell_style: Option<wp_core::TableCellStyle>,
    ) {
        if !self.document().is_in_table() {
            self.set_status_message("Cursor is not inside a table");
            return;
        }
        self.apply_m1_edit("Updated table borders & shading", |doc, sel| {
            *sel = None;
            doc.set_table_pro_meta(meta);
            if let (Some(new), Some(mut style)) = (cell_style, doc.table_cell_style(None, None)) {
                (style.fill_rgb, style.shading_pct) = (new.fill_rgb, new.shading_pct);
                style.vert_align = new.vert_align;
                doc.set_table_cell_style(None, None, style);
            }
        });
    }

    pub fn table_set_formula(&mut self, formula: &str, num_format: wp_core::CellNumberFormat) {
        if !self.document().is_in_table() {
            self.set_status_message("Cursor is not inside a table");
            return;
        }
        self.apply_m1_edit("Applied table formula", |doc, sel| {
            *sel = None;
            doc.set_table_cell_formula(None, None, formula, num_format);
        });
    }

    pub fn insert_floating_cell(
        &mut self,
        name: &str,
        formula: &str,
        num_format: wp_core::CellNumberFormat,
    ) {
        let area = self.selected_area();
        self.apply_m1_edit(format!("Inserted floating cell '{name}'"), |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_floating_cell(name, formula, num_format);
        });
    }

    pub fn recalculate_tables(&mut self) {
        let mut rep = wp_core::RecalcReport::default();
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            rep = doc.recalculate_tables();
        });
        self.active_mut().dirty = true;
        self.set_status_message(format!(
            "Recalculated {} cells, {} floating cells ({} errors)",
            rep.cells_evaluated,
            rep.floating_cells_evaluated,
            rep.errors.len()
        ));
        self.re_render_at_caret();
    }

    #[cfg(test)]
    pub fn set_columns(&mut self, col_type: ColumnType, num_cols: u8, gutter_in: f64) {
        let n = num_cols.clamp(2, 16);
        let gutter_wpu = Wpu::from_inches(gutter_in.clamp(0.0, 2.0)).0;
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.insert_columns_define(col_type, n, gutter_wpu, None, 0x0001_0000);
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(format!("Defined {n} columns"));
        self.re_render_at_caret();
    }

    pub fn discontinue_columns(&mut self) {
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.insert_columns_off();
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message("Columns discontinued");
        self.re_render_at_caret();
    }

    pub fn active_tab_set_at_cursor(&self) -> TabSetDef {
        self.document().active_tab_set_at_cursor()
    }

    /// Font and size of the document where no code says otherwise.
    pub(crate) fn initial_font(&self) -> (String, u32) {
        let layout = &self.rendered().layout;
        (layout.initial_font_family.clone(), layout.initial_size_50pt)
    }

    /// Add a whole macro command to the macro being recorded.
    pub(crate) fn record_command(&mut self, command: String) {
        self.macro_recorder.record(RecordedAction::Command(command));
    }

    pub(crate) fn apply_m1_edit(&mut self, msg: impl Into<String>, f: impl FnOnce(&mut Document, &mut Option<usize>)) {
        self.edit_with_undo(f);
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(msg.into());
        self.re_render_at_caret();
    }

    pub fn insert_wp_char(&mut self, set: u8, char_num: u8) {
        let area = self.selected_area();
        self.apply_m1_edit(format!("Inserted WP char ({set},{char_num})"), |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_wp_char(set, char_num);
        });
    }

    pub fn insert_tab_set(&mut self, def: &TabSetDef) {
        let def = def.clone();
        self.apply_m1_edit("Updated Tab Set", |doc, sel| {
            *sel = None;
            doc.insert_tab_set(&def);
        });
    }

    pub fn insert_tab_action(&mut self, action: TabAction) {
        let area = self.selected_area();
        self.apply_m1_edit(action.reveal_label(), |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_tab_action(action);
        });
    }

    /// Ctrl+Tab does in WP 8.1 what the Tab key does outside a table.
    pub fn insert_tab_or_indent(&mut self) {
        self.insert_token(Token::Tab);
    }

    pub fn insert_hanging_indent(&mut self) {
        let area = self.selected_area();
        self.apply_m1_edit("Inserted Hanging Indent", |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_hanging_indent();
        });
    }

    pub fn insert_decimal_align_char(&mut self, ch: char) {
        self.apply_m1_edit(format!("Decimal align char: {ch}"), |doc, sel| {
            *sel = None;
            doc.insert_decimal_align_char(ch);
        });
    }

    pub fn insert_dot_leader(&mut self, ch: char, spaces: u8) {
        self.apply_m1_edit("Updated dot leader", |doc, sel| {
            *sel = None;
            doc.insert_dot_leader(ch, spaces);
        });
    }

    pub fn insert_hyphenation(&mut self, enabled: bool) {
        let label = if enabled { "Hyphenation On" } else { "Hyphenation Off" };
        self.apply_m1_edit(label, |doc, sel| {
            *sel = None;
            doc.insert_hyphenation(enabled);
        });
    }

    pub fn insert_hzone(&mut self, left_pct: u8, right_pct: u8) {
        self.apply_m1_edit(format!("H-Zone: {left_pct}% / {right_pct}%"), |doc, sel| {
            *sel = None;
            doc.insert_hzone(left_pct, right_pct);
        });
    }

    pub fn insert_soft_hyphen(&mut self) {
        let area = self.selected_area();
        self.apply_m1_edit("Inserted Soft Hyphen", |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_soft_hyphen();
        });
    }

    /// Other Codes > Thousands Separator.
    pub fn insert_thousands_separator(&mut self, ch: char) {
        let area = self.selected_area();
        self.apply_m1_edit(format!("Thousands separator: {ch}"), |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_thousands_separator(ch);
        });
    }

    /// Other Codes > Left [Hd Left Tab]: a left tab that stays one when the tab stops change.
    pub fn insert_hard_left_tab(&mut self) {
        let area = self.selected_area();
        self.apply_m1_edit("Hd Left Tab", |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_hard_left_tab();
        });
    }

    pub fn insert_hard_hyphen(&mut self) {
        let area = self.selected_area();
        self.apply_m1_edit("Inserted Hyphen", |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_hard_hyphen();
        });
    }

    pub fn insert_hyphenation_soft_return(&mut self) {
        let area = self.selected_area();
        self.apply_m1_edit("Inserted Hyph SRt", |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_hyphenation_soft_return();
        });
    }

    pub fn insert_cancel_hyphenation(&mut self) {
        let area = self.selected_area();
        self.apply_m1_edit("Inserted Cancel Hyph", |doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_cancel_hyphenation();
        });
    }

    pub fn insert_widow_orphan(&mut self, enabled: bool) {
        let label = if enabled { "Widow/Orphan On" } else { "Widow/Orphan Off" };
        self.apply_m1_edit(label, |doc, sel| {
            *sel = None;
            doc.insert_widow_orphan(enabled);
        });
    }

    pub fn insert_cond_eop(&mut self, lines: u8) {
        self.apply_m1_edit(format!("Conditional EOP: {lines} lines"), |doc, sel| {
            *sel = None;
            doc.insert_cond_eop(lines);
        });
    }

    pub fn insert_block_protect(&mut self, on: bool) {
        let label = if on { "Block Protect On" } else { "Block Protect Off" };
        self.apply_m1_edit(label, |doc, sel| {
            *sel = None;
            doc.insert_block_protect(on);
        });
    }

    pub fn insert_center_page(&mut self, mode: CenterPageMode) {
        self.apply_m1_edit(mode.reveal_label(), |doc, sel| {
            *sel = None;
            doc.insert_center_page(mode);
        });
    }

    pub fn insert_advance(&mut self, kind: AdvanceKind, amount_wpu: i32) {
        self.apply_m1_edit(format!("Advance {} {amount_wpu} WPU", kind.reveal_short()), |doc, sel| {
            *sel = None;
            doc.insert_advance(kind, amount_wpu);
        });
    }

    pub fn insert_delay_codes(&mut self, pages: u16, deferred: &[Token]) {
        let deferred = deferred.to_vec();
        self.apply_m1_edit(format!("Delayed codes ({pages} pg)"), |doc, sel| {
            *sel = None;
            doc.insert_delay_codes(pages, &deferred);
        });
    }

    pub fn insert_footnote(&mut self, body_text: &str) {
        let toks = wp_core::text_with_numbers(body_text);
        self.apply_m1_edit("Inserted Footnote", move |doc, sel| {
            *sel = None;
            doc.insert_footnote(&toks);
        });
    }

    pub fn insert_endnote(&mut self, body_text: &str) {
        let toks = wp_core::text_with_numbers(body_text);
        self.apply_m1_edit("Inserted Endnote", move |doc, sel| {
            *sel = None;
            doc.insert_endnote(&toks);
        });
    }

    #[allow(dead_code)]
    pub fn edit_note_subdoc(&mut self, pid: u16, body_text: &str) -> bool {
        let toks = wp_core::text_with_numbers(body_text);
        let (ok, _) = self.edit_with_undo(|doc, _| doc.edit_note_subdoc(pid, &toks));
        if ok {
            self.active_mut().dirty = true;
            self.active_mut().preferred_x_wpu = None;
            self.note_activity();
            self.set_status_message("Updated note text");
            self.re_render();
        }
        ok
    }

    pub fn insert_endnote_placement(&mut self, restart_numbering: bool) {
        self.apply_m1_edit("Inserted Endnote Placement", move |doc, sel| {
            *sel = None;
            doc.insert_endnote_placement(restart_numbering);
        });
    }

    pub fn insert_watermark(
        &mut self,
        kind: WatermarkKind,
        occurrence: HeaderFooterOccurrence,
        text: &str,
        shading_pct: Option<u8>,
    ) {
        let lbl = match kind {
            WatermarkKind::WatermarkA => "Watermark A",
            WatermarkKind::WatermarkB => "Watermark B",
        };
        let toks = wp_core::text_with_numbers(text);
        self.apply_m1_edit(format!("Inserted {lbl}"), move |doc, sel| {
            *sel = None;
            doc.insert_watermark(kind, occurrence, &toks, shading_pct);
        });
    }

    pub fn discontinue_watermark(&mut self, kind: WatermarkKind) {
        let lbl = match kind {
            WatermarkKind::WatermarkA => "Watermark A",
            WatermarkKind::WatermarkB => "Watermark B",
        };
        self.apply_m1_edit(format!("Discontinued {lbl}"), move |doc, sel| {
            *sel = None;
            doc.discontinue_watermark(kind);
        });
    }

    pub fn insert_comment(&mut self, text: &str) {
        let toks = wp_core::text_with_numbers(text);
        self.apply_m1_edit("Inserted Comment", move |doc, sel| {
            *sel = None;
            doc.insert_comment(&toks);
        });
    }

    pub fn convert_comment_to_text(&mut self, tok_idx: usize) -> bool {
        let (ok, _) = self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.convert_comment_to_text(tok_idx)
        });
        if ok {
            self.active_mut().dirty = true;
            self.active_mut().preferred_x_wpu = None;
            self.note_activity();
            self.set_status_message("Converted Comment to Text");
            self.re_render_at_caret();
        }
        ok
    }

    pub fn insert_bookmark(&mut self, name: &str) {
        let sel_range = self.normalized_selection();
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        self.apply_m1_edit(format!("Inserted Bookmark: {name}"), move |doc, sel| {
            if let Some((lo, hi)) = sel_range {
                doc.insert_selected_bookmark(&name, lo, hi);
            } else {
                doc.insert_bookmark(&name);
            }
            *sel = None;
        });
    }

    pub fn delete_bookmark(&mut self, name: &str) -> bool {
        let (ok, _) = self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.delete_bookmark(name)
        });
        if ok {
            self.active_mut().dirty = true;
            self.note_activity();
            self.set_status_message(format!("Deleted Bookmark: {name}"));
            self.re_render();
        }
        ok
    }

    pub fn goto_bookmark(&mut self, name: &str) -> bool {
        let pos = self.active().document.find_bookmark(name);
        if let Some(p) = pos {
            let s = self.active_mut();
            s.selection_anchor = None;
            s.document.set_cursor(p);
            s.preferred_x_wpu = None;
            self.note_activity();
            self.set_status_message(format!("Bookmark: {name}"));
            self.re_render_at_caret();
            true
        } else {
            self.set_status_message(format!("Bookmark not found: {name}"));
            false
        }
    }

    pub fn set_quickmark(&mut self) {
        self.apply_m1_edit("QuickMark set", |doc, sel| {
            *sel = None;
            doc.set_quickmark();
        });
    }

    pub fn find_quickmark(&mut self) -> bool {
        let pos = self.active().document.find_quickmark();
        if let Some(p) = pos {
            let s = self.active_mut();
            s.selection_anchor = None;
            s.document.set_cursor(p);
            s.preferred_x_wpu = None;
            self.note_activity();
            self.set_status_message("Moved to QuickMark");
            self.re_render_at_caret();
            true
        } else {
            self.set_status_message("No QuickMark set");
            false
        }
    }

    pub fn insert_or_apply_hyperlink(&mut self, def: &HyperlinkDef, label: &str) {
        let pieces = self.selected_pieces();
        let def = def.clone();
        let label = label.to_string();
        self.apply_m1_edit("Inserted Hyperlink", move |doc, sel| {
            if let Some(pieces) = pieces {
                for (lo, hi) in pieces {
                    doc.apply_hyperlink_to_range(&def, lo, hi);
                }
            } else {
                let text = if label.is_empty() {
                    if !def.target.is_empty() {
                        def.target.as_str()
                    } else {
                        def.bookmark.as_str()
                    }
                } else {
                    label.as_str()
                };
                doc.insert_hyperlink(&def, text);
            }
            *sel = None;
        });
    }

    pub fn remove_hyperlink_at_cursor(&mut self) -> bool {
        let pos = self.active().document.cursor();
        let (ok, _) = self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.remove_hyperlink_at(pos)
        });
        if ok {
            self.active_mut().dirty = true;
            self.note_activity();
            self.set_status_message("Removed Hyperlink");
            self.re_render();
        }
        ok
    }

    pub fn insert_outline_item(&mut self, level: u8, is_bullet: bool, marker: &str) {
        let marker = marker.to_string();
        self.apply_m1_edit(
            if is_bullet {
                format!("Inserted Bullet (L{level})")
            } else {
                format!("Inserted Outline Item (L{level})")
            },
            move |doc, sel| {
                *sel = None;
                if is_bullet {
                    doc.insert_bullet_item(level);
                } else {
                    doc.insert_outline_item(level, false, &marker);
                }
            },
        );
    }

    pub fn promote_outline(&mut self) -> bool {
        let (ok, _) = self.edit_with_undo(|doc, _| doc.promote_outline_at_cursor());
        if ok {
            self.active_mut().dirty = true;
            self.note_activity();
            self.set_status_message("Promoted Outline item");
            self.re_render();
        }
        ok
    }

    pub fn demote_outline(&mut self) -> bool {
        let (ok, _) = self.edit_with_undo(|doc, _| doc.demote_outline_at_cursor());
        if ok {
            self.active_mut().dirty = true;
            self.note_activity();
            self.set_status_message("Demoted Outline item");
            self.re_render();
        }
        ok
    }

    pub fn insert_counter_op(&mut self, name: &str, level: u8, action: CounterAction) {
        let name = name.to_string();
        self.apply_m1_edit(format!("Counter {name} L{level}"), move |doc, sel| {
            *sel = None;
            doc.insert_counter_op(&name, level, action);
        });
    }

    pub fn insert_index_mark(&mut self, heading: &str, subheading: &str) {
        let h = heading.to_string();
        let s = subheading.to_string();
        self.apply_m1_edit(format!("Marked Index: {h}"), move |doc, sel| {
            *sel = None;
            doc.insert_index_mark(&h, &s);
        });
    }

    pub fn insert_toa_short(&mut self, short_form: &str) {
        let sf = short_form.to_string();
        self.apply_m1_edit(format!("Marked TOA Short: {sf}"), move |doc, sel| {
            *sel = None;
            doc.insert_toa_short(&sf);
        });
    }

    pub fn insert_cross_ref_target(&mut self, name: &str) {
        let name = name.to_string();
        self.apply_m1_edit(format!("Cross-Ref Target: {name}"), move |doc, sel| {
            *sel = None;
            doc.insert_cross_ref_target(&name);
        });
    }

    pub fn insert_cross_ref(&mut self, kind: &CrossRefKind, target: &str) {
        let kind = kind.clone();
        let target = target.to_string();
        self.apply_m1_edit(format!("Cross-Ref: {target}"), move |doc, sel| {
            *sel = None;
            doc.insert_cross_ref(&kind, &target);
        });
    }

    #[cfg(test)]
    pub fn insert_def_toc(&mut self, def: &DefToc) {
        let def = def.clone();
        self.apply_m1_edit("Inserted TOC Definition", move |doc, sel| {
            *sel = None;
            doc.insert_def_toc(&def);
        });
    }

    #[cfg(test)]
    pub fn generate_all(&mut self) -> GenerateReport {
        self.generate_document_now().0
    }

    pub fn insert_subdoc_link(&mut self, path: &str) {
        let path = path.to_string();
        self.apply_m1_edit(format!("Subdocument link: {path}"), move |doc, sel| {
            *sel = None;
            doc.insert_subdoc_link(&path);
        });
    }

    pub fn compare_with_file(
        &mut self,
        original_path: &Path,
        opts: CompareOptions,
    ) -> Result<CompareSummary, String> {
        let bytes = fs::read(original_path)
            .map_err(|e| format!("Failed to read {}: {e}", original_path.display()))?;
        let orig = Document::from_wpd_bytes(&bytes)
            .map_err(|e| format!("Failed to parse {}: {e}", original_path.display()))?;
        let (marked, summary) = compare_documents(&orig, self.document(), opts);
        let new_prefix = marked.wpd_prefix().cloned();
        let new_body = marked.tokens().to_vec();
        let _ = self.edit_with_undo(|doc, sel| {
            *sel = None;
            if let Some(p) = new_prefix {
                doc.replace_wpd_prefix_and_body(p, new_body);
            } else {
                doc.replace_body_tokens_preserving_prefix(new_body);
            }
        });
        let s = self.active_mut();
        s.dirty = true;
        s.preferred_x_wpu = None;
        s.layout_cache.invalidate();
        self.note_activity();
        self.set_status_message(format!(
            "Compare: +{} ins, -{} del, {} moved",
            summary.insertions, summary.deletions, summary.moved_blocks
        ));
        self.re_render_at_caret();
        Ok(summary)
    }

    pub fn remove_compare_markings(&mut self, mode: RemoveMarkingsMode) {
        self.apply_m1_edit("Removed compare markings", move |doc, sel| {
            *sel = None;
            remove_compare_markings(doc, mode);
        });
    }

    fn style_target_range(&self) -> (usize, usize) {
        if let Some((lo, hi)) = self.normalized_selection() {
            (lo, hi)
        } else {
            let doc = &self.active().document;
            doc.line_token_bounds(doc.cursor())
        }
    }

    pub fn apply_builtin_heading(&mut self, level: u8) {
        let pieces = self.selected_pieces().unwrap_or_else(|| vec![self.style_target_range()]);
        self.edit_with_undo(|doc, sel| {
            let shift = doc.ensure_initial_codes();
            let pid = doc.ensure_builtin_heading_style(level);
            for (lo, hi) in pieces {
                doc.apply_style_to_range(pid, lo + shift, hi + shift);
            }
            doc.enter_paragraph_style();
            *sel = None;
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(format!("Applied Heading {}", level.clamp(1, 5)));
        self.re_render_at_caret();
    }

    /// `<None>` of the Style List: the paragraphs of the selection or cursor lose their style.
    pub fn take_paragraph_style(&mut self) {
        let (lo, hi) = self.style_target_range();
        self.apply_m1_edit("Style: <None>", |doc, sel| {
            doc.remove_paragraph_styles(lo, hi);
            *sel = None;
        });
    }

    pub fn apply_style(&mut self, pid: u16) -> bool {
        let Some(def) = self
            .active()
            .document
            .styles()
            .into_iter()
            .find(|s| s.pid == pid)
        else {
            return false;
        };
        let pieces = self.selected_pieces();
        let para_range = self.style_target_range();
        let (ok, _) = self.edit_with_undo(|doc, sel| {
            let applied = if def.kind == StyleKind::Open {
                doc.insert_open_style(pid)
            } else {
                let usual = if def.kind == StyleKind::Character { (doc.cursor(), doc.cursor()) } else { para_range };
                let mut applied = false;
                for (lo, hi) in pieces.unwrap_or_else(|| vec![usual]) {
                    applied |= doc.apply_style_to_range(pid, lo, hi);
                }
                doc.enter_paragraph_style();
                applied
            };
            if applied {
                *sel = None;
            }
            applied
        });
        if ok {
            self.active_mut().dirty = true;
            self.active_mut().preferred_x_wpu = None;
            self.note_activity();
            self.set_status_message(format!("Applied style {}", def.name));
            self.re_render_at_caret();
        }
        ok
    }

    #[cfg(test)]
    pub fn create_and_apply_style(
        &mut self,
        name: &str,
        kind: StyleKind,
        bold: bool,
        italic: bool,
        underline: bool,
        just: Option<Justification>,
    ) -> u16 {
        let mut on_tokens = Vec::new();
        if let Some(j) = just {
            on_tokens.push(Token::RawVariable(RawVariableFunction::justification(
                j.to_wpd_code(),
            )));
        }
        if bold {
            on_tokens.push(Token::AttrOn(Attribute::Bold));
        }
        if italic {
            on_tokens.push(Token::AttrOn(Attribute::Italic));
        }
        if underline {
            on_tokens.push(Token::AttrOn(Attribute::Underline));
        }
        let clean_name = if name.trim().is_empty() {
            "Custom Style"
        } else {
            name.trim()
        };
        let char_sel = self.normalized_selection();
        let para_range = self.style_target_range();
        let (pid, _) = self.edit_with_undo(|doc, sel| {
            let shift = doc.ensure_initial_codes();
            let pid = doc.create_style(clean_name, kind, &on_tokens, &[]);
            if kind == StyleKind::Open {
                doc.insert_open_style(pid);
            } else {
                let moved = |(lo, hi)| (lo + shift, hi + shift);
                let (lo, hi) = if kind == StyleKind::Character {
                    char_sel.map_or((doc.cursor(), doc.cursor()), moved)
                } else {
                    moved(para_range)
                };
                doc.apply_style_to_range(pid, lo, hi);
                doc.enter_paragraph_style();
            }
            *sel = None;
            pid
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(format!("Created style {clean_name}"));
        self.re_render_at_caret();
        pid
    }

    pub fn copy(&mut self) -> Option<String> {
        self.take_selection(false, wp_core::CellCopy::Selection)
    }

    pub fn cut(&mut self) -> Option<String> {
        self.take_selection(true, wp_core::CellCopy::Selection)
    }

    pub fn paste(&mut self, os_text: &str) {
        let normalized = os_text.replace("\r\n", "\n").replace('\r', "\n");
        let plain_only = std::mem::take(&mut self.paste_plain_next);
        let rich = self
            .internal_clipboard
            .as_ref()
            .filter(|(plain, ..)| plain == &normalized && !plain_only)
            .map(|(_, toks, prefix)| (toks.clone(), prefix.clone()));

        let shaped = self.internal_clipboard.as_ref().is_some_and(|(plain, ..)| plain == &normalized);
        if shaped && !plain_only && self.paste_shape() {
            return;
        }
        if rich.is_none() && normalized.is_empty() {
            return;
        }
        let area = self.selected_area();
        self.edit_with_undo(|doc, sel| {
            select::take_out(&area, doc, sel);
            let start = doc.cursor();
            if let Some((copied, prefix)) = rich {
                doc.insert_copied_from(prefix.as_ref(), &copied);
            } else {
                doc.insert_str(&normalized);
            }
            wp_core::space_pasted_words(doc, start);
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    /// Edit > Append: add the selection to what the clipboard holds. Returns the whole text for
    /// the system clipboard.
    pub fn append_to_clipboard(&mut self) -> Option<String> {
        let area = self.selected_area()?;
        let select::Copied { plain, codes: added, .. } = self.copy_area(&area, CellCopy::Selection)?;
        let prefix = self.document().wpd_prefix().cloned();
        let (text, tokens) = match self.internal_clipboard.take() {
            Some((old_plain, old, old_prefix)) => {
                let old_tokens = old.tokens();
                let refers = old_tokens.iter().any(|t| {
                    matches!(t, Token::RawVariable(v) if v.prefix_ids().iter().any(|&p| p != 0))
                });
                let same_packets = match (&prefix, &old_prefix) {
                    (Some(now), Some(then)) => now.holds_packets_of(then, &old_tokens),
                    _ => false,
                };
                // Codes that point into another document's packets cannot be joined with this
                // one's: their text is kept, without them.
                let kept: Vec<Token> = if !refers || same_packets {
                    old_tokens
                } else {
                    old_plain
                        .chars()
                        .map(|c| match c {
                            '\n' => Token::HardReturn,
                            '\t' => Token::Tab,
                            other => Token::Char(other),
                        })
                        .collect()
                };
                let all: CopiedText = kept.into_iter().chain(added.tokens()).collect();
                (old_plain + &plain, all)
            }
            None => (plain, added),
        };
        self.internal_clipboard = Some((text.clone(), tokens, prefix));
        self.clip_shape = None;
        self.set_status_message("Appended selection to the clipboard");
        Some(text)
    }

    /// Edit > Paste Special, unformatted text: the next paste takes the text without its codes.
    pub fn paste_unformatted_next(&mut self) {
        self.paste_plain_next = true;
    }

    /// The paste that Paste Special asked for did not come (the clipboard was empty): the
    /// setting does not wait for a later paste.
    pub fn forget_unformatted_paste(&mut self) {
        self.paste_plain_next = false;
    }

    /// Whether F8's select mode is on.
    pub fn select_mode(&self) -> bool {
        self.select_mode
    }

    /// Select mode: a typed character extends the selection through the next place that
    /// character stands at, Enter through the next hard return, as in WP 8.1. Returns `false`
    /// when there is none after the cursor.
    pub fn extend_selection_through(&mut self, ch: char) -> bool {
        let doc = self.document();
        let (from, len) = (doc.cursor(), doc.tokens().len());
        let hit = |t: &Token| match ch {
            '\n' => t.is_paragraph_end(),
            ' ' => matches!(&*t.typed(), Token::Char(' ') | Token::HardSpace),
            _ => *t == Token::Char(ch),
        };
        let Some(at) = (from..len).find(|&i| hit(&doc.tokens()[i])) else { return false };
        let s = self.active_mut();
        if s.selection_anchor.is_none() {
            s.selection_anchor = Some(from);
        }
        s.document.set_cursor(at + 1);
        s.preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
        true
    }

    /// Use the number of items of the preferences for the documents that are open.
    pub fn limit_undo(&mut self) {
        let most = self.preferences.file_menu.undo_items as usize;
        self.sessions.iter_mut().for_each(|s| s.undo_log.set_max_entries(most));
    }

    /// The edits that can be undone and redone, each named after what it did; the next one to
    /// undo or redo comes first.
    pub fn undo_history(&self) -> (Vec<&'static str>, Vec<&'static str>) {
        fn name(e: &wp_core::UndoEntry) -> &'static str {
            let ins = e.token_patches.iter().flat_map(|p| p.inserted.iter());
            let del = e.token_patches.iter().flat_map(|p| p.removed.iter());
            let is_text = |t: &Token| matches!(t, Token::Char(_));
            let (ins_n, ins_codes) = ins.fold((0, 0), |(n, c), t| (n + 1, c + usize::from(!is_text(&t))));
            let del_n = del.count();
            match (ins_n, del_n) {
                (0, 0) => "Page Format",
                (0, _) => "Delete",
                (_, 0) if ins_codes == 0 => "Type",
                (_, 0) => "Insert Code",
                _ if ins_codes == 0 => "Replace",
                _ => "Format",
            }
        }
        let log = &self.active().undo_log;
        (log.undo_entries().map(name).collect(), log.redo_entries().map(name).collect())
    }

    /// Undo (or redo) the `count` latest entries of the history.
    pub fn undo_many(&mut self, count: usize, redo: bool) -> usize {
        (0..count)
            .take_while(|_| if redo { self.redo() } else { self.undo() })
            .count()
    }

    /// Edit > Repeat Next Action: the next typing, deleting or cursor key counts `times` times.
    pub fn set_repeat_next(&mut self, times: u32) {
        self.repeat_next = Some(times.clamp(1, 10_000));
        self.set_status_message(format!("Repeat next action {times} times"));
    }

    /// How often to carry out `action`, which is about to happen once. Any action uses up a
    /// pending Repeat; commands that open a dialog are carried out once, as in WP 8.1.
    pub fn take_repeat_for(&mut self, action: &crate::canvas::UiAction) -> u32 {
        use crate::canvas::UiAction as A;
        use crate::edit_actions::EditAction as E;
        // The text of the clipboard comes later, as an action of its own.
        if matches!(action, A::RequestPaste | A::SyncChrome) {
            return 1;
        }
        let Some(times) = self.repeat_next.take() else {
            return 1;
        };
        let repeats = matches!(
            action,
            A::InsertText(_)
                | A::InsertHardReturn
                | A::InsertTab
                | A::InsertTabAction(_)
                | A::InsertHardSpace
                | A::InsertHardPage
                | A::DeleteBackward
                | A::DeleteForward
                | A::MoveLeft(_)
                | A::MoveRight(_)
                | A::MoveWordLeft(_)
                | A::MoveWordRight(_)
                | A::MoveUp(_)
                | A::MoveDown(_)
                | A::MovePageUp(_)
                | A::MovePageDown(_)
                | A::Undo
                | A::Redo
                | A::PasteText(_)
                | A::InsertDateText
                | A::ToggleAttr(_)
                | A::InsertTabOrIndent
                | A::InsertHangingIndent
                | A::InsertSoftHyphen
                | A::InsertNumber(_)
                | A::InsertFilename(_)
                | A::InsertGraphicsLine(_)
                | A::InsertJustification(_)
                | A::InsertOutlineItem { .. }
                | A::PromoteOutline
                | A::DemoteOutline
                | A::TableNextCell
                | A::TablePrevCell
                | A::TableInsertRow
                | A::TableDeleteRow
                | A::TableInsertCol
                | A::TableDeleteCol
                | A::NextPage
                | A::PrevPage
                | A::MoveLineStart(_)
                | A::MoveLineEnd(_)
                | A::Edit(E::FontSizeBy(_) | E::FindWord { .. } | E::FindHyperlink { .. })
        );
        if repeats {
            times
        } else {
            1
        }
    }

    pub fn undo(&mut self) -> bool {
        let s = self.active_mut();
        if !s.undo_log.undo(&mut s.document, &mut s.selection_anchor) {
            return false;
        }
        s.dirty = true;
        s.preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message("Undo");
        self.re_render_at_caret();
        true
    }

    pub fn redo(&mut self) -> bool {
        let s = self.active_mut();
        if !s.undo_log.redo(&mut s.document, &mut s.selection_anchor) {
            return false;
        }
        s.dirty = true;
        s.preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message("Redo");
        self.re_render_at_caret();
        true
    }

    fn prepare_cursor_move(&mut self, extend: bool) {
        let extend = extend || self.select_mode;
        let s = self.active_mut();
        if extend {
            if s.selection_anchor.is_none() {
                s.selection_anchor = Some(s.document.cursor());
            }
        } else {
            s.selection_anchor = None;
        }
    }

    fn finish_cursor_move(&mut self, clear_pref_x: bool) {
        let s = self.active_mut();
        if s.selection_anchor == Some(s.document.cursor()) {
            s.selection_anchor = None;
        }
        if clear_pref_x {
            s.preferred_x_wpu = None;
        }
        self.note_activity();
        self.pending = true;
        if !self.defer {
            self.flush_render();
        }
    }

    pub fn move_left(&mut self, extend: bool) {
        if !extend && !self.select_mode {
            if let Some((lo, _)) = self.normalized_selection() {
                let s = self.active_mut();
                s.selection_anchor = None;
                s.document.set_cursor(lo);
                self.finish_cursor_move(true);
                return;
            }
        }
        self.prepare_cursor_move(extend);
        if !((extend || self.select_mode) && self.extend_by_cell(false)) {
            self.move_one_place(false);
        }
        self.finish_cursor_move(true);
    }

    pub fn move_right(&mut self, extend: bool) {
        if !extend && !self.select_mode {
            if let Some((_, hi)) = self.normalized_selection() {
                let s = self.active_mut();
                s.selection_anchor = None;
                s.document.set_cursor(hi);
                self.finish_cursor_move(true);
                return;
            }
        }
        self.prepare_cursor_move(extend);
        if !((extend || self.select_mode) && self.extend_by_cell(true)) {
            self.move_one_place(true);
        }
        self.finish_cursor_move(true);
    }

    /// A code is a place for the cursor only while Reveal Codes is open, as in WP 8.1.
    fn move_one_place(&mut self, forward: bool) {
        let s = self.active_mut();
        match (s.show_reveal_codes, forward) {
            (false, _) => wp_core::move_by_character(&mut s.document, forward),
            (true, true) => _ = s.document.move_cursor_right(),
            (true, false) => _ = s.document.move_cursor_left(),
        }
    }

    pub fn move_word_left(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        self.active_mut().document.move_cursor_word_left();
        self.finish_cursor_move(true);
    }

    pub fn move_word_right(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        self.active_mut().document.move_cursor_word_right();
        self.finish_cursor_move(true);
    }

    pub fn move_line_start(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        let start = {
            let doc = &self.active().document;
            self.rendered()
                .document_layout
                .visual_line_bounds(doc.cursor(), doc.min_cursor())
                .0
        };
        self.active_mut().document.set_cursor(start);
        self.finish_cursor_move(true);
    }

    pub fn move_line_end(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        let end = {
            let doc = &self.active().document;
            self.rendered()
                .document_layout
                .visual_line_bounds(doc.cursor(), doc.min_cursor())
                .1
        };
        self.active_mut().document.set_cursor(end);
        self.finish_cursor_move(true);
    }

    pub fn move_doc_start(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        self.active_mut().document.move_cursor_doc_start();
        self.finish_cursor_move(true);
    }

    pub fn move_doc_end(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        self.active_mut().document.move_cursor_doc_end();
        self.finish_cursor_move(true);
    }

    pub fn move_up(&mut self, extend: bool) {
        self.move_vertical(-1, extend);
    }

    pub fn move_down(&mut self, extend: bool) {
        self.move_vertical(1, extend);
    }

    pub fn move_page_up(&mut self, extend: bool) {
        let lines = self.visible_lines_estimate().max(1) as isize;
        self.move_vertical(-lines, extend);
    }

    pub fn move_page_down(&mut self, extend: bool) {
        let lines = self.visible_lines_estimate().max(1) as isize;
        self.move_vertical(lines, extend);
    }

    fn visible_lines_estimate(&self) -> usize {
        let rv = self.rendered();
        let doc_h = rv.split_y_px.max(24) as i32;
        let line_px = rv
            .scale
            .wpu_to_px(224, self.config.dpi)
            .max(12);
        (doc_h / line_px).max(1) as usize
    }

    fn move_vertical(&mut self, delta_lines: isize, extend: bool) {
        self.prepare_cursor_move(extend);
        let opts = PageRenderer::layout_options(&self.config);
        let moved = if self.on_page() {
            let (at, x) = (self.document().cursor(), self.active().preferred_x_wpu);
            let min = self.document().min_cursor();
            self.rendered().document_layout.move_cursor_vertical(at, delta_lines, x, min)
        } else {
            let s = &mut self.sessions[self.active_session];
            s.layout_cache.move_cursor_vertical(
                &s.document,
                self.renderer.catalog(),
                &opts,
                delta_lines,
                s.preferred_x_wpu,
            )
        };
        let s = self.active_mut();
        if let Some((new_tok, target_x)) = moved {
            s.preferred_x_wpu = Some(target_x);
            s.document.set_cursor(new_tok);
        } else if delta_lines < 0 {
            s.document.move_cursor_doc_start();
            s.preferred_x_wpu = None;
        } else if delta_lines > 0 {
            s.document.move_cursor_doc_end();
            s.preferred_x_wpu = None;
        }
        self.finish_cursor_move(false);
    }

    pub fn hit_test(&self, px_x: i32, px_y: i32) -> CanvasHit {
        self.rendered()
            .hit_test_point(px_x, px_y, self.active().document.min_cursor())
    }

    pub fn click_at(&mut self, px_x: i32, px_y: i32, clicks: i32, shift: bool) -> CanvasHit {
        if clicks == 0 && !shift && self.follow_click(px_x, px_y) {
            self.active_mut().selection_anchor = None;
        }
        let hit = self.hit_test(px_x, px_y);
        let shift = shift || (self.select_mode && clicks == 0);
        let token_index = match hit {
            CanvasHit::SplitDivider => return hit,
            CanvasHit::Document { token_index } | CanvasHit::RevealCodes { token_index } => {
                token_index
            }
        };
        let s = self.active_mut();
        let min = s.document.min_cursor();
        if clicks == 1 {
            let (ws, we) = s.document.word_bounds_at(token_index);
            s.selection_anchor = if ws != we { Some(ws) } else { None };
            s.document.set_cursor(we);
        } else if clicks >= 2 {
            let (ls, le) = s.document.line_token_bounds(token_index);
            s.selection_anchor = if ls != le { Some(ls) } else { None };
            s.document.set_cursor(le);
        } else if shift {
            if s.selection_anchor.is_none() {
                s.selection_anchor = Some(s.document.cursor());
            }
            s.document.set_cursor(token_index.max(min));
            if s.selection_anchor == Some(s.document.cursor()) {
                s.selection_anchor = None;
            }
        } else {
            s.selection_anchor = None;
            s.document.set_cursor(token_index.max(min));
        }
        s.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        hit
    }

    pub fn drag_select_to(&mut self, px_x: i32, px_y: i32, anchor: usize, in_reveal: bool) {
        let min = self.active().document.min_cursor();
        let target = if in_reveal {
            match self.rendered().hit_test_point(px_x, px_y, min) {
                CanvasHit::RevealCodes { token_index } | CanvasHit::Document { token_index } => {
                    token_index
                }
                CanvasHit::SplitDivider => return,
            }
        } else {
            self.rendered().hit_test_document_only(px_x, px_y, min)
        };
        let words = self.preferences.environment.select_whole_words;
        let (anchor, target) = if in_reveal || !words { (anchor, target) } else { self.whole_words(anchor, target) };
        let s = self.active_mut();
        let clamped_anchor = anchor.clamp(min, s.document.tokens().len());
        let clamped_target = target.clamp(min, s.document.tokens().len());
        s.selection_anchor = if clamped_anchor == clamped_target {
            None
        } else {
            Some(clamped_anchor)
        };
        s.document.set_cursor(clamped_target);
        s.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
    }

    pub fn set_reveal_codes_ratio_from_y(&mut self, px_y: i32) {
        let h = i64::from(self.config.height_px.max(1));
        let bottom = (h - i64::from(px_y)).max(0);
        let bps = ((bottom * 10_000 + h / 2) / h).clamp(1200, 7000) as u16;
        if self.active().reveal_codes_ratio_bps.abs_diff(bps) >= 20 {
            self.active_mut().reveal_codes_ratio_bps = bps;
            self.re_render();
        }
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32) {
        let w = width_px.max(1);
        let h = height_px.max(1);
        if self.config.width_px == w && self.config.height_px == h {
            return;
        }
        self.config.width_px = w;
        self.config.height_px = h;
        self.clamp_scroll();
        self.re_render();
    }

    pub fn scroll_metrics(&self) -> ScrollMetrics {
        let s = self.active();
        let rv = self.rendered();
        let viewport_w = self.config.width_px as i32;
        let viewport_h = rv.split_y_px as i32;
        if s.view() == ViewMode::FitPage {
            return ScrollMetrics {
                scroll_x: 0,
                max_x: 0,
                viewport_w,
                page_w: viewport_w,
                scroll_y: 0,
                max_y: 0,
                viewport_h,
                page_h: viewport_h,
            };
        }
        let page_w = rv.total_content_w_px;
        let page_h = rv.total_content_h_px;
        let max_x = (page_w - viewport_w).max(0);
        let max_y = (page_h - viewport_h).max(0);
        ScrollMetrics {
            scroll_x: s.scroll_x_px.clamp(0, max_x),
            max_x,
            viewport_w,
            page_w,
            scroll_y: s.scroll_y_px.clamp(0, max_y),
            max_y,
            viewport_h,
            page_h,
        }
    }

    fn clamp_scroll(&mut self) {
        let m = self.scroll_metrics();
        let s = self.active_mut();
        s.scroll_x_px = s.scroll_x_px.clamp(0, m.max_x);
        s.scroll_y_px = s.scroll_y_px.clamp(0, m.max_y);
    }

    pub fn scroll_by(&mut self, dx: i32, dy: i32) {
        if self.active().view() == ViewMode::FitPage {
            return;
        }
        let m = self.scroll_metrics();
        let s = self.active_mut();
        let nx = (s.scroll_x_px + dx).clamp(0, m.max_x);
        let ny = (s.scroll_y_px + dy).clamp(0, m.max_y);
        if nx != s.scroll_x_px || ny != s.scroll_y_px {
            s.scroll_x_px = nx;
            s.scroll_y_px = ny;
            self.re_render();
        }
    }

    pub fn set_scroll_x(&mut self, x: i32) {
        if self.active().view() == ViewMode::FitPage {
            return;
        }
        let m = self.scroll_metrics();
        let nx = x.clamp(0, m.max_x);
        if nx != self.active().scroll_x_px {
            self.active_mut().scroll_x_px = nx;
            self.re_render();
        }
    }

    pub fn set_scroll_y(&mut self, y: i32) {
        if self.active().view() == ViewMode::FitPage {
            return;
        }
        let m = self.scroll_metrics();
        let ny = y.clamp(0, m.max_y);
        if ny != self.active().scroll_y_px {
            self.active_mut().scroll_y_px = ny;
            self.re_render();
        }
    }

    pub fn toggle_reveal_codes(&mut self) {
        let next = !self.active().show_reveal_codes;
        self.active_mut().show_reveal_codes = next;
        self.macro_recorder
            .record(RecordedAction::RevealCodes(next));
        self.note_activity();
        self.clamp_scroll();
        self.re_render_at_caret();
    }

    /// View > Web Page changes the document, as in WP 8.1, and any other view but the whole page changes it back.
    pub fn set_view_mode(&mut self, mode: ViewMode) {
        let is_web = self.active().view() == ViewMode::WebPage;
        if is_web && mode == ViewMode::FitPage {
            return;
        }
        if is_web != (mode == ViewMode::WebPage) {
            self.leave_part();
            self.apply_m1_edit(if is_web { "Page view" } else { "Web Page" }, |doc, sel| {
                *sel = None;
                doc.set_web_page(!is_web);
            });
            self.active_mut().scroll_x_px = 0;
        }
        if mode == ViewMode::WebPage {
            return;
        }
        if self.active().view() != mode {
            let s = self.active_mut();
            s.view_mode = mode;
            if mode == ViewMode::FitPage {
                s.scroll_x_px = 0;
                s.scroll_y_px = 0;
            }
            self.clamp_scroll();
            self.re_render();
        }
    }

    /// Change what the window shows, for all documents.
    pub fn change_view(&mut self, change: impl FnOnce(&mut RenderConfig)) {
        change(&mut self.config);
        self.re_render();
    }

    pub(crate) fn active_document_mut(&mut self) -> &mut Document {
        &mut self.active_mut().document
    }

    pub fn toggle_margin_guides(&mut self) {
        let next = !self.active().show_margin_guides;
        self.active_mut().show_margin_guides = next;
        self.re_render();
    }

    /// The answer of the Guidelines dialog: Table, Margins, Columns and Headers/Footers.
    pub fn set_guidelines(&mut self, [table, margins, columns, header_footer]: [bool; 4], default: bool) {
        self.active_mut().show_margin_guides = margins;
        self.config.guides = wp_render::Guides { table, columns, header_footer };
        if default {
            let d = &mut self.preferences.display;
            (d.table_guides, d.show_margin_guides) = (table, margins);
            (d.column_guides, d.header_footer_guides) = (columns, header_footer);
            self.keep_preferences();
        }
        self.re_render();
    }

    /// The bars of View > Toolbars. They come back with the next start.
    pub fn set_toolbars(&mut self, names: Vec<String>) {
        if self.preferences.display.toolbars != names {
            self.preferences.display.toolbars = names;
            self.keep_preferences();
        }
    }

    pub(crate) fn keep_preferences(&mut self) {
        let path = self.prefs_path.clone().unwrap_or_else(Self::default_prefs_path);
        let status = self.status_message.take();
        match self.save_preferences_file(&path) {
            Ok(()) => self.status_message = status,
            Err(problem) => self.set_status_message(problem),
        }
    }

    pub fn toggle_show_comments(&mut self) {
        let next = !self.active().show_comments;
        self.active_mut().show_comments = next;
        self.re_render();
    }

    /// View > Show ¶: WP's marks for spaces, hard returns, tabs and indents.
    pub fn toggle_show_symbols(&mut self) {
        let next = !self.active().show_symbols;
        self.active_mut().show_symbols = next;
        self.re_render();
    }

    pub fn set_zoom_percent(&mut self, pct: u16) {
        let s = self.active_mut();
        s.view_mode = ViewMode::PageDirect;
        s.zoom_percent = pct.clamp(25, 400);
        self.clamp_scroll();
        self.re_render();
    }

    /// The choice the Zoom dialog starts with.
    pub fn zoom_choice(&self) -> ZoomChoice {
        let s = self.active();
        if s.view() == ViewMode::FitPage {
            ZoomChoice::FullPage
        } else {
            ZoomChoice::Percent(s.zoom_percent)
        }
    }

    /// The zoom at which the page (or the text between its margins) is as wide as the window.
    pub fn zoom_percent_for_width(&self, margins_only: bool) -> u16 {
        let (page_w, left, right) = self.active_page_margins_wpu();
        let wpu = if margins_only {
            (page_w - left - right).max(1200)
        } else {
            page_w
        };
        let at_100 = i64::from(Wpu(wpu).to_pixels(self.config.dpi).max(1));
        let room = i64::from(self.config.width_px.max(1));
        (room * 100 / at_100).clamp(25, 400) as u16
    }

    /// View > Zoom.
    pub fn apply_zoom_choice(&mut self, choice: ZoomChoice) {
        match choice {
            ZoomChoice::Percent(pct) => self.set_zoom_percent(pct),
            ZoomChoice::MarginWidth => {
                let pct = self.zoom_percent_for_width(true);
                self.set_zoom_percent(pct);
                // Bring the left margin to the window's edge.
                let (_, left, _) = self.active_page_margins_wpu();
                let x = i64::from(Wpu(left).to_pixels(self.config.dpi)) * i64::from(pct) / 100;
                self.set_scroll_x(x as i32);
            }
            ZoomChoice::PageWidth => {
                let pct = self.zoom_percent_for_width(false);
                self.set_zoom_percent(pct);
            }
            ZoomChoice::FullPage => self.set_view_mode(ViewMode::FitPage),
        }
    }

    pub fn set_left_margin_wpu(&mut self, wpu: i32) {
        let (page_w, _, _) = self.active_page_margins_wpu();
        let max_m = (page_w / 2 - 600).max(300);
        let clamped = wpu.clamp(300, max_m);
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.insert_margin(Token::MarginLeft(Wpu(clamped)));
        });
        self.macro_recorder.record(RecordedAction::Margin {
            side: 'l',
            inches: Wpu(clamped).to_inches(),
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(format!("Left Margin: {:.2}\"", Wpu(clamped).to_inches()));
        self.re_render_at_caret();
    }

    pub fn set_right_margin_wpu(&mut self, wpu: i32) {
        let (page_w, _, _) = self.active_page_margins_wpu();
        let max_m = (page_w / 2 - 600).max(300);
        let clamped = wpu.clamp(300, max_m);
        self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.insert_margin(Token::MarginRight(Wpu(clamped)));
        });
        self.macro_recorder.record(RecordedAction::Margin {
            side: 'r',
            inches: Wpu(clamped).to_inches(),
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(format!("Right Margin: {:.2}\"", Wpu(clamped).to_inches()));
        self.re_render_at_caret();
    }

    pub fn active_page_margins_wpu(&self) -> (i32, i32, i32) {
        let idx = self.current_page_index();
        let doc = &self.active().document;
        let (pw, mut ml, mut mr, page_start) =
            if let Some(pg) = self.rendered().document_layout.pages.get(idx) {
                let start = pg.lines.first().map(|l| l.start_token).unwrap_or(0);
                (pg.page_width_wpu, pg.margin_left_wpu, pg.margin_right_wpu, start)
            } else {
                let pg = doc.page();
                (pg.width.0, pg.margin_left.0, pg.margin_right.0, 0)
            };
        let tokens = doc.tokens();
        let end = doc.cursor().min(tokens.len());
        let lo = page_start.min(end);
        for tok in tokens.iter_range(lo..end) {
            match &*tok.typed() {
                Token::MarginLeft(w) => ml = w.0,
                Token::MarginRight(w) => mr = w.0,
                _ => {}
            }
        }
        (pw, ml, mr)
    }

    pub fn current_page_index(&self) -> usize {
        let dl = &self.rendered().document_layout;
        dl.cursor
            .map(|c| c.page_index)
            .unwrap_or(0)
            .min(dl.page_count().saturating_sub(1))
    }

    pub fn page_count(&self) -> usize {
        self.rendered().document_layout.page_count()
    }

    pub fn reset_view(&mut self) {
        let s = self.active_mut();
        s.view_mode = ViewMode::PageDirect;
        s.zoom_percent = 100;
        s.show_margin_guides = true;
        s.show_comments = true;
        s.reveal_codes_ratio_bps = 2800;
        s.scroll_x_px = 0;
        s.scroll_y_px = 0;
        s.page_index = None;
        self.mdi_mode = MdiMode::Maximized;
        self.re_render();
    }

    fn render_after_edit(&mut self) {
        self.pending = true;
        if self.defer {
            // Keep page positions in step with each edit; everything else waits for the frame.
            let opts = PageRenderer::layout_options(&self.config);
            if self.on_page() {
                return;
            }
            let s = &mut self.sessions[self.active_session];
            s.layout_cache.sync(&s.document, &opts);
        } else {
            self.flush_render();
        }
    }

    /// Draw after a command that edits, with the caret in view.
    fn re_render_at_caret(&mut self) {
        self.pending = true;
        self.flush_render();
    }

    /// Draw what typing and moves of the caret have changed since the last frame: once, with the caret in view.
    pub fn flush_render(&mut self) -> bool {
        if !std::mem::take(&mut self.pending) {
            return false;
        }
        if self.undo_group {
            self.re_render();
            return true;
        }
        self.sync_config_from_active();
        let mut moved = false;
        if self.active().view() == ViewMode::PageDirect {
            let caret = if self.on_page() {
                self.re_render();
                let at = self.rendered().cursor_screen_rect();
                at.map(|(_, y, _, h)| (y, y + h))
            } else {
                let s = &mut self.sessions[self.active_session];
                self.renderer.visible_layout(&s.document, &self.config, &mut s.layout_cache).1
            };
            let split = self.rendered().split_y_px as i32;
            if let (Some((top, bottom)), true) = (caret, split > 24) {
                let dy = if top < 8 { top - 8 } else { (bottom - (split - 8)).max(0) };
                let s = self.active_mut();
                let y = (s.scroll_y_px + dy).max(0);
                moved = y != s.scroll_y_px;
                s.scroll_y_px = y;
            }
        }
        self.re_render();
        if moved && self.active().scroll_y_px > self.scroll_metrics().max_y {
            self.clamp_scroll();
            self.re_render();
        }
        true
    }

    /// Lay out a few more pages after the ones in the window. `true` while there is more.
    pub fn layout_step(&mut self, pages: usize) -> bool {
        let index = self.page_session();
        let s = &mut self.sessions[index];
        s.layout_cache
            .advance(pages, &s.document, self.renderer.catalog())
    }

    /// Typed text or a move of the caret waits to be drawn.
    pub fn frame_pending(&self) -> bool {
        self.pending
    }

    /// Time since the last key or command.
    pub fn idle_for(&self) -> Duration {
        self.last_activity.elapsed()
    }

    /// Pages laid out so far for the active document, repeated ones included.
    #[cfg(test)]
    pub fn pages_laid_out(&self) -> usize {
        self.active().layout_cache.laid_out()
    }

    pub fn layout_complete(&self) -> bool {
        self.sessions[self.page_session()].layout_cache.is_complete()
    }

    pub fn re_render(&mut self) {
        self.pending = false;
        if self.undo_group {
            // The picture is made when the last edit is done; the places of pages are kept up.
            let opts = PageRenderer::layout_options(&self.config);
            let s = &mut self.sessions[self.active_session];
            return s.layout_cache.sync(&s.document, &opts);
        }
        self.sync_config_from_active();
        let sel = self.selection_pair();
        self.config.selection = sel;
        self.config.selection_shape = self.selection_shape();
        self.config.show_cursor =
            !self.suppress_cursor && self.has_focus && self.cursor_blink_on && sel.is_none();
        let part = if self.on_page() { self.layout_with_part() } else { None };
        let s = &mut self.sessions[self.active_session];
        let (dirty, failure) = match part {
            Some(layout) => {
                (self.renderer.render_layout_into(&s.document, &self.config, &layout, &mut self.rendered_opt), None)
            }
            None => render_or_notice(&self.renderer, s, &self.config, &mut self.rendered_opt),
        };
        if let Some(msg) = failure {
            self.set_status_message(msg);
        }
        // Only the first frame after a draw can be a move of what the window shows.
        let first = self.last_dirty_rect.is_none();
        self.record_dirty(dirty);
        let moved = self.rendered_opt.as_ref().and_then(|rv| rv.moved);
        self.frame_move = moved.filter(|_| first && failure.is_none());
    }

    #[cfg(test)]
    pub fn open_wpd_file(&mut self, path: &Path) -> Result<(), String> {
        let bytes = fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        let doc = Document::from_wpd_bytes(&bytes)
            .map_err(|e| format!("Failed to parse {}: {e}", path.display()))?;
        let s = self.active_mut();
        s.document = doc;
        s.file_path = Some(path.to_path_buf());
        s.lock_file(path);
        s.dirty = false;
        s.selection_anchor = None;
        s.preferred_x_wpu = None;
        s.undo_log.clear();
        s.layout_cache.invalidate();
        s.scroll_x_px = 0;
        s.scroll_y_px = 0;
        s.page_index = None;
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
        self.note_activity();
        self.re_render();
        Ok(())
    }

    #[cfg(test)]
    pub fn save_wpd_file(&mut self, path: &Path) -> Result<usize, String> {
        let bytes = self.active().document.to_wpd_bytes();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create directory {}: {e}", parent.display()))?;
            }
        }
        wp_core::atomic_write(path, &bytes)
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
        let s = self.active_mut();
        s.file_path = Some(path.to_path_buf());
        s.lock_file(path);
        s.dirty = false;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("document.wpd");
        self.set_status_message(format!("Saved {name} ({} bytes)", bytes.len()));
        Ok(bytes.len())
    }

    pub fn export_ps_file(&self, path: &Path, options: &ExportOptions) -> Result<usize, String> {
        let layout = self.renderer.layout_document_with_options(
            &self.active().document,
            &LayoutOptions {
                enable_kerning: self.config.enable_kerning,
                size_ratios: self.config.size_ratios,
                device: wp_core::OutputDevice::PostScriptPrinter,
                hide_highlight: !self.config.show_highlight,
                ..LayoutOptions::default()
            },
        );
        let fonts: Option<&dyn wp_core::FontEmbedProvider> =
            if options.font_embed_mode == FontEmbedMode::EmbedType1 {
                Some(self.renderer.catalog())
            } else {
                None
            };
        let bytes = wp_core::export_postscript_with_options(&layout, options, fonts)
            .map_err(|e| format!("Failed to export PostScript: {e}"))?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
            }
        }
        wp_core::atomic_write(path, &bytes)
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
        Ok(bytes.len())
    }

    pub fn export_pdf_file(&self, path: &Path, options: &ExportOptions) -> Result<usize, String> {
        let layout = self.renderer.layout_document_with_options(
            &self.active().document,
            &LayoutOptions {
                enable_kerning: self.config.enable_kerning,
                size_ratios: self.config.size_ratios,
                device: wp_core::OutputDevice::PostScriptPrinter,
                hide_highlight: !self.config.show_highlight,
                ..LayoutOptions::default()
            },
        );
        let fonts: Option<&dyn wp_core::FontEmbedProvider> =
            if options.font_embed_mode == FontEmbedMode::EmbedType1 {
                Some(self.renderer.catalog())
            } else {
                None
            };
        let bytes = wp_core::export_pdf_with_options(&layout, options, fonts)
            .map_err(|e| format!("Failed to export PDF: {e}"))?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
            }
        }
        wp_core::atomic_write(path, &bytes)
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
        Ok(bytes.len())
    }

    #[cfg(test)]
    pub fn insert_paper_size(&mut self, width: Wpu, height: Wpu) {
        self.edit_with_undo(|doc, _| {
            doc.insert_paper_size(width, height);
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.re_render();
    }

    // ---- Phase 5 M4: Preferences, Macros, Find/Replace, Case, Go To, Font, Summary ----

    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }

    pub fn set_preferences(&mut self, prefs: Preferences) {
        // The zoom and the view of a document change only with their preferences.
        let (old, new) = (&self.preferences.display, &prefs.display);
        let same_view = (old.default_view, old.default_zoom) == (new.default_view, new.default_zoom) && self.interactive;
        let (now_codes, now_symbols) = (new.show_reveal_codes_on_new, new.show_symbols);
        let (codes, symbols) = (old.show_reveal_codes_on_new != now_codes, old.show_symbols != now_symbols);
        self.preferences = prefs;
        self.renderer.spell_dictionary_mut().options = self.preferences.proofing.spell_options();
        Self::sync_quick_correct_from_prefs(&mut self.quick_correct, &self.preferences.proofing);
        self.config.apply_preferences(&self.preferences);
        let show_guides = self.config.show_margin_guides;
        let reveal_ratio_bps = self.config.reveal_codes_ratio_bps;
        let zoom_pct = self.config.zoom_percent;
        let view_mode = self.config.view_mode;
        let s = self.active_mut();
        s.show_margin_guides = show_guides;
        s.reveal_codes_ratio_bps = reveal_ratio_bps;
        if !same_view {
            s.zoom_percent = zoom_pct;
            s.view_mode = if view_mode == ViewMode::WebPage { ViewMode::PageDirect } else { view_mode };
        }
        if codes && s.part.is_none() {
            s.show_reveal_codes = now_codes;
        }
        if symbols {
            s.show_symbols = now_symbols;
        }
        self.note_activity();
        self.clamp_scroll();
        self.re_render();
    }

    // ---- Phase 9 M4: Multi-format I/O, Proofing, Merge, Envelopes, Labels, Sort, Native Print ----

    /// Open a document in any supported format (`.wpd`, OLE2, encrypted, WP 4.2/5.x, RTF, HTML, text).
    pub fn open_document_file(
        &mut self,
        path: &Path,
        in_new_tab: bool,
        password: Option<&str>,
    ) -> Result<usize, OpenDocError> {
        self.leave_part();
        let bytes = fs::read(path)
            .map_err(|e| OpenDocError::Message(format!("Failed to read {}: {e}", path.display())))?;
        let (mut doc, fmt) = wp_core::import_document(&bytes, None, Some(path), password).map_err(|e| {
            match e {
                wp_core::ConvertError::PasswordRequired(_) => {
                    OpenDocError::NeedPassword("This document is password-protected.".to_string())
                }
                wp_core::ConvertError::WrongPasswordOrUnsupportedEncryption { .. } => {
                    OpenDocError::NeedPassword("Incorrect password (or unsupported encryption).".to_string())
                }
                other => OpenDocError::Message(format!("Failed to open {}: {other}", path.display())),
            }
        })?;
        // As WP does. The file on disk keeps its old dates until the person saves.
        doc.refresh_dates(&DateTime::now());
        doc.refresh_styles();
        doc.refresh_filenames(&full_path_text(path));
        wp_core::note_subdocument_files(&mut doc, path.parent().unwrap_or(Path::new("")));
        // Linked spreadsheets are read only if the user chose so in Spreadsheet Link Options.
        if self.preferences.file_menu.links_on_open {
            let (_, problems) = wp_core::sheet_link::update_all(&mut doc, Some(path));
            if !problems.is_empty() {
                self.save_warning = Some(problems.join("\n"));
            }
        }
        // Only given after the import asked for one, so the file is protected.
        let file_password = password.map(str::to_string);
        let target_idx = if in_new_tab {
            let mut base_cfg = self.config;
            base_cfg.scroll_x_px = 0;
            base_cfg.scroll_y_px = 0;
            base_cfg.page_index = None;
            let mut session = DocumentSession::new(self.next_untitled_num, doc, &base_cfg);
            self.next_untitled_num += 1;
            session.file_path = Some(path.to_path_buf());
            session.disk_format = fmt;
            session.lock_file(path);
            session.password = file_password;
            self.sessions.push(session);
            self.active_session = self.sessions.len() - 1;
            self.active_session
        } else {
            self.drop_backup(self.active_session);
            let s = self.active_mut();
            s.document = doc;
            s.file_path = Some(path.to_path_buf());
            s.disk_format = fmt;
            s.lock_file(path);
            s.password = file_password;
            s.recovered = None;
            s.dirty = false;
            s.selection_anchor = None;
            s.preferred_x_wpu = None;
            s.undo_log.clear();
            s.layout_cache.invalidate();
            s.scroll_x_px = 0;
            s.scroll_y_px = 0;
            s.page_index = None;
            self.active_session
        };
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
        self.set_status_message(format!("Opened {} ({})", path.display(), fmt.display_name()));
        self.note_activity();
        self.re_render();
        release_freed_memory();
        Ok(target_idx)
    }

    /// What has to be asked before "Save" may write the active document to its own file.
    pub fn save_need(&self) -> SaveNeed {
        use wp_core::DocumentFormat as F;
        let s = self.active();
        if s.file_path.is_none() || s.file_lock.is_read_only() {
            return SaveNeed::FileName;
        }
        match s.disk_format {
            F::Wpd68 => SaveNeed::Nothing,
            F::WpdEncrypted if s.password.is_some() => SaveNeed::Nothing,
            other => SaveNeed::Format(other),
        }
    }

    /// "Save": write the active document back to its own file, in the format that file has
    /// unless `format` names another one. A password-protected document stays protected.
    pub fn save_in_place(
        &mut self,
        format: Option<wp_core::DocumentFormat>,
    ) -> Result<usize, String> {
        let s = self.active();
        let Some(path) = s.file_path.clone() else {
            return Err("The document has no file name".to_string());
        };
        let (format, password) = (format.unwrap_or(s.disk_format), s.password.clone());
        self.save_document_file(&path, Some(format), password.as_deref())
    }

    /// Letters that a file in `format` would lose, if nobody has agreed to that yet: how many, and some of them.
    pub fn letters_to_lose(&self, format: Option<wp_core::DocumentFormat>) -> Option<(usize, String)> {
        use wp_core::DocumentFormat as F;
        let wordperfect = matches!(format.unwrap_or(F::Wpd68), F::Wpd68 | F::WpdOle2 | F::WpdEncrypted | F::Wp51 | F::Wp50 | F::Wp42);
        Some(self.document().letters_without_a_place()).filter(|(n, _)| wordperfect && *n > self.active().lost_letters)
    }

    /// The letters of now may be lost; only more of them are asked about again.
    pub fn agree_to_lose_letters(&mut self, count: usize) {
        self.active_mut().lost_letters = count;
    }

    /// Whether "Save" can write the format the active document's file has now.
    pub fn can_keep_disk_format(&self) -> bool {
        use wp_core::DocumentFormat as F;
        let s = self.active();
        match s.disk_format {
            F::WpdEncrypted => s.password.is_some(),
            F::Wpd68 => true,
            // The other writers cannot encrypt. What a format cannot hold is lost only after the
            // question that every Save in another format asks.
            other => other.is_written() && s.password.is_none(),
        }
    }

    /// Password the active document's file is encrypted with.
    pub fn file_password(&self) -> Option<String> {
        self.active().password.clone()
    }

    /// Where Save As should start: the current file, or the original of a recovered document.
    pub fn save_as_suggestion(&self) -> Option<PathBuf> {
        let s = self.active();
        s.file_path.clone().or_else(|| {
            s.recovered
                .as_ref()
                .and_then(|(_, original)| original.clone())
        })
    }

    /// Problem that did not stop the last save (the original could not be backed up).
    /// The text of the note, header or box in session `index` goes into its document, in the form of the file:
    /// say which letters that form has no place for.
    fn tell_lost_letters(&mut self, index: usize) {
        let (lost, first) = self.sessions[index].document.letters_without_a_place();
        if lost > 0 {
            let what = "WordPerfect's format has no place for these letters of a note, header or box, which became question marks";
            self.part_warning = Some(format!("{what}:\n{first}"));
        }
    }

    pub fn take_part_warning(&mut self) -> Option<String> {
        self.part_warning.take()
    }

    pub fn take_save_warning(&mut self) -> Option<String> {
        self.save_warning.take()
    }

    // ---- Timed Backup & recovery ----

    /// Turn on Timed Backup for this process (interactive shell only).
    pub fn enable_backups(&mut self, root: PathBuf) {
        self.backup = Some(BackupStore::new(root));
        self.last_timed_backup = Instant::now();
    }

    fn drop_backup(&mut self, index: usize) {
        if let Some(s) = self.sessions.get_mut(index) {
            s.backed_up_rev = None;
            if let (Some(store), Some(slot)) = (self.backup.as_ref(), s.backup_slot.take()) {
                store.remove(&slot);
            }
        }
    }

    /// Run the Timed Backup when its interval has passed. Returns true if it left a message.
    pub fn tick_timed_backup(&mut self) -> bool {
        self.timed_backup_after(self.last_timed_backup.elapsed())
    }

    fn timed_backup_after(&mut self, elapsed: Duration) -> bool {
        let minutes = u64::from(self.preferences.files.timed_backup_minutes);
        if self.backup.is_none()
            || minutes == 0
            || elapsed < Duration::from_secs(minutes * 60)
        {
            return false;
        }
        self.last_timed_backup = Instant::now();
        match self.write_backups() {
            Some(msg) => {
                self.set_status_message(msg);
                true
            }
            None => false,
        }
    }

    /// Write a recovery copy of every modified document that changed since its last copy.
    pub fn write_backups(&mut self) -> Option<String> {
        let store = self.backup.as_mut()?;
        let dir = backup::preference_dir(&self.preferences.files.backup_dir);
        let mut message = None;
        for s in &mut self.sessions {
            let rev = (s.document.doc_id(), s.document.revision());
            if !s.dirty || s.part.is_some() || s.backed_up_rev == Some(rev) {
                continue;
            }
            // Never put the text of a password-protected document on disk in the clear.
            let format = if s.password.is_some() {
                wp_core::DocumentFormat::WpdEncrypted
            } else {
                wp_core::DocumentFormat::Wpd68
            };
            let title = match (&s.file_path, &s.recovered) {
                (None, Some((title, _))) => title.clone(),
                _ => s.display_name(),
            };
            let original = s
                .file_path
                .as_deref()
                .or_else(|| s.recovered.as_ref().and_then(|(_, p)| p.as_deref()));
            let written = wp_core::export_document(&s.document, format, s.password.as_deref())
                .map_err(|e| e.to_string())
                .and_then(|bytes| {
                    store
                        .write(s.backup_slot.as_ref(), dir.as_deref(), &title, original, &bytes)
                        .map_err(|e| e.to_string())
                });
            match written {
                Ok((slot, warning)) => {
                    s.backup_slot = Some(slot);
                    s.backed_up_rev = Some(rev);
                    if let Some(w) = warning {
                        message = Some(w);
                    }
                }
                Err(e) => message = Some(format!("Timed backup of {title} failed: {e}")),
            }
        }
        message
    }

    /// Documents left behind by instances that crashed.
    pub fn find_leftover_backups(&self) -> Vec<LeftoverBackup> {
        self.backup
            .as_ref()
            .map(BackupStore::find_leftovers)
            .unwrap_or_default()
    }

    /// Reopen a recovery copy as a new, modified document that is not tied to the user's file.
    /// The old recovery copy is removed only once this instance has written its own.
    pub fn open_leftover_backup(
        &mut self,
        leftover: &LeftoverBackup,
        password: Option<&str>,
    ) -> Result<(), OpenDocError> {
        let replace_empty = self.is_single_empty_untitled();
        self.open_document_file(leftover.data_path(), !replace_empty, password)?;
        let s = self.active_mut();
        s.file_path = None;
        s.file_lock = FileLock::None;
        s.disk_format = wp_core::DocumentFormat::Wpd68;
        s.recovered = Some((leftover.title.clone(), leftover.original.clone()));
        s.dirty = true;
        let title = leftover.title.clone();
        self.set_status_message(format!("Recovered {title}; use Save to keep it"));
        Ok(())
    }

    /// True when the active document's current contents have a recovery copy of this instance.
    pub fn active_is_backed_up(&self) -> bool {
        let s = self.active();
        s.backup_slot.is_some()
            && s.backed_up_rev == Some((s.document.doc_id(), s.document.revision()))
    }

    /// Clean exit: nothing is left to recover.
    pub fn close_backups(&mut self) {
        for i in 0..self.sessions.len() {
            self.drop_backup(i);
        }
        if let Some(store) = self.backup.as_mut() {
            store.close();
        }
    }

    /// Save the active document in `.wpd` (or OLE2/encrypted/RTF/HTML/plain text).
    pub fn save_document_file(
        &mut self,
        path: &Path,
        format_override: Option<wp_core::DocumentFormat>,
        encrypt_password: Option<&str>,
    ) -> Result<usize, String> {
        let inferred = format_override
            .or_else(|| wp_core::DocumentFormat::to_write_as(path))
            .unwrap_or(wp_core::DocumentFormat::Wpd68);
        let fmt = if encrypt_password.is_some() && inferred == wp_core::DocumentFormat::Wpd68 {
            wp_core::DocumentFormat::WpdEncrypted
        } else {
            inferred
        };
        let is_wpd = matches!(
            fmt,
            wp_core::DocumentFormat::Wpd68
                | wp_core::DocumentFormat::WpdOle2
                | wp_core::DocumentFormat::WpdEncrypted
        );
        let s = self.active();
        if s.file_lock.refuses(s.file_path.as_deref(), path) {
            return Err(format!("{} {IN_USE}", path.display()));
        }
        // A command like any other: work put off for idle time does not start during it.
        self.note_activity();
        if is_wpd && self.preferences.file_menu.quickmark_on_save && !self.in_part_view() {
            self.set_quickmark();
        }
        let opts = PageRenderer::layout_options(&self.config);
        let session = &mut self.sessions[self.active_session];
        let layout = (is_wpd && session.document.save_needs_layout()).then(|| {
            session
                .layout_cache
                .save_layout(&session.document, self.renderer.catalog(), &opts)
        });
        let bytes = wp_core::export_document_with_layout(
            &self.active().document,
            fmt,
            encrypt_password,
            layout.as_ref(),
        )
            .map_err(|e| format!("Failed to encode {}: {e}", path.display()))?;
        self.save_warning = None;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create directory {}: {e}", parent.display()))?;
            }
        }
        if self.preferences.files.original_doc_backup {
            if let Err(e) = wp_core::backup_original(path) {
                self.save_warning = Some(format!(
                    "The document was saved, but no backup of the original could be made: {e}"
                ));
            }
        }
        let s = self.active_mut();
        s.file_lock = FileLock::None;
        if let Err(e) = wp_core::atomic_write(path, &bytes) {
            if let Some(own) = s.file_path.clone() {
                s.lock_file(&own);
            }
            return Err(format!("Failed to write {}: {e}", path.display()));
        }
        self.drop_backup(self.active_session);
        let s = self.active_mut();
        s.file_path = Some(path.to_path_buf());
        s.disk_format = fmt;
        s.lock_file(path);
        s.password = if fmt == wp_core::DocumentFormat::WpdEncrypted {
            encrypt_password.map(str::to_string)
        } else {
            None
        };
        s.recovered = None;
        // File name codes show the name the document is saved under. As in WP 8.1 the file just
        // written still holds the name from before the save (seen live: a document saved as
        // `c.wpd` and then as `c2.wpd` reads `c.wpd` inside `c2.wpd`); only the window changes.
        // The change is kept in the undo history, whose older entries would otherwise be undone
        // at the wrong place.
        let shown = full_path_text(path);
        if self.edit_with_undo(|doc, _| doc.refresh_filenames(&shown)).0 > 0 {
            self.re_render();
        }
        self.active_mut().dirty = false;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("document");
        self.set_status_message(format!("Saved {name} ({} bytes)", bytes.len()));
        Ok(bytes.len())
    }

    pub fn show_spell_as_you_go(&self) -> bool {
        self.config.show_spell_as_you_go
    }

    pub fn toggle_spell_as_you_go(&mut self) {
        let next = !self.config.show_spell_as_you_go;
        self.config.show_spell_as_you_go = next;
        self.preferences.proofing.spell_as_you_go = next;
        self.set_status_message(if next {
            "Spell-As-You-Go: On"
        } else {
            "Spell-As-You-Go: Off"
        });
        self.re_render();
    }

    /// All issues in the active document; only the first one carries suggestions.
    #[cfg(test)]
    pub fn spell_issues(&self) -> Vec<wp_core::SpellIssue> {
        self.renderer
            .spell_dictionary()
            .check_document_stepwise(&self.active().document)
    }

    pub fn spell_issue_at_token(&self, tok_idx: usize) -> Option<wp_core::SpellIssue> {
        self.renderer
            .spell_dictionary()
            .issue_at_token(&self.active().document, tok_idx)
    }

    pub fn spell_replace_span(&mut self, start: usize, end: usize, replacement: &str) {
        self.edit_with_undo(|doc, sel| {
            let lo = start.max(doc.min_cursor()).min(doc.tokens().len());
            let hi = end.max(lo).min(doc.tokens().len());
            doc.replace_range_with_text(lo, hi, replacement);
            *sel = None;
        });
        self.active_mut().dirty = true;
        self.re_render();
    }

    pub fn spell_add_word(&mut self, word: &str) -> bool {
        let added = self.renderer.spell_dictionary_mut().add_user_word(word);
        if added {
            self.set_status_message(format!("Added '{word}' to user dictionary"));
            self.keep_user_words(&[word.to_string()], &[]);
            self.re_render();
        }
        added
    }

    pub fn spell_ignore_word(&mut self, word: &str) {
        self.renderer.spell_dictionary_mut().skip_all_word(word);
        self.set_status_message(format!("Ignoring '{word}' in this session"));
        self.re_render();
    }

    pub fn spell_load_hunspell(
        &mut self,
        dic_path: &Path,
        aff_path: Option<&Path>,
    ) -> Result<usize, String> {
        let dic_bytes = fs::read(dic_path)
            .map_err(|e| format!("Failed to read {}: {e}", dic_path.display()))?;
        let dic_txt = String::from_utf8_lossy(&dic_bytes);
        let aff_txt = match aff_path {
            Some(ap) => Some(
                fs::read_to_string(ap)
                    .map_err(|e| format!("Failed to read {}: {e}", ap.display()))?,
            ),
            None => None,
        };
        let n = self
            .renderer
            .spell_dictionary_mut()
            .load_hunspell_dic_aff(&dic_txt, aff_txt.as_deref());
        self.re_render();
        Ok(n)
    }

    pub fn quick_correct(&self) -> &wp_core::QuickCorrectEngine {
        &self.quick_correct
    }

    pub fn quick_correct_mut(&mut self) -> &mut wp_core::QuickCorrectEngine {
        &mut self.quick_correct
    }

    pub fn set_proofing(&mut self, proofing: wp_core::ProofingPrefs) {
        self.preferences.proofing = proofing;
        self.renderer.spell_dictionary_mut().options = self.preferences.proofing.spell_options();
        Self::sync_quick_correct_from_prefs(&mut self.quick_correct, &self.preferences.proofing);
    }

    /// Proofing settings that a writing tool changed: used at once and kept.
    pub fn keep_proofing(&mut self, proofing: wp_core::ProofingPrefs) {
        self.set_proofing(proofing);
        self.change_proofing(|_| ());
        self.re_render();
    }

    /// The user's words: `old` is what was shown, `new` what is to be there.
    pub fn change_user_words(&mut self, old: &[String], new: &[String]) {
        let gone: Vec<String> = old.iter().filter(|w| !new.contains(w)).cloned().collect();
        let added: Vec<String> = new.iter().filter(|w| !old.contains(w)).cloned().collect();
        let dictionary = self.renderer.spell_dictionary_mut();
        gone.iter().for_each(|w| _ = dictionary.remove_user_word(w));
        added.iter().for_each(|w| _ = dictionary.add_user_word(w));
        self.keep_user_words(&added, &gone);
        self.re_render();
    }

    /// The file with the words the user has added: that of the preferences, or one beside the settings.
    fn user_words_path(&self) -> Option<PathBuf> {
        let own = self.preferences.proofing.user_dictionary_path.trim();
        let settings = self.prefs_path.as_ref()?;
        Some(if own.is_empty() { settings.with_file_name("words.dic") } else { PathBuf::from(own) })
    }

    /// Put words into the file and take others out. Other windows may have changed it since.
    fn keep_user_words(&mut self, added: &[String], gone: &[String]) {
        let Some(path) = self.user_words_path() else { return };
        let now = match fs::read_to_string(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            now => now,
        };
        // A file that cannot be read is left as it is: writing it would lose the words in it.
        let result = now.and_then(|now| wp_core::atomic_write(&path, changed_words(&now, added, gone).as_bytes()));
        if let Err(e) = result {
            self.set_status_message(format!("The words count only in this session: {}: {e}", path.display()));
        }
    }

    /// Read the words the user added before.
    pub fn load_user_words(&mut self) {
        if let Some(text) = self.user_words_path().and_then(|p| fs::read_to_string(p).ok()) {
            self.renderer.spell_dictionary_mut().import_user_dic(&text);
        }
    }

    /// Take the entries of a thesaurus file in. Returns how many there were.
    pub fn load_thesaurus(&mut self, text: &str) -> usize {
        std::cell::LazyCell::force_mut(&mut self.thesaurus).load_custom_str(text)
    }

    pub fn run_quick_correct_batch(&mut self) -> usize {
        let qc = self.quick_correct.clone();
        let (count, _) = self.edit_with_undo(|doc, sel| {
            *sel = None;
            qc.apply_to_document(doc)
        });
        if count > 0 {
            self.active_mut().dirty = true;
            self.re_render();
        }
        self.set_status_message(format!("QuickCorrect replaced {count} item(s)"));
        count
    }

    pub fn thesaurus(&self) -> &wp_core::Thesaurus {
        &self.thesaurus
    }

    pub fn current_word_span(&self) -> Option<(usize, usize, String)> {
        let doc = &self.active().document;
        let (s, e) = doc.word_bounds_at(doc.cursor());
        if s >= e {
            return None;
        }
        let w = doc.plain_text_range(s, e);
        if w.trim().is_empty() {
            None
        } else {
            Some((s, e, w))
        }
    }

    pub fn replace_word_span(&mut self, start: usize, end: usize, replacement: &str) {
        self.spell_replace_span(start, end, replacement);
    }

    pub fn insert_merge_command(&mut self, command: u8, params: &str) {
        if command == wp_core::merge_codes::cmd::FIELD {
            self.macro_recorder.record(RecordedAction::MergeField(params.to_string()));
        }
        let area = self.selected_area();
        self.edit_with_undo(|doc, sel| {
            select::take_out(&area, doc, sel);
            doc.insert_merge_command(command, params);
        });
        self.active_mut().dirty = true;
        self.re_render();
    }

    /// Choose how merge codes show in this document.
    pub fn set_merge_display(&mut self, display: wp_core::merge_codes::MergeDisplay) {
        self.active_mut().document.set_merge_display(display);
        self.active_mut().dirty = true;
        self.re_render();
    }

    /// Show a document that was made and not opened: it has no name yet.
    pub fn open_made_document(&mut self, doc: Document, what: &str) -> usize {
        let at = self.open_merged_document(doc, &wp_core::MergeReport::default());
        self.set_status_message(format!("New document: {what}"));
        at
    }

    /// Put a made document in place of the empty one in front.
    pub fn replace_empty_document(&mut self, doc: Document) {
        let at = self.active_session;
        self.open_merged_document(doc, &wp_core::MergeReport::default());
        self.close_document_at(at);
    }

    /// The open document whose file is `path`.
    pub fn document_index_of(&self, path: &Path) -> Option<usize> {
        let full = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let path = full(path);
        self.sessions.iter().position(|s| s.file_path.as_deref().is_some_and(|p| full(p) == path))
    }

    pub fn set_file_menu_prefs(&mut self, prefs: wp_core::prefs::FileMenuPrefs) {
        self.config.show_link_icons = prefs.link_icons;
        self.preferences.file_menu = prefs;
    }

    /// Take out the codes that a web page has no place for: the number of them.
    pub fn format_as_web_page(&mut self) -> usize {
        let gone: Vec<usize> = {
            let doc = self.document();
            let page = |t: &Token| match t {
                Token::MarginTop(_) | Token::MarginBottom(_) | Token::MarginLeft(_) | Token::MarginRight(_) => true,
                // Page format, columns, tab stops, headers and watermarks.
                Token::RawVariable(f) => matches!((f.group, f.subgroup), (0xD1 | 0xD6, _) | (0xD2, 0..=2) | (0xD3, 0x04)),
                _ => false,
            };
            doc.tokens().iter().enumerate().skip(doc.min_cursor()).filter(|(_, t)| page(t)).map(|(i, _)| i).collect()
        };
        if !gone.is_empty() {
            self.apply_m1_edit("Format as Web Document", |doc, sel| {
                *sel = None;
                let cursor = doc.cursor();
                for &i in gone.iter().rev() {
                    doc.delete_range(i, i + 1);
                }
                doc.set_cursor(cursor - gone.iter().filter(|i| **i < cursor).count());
            });
        }
        gone.len()
    }

    /// Show the result of a merge in a new tab.
    pub fn open_merged_document(
        &mut self,
        merged: Document,
        report: &wp_core::MergeReport,
    ) -> usize {
        self.leave_part();
        let mut base_cfg = self.config;
        base_cfg.scroll_x_px = 0;
        base_cfg.scroll_y_px = 0;
        base_cfg.page_index = None;
        let untitled = self.next_untitled_num;
        self.next_untitled_num += 1;
        let mut session = DocumentSession::new(untitled, merged, &base_cfg);
        session.dirty = true;
        self.sessions.push(session);
        self.active_session = self.sessions.len() - 1;
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
        self.set_status_message(format!(
            "Mail Merge complete ({} record(s)){}{}",
            report.records_merged,
            if report.warnings.is_empty() { "" } else { ": " },
            report.warnings.join("; ")
        ));
        self.re_render();
        self.active_session
    }

    pub fn create_envelope(&mut self, spec: &wp_core::EnvelopeSpec, append_to_active: bool) {
        self.leave_part();
        if append_to_active {
            self.edit_with_undo(|doc, sel| {
                *sel = None;
                wp_core::append_envelope_to_document(doc, spec);
            });
            self.active_mut().dirty = true;
            self.set_status_message("Appended envelope");
        } else {
            let env_doc = wp_core::build_envelope_document(spec);
            let mut base_cfg = self.config;
            base_cfg.scroll_x_px = 0;
            base_cfg.scroll_y_px = 0;
            base_cfg.page_index = None;
            let untitled = self.next_untitled_num;
            self.next_untitled_num += 1;
            let mut session = DocumentSession::new(untitled, env_doc, &base_cfg);
            session.dirty = true;
            self.sessions.push(session);
            self.active_session = self.sessions.len() - 1;
            if let Some(ref mut rv) = self.rendered_opt {
                rv.invalidate_pixel_cache();
            }
            self.set_status_message("Created envelope");
        }
        self.re_render();
    }

    /// Put labels on the pages from the current one, or end them.
    pub fn insert_labels(&mut self, form: Option<&wp_core::sheet::LabelForm>) {
        self.apply_m1_edit(form.map_or("Labels off", |_| "Labels"), |doc, sel| {
            *sel = None;
            doc.insert_labels(form);
        });
    }

    pub fn subdivide_page(&mut self, cols: u8, rows: u8) {
        self.apply_m1_edit(format!("Subdivided Page {cols} x {rows}"), |doc, sel| {
            *sel = None;
            doc.insert_subdivided_page(cols, rows);
        });
    }

    /// Insert the present date, as text or as a code that stays up to date.
    pub fn insert_date(&mut self, request: &crate::dialogs::DateDialogResult) {
        let now = DateTime::now();
        let area = self.selected_area();
        self.apply_m1_edit("Date", |doc, sel| {
            select::take_out(&area, doc, sel);
            if request.format != doc.date_format_at_cursor() {
                doc.insert_date_format(&request.format);
            }
            if request.automatic {
                doc.insert_date_code(&now);
            } else {
                doc.insert_str(&now.format(&request.format));
            }
        });
    }

    pub fn create_labels_into_new_tab(
        &mut self,
        form: &wp_core::sheet::LabelForm,
        entries: &[String],
    ) -> usize {
        self.leave_part();
        let lbl_doc = wp_core::labels_document(form, entries);
        let mut base_cfg = self.config;
        base_cfg.scroll_x_px = 0;
        base_cfg.scroll_y_px = 0;
        base_cfg.page_index = None;
        let untitled = self.next_untitled_num;
        self.next_untitled_num += 1;
        let mut session = DocumentSession::new(untitled, lbl_doc, &base_cfg);
        session.dirty = true;
        self.sessions.push(session);
        self.active_session = self.sessions.len() - 1;
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
        self.set_status_message(format!("Created {} label(s)", entries.len()));
        self.re_render();
        self.active_session
    }

    pub fn sort_active_document(
        &mut self,
        opts: &wp_core::SortOptions,
    ) -> Result<usize, String> {
        let (res, _) = self.edit_with_undo(|doc, sel| {
            *sel = None;
            wp_core::sort_document(doc, opts)
        });
        let count = res.map_err(|e| format!("Sort failed: {e}"))?;
        self.active_mut().dirty = true;
        self.set_status_message(format!("Sorted {count} record(s)"));
        self.re_render();
        Ok(count)
    }

    /// Page of the cursor in the print, from 1, and the number of printed pages. Text in fonts of a
    /// printer can end its pages elsewhere than in the window.
    pub fn printed_page(&self) -> (usize, usize) {
        let doc = &self.active().document;
        let layout = self.renderer.layout_document_with_options(
            doc,
            &LayoutOptions {
                enable_kerning: self.config.enable_kerning,
                size_ratios: self.config.size_ratios,
                device: wp_core::OutputDevice::PostScriptPrinter,
                ..LayoutOptions::default()
            },
        );
        (layout.page_and_line_for_cursor(doc.cursor()).0 + 1, layout.page_count())
    }

    /// Warning to show after an export or print whose text runs off the paper.
    pub fn off_page_warning(&self) -> Option<String> {
        self.renderer
            .layout_document_with_options(
                &self.active().document,
                &LayoutOptions {
                    enable_kerning: self.config.enable_kerning,
                    size_ratios: self.config.size_ratios,
                    device: wp_core::OutputDevice::PostScriptPrinter,
                    ..LayoutOptions::default()
                },
            )
            .off_page_warning()
    }

    pub fn print_active_document(
        &self,
        opts: &wp_core::PrintJobOptions,
    ) -> Result<wp_core::PrintJobReport, String> {
        self.print_document(&self.active().document, opts)
    }

    /// Print a document that need not be open.
    pub fn print_document(
        &self,
        document: &Document,
        opts: &wp_core::PrintJobOptions,
    ) -> Result<wp_core::PrintJobReport, String> {
        self.print_document_with(document, opts, false)
    }

    /// Like `print_document`; `no_graphics` leaves the places of pictures empty.
    pub fn print_document_with(
        &self,
        document: &Document,
        opts: &wp_core::PrintJobOptions,
        no_graphics: bool,
    ) -> Result<wp_core::PrintJobReport, String> {
        self.print_range_of(document, None, opts, no_graphics)
    }

    /// The pages with the numbers of Multiple Pages, or all.
    pub fn print_range_of(
        &self,
        document: &Document,
        range: Option<&wp_core::PrintRange>,
        opts: &wp_core::PrintJobOptions,
        no_graphics: bool,
    ) -> Result<wp_core::PrintJobReport, String> {
        let mut opts = opts.clone();
        let mut layout = self.renderer.layout_document_with_options(
            document,
            &LayoutOptions {
                enable_kerning: self.config.enable_kerning,
                size_ratios: self.config.size_ratios,
                device: wp_core::OutputDevice::PostScriptPrinter,
                ..LayoutOptions::default()
            },
        );
        if let Some(range) = range {
            opts.export_options.page_subset = wp_core::PageSubset::Pages(range.choose(document, &layout)?);
        }
        if no_graphics {
            for page in &mut layout.pages {
                std::sync::Arc::make_mut(page).graphics_boxes.retain(|b| b.content.graphic().is_none());
            }
        }
        let provider: Option<&dyn wp_core::FontEmbedProvider> =
            if opts.export_options.font_embed_mode == FontEmbedMode::EmbedType1 {
                Some(self.renderer.catalog())
            } else {
                None
            };
        wp_core::print_document_layout(&layout, provider, &opts).map_err(|e| e.to_string())
    }

    pub fn default_prefs_path() -> PathBuf {
        if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
            PathBuf::from(home).join(".wprc").join("wordexact.ini")
        } else {
            PathBuf::from(".wprc").join("wordexact.ini")
        }
    }

    pub fn load_preferences_file(&mut self, path: &Path) -> Result<(), String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        let prefs = Preferences::from_ini_str(&raw)
            .map_err(|e| format!("Failed to parse {}: {e}", path.display()))?;
        self.kept_preferences = prefs.clone();
        self.set_preferences(prefs);
        self.set_status_message(format!("Loaded preferences from {}", path.display()));
        Ok(())
    }

    /// Load the preferences of the last session from their usual place, if there are any.
    /// Returns a warning when they are there but cannot be used.
    pub fn load_default_preferences(&mut self, path: &Path) -> Option<String> {
        let status = self.status_message.take();
        let problem = match fs::metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            _ => self.load_preferences_file(path).err(),
        };
        // Without a file too: a window that is not for a test starts with these marks, as in WP 8.1.
        self.config.show_spell_as_you_go = self.preferences.proofing.spell_as_you_go;
        self.config.show_grammar_as_you_go = self.preferences.proofing.grammar_as_you_go;
        self.re_render();
        self.status_message = status;
        problem.map(|e| format!("{e}\nThe default preferences are used (backups included)."))
    }

    /// Another window kept preferences: take them over, but not over changes that are not kept yet. Returns
    /// whether something is different now.
    pub fn take_kept_preferences(&mut self) -> bool {
        let path = self.prefs_path.clone();
        let raw = path.and_then(|p| fs::read_to_string(p).ok());
        let Some(theirs) = raw.and_then(|raw| Preferences::from_ini_str(&raw).ok()) else { return false };
        if theirs == self.kept_preferences {
            return false;
        }
        let new = theirs.with_changes(&self.kept_preferences, &self.preferences);
        self.kept_preferences = theirs;
        if new == self.preferences {
            return false;
        }
        let proofing = new.proofing != self.preferences.proofing;
        self.set_preferences(new);
        if proofing {
            self.config.show_spell_as_you_go = self.preferences.proofing.spell_as_you_go;
            self.config.show_grammar_as_you_go = self.preferences.proofing.grammar_as_you_go;
            self.re_render();
        }
        true
    }

    pub fn save_preferences_file(&mut self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
            }
        }
        // Another window may have changed the file since.
        let theirs = fs::read_to_string(path).ok().and_then(|raw| Preferences::from_ini_str(&raw).ok());
        if let Some(theirs) = theirs.filter(|t| *t != self.kept_preferences) {
            self.preferences = theirs.with_changes(&self.kept_preferences, &self.preferences);
            Self::sync_quick_correct_from_prefs(&mut self.quick_correct, &self.preferences.proofing);
        }
        let ini = self.preferences.to_ini_string();
        wp_core::atomic_write(path, ini.as_bytes())
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
        self.kept_preferences = self.preferences.clone();
        self.set_status_message(format!("Saved preferences to {}", path.display()));
        Ok(())
    }

    pub fn is_macro_recording(&self) -> bool {
        self.macro_recorder.is_recording()
    }

    pub fn is_macro_paused(&self) -> bool {
        self.macro_recorder.is_paused()
    }

    pub fn last_find(&self) -> &str {
        &self.last_find
    }

    pub fn last_replace(&self) -> &str {
        &self.last_replace
    }

    pub fn start_macro_recording(&mut self, target_path: Option<PathBuf>) {
        self.last_macro_path = target_path;
        self.macro_recorder.start();
        self.set_status_message("Recording macro...");
    }

    pub fn toggle_macro_pause(&mut self) {
        if !self.macro_recorder.is_recording() {
            return;
        }
        self.macro_recorder.toggle_pause();
        if self.macro_recorder.is_paused() {
            self.set_status_message("Macro recording paused");
        } else {
            self.set_status_message("Macro recording resumed");
        }
    }

    /// Stop recording and write the macro to the file chosen at the start. If that fails the
    /// recorded source comes back with the reason, to be saved with [`Self::save_macro_source`].
    pub fn stop_macro_recording(&mut self) -> Result<String, UnsavedMacro> {
        let source = self.macro_recorder.stop();
        if let Some(path) = self.last_macro_path.clone() {
            if let Err(message) = self.save_macro_source(&path, &source) {
                return Err(UnsavedMacro { source, message });
            }
        } else {
            self.set_status_message("Macro recording stopped");
        }
        Ok(source)
    }

    /// Write macro source to `path`, which becomes the current macro file.
    pub fn save_macro_source(&mut self, path: &Path, source: &str) -> Result<(), String> {
        let size = write_macro_file(path, source)?;
        self.last_macro_path = Some(path.to_path_buf());
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("macro.wcm");
        self.set_status_message(format!("Saved macro {name} ({size} bytes)"));
        Ok(())
    }

    pub fn play_macro_source(&mut self, source: &str) -> Result<MacroRunResult, String> {
        let was_recording = self.macro_recorder.is_recording();
        let was_paused = self.macro_recorder.is_paused();
        if was_recording && !was_paused {
            self.macro_recorder.pause();
        }
        let mut clip_text = self
            .internal_clipboard
            .as_ref()
            .map(|(t, ..)| t.clone())
            .unwrap_or_default();
        let mut messages = Vec::new();
        let doc_path_str = self
            .active()
            .file_path
            .as_deref()
            .map(|p| p.to_string_lossy().into_owned());
        let password = self.active().password.clone();
        let mut save_warning = None;
        let after_macro;
        let mut reveal_flag = self.active().show_reveal_codes;
        let prefs = &self.preferences;
        let thesaurus = &self.thesaurus;
        let quick_correct = &mut self.quick_correct;
        // The dictionary leaves the renderer, which lays out lines meanwhile.
        let mut spell_dict = std::mem::take(self.renderer.spell_dictionary_mut());
        let (renderer, kerning) = (&self.renderer, self.config.enable_kerning);
        let lay_out = |doc: &Document, device| {
            let options = LayoutOptions { enable_kerning: kerning, device, ..LayoutOptions::default() };
            renderer.layout_document_with_options(doc, &options)
        };
        let mut spell_ayg = self.config.show_spell_as_you_go;
        let s = &mut self.sessions[self.active_session];
        let sel_before = s.selection_anchor;
        let clean_rev = (!s.dirty).then(|| (s.document.doc_id(), s.document.revision()));
        s.document.begin_undo_capture();
        let (res, last, displaced) = {
            let mut host = GuiMacroHost {
                doc: &mut s.document,
                selection_anchor: &mut s.selection_anchor,
                show_reveal_codes: &mut reveal_flag,
                show_spell_as_you_go: &mut spell_ayg,
                spell_dict: &mut spell_dict,
                quick_correct,
                thesaurus,
                prefs,
                file: MacroFileState {
                    path: doc_path_str,
                    password,
                    format: s.disk_format,
                    lock: std::mem::take(&mut s.file_lock),
                    clean_rev,
                    file_changed: false,
                },
                displaced: Vec::new(),
                clipboard: &mut clip_text,
                messages: &mut messages,
                save_warning: &mut save_warning,
                layout: wp_core::MacroLayout::new(&lay_out),
                interactive: self.interactive,
                wanted: Vec::new(),
            };
            let res = execute_macro(source, &mut host, DEFAULT_MAX_MACRO_STEPS);
            after_macro = host.wanted;
            (res, host.file, host.displaced)
        };
        self.after_macro = after_macro;
        *self.renderer.spell_dictionary_mut() = spell_dict;
        self.config.show_spell_as_you_go = spell_ayg;
        s.show_reveal_codes = reveal_flag;
        self.save_warning = save_warning;
        self.adopt_macro_documents(sel_before, last, displaced);
        if was_recording && !was_paused {
            self.macro_recorder.resume();
        }
        match res {
            Ok(run) => {
                if !clip_text.is_empty() {
                    let toks: CopiedText = clip_text.chars().map(Token::Char).collect();
                    self.internal_clipboard = Some((clip_text, toks, None));
                    self.clip_shape = None;
                }
                self.active_mut().preferred_x_wpu = None;
                self.note_activity();
                self.set_status_message(match run.unknown_commands.len() {
                    0 => format!("Macro ran ({} commands)", run.commands_executed),
                    n => format!(
                        "Macro ran ({} commands); {n} unknown skipped: {}",
                        run.commands_executed,
                        run.unknown_commands.join(", ")
                    ),
                });
                self.re_render_at_caret();
                Ok(run)
            }
            Err(e) => {
                // The commands before the failing one did change the document.
                self.active_mut().preferred_x_wpu = None;
                self.note_activity();
                self.re_render_at_caret();
                Err(format!("Macro error: {e}"))
            }
        }
    }

    /// Bring the open documents in line with what a macro did to its document: `FileNew`,
    /// `FileOpen` and the like open a document of their own (as in WP) instead of replacing
    /// the text of the one that was active, and a document that the macro opened or saved and
    /// did not touch afterwards is unmodified.
    fn adopt_macro_documents(
        &mut self,
        sel_before: Option<usize>,
        last: MacroFileState,
        displaced: Vec<(Document, MacroFileState)>,
    ) {
        self.leave_part();
        let idx = self.active_session;
        let mut displaced = displaced.into_iter();
        let Some((first_doc, first)) = displaced.next() else {
            let s = &mut self.sessions[idx];
            let sel_after = s.selection_anchor;
            if let Some(entry) = s.document.finish_undo_capture(sel_before, sel_after) {
                s.undo_log.push(entry);
            }
            last.apply_to(s);
            if !s.dirty {
                self.drop_backup(idx);
            }
            return;
        };
        let s = &mut self.sessions[idx];
        let last_doc = std::mem::replace(&mut s.document, first_doc);
        let last_sel = s.selection_anchor.take();
        if let Some(entry) = s.document.finish_undo_capture(sel_before, None) {
            s.undo_log.push(entry);
        }
        first.apply_to(s);
        s.preferred_x_wpu = None;
        s.layout_cache.invalidate();
        let replace_first = !s.dirty && s.file_path.is_none();
        if !s.dirty {
            self.drop_backup(idx);
        }

        self.sync_config_from_active();
        let mut base_cfg = self.config;
        base_cfg.scroll_x_px = 0;
        base_cfg.scroll_y_px = 0;
        base_cfg.page_index = None;
        let unsaved = displaced.filter(|(doc, file)| !file.is_clean(doc));
        for (mut doc, file) in unsaved.chain(std::iter::once((last_doc, last))) {
            doc.cancel_undo_capture();
            let mut session = DocumentSession::new(self.next_untitled_num, doc, &base_cfg);
            self.next_untitled_num += 1;
            file.apply_to(&mut session);
            self.sessions.push(session);
        }
        if replace_first {
            self.sessions.remove(idx);
        }
        // A file that the macro opened twice is free again when the first copy was not kept.
        for s in self.sessions.iter_mut().filter(|s| s.file_lock.is_read_only()) {
            if let Some(own) = s.file_path.clone() {
                s.lock_file(&own);
            }
        }
        self.active_session = self.sessions.len() - 1;
        self.active_mut().selection_anchor = last_sel;
        if let Some(ref mut rv) = self.rendered_opt {
            rv.invalidate_pixel_cache();
        }
    }

    pub fn play_macro_file(&mut self, path: &Path) -> Result<MacroRunResult, String> {
        let bytes = fs::read(path)
            .map_err(|e| format!("Failed to read macro {}: {e}", path.display()))?;
        let source = decode_wcm_source(&bytes)
            .map_err(|e| format!("Failed to decode macro {}: {e}", path.display()))?;
        // While recording this names the file the recording goes to.
        if !self.macro_recorder.is_recording() {
            self.last_macro_path = Some(path.to_path_buf());
        }
        self.play_macro_source(&source)
    }

    pub fn find_next(&mut self, needle: &str, opts: FindOptions) -> bool {
        self.last_find = needle.to_string();
        let start = if let Some((lo, hi)) = self.normalized_selection() {
            if opts.backward {
                lo
            } else {
                hi
            }
        } else {
            self.active().document.cursor()
        };
        let found = self.active().document.find_text(needle, start, opts);
        if let Some((lo, hi)) = found {
            let s = self.active_mut();
            s.selection_anchor = Some(lo);
            s.document.set_cursor(hi);
            s.preferred_x_wpu = None;
            self.note_activity();
            self.re_render_at_caret();
            true
        } else {
            self.set_status_message(format!("Not found: \"{needle}\""));
            false
        }
    }

    /// Find Next and Find Prev of the dialog. What went wrong is said there.
    pub fn find_and(
        &mut self,
        text: &str,
        opts: FindOptions,
        settings: &crate::find_forms::FindSettings,
        within: Option<(usize, usize)>,
    ) -> Result<(), String> {
        use crate::find_forms::AtMatch;
        self.last_find = text.to_string();
        let (anchor, cursor) = (self.active().selection_anchor, self.document().cursor());
        let start = match self.normalized_selection() {
            _ if settings.from_top => if opts.backward { self.document().tokens().len() } else { 0 },
            // The whole selection is searched, not what stands behind it.
            Some(pair) if within == Some(pair) => if opts.backward { pair.1 } else { pair.0 },
            Some((lo, hi)) => if opts.backward { lo } else { hi },
            None => cursor,
        };
        let found = self.document().find_with_codes(text, start, opts, within.map(|(a, b)| a..b));
        let Some((lo, hi)) = found else { return Err(format!("Not found: \"{text}\"")) };
        let s = self.active_mut();
        let (anchor, cursor) = match settings.action {
            AtMatch::Select => (Some(lo), hi),
            AtMatch::Before => (None, lo),
            AtMatch::After => (None, hi),
            AtMatch::Extend => (Some(anchor.unwrap_or(cursor)), if opts.backward { lo } else { hi }),
        };
        s.selection_anchor = anchor;
        s.document.set_cursor(cursor);
        s.preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
        Ok(())
    }

    /// The Replace button: the match that is selected is replaced and the next one shown.
    pub fn replace_and(
        &mut self,
        text: &str,
        new: &str,
        settings: &crate::find_forms::FindSettings,
        within: Option<(usize, usize)>,
    ) -> Result<(), String> {
        (self.last_find, self.last_replace) = (text.to_string(), new.to_string());
        let opts = FindOptions { wrap: false, ..settings.options(false) };
        let here = self.normalized_selection().filter(|&(lo, hi)| self.document().find_with_codes(text, lo, opts, Some(lo..hi)) == Some((lo, hi)));
        let select = crate::find_forms::FindSettings { action: crate::find_forms::AtMatch::Select, ..*settings };
        let Some((lo, hi)) = here else { return self.find_and(text, settings.options(false), &select, within) };
        self.edit_with_undo(|doc, sel| {
            doc.replace_range_with_text(lo, hi, new);
            *sel = None;
        });
        self.active_mut().dirty = true;
        self.note_activity();
        self.re_render_at_caret();
        let within = within.map(|(a, b)| (a, (b + new.chars().count()).saturating_sub(hi - lo).max(a)));
        self.find_and(text, settings.options(false), &select, within).map_err(|e| format!("Replaced. {e}"))
    }

    pub fn replace_all_and(&mut self, text: &str, new: &str, opts: FindOptions, within: Option<(usize, usize)>, most: usize) -> usize {
        (self.last_find, self.last_replace) = (text.to_string(), new.to_string());
        let (count, _) = self.edit_with_undo(|doc, sel| {
            *sel = None;
            doc.replace_with_codes(text, new, opts, within.map(|(a, b)| a..b), most)
        });
        if count > 0 {
            self.active_mut().dirty = true;
        }
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
        count
    }

    #[cfg(test)]
    pub fn replace_current(&mut self, needle: &str, replacement: &str, opts: FindOptions) -> bool {
        self.last_find = needle.to_string();
        self.last_replace = replacement.to_string();
        let span = self.normalized_selection().filter(|&(lo, hi)| {
            let txt = self.active().document.plain_text_range(lo, hi);
            if opts.case_sensitive {
                txt == needle
            } else {
                txt.to_lowercase() == needle.to_lowercase()
            }
        });
        let target = span.or_else(|| {
            let doc = &self.active().document;
            doc.find_text(needle, doc.cursor(), opts)
        });
        if let Some((lo, hi)) = target {
            self.edit_with_undo(|doc, sel| {
                doc.replace_range_with_text(lo, hi, replacement);
                *sel = None;
            });
            self.active_mut().dirty = true;
            self.active_mut().preferred_x_wpu = None;
            self.note_activity();
            self.set_status_message("Replaced occurrence");
            self.re_render_at_caret();
            true
        } else {
            self.set_status_message(format!("Not found: \"{needle}\""));
            false
        }
    }

    #[cfg(test)]
    pub fn replace_all(&mut self, needle: &str, replacement: &str, opts: FindOptions) -> usize {
        self.last_find = needle.to_string();
        self.last_replace = replacement.to_string();
        let (count, _) = self.edit_with_undo(|doc, sel| {
            let c = doc.replace_all(needle, replacement, opts);
            if c > 0 {
                *sel = None;
            }
            c
        });
        if count > 0 {
            self.active_mut().dirty = true;
            self.active_mut().preferred_x_wpu = None;
            self.note_activity();
            self.set_status_message(format!("Replaced {count} occurrence(s)"));
            self.re_render_at_caret();
        } else {
            self.set_status_message(format!("Not found: \"{needle}\""));
        }
        count
    }

    pub fn convert_case(&mut self, mode: CaseMode) -> bool {
        if self.selects_parts() {
            self.on_every_part(|s| _ = s.convert_case(mode));
            return true;
        }
        let (lo, hi) = self.normalized_selection().unwrap_or_else(|| {
            let doc = &self.active().document;
            doc.word_bounds_at(doc.cursor())
        });
        if lo == hi {
            return false;
        }
        let (changed, _) = self.edit_with_undo(|doc, _| doc.convert_case_range(lo, hi, mode));
        if changed {
            self.active_mut().dirty = true;
            self.note_activity();
            self.re_render();
        }
        changed
    }

    fn go_to_page_index(&mut self, page_idx: usize) -> bool {
        self.leave_part();
        let s = &mut self.sessions[self.active_session];
        let start = s
            .layout_cache
            .page_start(page_idx, &s.document, self.renderer.catalog());
        self.sync_config_from_active();
        let s = &mut self.sessions[self.active_session];
        let layout =
            self.renderer.visible_layout(&s.document, &self.config, &mut s.layout_cache).0;
        let (tok, disp_num, target_scroll_y, is_fit) = {
            let s = self.active();
            let pages = &layout.pages;
            let Some(pg) = pages.get(page_idx) else {
                return false;
            };
            let min = s.document.min_cursor();
            let tok = start.unwrap_or(min).max(min);
            let disp_num = pg.displayed_page_number;
            let is_fit = s.view() == ViewMode::FitPage;
            let target_y = if is_fit {
                0
            } else {
                // The same steps as the canvas: a whole number of WPU per pixel.
                let zoom_scale = if s.zoom_percent != 100 {
                    12.0 / (wp_render::ScaleRatio::wpu_per_pixel(s.zoom_percent) as f32)
                } else {
                    1.0
                };
                let mut ty = 0i32;
                for (i, p) in pages.iter().enumerate() {
                    if i == page_idx {
                        break;
                    }
                    let ph = ((Wpu(p.page_height_wpu).to_pixels(self.config.dpi) as f32)
                        * zoom_scale)
                        .round() as i32;
                    ty += ph + wp_render::INTER_PAGE_GAP_PX;
                }
                ty
            };
            (tok, disp_num, target_y, is_fit)
        };
        let s = self.active_mut();
        s.selection_anchor = None;
        s.document.set_cursor(tok);
        s.preferred_x_wpu = None;
        if is_fit {
            s.page_index = Some(page_idx);
        } else {
            s.scroll_y_px = target_scroll_y;
        }
        self.note_activity();
        self.clamp_scroll();
        self.re_render();
        self.set_status_message(format!("Page {disp_num}"));
        true
    }

    /// Lay the document out to its end, so that page numbers and the page count are exact.
    pub fn finish_layout(&mut self) {
        self.flush_render();
        if !self.layout_complete() {
            let index = self.page_session();
            let s = &mut self.sessions[index];
            s.layout_cache
                .ensure_page(usize::MAX, &s.document, self.renderer.catalog());
            self.re_render();
        }
    }

    pub fn go_to_page(&mut self, page_num: usize) -> bool {
        self.finish_layout();
        let target_idx = {
            let pages = &self.rendered().document_layout.pages;
            if pages.is_empty() {
                return false;
            }
            pages
                .iter()
                .position(|p| p.displayed_page_number as usize == page_num)
                .or_else(|| {
                    let i = page_num.saturating_sub(1);
                    if i < pages.len() {
                        Some(i)
                    } else {
                        None
                    }
                })
        };
        let Some(idx) = target_idx else {
            return false;
        };
        self.go_to_page_index(idx)
    }

    pub fn go_to_prev_page(&mut self) -> bool {
        let cur = self.current_page_index();
        if cur == 0 {
            return false;
        }
        self.go_to_page_index(cur - 1)
    }

    pub fn go_to_next_page(&mut self) -> bool {
        let cur = self.current_page_index();
        let total = self.page_count();
        if cur + 1 >= total {
            return false;
        }
        self.go_to_page_index(cur + 1)
    }

    pub fn set_font_face_only(&mut self, family: &str) {
        if self.selects_parts() {
            return self.on_every_part(|s| s.set_font_face_only(family));
        }
        let size = f64::from(self.font_and_layout_at_cursor().1) / 50.0;
        self.note_font(family, size);
        self.change_font(Some(family), None);
        self.macro_recorder.record(RecordedAction::FontFace {
            family: family.to_string(),
            size_pt: None,
        });
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    pub fn set_font_size_only(&mut self, size_pt: f64) {
        if self.selects_parts() {
            return self.on_every_part(|s| s.set_font_size_only(size_pt));
        }
        let clamped_pt = size_pt.clamp(4.0, 144.0);
        let size_50pt = (clamped_pt * 50.0).round() as u32;
        self.change_font(None, Some(size_50pt));
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    pub fn insert_justification(&mut self, just: Justification) {
        if self.justify_cells(just) {
            return self.macro_recorder.record(RecordedAction::Justification(just));
        }
        if self.selects_parts() {
            return self.on_every_part(|s| s.insert_justification(just));
        }
        self.change_justification(just);
        self.macro_recorder
            .record(RecordedAction::Justification(just));
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    pub fn insert_line_spacing(&mut self, spacing: f64) {
        if self.selects_parts() {
            return self.on_every_part(|s| s.insert_line_spacing(spacing));
        }
        let sp = spacing.clamp(0.5, 8.0);
        self.change_line_spacing(sp);
        self.macro_recorder.record(RecordedAction::LineSpacing(sp));
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    pub fn apply_font_selection(
        &mut self,
        family: &str,
        size_pt: f64,
        color_rgb: Option<[u8; 3]>,
        attrs: &[Attribute],
    ) {
        if self.selects_parts() {
            return self.on_every_part(|s| s.apply_font_selection(family, size_pt, color_rgb, attrs));
        }
        let clamped_pt = size_pt.clamp(4.0, 144.0);
        self.note_font(family, clamped_pt);
        let size_50pt = (clamped_pt * 50.0).round() as u32;
        let cur_sel = self.normalized_selection();
        let mut toggled_attrs = Vec::new();
        let in_style = self.active().part.as_ref().is_some_and(|p| p.style.is_some());
        // Only what the dialog changed gets codes.
        let at = cur_sel.map_or(self.document().cursor(), |s| s.0 + 1);
        let now = self.format_at(at).map(|f| (f.family().to_string(), f.size_50pt()));
        let now = now.unwrap_or_else(|| self.initial_font());
        let face = Some(family).filter(|f| cur_sel.is_some() || *f != now.0);
        let size = Some(size_50pt).filter(|s| cur_sel.is_some() || *s != now.1);
        let behind = cur_sel.map(|(_, hi)| {
            let after = self.format_at(hi).map(|f| (f.family().to_string(), f.size_50pt()));
            (after.unwrap_or_else(|| self.initial_font()), crate::block_format::color_at(self.document(), hi))
        });
        self.edit_with_undo(|doc, sel| {
            if let (Some((lo, hi)), Some((font, color))) = (cur_sel, &behind) {
                let (mut lo, mut hi) = crate::block_format::set_font(doc, (face, size), font, lo, hi);
                if let Some(rgb) = color_rgb {
                    (lo, hi) = crate::block_format::set_color(doc, rgb, *color, lo, hi);
                }
                for &attr in attrs {
                    doc.apply_attribute_to_range(attr, lo, hi);
                }
                *sel = None;
            } else {
                match (face, size) {
                    (Some(face), _) => {
                        doc.insert_font_face(face, size);
                    }
                    (None, Some(size)) => doc.insert_font_size(size),
                    (None, None) => {}
                }
                if let Some([r, g, b]) = color_rgb {
                    doc.insert_text_color(r, g, b);
                }
                for &attr in attrs {
                    if !doc.is_attribute_active(attr) {
                        if in_style {
                            doc.switch_in_style(attr);
                        } else {
                            doc.toggle_attribute(attr);
                        }
                        toggled_attrs.push(attr);
                    }
                }
            }
        });
        for attr in toggled_attrs {
            self.macro_recorder.record(RecordedAction::ToggleAttr(attr));
        }
        self.macro_recorder.record(RecordedAction::FontFace {
            family: family.to_string(),
            size_pt: Some(clamped_pt),
        });
        if let Some([r, g, b]) = color_rgb {
            self.macro_recorder
                .record(RecordedAction::TextColor { r, g, b });
        }
        self.active_mut().dirty = true;
        self.active_mut().preferred_x_wpu = None;
        self.note_activity();
        self.re_render_at_caret();
    }

    pub fn document_summary(&self) -> Option<DocumentSummary> {
        self.active().document.document_summary()
    }

    pub fn set_document_summary(&mut self, summary: &DocumentSummary) {
        self.edit_with_undo(|doc, _| {
            doc.set_document_summary(summary);
        });
        self.active_mut().dirty = true;
        self.set_status_message("Updated Document Summary");
    }

    pub fn window_title(&self) -> String {
        let s = self.active();
        let name = s.shown_name();
        let star = if s.dirty { " *" } else { "" };
        if self.windows() <= 1 {
            format!("wordexact — {name}{star}")
        } else {
            format!(
                "wordexact — {name}{star} [{}/{}]",
                self.page_session() + 1,
                self.windows()
            )
        }
    }

    /// Left status bar well: active font family, size, and bold/italic/underline indicators.
    pub fn status_font_text(&self) -> String {
        let (family, size_50pt, _) = self.active_font_info();
        let doc = &self.active().document;
        let fmt = self.caret_format();
        let has = |a| {
            fmt.as_ref()
                .map_or_else(|| doc.is_attribute_active(a), |f| f.has(a))
        };
        let pt = size_50pt as f32 / 50.0;
        let pt_str = if (pt - pt.round()).abs() < 0.05 {
            format!("{:.0}pt", pt.round())
        } else {
            format!("{pt:.1}pt")
        };
        let mut flags = String::new();
        if has(Attribute::Bold) {
            flags.push('B');
        }
        if has(Attribute::Italic) {
            if !flags.is_empty() {
                flags.push(' ');
            }
            flags.push('I');
        }
        if has(Attribute::Underline) {
            if !flags.is_empty() {
                flags.push(' ');
            }
            flags.push('U');
        }
        if flags.is_empty() {
            format!(" {family} {pt_str}")
        } else {
            format!(" {family} {pt_str} [{flags}]")
        }
    }

    /// Dedicated Insert/Typeover well label for the interactive Application Bar.
    pub fn status_insert_mode_text(&self) -> &'static str {
        if self.select_mode {
            " Select"
        } else if self.typeover_mode {
            " Typeover"
        } else {
            " Insert"
        }
    }

    /// Center status bar well: transient message or mode + Reveal Codes state.
    pub fn status_mode_text(&self) -> String {
        let rec_prefix =
            if self.macro_recorder.is_recording() && self.preferences.app_bar.show_macro_status {
                if self.macro_recorder.is_paused() {
                    "REC (Paused)  |  "
                } else {
                    "REC  |  "
                }
            } else {
                ""
            };
        if let Some(msg) = &self.status_message {
            return format!(" {rec_prefix}{msg}");
        }
        let reveal = if self.config.show_reveal_codes {
            "On"
        } else {
            "Off"
        };
        if let Some((lo, hi)) = self.normalized_selection() {
            let n = self.active().document.plain_text_range(lo, hi).chars().count();
            format!(" {rec_prefix}Select ({n} chars)  |  Reveal Codes: {reveal}")
        } else {
            let mode = if self.typeover_mode {
                "Typeover"
            } else {
                "Insert"
            };
            format!(" {rec_prefix}{mode}  |  Reveal Codes: {reveal}")
        }
    }

    /// The position of the caret by the widths of the layout, as WP shows it: text in a font of the printer
    /// is drawn with others.
    fn caret_position_wpu(&self, caret: &wp_core::DocumentCursor) -> i32 {
        let pages = &self.rendered().document_layout.pages;
        let line = pages.get(caret.page_index).and_then(|p| p.lines.get(caret.cursor.line_index));
        line.filter(|l| l.y_top_wpu == caret.cursor.y_top_wpu)
            .and_then(|l| l.position_wpu(caret.cursor.token_index))
            .unwrap_or(caret.cursor.x_wpu)
    }

    /// Right status bar well: position readout in the configured status bar unit.
    pub fn status_position_text(&self) -> String {
        let unit = self.preferences.display.status_bar_units;
        let doc = &self.active().document;
        let (pg, ln_wpu, pos_wpu) = match self.rendered().document_layout.cursor {
            Some(dc) => (
                dc.displayed_page_number,
                Wpu(dc.cursor.y_top_wpu),
                Wpu(self.caret_position_wpu(&dc)),
            ),
            None => (
                1,
                Wpu(doc.page().margin_top.0),
                Wpu(doc.page().margin_left.0),
            ),
        };
        // As WP's application bar writes it: `Pg 1 Ln 1" Pos 1.5"`, without trailing zeros.
        let short = |text: String| {
            let digits = text.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'));
            let (number, unit) = text.split_at(digits.unwrap_or(text.len()));
            if number.contains('.') {
                format!("{}{unit}", number.trim_end_matches('0').trim_end_matches('.'))
            } else {
                text
            }
        };
        format!(
            " Pg {pg} Ln {} Pos {}",
            short(unit.format_wpu(ln_wpu)),
            short(unit.format_wpu(pos_wpu))
        )
    }

    pub fn word_count_stats(&self) -> DocumentStats {
        let doc = &self.active().document;
        let layout = self
            .renderer
            .layout_document(doc, self.config.enable_kerning);
        let plain = doc.plain_text();
        let words = plain.split_whitespace().count();
        let characters = plain.chars().count();
        let pages = layout.page_count();
        let lines = layout.total_body_lines();
        let tokens = doc.tokens().len();
        let formatting_codes = doc
            .tokens()
            .iter()
            .filter(|t| !matches!(t, Token::Char(_)))
            .count();
        let packet_count = doc.wpd_prefix().map(|p| p.packets.len()).unwrap_or(0);
        DocumentStats {
            pages,
            words,
            characters,
            lines,
            tokens,
            formatting_codes,
            packet_count,
        }
    }

    /// Compute the deterministic lowercase hex SHA-256 digest of the RGBA framebuffer bytes.
    pub fn rgba_sha256_hex(&self) -> String {
        sha256_hex(self.rendered().buffer.as_bytes())
    }
}

trait DefaultViewExt {
    fn apply_to_render_view(&self, mode: &mut ViewMode);
}

impl DefaultViewExt for wp_core::DefaultViewPref {
    fn apply_to_render_view(&self, mode: &mut ViewMode) {
        *mode = match self {
            wp_core::DefaultViewPref::FitPage => ViewMode::FitPage,
            wp_core::DefaultViewPref::Page => ViewMode::PageDirect,
            wp_core::DefaultViewPref::Draft => ViewMode::Draft,
            wp_core::DefaultViewPref::TwoPage => ViewMode::TwoPage,
        };
    }
}

/// A recorded macro that could not be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsavedMacro {
    pub source: String,
    pub message: String,
}

/// Write macro source as a `.wcm` file, creating its folder. Returns the size of the file.
pub fn write_macro_file(path: &Path, source: &str) -> Result<usize, String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
        }
    }
    let bytes = encode_wcm_bytes(source);
    wp_core::atomic_write(path, &bytes)
        .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    Ok(bytes.len())
}

/// Give the memory back to the system that was used for a while and is free again. Reading a
/// file takes several times the room of the document it becomes (the bytes, a list of 16-byte
/// tokens, what the converters build), and the C library keeps what was freed for later unless
/// it is told otherwise. Only glibc has the call; elsewhere nothing is done.
pub fn release_freed_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        // SAFETY: `malloc_trim` may be called at any time; it takes the allocator's own locks.
        unsafe {
            malloc_trim(0);
        }
    }
}

/// Why a document is not saved to a file that is open elsewhere.
const IN_USE: &str = "is open in another window or program. Save the document under another name.";

/// File a macro's current document belongs to, and the revision that file holds.
struct MacroFileState {
    path: Option<String>,
    password: Option<String>,
    /// Format of that file when the document was last read from it or written to it.
    format: wp_core::DocumentFormat,
    lock: FileLock,
    clean_rev: Option<(u64, u64)>,
    /// The macro opened, saved or created the document.
    file_changed: bool,
}

impl MacroFileState {
    fn is_clean(&self, doc: &Document) -> bool {
        self.clean_rev == Some((doc.doc_id(), doc.revision()))
    }

    fn apply_to(self, s: &mut DocumentSession) {
        s.dirty = !self.is_clean(&s.document);
        s.file_lock = self.lock;
        if !self.file_changed {
            return;
        }
        s.recovered = None;
        s.password = self.password;
        s.file_path = self.path.map(PathBuf::from);
        s.disk_format = self.format;
    }
}

struct GuiMacroHost<'a> {
    doc: &'a mut Document,
    selection_anchor: &'a mut Option<usize>,
    show_reveal_codes: &'a mut bool,
    show_spell_as_you_go: &'a mut bool,
    spell_dict: &'a mut wp_core::SpellDictionary,
    quick_correct: &'a mut wp_core::QuickCorrectEngine,
    thesaurus: &'a std::cell::LazyCell<wp_core::Thesaurus>,
    prefs: &'a Preferences,
    file: MacroFileState,
    /// Documents the macro left for another one (`FileNew`, `FileOpen`, ...).
    displaced: Vec<(Document, MacroFileState)>,
    clipboard: &'a mut String,
    messages: &'a mut Vec<String>,
    save_warning: &'a mut Option<String>,
    layout: wp_core::MacroLayout<'a>,
    interactive: bool,
    wanted: Vec<crate::canvas::UiAction>,
}

impl MacroHost for GuiMacroHost<'_> {
    fn show_dialog(&mut self, dialog: &mut wp_core::macro_dialogs::MacroDialog) -> Option<String> {
        // Tests and captures have no window to show it in.
        if !self.interactive {
            return None;
        }
        crate::macro_forms::show_dialog(dialog)
    }
    fn get_string(&mut self, prompt: &str, title: &str) -> Option<String> {
        if !self.interactive {
            return None;
        }
        crate::reference_forms::ask_name(if title.is_empty() { "Macro" } else { title }, prompt, "")
    }
    fn open_dialog(&mut self, name: &str) -> bool {
        let action = crate::tools_actions::dialog_for_command(name);
        let known = action.is_some();
        self.wanted.extend(action);
        known
    }
    fn laid_out(&self) -> Option<std::sync::Arc<wp_core::DocumentLayout>> {
        Some(self.layout.of(self.doc))
    }
    fn laid_out_for_print(&self) -> Option<wp_core::DocumentLayout> {
        Some(self.layout.printed(self.doc))
    }
    fn document(&self) -> &Document {
        self.doc
    }
    fn document_mut(&mut self) -> &mut Document {
        self.doc
    }
    fn selection_anchor(&self) -> Option<usize> {
        *self.selection_anchor
    }
    fn set_selection_anchor(&mut self, anchor: Option<usize>) {
        *self.selection_anchor = anchor;
    }
    fn show_reveal_codes(&self) -> bool {
        *self.show_reveal_codes
    }
    fn set_show_reveal_codes(&mut self, show: bool) {
        *self.show_reveal_codes = show;
    }
    fn preferences(&self) -> &Preferences {
        self.prefs
    }
    fn doc_path(&self) -> Option<&str> {
        self.file.path.as_deref()
    }
    fn set_doc_path(&mut self, path: Option<String>) {
        let file = path.as_deref().map(Path::new).filter(|p| p.is_file());
        self.file.format = file
            .and_then(|p| Some(wp_core::detect_format(&fs::read(p).ok()?, Some(p))))
            .unwrap_or(wp_core::DocumentFormat::Wpd68);
        // What the document had of a file is given back first: it can be the same one.
        self.file.lock = FileLock::None;
        self.file.lock = file.map_or(FileLock::None, FileLock::take);
        self.file.path = path;
        self.file.file_changed = true;
        self.file.clean_rev = Some((self.doc.doc_id(), self.doc.revision()));
    }
    fn set_doc_password(&mut self, password: Option<String>) {
        self.file.password = password;
    }
    fn doc_password(&self) -> Option<&str> {
        self.file.password.as_deref()
    }
    fn file_in_use(&self, path: &str) -> bool {
        self.file.lock.refuses(self.file.path.as_deref().map(Path::new), Path::new(path))
    }
    fn write_document(&mut self, path: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.file.lock = FileLock::None;
        wp_core::atomic_write(path, bytes).inspect_err(|_| {
            self.file.lock = self.file.path.as_deref().map_or(FileLock::None, |p| FileLock::take(Path::new(p)));
        })
    }
    fn on_save_warning(&mut self, msg: &str) {
        *self.save_warning = Some(msg.to_string());
    }
    fn set_document(&mut self, doc: Document) {
        let old = std::mem::replace(&mut *self.doc, doc);
        let untitled = MacroFileState {
            path: None,
            password: None,
            format: wp_core::DocumentFormat::Wpd68,
            lock: FileLock::None,
            clean_rev: None,
            file_changed: true,
        };
        let old_file = std::mem::replace(&mut self.file, untitled);
        self.displaced.push((old, old_file));
        *self.selection_anchor = None;
    }
    fn clipboard_get(&self) -> String {
        self.clipboard.clone()
    }
    fn clipboard_set(&mut self, text: &str) {
        *self.clipboard = text.to_string();
    }
    fn log_message(&mut self, msg: &str) {
        self.messages.push(msg.to_string());
    }
    fn spell_dictionary_mut(&mut self) -> Option<&mut wp_core::SpellDictionary> {
        Some(self.spell_dict)
    }
    fn quick_correct_mut(&mut self) -> Option<&mut wp_core::QuickCorrectEngine> {
        Some(self.quick_correct)
    }
    fn thesaurus(&self) -> Option<&wp_core::Thesaurus> {
        Some(self.thesaurus)
    }
    fn show_spell_as_you_go(&self) -> bool {
        *self.show_spell_as_you_go
    }
    fn set_spell_as_you_go(&mut self, on: bool) {
        *self.show_spell_as_you_go = on;
    }
}

pub use wp_core::sha256_hex;

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state(text: &str, show_reveal_codes: bool) -> AppState {
        let mut doc = Document::new();
        if !text.is_empty() {
            doc.insert_str(text);
        }
        let cfg = RenderConfig {
            width_px: 850,
            height_px: 568,
            show_reveal_codes,
            show_cursor: true,
            ..RenderConfig::default()
        };
        AppState::new(doc, cfg)
    }

    fn selected(state: &AppState) -> String {
        let (lo, hi) = state.normalized_selection().unwrap_or((0, 0));
        state.document().plain_text_range(lo, hi)
    }

    /// What WP 8.1 selected in the same text (docs/re/30-menu-inventory.md).
    #[test]
    fn select_sentence_and_paragraph_take_what_wp_takes() {
        let mut state = test_state("Aaa bbb.  Ccc ddd? Eee fff! Ggg.\nSecond para\nThird", false);
        state.move_doc_start(false);
        for _ in 0..11 {
            state.move_right(false);
        }
        state.select_sentence();
        assert_eq!(selected(&state), "Ccc ddd? ");
        state.move_doc_start(false);
        state.select_sentence();
        assert_eq!(selected(&state), "Aaa bbb.  ");
        state.move_line_end(false);
        state.select_sentence();
        assert_eq!(selected(&state), "Ggg.", "the last sentence stops before the hard return");
        state.select_paragraph();
        assert_eq!(selected(&state), "Aaa bbb.  Ccc ddd? Eee fff! Ggg.\n");
        state.move_doc_end(false);
        state.select_paragraph();
        assert_eq!(selected(&state), "Third");
        state.select_sentence();
        assert_eq!(selected(&state), "Third", "a paragraph without an end mark is one sentence");
    }

    #[test]
    fn select_page_takes_the_page_of_the_cursor() {
        let mut doc = Document::new();
        doc.insert_str("first page");
        doc.insert_token(Token::HardPage);
        doc.insert_str("second page");
        doc.insert_token(Token::HardPage);
        doc.insert_str("third");
        let cfg = RenderConfig {
            width_px: 850,
            height_px: 568,
            ..RenderConfig::default()
        };
        let mut state = AppState::new(doc, cfg);
        state.move_doc_start(false);
        state.select_page();
        assert_eq!(selected(&state), "first page\n");
        state.go_to_page(2);
        state.select_page();
        assert_eq!(selected(&state), "second page\n");
        state.move_doc_end(false);
        state.select_page();
        assert_eq!(selected(&state), "third");
    }

    #[test]
    fn append_adds_to_the_clipboard_and_keeps_the_codes() {
        let mut doc = Document::new();
        doc.insert_str("one ");
        doc.insert_token(Token::AttrOn(Attribute::Bold));
        doc.insert_str("two");
        doc.insert_token(Token::AttrOff(Attribute::Bold));
        let cfg = RenderConfig {
            width_px: 850,
            height_px: 568,
            ..RenderConfig::default()
        };
        let mut state = AppState::new(doc, cfg);
        assert_eq!(state.append_to_clipboard(), None, "nothing selected");
        state.move_doc_start(false);
        for _ in 0..4 {
            state.move_right(true);
        }
        assert_eq!(state.copy().as_deref(), Some("one "));
        state.move_doc_end(false);
        state.select_paragraph();
        let all = state.append_to_clipboard().expect("a selection");
        assert_eq!(all, "one one two");
        state.move_doc_end(false);
        state.paste(&all);
        let codes = state.document().reveal_codes_string();
        assert!(codes.ends_with("one one [Bold On]two[Bold Off]"), "{codes}");
    }

    #[test]
    fn paste_special_unformatted_drops_the_codes_once() {
        let mut doc = Document::new();
        doc.insert_token(Token::AttrOn(Attribute::Bold));
        doc.insert_str("bold");
        doc.insert_token(Token::AttrOff(Attribute::Bold));
        let cfg = RenderConfig {
            width_px: 850,
            height_px: 568,
            ..RenderConfig::default()
        };
        let mut state = AppState::new(doc, cfg);
        state.select_all();
        let text = state.copy().expect("a selection");
        state.move_doc_end(false);
        state.paste_unformatted_next();
        state.paste(&text);
        assert!(state.document().reveal_codes_string().ends_with("[Bold Off] bold"));
        state.paste(&text);
        let codes = state.document().reveal_codes_string();
        assert!(codes.ends_with("[Bold Off] bold [Bold On]bold[Bold Off]"), "{codes}");
    }

    #[test]
    fn the_history_names_edits_and_undoes_several_at_once() {
        let mut state = test_state("", false);
        state.insert_text("one");
        state.toggle_attribute(Attribute::Bold);
        state.insert_text("two");
        state.delete_backward();
        let (undo, redo) = state.undo_history();
        assert_eq!(undo.first(), Some(&"Delete"));
        assert!(undo.contains(&"Type") && undo.contains(&"Insert Code"), "{undo:?}");
        assert!(redo.is_empty());
        let n = undo.len();
        assert_eq!(state.undo_many(2, false), 2);
        let (undo, redo) = state.undo_history();
        assert_eq!((undo.len(), redo.len()), (n - 2, 2));
        assert_eq!(state.undo_many(99, true), 2, "stops when nothing is left");
        assert_eq!(state.undo_history().0.len(), n);
    }

    #[test]
    fn repeat_next_action_counts_for_one_typing_or_cursor_action() {
        use crate::canvas::UiAction;
        let mut state = test_state("", false);
        assert_eq!(state.take_repeat_for(&UiAction::InsertText("x".into())), 1);
        state.set_repeat_next(8);
        assert_eq!(state.take_repeat_for(&UiAction::InsertText("x".into())), 8);
        assert_eq!(state.take_repeat_for(&UiAction::InsertText("x".into())), 1, "used up");
        state.set_repeat_next(5);
        assert_eq!(state.take_repeat_for(&UiAction::ShowFontDialog), 1, "a dialog is not repeated");
        assert_eq!(state.take_repeat_for(&UiAction::MoveRight(false)), 1, "and ends the repeat");
        // Edit > Paste: the text comes after the command.
        state.set_repeat_next(3);
        assert_eq!(state.take_repeat_for(&UiAction::RequestPaste), 1);
        assert_eq!(state.take_repeat_for(&UiAction::PasteText("x".into())), 3);
    }

    #[test]
    fn select_mode_extends_the_selection_with_plain_cursor_keys() {
        let mut state = test_state("one two three", false);
        state.move_doc_start(false);
        let start = state.document().cursor();
        state.move_right(false);
        assert_eq!(state.selection_pair(), None);
        state.move_doc_start(false);
        state.toggle_select_mode();
        assert_eq!(state.status_insert_mode_text(), " Select");
        state.move_right(false);
        state.move_right(false);
        state.move_right(false);
        assert_eq!(state.selection_pair(), Some((start, start + 3)));
        // Back over the start and out again: the anchor stays where F8 was pressed.
        for _ in 0..3 {
            state.move_left(false);
        }
        state.move_right(false);
        assert_eq!(state.selection_pair(), Some((start, start + 1)));
        state.toggle_select_mode();
        assert_eq!(state.selection_pair(), None);
        assert_eq!(state.status_insert_mode_text(), " Insert");
        state.move_right(false);
        assert_eq!(state.selection_pair(), None);
    }

    #[test]
    fn the_zoom_dialog_fits_the_page_or_its_margins_to_the_window() {
        let mut state = test_state("text", false);
        assert_eq!(state.zoom_choice(), ZoomChoice::Percent(100));
        // The page is 8.5 inches wide and the text 6.5; at 100 dpi the window shows 8.5 inches.
        assert_eq!(state.zoom_percent_for_width(false), 100);
        assert_eq!(state.zoom_percent_for_width(true), 130);
        state.resize(425, 568);
        assert_eq!(state.zoom_percent_for_width(false), 50);
        state.resize(850, 568);
        state.apply_zoom_choice(ZoomChoice::MarginWidth);
        assert_eq!(state.zoom_choice(), ZoomChoice::Percent(130));
        state.apply_zoom_choice(ZoomChoice::Percent(75));
        assert_eq!(state.zoom_choice(), ZoomChoice::Percent(75));
        state.apply_zoom_choice(ZoomChoice::FullPage);
        assert_eq!(state.zoom_choice(), ZoomChoice::FullPage);
        state.apply_zoom_choice(ZoomChoice::PageWidth);
        assert_eq!(state.zoom_choice(), ZoomChoice::Percent(100));
    }

    #[test]
    fn the_filename_code_follows_the_name_the_document_is_saved_under() {
        let dir = std::env::temp_dir().join(format!("wx_fname_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut state = test_state("", false);
        state.insert_text("File: ");
        state.insert_filename(false);
        assert_eq!(state.document().plain_text(), "File: ", "no name before the first save");
        let first = dir.join("first.wpd");
        state.save_document_file(&first, None, None).unwrap();
        assert_eq!(state.document().plain_text(), "File: first.wpd");
        assert!(!state.is_dirty(), "the new name is no change to save");
        // As in WP, the file of that save still holds the name from before (none here); the
        // next save writes the name.
        let saved = Document::from_wpd_bytes(&fs::read(&first).unwrap()).unwrap();
        assert_eq!(saved.plain_text(), "File: ");
        state.save_document_file(&first, None, None).unwrap();
        let saved = Document::from_wpd_bytes(&fs::read(&first).unwrap()).unwrap();
        assert_eq!(saved.plain_text(), "File: first.wpd");
        assert!(saved.reveal_codes_string().contains("[Filename]first.wpd"));
        // Opened under another name, it shows that name; with the path, the whole path.
        let second = dir.join("second.wpd");
        fs::copy(&first, &second).unwrap();
        let mut other = test_state("", false);
        other.open_document_file(&second, false, None).unwrap();
        assert_eq!(other.document().plain_text(), "File: second.wpd");
        other.move_doc_end(false);
        other.insert_text(" ");
        other.insert_filename(true);
        let want = format!("File: second.wpd {}", second.display());
        assert_eq!(other.document().plain_text(), want);
        fs::remove_dir_all(&dir).ok();
    }

    /// The name written by a save is no edit: what was typed before it is still undone whole.
    #[test]
    fn undo_after_a_save_that_changed_a_filename_removes_what_was_typed() {
        let dir = std::env::temp_dir().join(format!("wx_fname_undo_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut state = test_state("", false);
        state.insert_filename(false);
        state.insert_text(" tail");
        state.save_document_file(&dir.join("a_long_name.wpd"), None, None).unwrap();
        assert_eq!(state.document().plain_text(), "a_long_name.wpd tail");
        // The first undo takes the name back, the second what was typed.
        assert!(state.undo());
        assert_eq!(state.document().plain_text(), " tail");
        assert!(state.undo());
        assert_eq!(state.document().plain_text(), "");
        assert!(state.redo() && state.redo());
        assert_eq!(state.document().plain_text(), "a_long_name.wpd tail");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn insert_file_brings_text_and_codes_of_another_document() {
        let dir = std::env::temp_dir().join(format!("wx_insfile_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut source = Document::new();
        source.insert_token(Token::AttrOn(Attribute::Bold));
        source.insert_str("bold part");
        source.insert_token(Token::AttrOff(Attribute::Bold));
        let path = dir.join("part.wpd");
        fs::write(&path, source.to_wpd_bytes()).unwrap();
        let mut state = test_state("before  after", false);
        state.move_doc_start(false);
        for _ in 0..7 {
            state.move_right(false);
        }
        assert!(state.insert_file(&path).unwrap() > 0);
        let codes = state.document().reveal_codes_string();
        assert!(codes.ends_with("before [Bold On]bold part[Bold Off] after"), "{codes}");
        assert!(state.insert_file(&dir.join("missing.wpd")).is_err());
        state.undo();
        assert_eq!(state.document().plain_text(), "before  after");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_minimized_document_comes_back_in_the_arrangement_before() {
        let mut state = test_state("one", false);
        state.new_document_tab();
        state.set_mdi_mode(MdiMode::TiledRows);
        state.set_mdi_mode(MdiMode::Minimized);
        state.set_mdi_mode(MdiMode::Minimized);
        state.restore_document(0);
        assert_eq!((state.mdi_mode(), state.active_document_index()), (MdiMode::TiledRows, 0));
        assert_eq!(state.document().plain_text(), "one");
    }

    #[test]
    fn the_format_commands_write_wps_codes_and_can_be_undone() {
        let mut state = test_state("first\nsecond", false);
        state.set_line_height(600);
        state.insert_force_page(wp_core::codes::ForcedPage::Odd);
        state.set_paragraph_format(&wp_core::format_codes::ParagraphFormatSpec {
            left_adjust_wpu: 900,
            ..Default::default()
        });
        state.apply_m1_edit("Word/Letter Spacing", |doc, _| doc.set_letter_word_spacing(120, 100));
        let codes = state.document().reveal_codes_string();
        assert!(
            codes.ends_with("first[HRt][Ln Height][Force][Lft Mar Adj]second[Wrd/Ltr Spacing]"),
            "{codes}"
        );
        assert!(state.is_dirty());
        for _ in 0..4 {
            assert!(state.undo());
        }
        assert!(state.document().reveal_codes_string().ends_with("first[HRt]second"));
    }

    #[test]
    fn shift_f5_shows_the_whole_page_and_goes_back() {
        let mut state = test_state("text", false);
        state.set_view_mode(ViewMode::Draft);
        state.toggle_full_page_zoom();
        assert_eq!(state.active().view_mode, ViewMode::FitPage);
        state.toggle_full_page_zoom();
        assert_eq!(state.active().view_mode, ViewMode::Draft);
    }

    #[test]
    fn ctrl_d_inserts_the_date_as_text() {
        let mut state = test_state("", false);
        let before = state.document().tokens().len();
        state.insert_date_text();
        let text = state.document().plain_text();
        assert!(state.document().tokens().len() > before);
        assert!(text.chars().any(|c| c.is_ascii_digit()), "{text:?}");
    }

    #[test]
    fn moves_of_the_caret_wait_for_one_frame() {
        let steps = |defer: bool| {
            let mut state = test_state(&"A line of the ledger\n".repeat(120), true);
            state.move_doc_start(false);
            state.flush_render();
            state.defer = defer;
            for _ in 0..80 {
                state.move_down(false);
                state.move_right(false);
            }
            state.move_left(false);
            let waits = state.frame_pending();
            state.flush_render();
            (waits, state.document().cursor(), state.scroll_metrics(), state.rendered().buffer.as_bytes().to_vec())
        };
        let (now, later) = (steps(false), steps(true));
        assert!(!now.0 && later.0);
        assert_eq!((now.1, now.2), (later.1, later.2));
        assert!(now.3 == later.3, "another picture");
    }

    /// As in WP 8.1: in a heading whose style is automatic the window changes the style, with or
    /// without a block, and puts no pair of codes into the text.
    #[test]
    fn an_attribute_in_an_automatic_heading_changes_the_style() {
        for block in [false, true] {
            let mut state = AppState::new(Document::new(), RenderConfig::default());
            let bold = ([Token::AttrOn(Attribute::Bold)], [Token::AttrOff(Attribute::Bold)]);
            let doc = state.active_document_mut();
            *doc = Document::new();
            let prefix = doc.ensure_wpd_prefix_mut();
            let (pid, _) = prefix.add_style_data_packet("Heading 1", wp_core::StyleKind::Paragraph, &bold.0, &[], &[], &bold.1);
            prefix.packets.iter_mut().find(|p| p.id == pid).unwrap().data[27] |= 0x40;
            doc.insert_str("One\nTwo\nplain");
            let (start, end) = (doc.min_cursor(), doc.tokens().len());
            doc.apply_style_to_range(pid, start, end - 6);
            let o = doc.tokens().iter().position(|t| *t == Token::Char('O')).unwrap();
            doc.set_cursor(o + 2);
            state.active_mut().selection_anchor = block.then_some(o);
            let on = |s: &AppState, c: char| {
                let mut doc = s.document().clone();
                doc.set_cursor(doc.tokens().iter().position(|t| *t == Token::Char(c)).unwrap() + 1);
                doc.is_attribute_active(Attribute::Italic)
            };
            let file = |s: &AppState| {
                let doc = s.document();
                let style = doc.wpd_prefix().unwrap().packet_by_id(pid).unwrap().data.clone();
                (doc.tokens().iter().cloned().collect::<Vec<_>>(), style)
            };
            let before = file(&state);
            state.toggle_attribute(Attribute::Italic);
            assert!(on(&state, 'O') && on(&state, 'e') && on(&state, 'T') && !on(&state, 'p'), "block {block}");
            let pairs = state.document().tokens().iter().filter(|t| **t == Token::AttrOn(Attribute::Italic)).count();
            // One in the begin codes of each heading, none in the text.
            assert_eq!(pairs, 2, "block {block}");
            state.undo();
            assert!(!on(&state, 'O') && !on(&state, 'T'));
            assert_eq!(file(&state), before, "undo, block {block}");
        }
    }

    /// The Print dialog counts pages as they are printed: Courier of the printer comes in every size
    /// there, in the window in two only.
    #[test]
    fn the_print_dialog_has_the_pages_of_the_print() {
        let mut state = AppState::new(Document::new(), RenderConfig::default());
        let doc = state.active_document_mut();
        *doc = Document::new();
        doc.insert_font_face(wp_core::font_choice::PRINTER_COURIER, Some(1200));
        doc.insert_str(&"line\n".repeat(50));
        state.re_render();
        assert_eq!(state.page_count(), 1);
        assert_eq!(state.printed_page(), (2, 2));
    }

    #[test]
    fn toggle_reveal_codes_updates_state_and_framebuffer() {
        let mut state = test_state("WordPerfect 8.1", false);
        let initial_bytes = state.framebuffer().as_bytes().to_vec();
        assert!(state.status_mode_text().contains("Reveal Codes: Off"));

        state.toggle_reveal_codes();
        assert!(state.config().show_reveal_codes);
        assert!(state.status_mode_text().contains("Reveal Codes: On"));
        assert_ne!(state.framebuffer().as_bytes(), initial_bytes.as_slice());
    }

    #[test]
    fn typing_editing_and_undo_redo_work() {
        let mut state = test_state("", true);
        state.insert_text("Hello ");
        state.toggle_attribute(Attribute::Bold);
        state.insert_text("Motif");
        state.toggle_attribute(Attribute::Bold);
        state.insert_token(Token::HardReturn);
        state.insert_text("Line 2");
        assert!(state.is_dirty());
        assert_eq!(
            state.document().reveal_codes_string(),
            "Hello [Bold On]Motif[Bold Off][HRt]Line 2"
        );

        state.delete_backward();
        assert_eq!(state.document().plain_text(), "Hello Motif\nLine ");
        state.move_left(false);
        state.delete_forward();
        assert_eq!(state.document().plain_text(), "Hello Motif\nLine");

        assert!(state.undo());
        assert_eq!(state.document().plain_text(), "Hello Motif\nLine ");
        assert!(state.redo());
        assert_eq!(state.document().plain_text(), "Hello Motif\nLine");

        state.insert_token(Token::HardSpace);
        assert!(state.document().reveal_codes_string().ends_with("[HSpc]"));
    }

    #[test]
    fn selection_formatting_cut_copy_paste_and_mouse_clicks() {
        let mut state = test_state("Alpha Beta Gamma", true);
        state.move_doc_start(false);
        state.move_right(true);
        state.move_right(true);
        state.move_right(true);
        state.move_right(true);
        state.move_right(true);
        assert_eq!(state.normalized_selection(), Some((0, 5)));
        assert!(state.status_mode_text().contains("Select (5 chars)"));

        // Applying attribute to selection wraps it cleanly.
        state.toggle_attribute(Attribute::Bold);
        assert_eq!(state.selection_pair(), None);
        assert_eq!(
            state.document().reveal_codes_string(),
            "[Bold On]Alpha[Bold Off] Beta Gamma"
        );

        // Select "Alpha" inside bold span, copy rich tokens, paste at end.
        state.set_file_path(None);
        state.move_doc_start(false);
        state.move_right(false); // after [Bold On]
        for _ in 0..5 {
            state.move_right(true);
        }
        let copied = state.copy().expect("should copy");
        assert_eq!(copied, "Alpha");
        state.move_doc_end(false);
        state.insert_text(" ");
        state.paste("Alpha");
        assert_eq!(
            state.document().reveal_codes_string(),
            "[Bold On]Alpha[Bold Off] Beta Gamma [Bold On]Alpha[Bold Off]"
        );

        // Select all & cut empties document cleanly.
        state.select_all();
        assert_eq!(state.cut().as_deref(), Some("Alpha Beta Gamma Alpha"));
        assert_eq!(state.document().plain_text(), "");
        assert!(state.undo());
        assert_eq!(state.document().plain_text(), "Alpha Beta Gamma Alpha");

        // Double-click and triple-click via document pixel coordinates.
        let g = &state.rendered().layout.lines[0].glyphs[1];
        let gx = state.rendered().sheet_x_px + Wpu(g.x_wpu).to_pixels(state.config().dpi) + 1;
        let gy = state.rendered().sheet_y_px
            + Wpu(state.rendered().layout.lines[0].y_top_wpu).to_pixels(state.config().dpi)
            + 5;
        assert!(matches!(
            state.click_at(gx, gy, 1, false),
            CanvasHit::Document { .. }
        ));
        assert_eq!(state.normalized_selection(), Some((1, 6)));

        assert!(matches!(
            state.click_at(gx, gy, 2, false),
            CanvasHit::Document { .. }
        ));
        assert_eq!(
            state.normalized_selection(),
            Some((0, state.document().tokens().len()))
        );
    }

    #[test]
    fn reveal_codes_click_and_divider_drag_work() {
        let mut state = test_state("Hello world", true);
        let orig_ratio_bps = state.config().reveal_codes_ratio_bps;
        let hb = *state.rendered().reveal_hits.first().expect("reveal hit");
        assert!(matches!(
            state.click_at(hb.x + 1, hb.y + 4, 0, false),
            CanvasHit::RevealCodes { token_index: 0 }
        ));
        assert_eq!(state.document().cursor(), 0);

        state.set_reveal_codes_ratio_from_y(284);
        assert!(state.config().reveal_codes_ratio_bps > orig_ratio_bps);
        assert!(state.config().reveal_codes_ratio_bps.abs_diff(5000) < 200);
    }

    #[test]
    fn blinking_cursor_and_status_position_readout() {
        let mut state = test_state("Line one\nLine two", true);
        state.move_doc_start(false);
        assert_eq!(state.status_position_text(), " Pg 1 Ln 1\" Pos 1\"");

        // Moving to line 2 advances Ln from 1.00" to 1.19" (224 WPU = 0.1867").
        state.move_down(false);
        assert_eq!(state.status_position_text(), " Pg 1 Ln 1.19\" Pos 1\"");

        // Within 400ms idle grace period, cursor stays solid.
        assert!(state.is_cursor_visible());
        assert!(!state.tick_cursor_blink());

        // Past idle grace, focused + no selection blinks cursor off then back on with 1px dirty rect.
        state.last_activity = Instant::now() - Duration::from_millis(500);
        let _ = state.take_last_dirty_rect();
        assert!(state.tick_cursor_blink());
        assert!(!state.is_cursor_visible());
        assert_eq!(state.peek_last_dirty_rect().unwrap().w, 1);
        let _ = state.take_last_dirty_rect();
        assert!(state.tick_cursor_blink());
        assert!(state.is_cursor_visible());
        assert_eq!(state.peek_last_dirty_rect().unwrap().w, 1);

        // Unfocused hides cursor and pauses blink.
        state.set_focus(false);
        assert!(!state.is_cursor_visible());
        assert!(!state.tick_cursor_blink());

        // Active selection keeps blink paused.
        state.set_focus(true);
        state.select_all();
        state.last_activity = Instant::now() - Duration::from_millis(500);
        assert!(!state.tick_cursor_blink());
    }

    /// Memory freed after a file was read stays with the program unless it is given back.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn freed_memory_goes_back_to_the_system() {
        let resident = || {
            let statm = std::fs::read_to_string("/proc/self/statm").unwrap();
            statm.split_whitespace().nth(1).unwrap().parse::<usize>().unwrap() * 4096
        };
        // Many small pieces, as a list of tokens with codes is; the last one stays, so that the
        // free room is not at the end of the heap, where it would be given back anyway.
        let mut pieces: Vec<Vec<u8>> = (0..400_000).map(|i| vec![i as u8; 100]).collect();
        let last = pieces.pop();
        let full = resident();
        drop(pieces);
        release_freed_memory();
        let released = resident();
        drop(last);
        // Other tests run at the same time, so only a large part of the 40 MiB is asked for.
        // (With glibc 2.39 freeing alone gave 8 MiB of them back.)
        assert!(released + 24 * 1024 * 1024 < full, "{} KiB before, {} KiB after", full / 1024, released / 1024);
    }

    #[test]
    fn wpd_roundtrip_and_sha256_vector_match() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let mut state = test_state("Roundtrip test", true);
        let hash1 = state.rgba_sha256_hex();
        let hash2 = state.rgba_sha256_hex();
        assert_eq!(hash1, hash2);

        let tmp = std::env::temp_dir().join("wordexact_gui_state_test.wpd");
        let bytes = state.save_wpd_file(&tmp).expect("save wpd");
        assert!(bytes > 0);
        assert!(!state.is_dirty());

        let mut fresh = test_state("", true);
        fresh.open_wpd_file(&tmp).expect("open wpd");
        assert_eq!(fresh.document().plain_text(), "Roundtrip test");
        assert!(!fresh.is_dirty());
        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn multipage_status_nav_scroll_and_mutators_work() {
        let mut state = test_state("", true);
        state.insert_header_footer(
            HeaderFooterKind::HeaderA,
            HeaderFooterOccurrence::Every,
            "Hdr [Pg #]/[Total Pgs]",
        );
        state.set_page_numbering(
            PageNumberPosition::BottomRight,
            PageNumberMethod::LowerRoman,
            Some(3),
            Some("Pg [Pg #]"),
        );
        state.suppress_current_page(wp_core::SUPPRESS_PAGE_NUMBER);
        state.insert_text("Page 1 body");
        state.insert_token(Token::HardPage);
        state.insert_text("Page 2 body");

        assert_eq!(state.word_count_stats().pages, 2);
        assert!(state.status_position_text().starts_with(" Pg 4 ")); // displayed 3 -> next page 4!
        assert!(state.scroll_metrics().page_h > 2200);

        // Up arrow moves across the page boundary back to displayed Page 3.
        state.move_up(false);
        assert!(state.status_position_text().starts_with(" Pg 3 "));

        // Discontinue Header A and undo restores it.
        let tokens_before = state.document().tokens().len();
        state.discontinue_header_footer(HeaderFooterKind::HeaderA);
        assert_eq!(state.document().tokens().len(), tokens_before + 1);
        assert!(state.undo());
        assert_eq!(state.document().tokens().len(), tokens_before);
    }

    #[test]
    fn phase5_m2_table_column_and_style_mutators_work() {
        let mut state = test_state("Heading text", true);
        let t0 = state.document().tokens().len();
        state.apply_builtin_heading(1);
        assert!(state.document().tokens().len() > t0);
        assert!(state.document().styles().iter().any(|s| s.name == "Heading 1"));

        let t1 = state.document().tokens().len();
        state.insert_table(3, 2);
        assert!(state.document().tokens().len() > t1);
        assert!(!state.rendered().layout.table_rules.is_empty());
        assert!(state.undo());
        assert_eq!(state.document().tokens().len(), t1);

        state.set_columns(ColumnType::Newspaper, 2, 0.5);
        state.insert_text("Col1");
        state.discontinue_columns();
        assert!(state
            .document()
            .tokens()
            .iter()
            .any(|t| matches!(t, Token::RawVariable(v) if v.column_def_info().is_some())));

        let pid = state.create_and_apply_style(
            "NoteStyle",
            StyleKind::Paragraph,
            true,
            true,
            false,
            Some(Justification::Center),
        );
        assert!(state.document().style_name_by_pid(pid).as_deref() == Some("NoteStyle"));
        assert!(state.apply_style(pid));
    }

    #[test]
    fn phase5_m3_export_and_paper_size_work() {
        let mut state = test_state("Portrait page", false);
        state.insert_token(Token::HardPage);
        state.insert_paper_size(Wpu(13_200), Wpu(10_200));
        state.insert_text("Landscape page");
        assert_eq!(state.rendered().document_layout.page_count(), 2);
        let p2 = &state.rendered().document_layout.pages[1];
        assert_eq!((p2.page_width_wpu, p2.page_height_wpu), (13_200, 10_200));

        let tmp = std::env::temp_dir().join("wp_gui_phase5_m3_test");
        let ps_path = tmp.join("out.ps");
        let pdf_path = tmp.join("out.pdf");
        let opts = ExportOptions::default();
        let ps_n = state.export_ps_file(&ps_path, &opts).unwrap();
        let pdf_n = state.export_pdf_file(&pdf_path, &opts).unwrap();
        assert!(ps_n > 100 && pdf_n > 100);
        let ps = fs::read_to_string(&ps_path).unwrap();
        assert!(ps.contains("%%PageOrientation: Landscape\n"));
        assert!(fs::read(&pdf_path).unwrap().starts_with(b"%PDF-1.4\n"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn phase5_m4_gui_state_macros_prefs_find_case_summary_and_goto() {
        let mut state = test_state("", true);
        let default_pos = state.status_position_text();
        assert!(default_pos.contains('"'), "default status bar uses inches: {default_pos}");

        // Macro record -> pause -> resume -> stop -> replay.
        state.start_macro_recording(None);
        assert!(state.is_macro_recording());
        assert!(state.status_mode_text().contains("REC"));
        state.insert_text("alpha ");
        state.toggle_macro_pause();
        assert!(state.is_macro_paused());
        assert!(state.status_mode_text().contains("Paused"));
        state.insert_text("skip ");
        state.toggle_macro_pause();
        state.toggle_attribute(Attribute::Bold);
        state.insert_text("beta");
        state.toggle_attribute(Attribute::Bold);
        state.insert_justification(Justification::Center);
        state.insert_line_spacing(1.5);
        let src = state.stop_macro_recording().unwrap();
        assert!(!src.contains("skip"));
        assert!(!state.is_macro_recording());

        let mut replay = test_state("", true);
        replay.play_macro_source(&src).unwrap();
        assert_eq!(replay.document().plain_text(), "alpha beta");
        assert!(replay
            .document()
            .reveal_codes_string()
            .contains("[Bold On]beta[Bold Off]"));
        assert!(replay.document().reveal_codes_string().contains("[Just:Center]"));

        // Find/Replace & Case conversion.
        let wrap_opts = FindOptions {
            wrap: true,
            ..FindOptions::default()
        };
        assert!(replay.find_next("beta", wrap_opts));
        assert!(replay.replace_current("beta", "gamma", wrap_opts));
        assert_eq!(replay.document().plain_text(), "alpha gamma");
        assert_eq!(replay.replace_all("alpha", "omega", wrap_opts), 1);
        assert_eq!(replay.document().plain_text(), "omega gamma");
        replay.select_all();
        assert!(replay.convert_case(CaseMode::InitialCap));
        assert_eq!(replay.document().plain_text(), "Omega Gamma");

        // Preferences (units, colors, size ratios) apply live & round-trip via INI.
        let mut prefs = Preferences::default();
        prefs.display.status_bar_units = wp_core::MeasureUnit::Centimeters;
        prefs.font.size_ratios.large_pct = 150;
        wp_core::ColorScheme::ClassicPaper.apply_to(&mut prefs.colors);
        let tmp = std::env::temp_dir().join("wp_gui_phase5_m4_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let ini_path = tmp.join("wordexact.ini");
        replay.set_preferences(prefs);
        replay.save_preferences_file(&ini_path).unwrap();
        assert!(replay.status_position_text().contains(" cm"));
        assert_eq!(replay.config().doc_bg_rgb, [252, 248, 234]);

        let mut fresh = test_state("", true);
        fresh.load_preferences_file(&ini_path).unwrap();
        assert_eq!(fresh.preferences().font.size_ratios.large_pct, 150);

        // Font selection & Document Summary (0x12).
        fresh.apply_font_selection("Helve-WP", 14.0, Some([0, 0, 128]), &[Attribute::Italic]);
        assert!(fresh.document().is_attribute_active(Attribute::Italic));
        let sum = DocumentSummary {
            descriptive_name: "GUI Summary".to_string(),
            author: "Tester".to_string(),
            ..DocumentSummary::default()
        };
        fresh.set_document_summary(&sum);
        assert_eq!(fresh.document_summary().unwrap().author, "Tester");

        // Go To page.
        fresh.insert_text("P1");
        fresh.insert_token(Token::HardPage);
        fresh.insert_text("P2");
        assert!(fresh.go_to_page(2));
        assert!(fresh.status_position_text().starts_with(" Pg 2 "));
        assert!(fresh.go_to_page(1));
        assert!(fresh.status_position_text().starts_with(" Pg 1 "));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn phase6_state_typeover_zoom_margins_page_jump_and_cursor_font_work() {
        let mut state = test_state("ab", true);
        state.move_doc_start(false);
        state.toggle_attribute(Attribute::Bold);
        state.insert_text("X");
        state.move_doc_start(false);
        state.toggle_typeover();
        assert!(state.is_typeover());
        assert_eq!(state.status_insert_mode_text(), " Typeover");
        // Typeover right before [Bold On] must NOT delete [Bold On]; it inserts before it.
        state.insert_text("Z");
        assert!(state.document().reveal_codes_string().contains("[Bold On]X[Bold Off]"));
        // Moving onto 'a' overwrites 'a' with 'Q'.
        state.move_doc_end(false);
        state.move_left(false);
        state.move_left(false);
        state.insert_text("Q");
        assert_eq!(state.document().plain_text(), "ZXQb");

        // Zoom & reset_view.
        state.set_zoom_percent(150);
        assert_eq!(state.config().zoom_percent, 150);
        state.reset_view();
        assert_eq!(state.config().zoom_percent, 100);

        // Margins from ruler + undo.
        let before_tokens = state.document().tokens().len();
        state.set_left_margin_wpu(1800);
        assert_eq!(state.active_page_margins_wpu().1, 1800);
        assert!(state.undo());
        assert_eq!(state.document().tokens().len(), before_tokens);
        state.set_right_margin_wpu(1500);
        assert_eq!(state.active_page_margins_wpu().2, 1500);

        // Multi-page prev/next navigation.
        let mut mp = test_state("P1", false);
        mp.insert_token(Token::HardPage);
        mp.insert_text("P2");
        mp.insert_token(Token::HardPage);
        mp.insert_text("P3");
        assert_eq!(mp.page_count(), 3);
        mp.move_doc_start(false);
        assert_eq!(mp.current_page_index(), 0);
        assert!(mp.go_to_next_page());
        assert_eq!(mp.current_page_index(), 1);
        assert!(mp.go_to_next_page());
        assert_eq!(mp.current_page_index(), 2);
        assert!(!mp.go_to_next_page());
        assert!(mp.go_to_prev_page());
        assert_eq!(mp.current_page_index(), 1);

        // Cursor-aware font & layout readout.
        mp.move_doc_end(false);
        mp.set_font_face_only("Helve-WP");
        mp.set_font_size_only(14.0);
        mp.insert_justification(Justification::Center);
        mp.insert_line_spacing(1.5);
        let (fam, sz, just, sp) = mp.font_and_layout_at_cursor();
        assert_eq!(fam, "Helve-WP");
        assert_eq!(sz, 700);
        assert_eq!(just, Justification::Center);
        assert!((sp - 1.5).abs() < 0.01);
    }

    #[test]
    fn note_cut_into_another_document_keeps_its_text() {
        let mut state = AppState::new(Document::new(), RenderConfig::default());
        state.insert_text("first");
        state.insert_footnote("own words");
        state.new_document_tab();
        state.insert_text("Clause");
        state.insert_footnote("citation words");
        state.select_all();
        let text = state.cut().unwrap();
        assert!(state.switch_document(0));
        state.paste(&text);
        let doc = state.document();
        let notes: Vec<String> = doc
            .tokens()
            .iter()
            .filter_map(|t| match t {
                Token::RawVariable(v) if v.group == 0xD7 && v.subgroup == 0 => {
                    let toks = doc.subdocument_tokens(v.prefix_ids()[0])?;
                    Some(toks.iter().filter_map(Token::to_plain_text).collect())
                }
                _ => None,
            })
            .collect();
        assert_eq!(notes.len(), 2);
        assert!(notes[0].contains("own words") && notes[1].contains("citation words"));
    }

    #[test]
    fn first_heading_of_a_new_document_covers_the_whole_line() {
        let mut state = AppState::new(Document::new(), RenderConfig::default());
        state.insert_text("Alpha\nclosing title");
        state.apply_builtin_heading(1);
        let codes = state.document().reveal_codes_string();
        assert!(codes.contains("Alpha[HRt][Para Style]"), "{codes}");
        assert!(codes.contains("closing title[Para Style]"), "{codes}");
    }

    #[test]
    fn phase7_mdi_sessions_delta_undo_and_doc_id_switch_work() {
        let mut state = test_state("First tab", false);
        assert_eq!(state.document_count(), 1);
        assert!(!state.tab_bar_visible());
        assert_eq!(state.window_title(), "wordexact — Document1");
        let tab1_hash = state.rgba_sha256_hex();

        // Compact delta undo across 200 char edits stays bounded and small.
        for i in 0..200 {
            let ch = (b'a' + (i % 26) as u8) as char;
            state.insert_text(&ch.to_string());
        }
        assert!(state.undo_log_bytes() < 64 * 1024, "undo_log_bytes={}", state.undo_log_bytes());
        assert!(state.window_title().starts_with("wordexact — Document1 *"));
        for _ in 0..200 {
            assert!(state.undo());
        }
        assert_eq!(state.document().plain_text(), "First tab");
        assert_eq!(state.rgba_sha256_hex(), tab1_hash);

        // Open a second tab — both tabs share one RenderedView and doc_id guard prevents stale blits.
        let tab2 = state.new_document_tab();
        assert_eq!(tab2, 1);
        assert_eq!(state.document_count(), 2);
        assert!(state.tab_bar_visible());
        assert_eq!(state.window_title(), "wordexact — Document2 [2/2]");
        state.insert_text("Second tab text");
        let tab2_hash = state.rgba_sha256_hex();
        assert_ne!(tab1_hash, tab2_hash);

        // Switching back to tab 1 restores exact pixels.
        assert!(state.switch_document(0));
        assert_eq!(state.rgba_sha256_hex(), tab1_hash);
        assert_eq!(state.window_title(), "wordexact — Document1 * [1/2]");

        // Two freshly opened `.wpd` files (both rev=1, identical Letter page_rects) must repaint.
        let mut d_a = Document::new();
        d_a.insert_str("Alpha");
        let mut d_b = Document::new();
        d_b.insert_str("Beta");
        let tmp = std::env::temp_dir().join("wp_gui_phase7_mdi_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let pa = tmp.join("a.wpd");
        let pb = tmp.join("b.wpd");
        fs::write(&pa, d_a.to_wpd_bytes()).unwrap();
        fs::write(&pb, d_b.to_wpd_bytes()).unwrap();
        let ia = state.open_wpd_in_new_tab(&pa).unwrap();
        let ha = state.rgba_sha256_hex();
        let ib = state.open_wpd_in_new_tab(&pb).unwrap();
        let hb = state.rgba_sha256_hex();
        assert_ne!(ha, hb);
        assert!(state.switch_document(ia));
        assert_eq!(state.rgba_sha256_hex(), ha);
        assert!(state.next_document());
        assert_eq!(state.active_document_index(), ib);
        assert!(state.prev_document());
        assert_eq!(state.active_document_index(), ia);
        assert_eq!(state.dirty_document_indices(), vec![0, 1]);

        // Cascade mode toggle.
        state.set_mdi_mode(MdiMode::Cascaded);
        assert_eq!(state.mdi_mode(), MdiMode::Cascaded);
        state.set_mdi_mode(MdiMode::Maximized);

        // Close tabs down to 1 -> tab bar hides again; closing last resets to fresh Document1.
        assert!(state.close_document_at(ib));
        assert!(state.close_document_at(ia));
        assert!(state.close_document_at(1));
        assert_eq!(state.document_count(), 1);
        assert!(!state.tab_bar_visible());
        assert!(state.close_active_document());
        assert_eq!(state.document_count(), 1);
        assert_eq!(state.window_title(), "wordexact — Document1");
        assert!(state.is_single_empty_untitled());
        let _ = fs::remove_dir_all(&tmp);
    }

    /// A header is typed in an editing window named as WP names it. Closing the window puts
    /// the text into the document as one step that Undo takes back; the window never asks to
    /// be saved, and it goes when its document is closed.
    #[test]
    fn parts_are_edited_in_windows_of_their_own_and_put_back() {
        let mut state = test_state("Body", false);
        // Draft view does not show a header on the page.
        state.active_mut().view_mode = ViewMode::Draft;
        state.re_render();
        state.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, "");
        assert!(state.open_part_before_cursor());
        assert_eq!(state.document_count(), 2);
        assert!(state.in_part_view());
        assert_eq!(state.document_display_name(1), "Document1 - Header A");
        assert_eq!(state.part_parent_index(1), Some(0));
        state.insert_text("Head");
        assert_eq!(state.dirty_document_indices(), vec![0]);
        // The same part is not opened twice.
        state.switch_document(0);
        let at = state.document().header_code_near(0, 0).unwrap();
        assert!(state.open_part_view(at, false));
        assert_eq!((state.document_count(), state.active_document_index()), (2, 1));

        assert!(state.close_document_at(1));
        assert_eq!((state.document_count(), state.active_document_index()), (1, 0));
        assert_eq!(state.document().part_text(at).unwrap().1, "Head");
        assert!(state.undo());
        assert_eq!(state.document().part_text(at).unwrap().1, "");

        // Text that is still in a window goes into the document before it is saved.
        assert!(state.open_part_view(at, false));
        state.insert_text("Again");
        assert_eq!(state.store_part_views(), None);
        state.switch_document(0);
        assert_eq!(state.document().part_text(at).unwrap().1, "Again");
        // Closing the document closes its window.
        assert!(state.close_document_at(0));
        assert_eq!(state.document_count(), 1);
        assert!(!state.in_part_view());
    }

    /// A document that was not changed itself becomes a changed one when the text of one of
    /// its editing windows is stored in it. The window's text is stored before a document is
    /// closed, so that closing asks whether to save it.
    #[test]
    fn storing_a_part_makes_an_unchanged_document_a_changed_one() {
        let mut doc = Document::new();
        let head: Vec<Token> = "Head".chars().map(Token::Char).collect();
        doc.insert_header_footer(HeaderFooterKind::HeaderA, HeaderFooterOccurrence::Every, &head);
        doc.insert_str("Body");
        let cfg = RenderConfig { width_px: 850, height_px: 568, ..RenderConfig::default() };
        let mut state = AppState::new(doc, cfg);
        state.active_mut().view_mode = ViewMode::Draft;
        assert!(state.dirty_document_indices().is_empty());
        let at = state.document().header_code_near(0, 0).unwrap();
        assert!(state.open_part_view(at, false));
        state.insert_text("er");
        assert!(state.dirty_document_indices().is_empty(), "the window itself never asks to be saved");
        assert_eq!(state.store_part_views(), None);
        assert_eq!(state.dirty_document_indices(), vec![0]);
        assert_eq!(state.active_document_index(), 1);
        state.switch_document(0);
        assert_eq!(state.document().part_text(at).unwrap().1, "Header");
    }

    /// Seen in live WP 8.1: Ctrl+Tab writes what Tab writes there, `E0 11` in a line that has
    /// no text yet and `E0 30` behind text.
    #[test]
    fn ctrl_tab_is_a_tab_in_an_empty_line_and_an_indent_behind_text() {
        let mut state = test_state("", false);
        state.insert_tab_or_indent();
        state.insert_tab_or_indent();
        state.insert_text("kk");
        state.insert_tab_or_indent();
        state.insert_text("ll\n");
        state.insert_tab_or_indent();
        assert!(
            state.document().reveal_codes_string().ends_with("[Tab][Tab]Kk[Hd Left Ind]ll[HRt][Tab]"),
            "{}",
            state.document().reveal_codes_string()
        );
    }

    #[test]
    fn make_it_fit_brings_two_pages_to_one_and_undo_brings_them_back() {
        let text: String = (0..70).map(|i| format!("Line {i} of the text that is to be fitted.\n")).collect();
        let mut state = test_state(&text, false);
        state.finish_layout();
        assert_eq!(state.rendered().document_layout.page_count(), 2);
        let permille = state.make_it_fit(1, &wp_core::fit::FitItems::default()).unwrap();
        assert!(permille < 1000);
        state.finish_layout();
        assert_eq!(state.rendered().document_layout.page_count(), 1);
        assert!(state.undo());
        state.finish_layout();
        assert_eq!(state.rendered().document_layout.page_count(), 2);
        let none = wp_core::fit::FitItems { font_size: false, line_spacing: false, ..Default::default() };
        assert!(state.make_it_fit(1, &none).is_err());
    }

    /// Undelete offers the last three deletions: a run of Backspaces is one of them, a
    /// deleted selection another. The shown one is selected; Cancel takes it out again.
    #[test]
    fn undelete_shows_and_restores_the_last_deletions() {
        let mut state = test_state("one two three", false);
        for _ in 0..5 {
            state.delete_backward();
        }
        assert_eq!(state.document().plain_text(), "one two ");
        assert_eq!(state.undelete_count(), 1);
        state.insert_text("x");
        state.delete_backward();
        assert_eq!(state.undelete_count(), 2);
        // A selection: "two ".
        state.move_word_left(true);
        state.delete_forward();
        assert_eq!((state.document().plain_text(), state.undelete_count()), ("one ".to_string(), 3));

        assert!(state.undelete_show(0));
        assert_eq!(state.document().plain_text(), "one two ");
        assert_eq!(state.normalized_selection().map(|(a, b)| b - a), Some(4));
        state.undelete_hide();
        assert_eq!(state.document().plain_text(), "one ");
        assert!(state.undelete_show(2));
        assert_eq!(state.document().plain_text(), "one three");
        state.undelete_keep();
        assert_eq!(state.normalized_selection(), None);
        assert_eq!(state.document().plain_text(), "one three");
        assert!(!state.undelete_show(3));
        // Restoring is one step for Undo.
        assert!(state.undo());
        assert_eq!(state.document().plain_text(), "one ");
    }

    /// A frame that is not the active one shows its own document, drawn by wp-render.
    #[test]
    fn an_inactive_frame_is_drawn_from_its_own_document() {
        let mut state = test_state("first document", false);
        state.new_document_tab();
        assert_eq!(state.active_document_index(), 1);
        let ink = |b: &PixelBuffer| b.as_bytes().chunks_exact(4).filter(|p| p[..3] == [0, 0, 0]).count();
        let first = state.render_inactive_view(0, 900, 300).unwrap();
        let second = state.render_inactive_view(1, 900, 300).unwrap();
        assert_eq!((first.width(), first.height()), (900, 300));
        assert!(ink(&first) > 50, "the text of the first document");
        assert_eq!(ink(&second), 0, "the empty second document");
        assert_ne!(state.document_stamp(0), state.document_stamp(1));
        let before = state.document_stamp(1);
        state.insert_text("x");
        assert_ne!(state.document_stamp(1), before);
        assert!(state.render_inactive_view(2, 900, 300).is_none());
    }

    /// In select mode a typed letter takes the selection through its next occurrence, as WP
    /// does ("one two three four", F8, t: "one t"; r: "one two thr").
    #[test]
    fn typing_in_select_mode_extends_the_selection_to_that_character() {
        let mut state = test_state("one two three four\nnext", false);
        state.move_doc_start(false);
        state.toggle_select_mode();
        assert!(state.extend_selection_through('t'));
        let sel = |s: &AppState| s.normalized_selection().map(|(a, b)| s.document().plain_text_range(a, b));
        assert_eq!(sel(&state).as_deref(), Some("one t"));
        assert!(state.extend_selection_through('r'));
        assert_eq!(sel(&state).as_deref(), Some("one two thr"));
        assert!(state.extend_selection_through('\n'));
        assert_eq!(sel(&state).as_deref(), Some("one two three four\n"));
        assert!(!state.extend_selection_through('q'));
        assert_eq!(sel(&state).as_deref(), Some("one two three four\n"));
        assert_eq!(state.document().plain_text(), "one two three four\nnext");
    }

    #[test]
    fn a_paste_special_that_no_paste_follows_is_forgotten() {
        let mut state = test_state("", false);
        state.insert_text("bold");
        state.select_all();
        state.toggle_attribute(Attribute::Bold);
        state.select_all();
        let text = state.copy().unwrap();
        state.move_doc_end(false);
        state.paste_unformatted_next();
        state.forget_unformatted_paste();
        state.paste(&text);
        let codes = state.document().reveal_codes_string();
        assert!(codes.ends_with("[Bold Off] [Bold On]bold[Bold Off]"), "{codes}");
    }

    #[test]
    fn show_symbols_is_a_setting_of_the_view_that_reaches_the_renderer() {
        let mut state = test_state("a b", false);
        assert!(!state.config().show_symbols);
        let plain = state.framebuffer().as_bytes().to_vec();
        state.toggle_show_symbols();
        assert!(state.config().show_symbols);
        let marked = state.framebuffer().as_bytes().to_vec();
        // The square in the space: nine pixels that were paper are ink now.
        let changed = plain.chunks_exact(4).zip(marked.chunks_exact(4)).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 9);
        state.toggle_show_symbols();
        assert_eq!(state.framebuffer().as_bytes(), &plain[..]);
    }

    #[test]
    fn phase9_m2_gui_state_mutators_work() {
        let mut state = test_state("", false);
        assert!(state.config().show_comments);
        state.toggle_show_comments();
        assert!(!state.config().show_comments);
        state.toggle_show_comments();
        assert!(state.config().show_comments);

        state.insert_watermark(
            WatermarkKind::WatermarkA,
            HeaderFooterOccurrence::Every,
            "DRAFT",
            Some(25),
        );
        state.insert_comment("Reviewer note");
        assert_eq!(state.document().comments().len(), 1);
        state.insert_footnote("Footnote body");
        state.insert_bookmark("sec_a");
        state.insert_text("Hello ");
        state.insert_or_apply_hyperlink(
            &HyperlinkDef {
                target: "https://example.org".to_string(),
                bookmark: String::new(),
            },
            "Spec",
        );
        state.apply_m1_edit("Outline", |doc, _| _ = doc.insert_outline_define(OutlinePreset::Legal, None));
        state.insert_outline_item(1, false, "1.");
        state.insert_text("Heading");
        state.insert_token(Token::HardReturn);
        state.insert_def_toc(&DefToc::default());
        state.insert_cross_ref_target("sec_a");
        state.insert_cross_ref(&CrossRefKind::Page, "sec_a");
        assert!(state.goto_bookmark("sec_a"));
        let rep = state.generate_all();
        assert!(rep.xrefs_resolved >= 1);
        assert!(state.undo());
        assert!(state.redo());
    }

    #[test]
    fn phase9_m3_gui_state_graphics_equations_and_table_pro() {
        let mut state = AppState::new(Document::new(), RenderConfig::default());
        state.apply_m1_edit("Equation", |doc, _| {
            doc.insert_equation_box("e^{i pi} + 1 = 0", wp_core::GraphicsBoxDef::default(), true, None);
        });
        let grid = [["", "Rev"], ["Q1", "10"], ["Q2", "20"]].map(|r| r.map(String::from).to_vec());
        let chart = wp_core::ChartSpec::from_table_grid(wp_core::ChartType::Bar, "Sales", &grid);
        state.apply_m1_edit("Chart", |doc, _| {
            doc.insert_chart_box(&chart, wp_core::GraphicsBoxDef::default(), None);
        });
        state.insert_table(2, 2);
        state.table_prev_cell();
        state.table_set_formula("=12*5", wp_core::CellNumberFormat::Currency(2));
        state.table_next_cell();
        assert!(state.document().is_in_table());
        state.insert_floating_cell("Calc", "2+3", wp_core::CellNumberFormat::Integer);
        state.recalculate_tables();
        assert!(state.document().plain_text().contains("5"));
        assert!(state.undo());
        assert!(state.redo());
    }

    #[test]
    fn phase9_m4_proofing_merge_sort_and_convert() {
        let mut st = test_state("Teh recieve quick fox", false);
        assert!(!st.show_spell_as_you_go());
        st.toggle_spell_as_you_go();
        assert!(st.show_spell_as_you_go());
        let issues = st.spell_issues();
        assert!(issues.iter().any(|i| i.word == "recieve"));
        let rec = issues.iter().find(|i| i.word == "recieve").unwrap().clone();
        assert!(st.spell_issue_at_token(rec.start_tok).is_some());
        st.spell_replace_span(rec.start_tok, rec.end_tok, "receive");
        assert!(st.document().plain_text().contains("receive"));

        // Thesaurus lookup & QuickCorrect batch.
        assert!(!st.thesaurus().lookup("quick").is_empty());
        st.quick_correct_mut().add_entry("wpx", "wordexact");
        st.insert_text(" wpx");
        assert!(st.run_quick_correct_batch() >= 1);
        assert!(st.document().plain_text().contains("wordexact"));

        // Undoable Sort.
        let mut sdoc = test_state("cherry\napple\nbanana", false);
        let n = sdoc
            .sort_active_document(&wp_core::SortOptions::default())
            .expect("sort");
        assert_eq!(n, 3);
        assert_eq!(sdoc.document().plain_text(), "apple\nbanana\ncherry");
        assert!(sdoc.undo());
        assert_eq!(sdoc.document().plain_text(), "cherry\napple\nbanana");

        // Envelope & Labels open new tabs cleanly.
        let before_tabs = sdoc.document_count();
        sdoc.create_envelope(
            &wp_core::EnvelopeSpec {
                return_address: "From".into(),
                mailing_address: "To\n90210-1234".into(),
                ..wp_core::EnvelopeSpec::default()
            },
            false,
        );
        assert_eq!(sdoc.document_count(), before_tabs + 1);
        sdoc.create_labels_into_new_tab(
            &wp_core::LabelPreset::Avery5160.spec().form(),
            &["Alice".into(), "Bob".into()],
        );
        assert_eq!(sdoc.document_count(), before_tabs + 2);

        // Multi-format RTF, HTML, and encrypted WPD open/save round-trip.
        let dir = std::env::temp_dir().join("wordexact_gui_m4_test");
        let _ = fs::create_dir_all(&dir);
        let rtf_p = dir.join("test.rtf");
        let html_p = dir.join("test.html");
        let enc_p = dir.join("secret.wpd");
        st.save_document_file(&rtf_p, None, None).expect("save rtf");
        st.save_document_file(&html_p, None, None).expect("save html");
        st.save_document_file(&enc_p, None, Some("PASS123"))
            .expect("save enc");
        st.open_document_file(&rtf_p, true, None).expect("open rtf");
        assert!(st.document().plain_text().contains("wordexact"));
        st.open_document_file(&html_p, true, None).expect("open html");
        assert!(st.document().plain_text().contains("wordexact"));
        assert!(matches!(
            st.open_document_file(&enc_p, true, None),
            Err(OpenDocError::NeedPassword(_))
        ));
        assert!(matches!(
            st.open_document_file(&enc_p, true, Some("WRONG")),
            Err(OpenDocError::NeedPassword(_))
        ));
        st.open_document_file(&enc_p, true, Some("PASS123"))
            .expect("open enc");
        assert!(st.document().plain_text().contains("wordexact"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn typing_goes_on_in_a_heading_applied_at_the_end_of_a_line() {
        let mut state = AppState::new(Document::new(), RenderConfig::default());
        state.insert_text("ab");
        state.apply_builtin_heading(1);
        state.insert_text("cd");
        state.insert_token(Token::HardReturn);
        state.apply_builtin_heading(2);
        state.insert_text("ef");
        let layout = wp_core::layout_document_pages(state.document(), &wp_core::FallbackMetrics, &Default::default());
        let lines: Vec<_> = layout.pages[0].lines.iter().map(|l| (l.text(), l.glyphs[0].style.bold)).collect();
        assert_eq!(lines, [("Abcd".to_string(), true), ("ef".to_string(), true)]);
    }

    #[test]
    fn failed_render_never_leaves_another_documents_canvas_on_screen() {
        let mut first = Document::new();
        first.insert_str("Unsaved work in the first document");
        let mut st = AppState::new(first, RenderConfig::default());
        let first_px = st.framebuffer().as_bytes().to_vec();

        FORCE_RENDER_PANIC.set(true);
        st.new_document_tab();
        let failed_px = st.framebuffer().as_bytes().to_vec();
        assert_ne!(failed_px, first_px, "canvas still shows the first document");
        assert_eq!(st.status_message.as_deref(), Some(RENDER_FAILURE_NOTICE));

        // The other tab, and the failing one once it can be drawn, come back normally.
        FORCE_RENDER_PANIC.set(false);
        assert!(st.switch_document(0));
        assert_eq!(st.framebuffer().as_bytes(), first_px);
        assert!(st.switch_document(1));
        assert_ne!(st.framebuffer().as_bytes(), failed_px);
    }

    #[test]
    fn document_with_malformed_jpeg_opens_with_a_placeholder() {
        let jpg = wp_core::encode_baseline_jpeg_rgb(16, 8, &[90; 16 * 8 * 3]).unwrap();
        let mut doc = Document::new();
        doc.insert_str("Text beside a damaged picture");
        // The way older versions stored pictures. A new box has a converted copy, without this data.
        let pid = doc.ensure_wpd_prefix_mut().append_packet(0, 0x6F, 1, jpg.clone());
        let old = wp_core::codes::RawVariableFunction::graphics_box_code(&wp_core::GraphicsBoxDef::default(), pid, 0);
        doc.insert_token(wp_core::Token::RawVariable(old));
        let sos = jpg.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
        let mut bytes = doc.to_wpd_bytes();
        let at = bytes.windows(jpg.len()).position(|w| w == jpg).unwrap();
        bytes[at + sos + 6] = 0x77;

        let dir = std::env::temp_dir().join(format!("wordexact_badjpg_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("badjpg.wpd");
        fs::write(&path, &bytes).unwrap();
        let mut st = AppState::new(Document::new(), RenderConfig::default());
        let opened = st.open_document_file(&path, true, None);
        fs::remove_dir_all(&dir).unwrap();
        assert!(opened.is_ok());
        assert!(st.document().plain_text().contains("Text beside"));
        assert_ne!(st.status_message.as_deref(), Some(RENDER_FAILURE_NOTICE));
    }

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(tag: &str) -> Self {
            let d = std::env::temp_dir().join(format!("wx_save_{}_{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
        fn count(&self) -> usize {
            fs::read_dir(&self.0).unwrap().count()
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Smallest WP 5.1 file the importer accepts: a header and plain text.
    fn wp51_bytes(text: &str) -> Vec<u8> {
        let mut b = vec![0xFF, b'W', b'P', b'C', 16, 0, 0, 0, 1, 10, 0, 1, 0, 0, 0, 0];
        b.extend_from_slice(text.as_bytes());
        b
    }

    #[test]
    fn saving_over_another_format_needs_an_answer() {
        use wp_core::DocumentFormat as F;
        let d = TestDir::new("formats");
        let old = d.path("old.ws");
        fs::write(&old, b"legacy text\r\n\x1A").unwrap();
        let mut state = test_state("", false);
        assert_eq!(state.save_need(), SaveNeed::FileName);
        state.open_document_file(&old, false, None).unwrap();
        state.insert_text("x");
        assert_eq!(state.save_need(), SaveNeed::Format(F::WordStar));
        assert!(!state.can_keep_disk_format());
        // The original format has no writer: the file must stay as it is and stay modified.
        let before = fs::read(&old).unwrap();
        assert!(state.save_in_place(None).is_err());
        assert!(state.is_dirty());
        assert_eq!(fs::read(&old).unwrap(), before);
        // After an explicit answer the file is a WordPerfect 6/7/8 file and no longer asks.
        state.save_in_place(Some(F::Wpd68)).unwrap();
        assert!(!state.is_dirty());
        assert_eq!(state.save_need(), SaveNeed::Nothing);
        assert_eq!(wp_core::detect_format(&fs::read(&old).unwrap(), None), F::Wpd68);

        // A WP 5.1 file can stay one, if the user says so.
        let older = d.path("older.wp");
        fs::write(&older, wp51_bytes("legacy text")).unwrap();
        state.open_document_file(&older, false, None).unwrap();
        state.insert_text("x");
        assert_eq!(state.save_need(), SaveNeed::Format(F::Wp51));
        assert!(state.can_keep_disk_format());
        state.save_in_place(None).unwrap();
        assert_eq!(wp_core::detect_format(&fs::read(&older).unwrap(), None), F::Wp51);

        // Other formats keep their format, ask every time (as WP does), and clear the flag.
        let rtf = d.path("note.rtf");
        state.save_document_file(&rtf, None, None).unwrap();
        assert!(!state.is_dirty());
        assert_eq!(state.file_path(), Some(rtf.as_path()));
        assert_eq!(state.save_need(), SaveNeed::Format(F::Rtf));
        state.insert_text("more");
        assert!(state
            .save_document_file(&d.path("no.rtf").join("x.rtf").join("y"), None, None)
            .is_ok());
        state.insert_text("more");
        fs::create_dir_all(d.path("dir.rtf")).unwrap();
        assert!(state.save_document_file(&d.path("dir.rtf"), None, None).is_err());
        assert!(state.is_dirty(), "a failed save keeps the modified flag");
    }

    /// As in WP 8.1: nobody is asked when a program that knows nothing of the lock changed the file.
    #[test]
    fn save_replaces_what_another_program_wrote() {
        let d = TestDir::new("changed");
        let a = d.path("a.wpd");
        let mut state = test_state("one", false);
        state.save_document_file(&a, None, None).unwrap();
        let mine = fs::read(&a).unwrap();
        for macro_too in [false, true] {
            fs::write(&a, b"something else").unwrap();
            assert_eq!(state.save_need(), SaveNeed::Nothing);
            if macro_too {
                state.play_macro_source("FileSave ()\n").unwrap();
            } else {
                state.save_in_place(None).unwrap();
            }
            assert_eq!(fs::read(&a).unwrap(), mine);
            assert_eq!(state.save_need(), SaveNeed::Nothing);
        }
        fs::remove_file(&a).unwrap();
        state.save_in_place(None).unwrap();
        assert_eq!(fs::read(&a).unwrap(), mine);
    }

    /// As in WP 8.1: the second window of a file is read-only, in the same program or another one, and
    /// no other document is saved over a file that is open.
    #[test]
    fn a_name_of_a_format_that_is_only_read_gets_a_wordperfect_file() {
        let d = TestDir::new("doc_name");
        let mut state = test_state("text", false);
        state.save_document_file(&d.path("a.doc"), None, None).unwrap();
        assert!(Document::from_wpd_bytes(&fs::read(d.path("a.doc")).unwrap()).unwrap().plain_text().contains("text"));
        // Word's format itself is refused, as it is not written.
        assert!(state.save_document_file(&d.path("b.doc"), Some(wp_core::DocumentFormat::Doc), None).is_err());
        assert!(!d.path("b.doc").exists());
    }

    #[test]
    fn a_window_without_saved_preferences_proofreads() {
        let d = TestDir::new("proof_start");
        let mut state = test_state("", false);
        assert_eq!(state.load_default_preferences(&d.path("none.ini")), None);
        assert_eq!(state.proofread(), 2);
        fs::write(d.path("off.ini"), "[proofing]\nspell_as_you_go = false\ngrammar_as_you_go = false\n").unwrap();
        assert_eq!(state.load_default_preferences(&d.path("off.ini")), None);
        assert_eq!(state.proofread(), 0);
    }

    #[test]
    fn a_file_that_is_open_elsewhere_is_read_only() {
        let d = TestDir::new("locked");
        let (a, b, c) = (d.path("a.wpd"), d.path("b.wpd"), d.path("c.wpd"));
        let mut state = test_state("one", false);
        state.save_document_file(&a, None, None).unwrap();
        let mine = fs::read(&a).unwrap();
        // Another program, then a second window here.
        let mut other = test_state("", false);
        other.open_document_file(&a, false, None).unwrap();
        state.open_document_file(&a, true, None).unwrap();
        for s in [&mut other, &mut state] {
            assert!(s.window_title().contains("a.wpd (Read Only)"), "{}", s.window_title());
            s.insert_text("two");
            assert_eq!(s.save_need(), SaveNeed::FileName);
            let err = s.save_document_file(&a, None, None).unwrap_err();
            assert!(err.contains("open in another window"), "{err}");
            let err = s.play_macro_source("FileSave ()\n").unwrap_err();
            assert!(err.contains("open in another window"), "{err}");
            assert!(s.is_dirty());
            assert_eq!(fs::read(&a).unwrap(), mine);
        }
        assert!(other.in_use_elsewhere(&a) && !state.in_use_elsewhere(&a));
        // Under another name the document is an ordinary one, and that file is taken now.
        other.save_document_file(&b, None, None).unwrap();
        assert!(!other.window_title().contains("Read Only"));
        assert_eq!(other.save_need(), SaveNeed::Nothing);
        assert!(state.save_document_file(&b, None, None).is_err());
        // The first window keeps its file through its own saves, a macro's too.
        state.switch_document(0);
        state.insert_text("more");
        state.save_in_place(None).unwrap();
        state.play_macro_source("Type (\"x\")\nFileSave ()\nType (\"y\")\nFileSave ()\n").unwrap();
        other.insert_text("more");
        assert!(other.save_document_file(&a, None, None).is_err());
        // Saved elsewhere or closed, it lets go of it.
        state.save_document_file(&c, None, None).unwrap();
        other.save_document_file(&a, None, None).unwrap();
        drop(other);
        state.open_document_file(&b, false, None).unwrap();
        assert!(!state.window_title().contains("Read Only"));
        // A failed save keeps the file.
        fs::create_dir_all(d.path("dir.wpd")).unwrap();
        assert!(state.save_document_file(&d.path("dir.wpd"), None, None).is_err());
        assert!(test_state("new", false).save_document_file(&b, None, None).is_err());
    }

    #[test]
    fn macro_file_save_keeps_backup_and_password() {
        use wp_core::DocumentFormat as F;
        let d = TestDir::new("macrosave");
        let (p, copy) = (d.path("secret.wpd"), d.path("copy.wpd"));
        let mut state = test_state("Secret words", false);
        state.save_document_file(&p, Some(F::WpdEncrypted), Some("pw")).unwrap();
        let v1 = fs::read(&p).unwrap();
        state.preferences.files.original_doc_backup = true;
        state.play_macro_source("Type (\"x\")\nFileSave ()\n").unwrap();
        assert_eq!(fs::read(d.path("secret.wpdBK!")).unwrap(), v1);
        assert_eq!(state.take_save_warning(), None);
        let name = copy.display().to_string().replace('\\', "/");
        state
            .play_macro_source(&format!("FileSave (Filename: \"{name}\")\n"))
            .unwrap();
        assert_eq!(wp_core::detect_format(&fs::read(&copy).unwrap(), None), F::WpdEncrypted);
        assert_eq!(state.file_password().as_deref(), Some("pw"));
        assert_eq!(state.save_need(), SaveNeed::Nothing);
    }

    #[test]
    fn a_recording_survives_a_failed_write() {
        let d = TestDir::new("recording");
        fs::write(d.path("file"), b"in the way").unwrap();
        let mut state = test_state("", false);
        state.start_macro_recording(Some(d.path("file").join("rec.wcm")));
        state.insert_text("RECORDED");
        let lost = state.stop_macro_recording().unwrap_err();
        assert!(lost.source.contains("RECORDED"));
        assert!(!lost.message.is_empty());
        let good = d.path("rec.wcm");
        state.save_macro_source(&good, &lost.source).unwrap();
        assert_eq!(decode_wcm_source(&fs::read(&good).unwrap()).unwrap(), lost.source);

        // Playing a macro while recording must not make it the target of the recording.
        let played = fs::read(&good).unwrap();
        let target = d.path("second.wcm");
        state.start_macro_recording(Some(target.clone()));
        state.play_macro_file(&good).unwrap();
        state.insert_text("MORE");
        state.stop_macro_recording().unwrap();
        assert_eq!(fs::read(&good).unwrap(), played);
        assert!(target.is_file());
    }

    #[test]
    fn default_preferences_are_loaded_or_reported() {
        let d = TestDir::new("prefs");
        let ini = d.path("wordexact.ini");
        let mut state = test_state("", false);
        assert_eq!(state.load_default_preferences(&ini), None);
        fs::write(&ini, "[files]\noriginal_doc_backup = true\n").unwrap();
        assert_eq!(state.load_default_preferences(&ini), None);
        assert!(state.preferences().files.original_doc_backup);
        fs::write(&ini, "[files]\noriginal_doc_backup = perhaps\n").unwrap();
        assert!(state.load_default_preferences(&ini).is_some());
    }

    #[test]
    fn encrypted_document_stays_encrypted_on_save_and_backup() {
        use wp_core::DocumentFormat as F;
        let d = TestDir::new("enc");
        let p = d.path("secret.wpd");
        let mut state = test_state("Secret words", false);
        state
            .save_document_file(&p, Some(F::WpdEncrypted), Some("pw"))
            .unwrap();
        drop(state);
        let mut state = test_state("", false);
        state.open_document_file(&p, false, Some("pw")).unwrap();
        state.insert_text("x");
        state.enable_backups(d.path("bk"));
        assert_eq!(state.write_backups(), None);
        let left = {
            let slot_dir = fs::read_dir(d.path("bk")).unwrap();
            slot_dir
                .flatten()
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|e| e == "wpd"))
                .unwrap()
        };
        assert_eq!(wp_core::detect_format(&fs::read(left).unwrap(), None), F::WpdEncrypted);
        assert_eq!(state.save_need(), SaveNeed::Nothing);
        state.save_in_place(None).unwrap();
        assert_eq!(wp_core::detect_format(&fs::read(&p).unwrap(), None), F::WpdEncrypted);
    }

    #[test]
    fn timed_backup_is_recovered_after_a_crash_and_removed_after_a_clean_exit() {
        let d = TestDir::new("timed");
        let root = d.path("recovery");
        let doc = d.path("letter.wpd");
        let mut state = test_state("On disk.", false);
        state.save_document_file(&doc, None, None).unwrap();
        let on_disk = fs::read(&doc).unwrap();
        state.enable_backups(root.clone());

        // Nothing modified: nothing to back up, whatever the clock says.
        state.timed_backup_after(Duration::from_secs(600));
        assert!(state.sessions[0].backup_slot.is_none());

        state.insert_text(" Unsaved.");
        state.timed_backup_after(Duration::from_secs(599));
        assert!(state.sessions[0].backup_slot.is_none(), "interval has not passed yet");
        state.timed_backup_after(Duration::from_secs(600));
        assert!(state.active_is_backed_up());
        assert_eq!(fs::read(&doc).unwrap(), on_disk, "the user's file is never touched");
        drop(state); // crash

        let mut next = test_state("", false);
        next.enable_backups(root.clone());
        let left = next.find_leftover_backups().pop().expect("leftover");
        assert_eq!(left.title, "letter.wpd");
        next.open_leftover_backup(&left, None).unwrap();
        assert!(next.document().plain_text().contains("Unsaved."));
        assert!(next.is_dirty());
        assert_eq!(next.save_need(), SaveNeed::FileName, "never bound to the user's file");
        assert_eq!(next.save_as_suggestion().as_deref(), Some(doc.as_path()));
        assert_eq!(next.write_backups(), None);
        assert!(next.active_is_backed_up());
        left.delete();
        next.close_backups();
        let mut third = test_state("", false);
        third.enable_backups(root);
        assert!(third.find_leftover_backups().is_empty());
    }

    #[test]
    fn original_document_backup_preference_keeps_previous_version() {
        let d = TestDir::new("orig");
        let doc = d.path("a.wpd");
        let mut state = test_state("one", false);
        state.save_document_file(&doc, None, None).unwrap();
        assert_eq!(d.count(), 1, "off by default");
        let v1 = fs::read(&doc).unwrap();
        state.preferences.files.original_doc_backup = true;
        state.insert_text("two");
        state.save_in_place(None).unwrap();
        assert_eq!(fs::read(d.path("a.wpdBK!")).unwrap(), v1);
        assert_ne!(fs::read(&doc).unwrap(), v1);
        assert_eq!(state.take_save_warning(), None);
    }

    #[test]
    fn macro_file_commands_do_not_mix_up_documents() {
        let d = TestDir::new("macro");
        let a = d.path("a.wpd");
        let b = d.path("b.wpd");
        let esc = |p: &Path| p.display().to_string().replace('\\', "/");
        let mut st = test_state("Doc B", false);
        st.save_document_file(&b, None, None).unwrap();
        drop(st);
        let mut state = test_state("Doc A", false);
        state.save_document_file(&a, None, None).unwrap();
        let a_bytes = fs::read(&a).unwrap();
        state.insert_text(" edited");
        state
            .play_macro_source(&format!(
                "FileOpen (Filename: \"{}\")\nType (\"!\")\n",
                esc(&b)
            ))
            .unwrap();
        // The edited document is still open under its own name; the macro got its own window.
        assert_eq!(state.document_count(), 2);
        assert_eq!(state.document_display_name(1), "b.wpd");
        assert_eq!(state.active_document_index(), 1);
        assert_eq!(state.dirty_document_indices(), vec![0, 1]);
        state.save_in_place(None).unwrap();
        assert_eq!(fs::read(&a).unwrap(), a_bytes);
        state.switch_document(0);
        assert_eq!(state.document().plain_text(), "Doc A edited");
        assert!(state.undo());

        // A failing command is an error, and the edits made before it still count.
        state.save_in_place(None).unwrap();
        let err = state
            .play_macro_source(&format!(
                "Type (\"Z\")\nFileSave (Filename: \"{}/none/x.wpd\")\n",
                esc(&d.0)
            ))
            .unwrap_err();
        assert!(err.contains("FileSave"), "{err}");
        assert!(state.is_dirty());
        // FileSave to the document's own file leaves it unmodified.
        state.play_macro_source("FileSave ()\n").unwrap();
        assert!(!state.is_dirty());
        assert_eq!(state.file_path(), Some(a.as_path()));
    }

    /// Words are added to the user's list without touching its other lines, and a list that cannot be read stays.
    #[test]
    fn a_word_list_keeps_what_is_in_it() {
        let add = ["Ab\u{2019}c".to_string(), "new".to_string()];
        assert_eq!(changed_words("# mine\nab'c\nOld\n", &add, &["old".to_string()]), "# mine\nab'c\nnew\n");
        let dir = std::env::temp_dir().join(format!("wordexact_words_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut s = AppState::new(Document::new(), RenderConfig::default());
        s.prefs_path = Some(dir.join("prefs.ini"));
        let list = dir.join("words.dic");
        fs::write(&list, b"caf\xE9\n").unwrap();
        s.spell_add_word("zzyzx");
        assert_eq!(fs::read(&list).unwrap(), b"caf\xE9\n");
        fs::remove_file(&list).unwrap();
        s.spell_add_word("zzyzy");
        assert_eq!(fs::read(&list).unwrap(), b"zzyzy\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// In live WP 8.1 a style, a link and a mark for the contents take every selected cell with text, and no other.
    #[test]
    fn links_styles_and_marks_take_each_selected_cell() {
        let with = |act: fn(&mut AppState)| {
            let mut doc = Document::new();
            let cells: Vec<Vec<Token>> = ["a", "b", "x", "c", "", "y"].iter().map(|t| t.chars().map(Token::Char).collect()).collect();
            doc.insert_table(3, 2, None, &cells, None);
            let mut s = AppState::new(doc, RenderConfig::default());
            let of = |s: &AppState, c: char| s.document().tokens().iter().position(|t| *t == Token::Char(c)).unwrap();
            // From `a` to the empty cell below `b`.
            let (from, to) = (of(&s, 'a'), of(&s, 'y') - 1);
            s.select_between(from, to);
            act(&mut s);
            s.document().reveal_codes_string()
        };
        let linked = with(|s| s.insert_or_apply_hyperlink(&HyperlinkDef { target: "x.org".into(), bookmark: String::new() }, ""));
        assert_eq!(linked.matches("[Hypertext Begin").count().max(linked.matches("[Hypertext").count() / 2), 3, "{linked}");
        let headed = with(|s| s.apply_builtin_heading(1));
        assert_eq!(headed.matches("[Very Large On]").count(), 3, "{headed}");
        assert!(headed.contains("x") && headed.ends_with("y[Tbl Off]"), "{headed}");
    }

}
