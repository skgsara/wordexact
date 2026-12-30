//! Headless GUI state backing the FLTK shell (zero FLTK deps; testable without X11).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use wp_core::{
    decode_wcm_source, encode_wcm_bytes, execute_macro, Attribute, CaseMode, ColumnType, Document,
    DocumentSummary, ExportOptions, FindOptions, FontEmbedMode, HeaderFooterKind,
    HeaderFooterOccurrence, InlineNumberKind, Justification, LayoutOptions, MacroHost,
    MacroRecorder, MacroRunResult, PageGeometry, PageNumberMethod, PageNumberPosition,
    Preferences, RawVariableFunction, RecordedAction, StyleKind, Token, Wpu,
    DEFAULT_MAX_MACRO_STEPS,
};
use wp_render::{CanvasHit, PageRenderer, PixelBuffer, RenderConfig, RenderedView, ViewMode};

const MAX_UNDO_HISTORY: usize = 200;
const BLINK_IDLE_GRACE: Duration = Duration::from_millis(400);

#[derive(Debug, Clone)]
struct Snapshot {
    document: Document,
    selection_anchor: Option<usize>,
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

/// Owns the active document, selection, undo history, render config, and latest RGBA view.
pub struct AppState {
    document: Document,
    file_path: Option<PathBuf>,
    dirty: bool,
    selection_anchor: Option<usize>,
    preferred_x_wpu: Option<i32>,
    undo_stack: Vec<Snapshot>,
    redo_stack: Vec<Snapshot>,
    internal_clipboard: Option<(String, Vec<Token>)>,
    config: RenderConfig,
    renderer: PageRenderer,
    rendered: RenderedView,
    has_focus: bool,
    cursor_blink_on: bool,
    suppress_cursor: bool,
    last_activity: Instant,
    status_message: Option<String>,
    preferences: Preferences,
    macro_recorder: MacroRecorder,
    last_find: String,
    last_replace: String,
    last_macro_path: Option<PathBuf>,
    typeover_mode: bool,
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
        let rendered = renderer.render_with_metrics(&document, &config);
        Self {
            document,
            file_path: None,
            dirty: false,
            selection_anchor: None,
            preferred_x_wpu: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            internal_clipboard: None,
            config,
            renderer,
            rendered,
            has_focus: true,
            cursor_blink_on: true,
            suppress_cursor,
            last_activity: Instant::now(),
            status_message: None,
            preferences: Preferences::default(),
            macro_recorder: MacroRecorder::new(),
            last_find: String::new(),
            last_replace: String::new(),
            last_macro_path: None,
            typeover_mode: false,
        }
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn config(&self) -> &RenderConfig {
        &self.config
    }

    pub fn file_path(&self) -> Option<&Path> {
        self.file_path.as_deref()
    }

    pub fn set_file_path(&mut self, path: Option<PathBuf>) {
        self.file_path = path;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    #[cfg(test)]
    pub fn is_cursor_visible(&self) -> bool {
        self.config.show_cursor
    }

    pub fn framebuffer(&self) -> &PixelBuffer {
        &self.rendered.buffer
    }

    pub fn rendered(&self) -> &RenderedView {
        &self.rendered
    }

    pub fn selection_pair(&self) -> Option<(usize, usize)> {
        let anchor = self.selection_anchor?;
        let cursor = self.document.cursor();
        if anchor == cursor {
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
        if self.selection_anchor.take().is_some() {
            self.note_activity();
            self.re_render();
            true
        } else {
            false
        }
    }

    pub fn select_all(&mut self) {
        let min = self.document.min_cursor();
        let len = self.document.tokens().len();
        if len > min {
            self.selection_anchor = Some(min);
            self.document.set_cursor(len);
        } else {
            self.selection_anchor = None;
            self.document.set_cursor(min);
        }
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
    }

    /// Return `(family, size_50pt, justification, line_spacing)` active at the current cursor.
    pub fn font_and_layout_at_cursor(&self) -> (String, u32, Justification, f64) {
        let mut family = self.rendered.layout.initial_font_family.clone();
        let mut size_50pt = self.rendered.layout.initial_size_50pt;
        let mut just = Justification::Left;
        let mut spacing = 1.0f64;
        let end = self.document.cursor().min(self.document.tokens().len());
        for tok in &self.document.tokens()[..end] {
            if let Token::RawVariable(rv) = tok {
                if let Some(pid) = rv.font_face_pid() {
                    if let Some(name) = self
                        .document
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

    pub fn active_font_info(&self) -> (String, u32, Option<String>) {
        let (family, size_50pt, _, _) = self.font_and_layout_at_cursor();
        let style = wp_core::FontStyle {
            family: family.clone(),
            bold: self.document.is_attribute_active(Attribute::Bold),
            italic: self.document.is_attribute_active(Attribute::Italic),
            size_50pt,
        };
        let resolved = self.renderer.catalog().resolved_font_name(&style);
        (family, size_50pt, resolved)
    }

    #[cfg(test)]
    pub fn is_typeover(&self) -> bool {
        self.typeover_mode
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
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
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

    /// Toggle cursor blink state when focused, idle, and without an active selection.
    /// Returns `true` if the framebuffer changed and needs redrawing.
    pub fn tick_cursor_blink(&mut self) -> bool {
        if self.suppress_cursor || !self.has_focus || self.selection_pair().is_some() {
            let changed = !self.cursor_blink_on && !self.suppress_cursor && self.has_focus;
            self.cursor_blink_on = true;
            if changed {
                self.re_render();
            }
            return changed;
        }
        if !self.preferences.display.blinking_cursor {
            let changed = !self.cursor_blink_on;
            self.cursor_blink_on = true;
            if changed {
                self.re_render();
            }
            return changed;
        }
        if self.last_activity.elapsed() < BLINK_IDLE_GRACE {
            return false;
        }
        self.cursor_blink_on = !self.cursor_blink_on;
        self.re_render();
        true
    }

    fn note_activity(&mut self) {
        self.cursor_blink_on = true;
        self.last_activity = Instant::now();
        self.status_message = None;
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(Snapshot {
            document: self.document.clone(),
            selection_anchor: self.selection_anchor,
        });
        self.redo_stack.clear();
    }

    fn delete_active_selection_inner(&mut self) -> bool {
        if let Some((lo, hi)) = self.normalized_selection() {
            self.document.delete_range(lo, hi);
            self.selection_anchor = None;
            true
        } else {
            self.selection_anchor = None;
            false
        }
    }

    pub fn insert_text(&mut self, text: &str) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        if normalized.is_empty() && self.normalized_selection().is_none() {
            return;
        }
        self.push_undo();
        let had_selection = self.delete_active_selection_inner();
        if self.typeover_mode && !had_selection && !normalized.contains('\n') {
            for ch in normalized.chars() {
                if matches!(
                    self.document.tokens().get(self.document.cursor()),
                    Some(Token::Char(_))
                ) {
                    self.document.delete_forward();
                }
                self.document.insert_char(ch);
            }
        } else {
            self.document.insert_str(&normalized);
        }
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
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn insert_token(&mut self, token: Token) {
        self.push_undo();
        self.delete_active_selection_inner();
        match &token {
            Token::HardReturn => self.macro_recorder.record(RecordedAction::HardReturn),
            Token::Tab => self.macro_recorder.record(RecordedAction::Tab),
            Token::HardSpace => self.macro_recorder.record(RecordedAction::HardSpace),
            Token::HardPage => self.macro_recorder.record(RecordedAction::HardPageBreak),
            Token::Char(c) => self.macro_recorder.record(RecordedAction::Type(c.to_string())),
            _ => {}
        }
        self.document.insert_token(token);
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn delete_backward(&mut self) {
        if self.normalized_selection().is_some() {
            self.push_undo();
            self.delete_active_selection_inner();
            self.macro_recorder.record(RecordedAction::DeleteBackward);
            self.dirty = true;
            self.preferred_x_wpu = None;
            self.note_activity();
            self.re_render();
            self.ensure_cursor_visible();
            return;
        }
        if self.document.cursor() <= self.document.min_cursor() {
            self.selection_anchor = None;
            self.note_activity();
            self.re_render();
            return;
        }
        self.push_undo();
        self.selection_anchor = None;
        self.document.delete_backward();
        self.macro_recorder.record(RecordedAction::DeleteBackward);
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn delete_forward(&mut self) {
        if self.normalized_selection().is_some() {
            self.push_undo();
            self.delete_active_selection_inner();
            self.macro_recorder.record(RecordedAction::DeleteForward);
            self.dirty = true;
            self.preferred_x_wpu = None;
            self.note_activity();
            self.re_render();
            self.ensure_cursor_visible();
            return;
        }
        if self.document.cursor() >= self.document.tokens().len() {
            self.selection_anchor = None;
            self.note_activity();
            self.re_render();
            return;
        }
        self.push_undo();
        self.selection_anchor = None;
        self.document.delete_forward();
        self.macro_recorder.record(RecordedAction::DeleteForward);
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn toggle_attribute(&mut self, attr: Attribute) {
        self.push_undo();
        if let Some((lo, hi)) = self.normalized_selection() {
            self.document.apply_attribute_to_range(attr, lo, hi);
            self.selection_anchor = None;
        } else {
            self.selection_anchor = None;
            self.document.toggle_attribute(attr);
        }
        self.macro_recorder.record(RecordedAction::ToggleAttr(attr));
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn insert_margins(&mut self, left_in: f64, right_in: f64, top_in: f64, bottom_in: f64) {
        let l = Wpu::from_inches(left_in.clamp(0.1, 4.0));
        let r = Wpu::from_inches(right_in.clamp(0.1, 4.0));
        let t = Wpu::from_inches(top_in.clamp(0.1, 4.5));
        let b = Wpu::from_inches(bottom_in.clamp(0.1, 4.5));

        self.push_undo();
        self.selection_anchor = None;
        let old = *self.document.page();
        if self.document.cursor() == self.document.min_cursor() {
            self.document.set_page_geometry(PageGeometry {
                width: old.width,
                height: old.height,
                margin_left: l,
                margin_right: r,
                margin_top: t,
                margin_bottom: b,
            });
        }
        if l != old.margin_left {
            self.document.insert_token(Token::MarginLeft(l));
            self.macro_recorder.record(RecordedAction::Margin {
                side: 'l',
                inches: l.to_inches(),
            });
        }
        if r != old.margin_right {
            self.document.insert_token(Token::MarginRight(r));
            self.macro_recorder.record(RecordedAction::Margin {
                side: 'r',
                inches: r.to_inches(),
            });
        }
        if t != old.margin_top {
            self.document.insert_token(Token::MarginTop(t));
            self.macro_recorder.record(RecordedAction::Margin {
                side: 't',
                inches: t.to_inches(),
            });
        }
        if b != old.margin_bottom {
            self.document.insert_token(Token::MarginBottom(b));
            self.macro_recorder.record(RecordedAction::Margin {
                side: 'b',
                inches: b.to_inches(),
            });
        }
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn insert_header_footer(
        &mut self,
        kind: HeaderFooterKind,
        occ: HeaderFooterOccurrence,
        text: &str,
    ) {
        let tokens = parse_hf_tokens(text);
        self.push_undo();
        self.selection_anchor = None;
        self.document.insert_header_footer(kind, occ, &tokens);
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn discontinue_header_footer(&mut self, kind: HeaderFooterKind) {
        self.push_undo();
        self.selection_anchor = None;
        self.document.discontinue_header_footer(kind);
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn set_page_numbering(
        &mut self,
        pos: PageNumberPosition,
        method: PageNumberMethod,
        new_page_num: Option<u16>,
        fmt: Option<&str>,
    ) {
        self.push_undo();
        self.selection_anchor = None;
        self.document.insert_page_number_method(method);
        if let Some(num) = new_page_num.filter(|&v| v >= 1) {
            self.document.insert_new_page_number(num);
        }
        if let Some(f) = fmt {
            if !f.is_empty() && f != "[Pg #]" {
                self.document.insert_page_number_format(f);
            }
        }
        self.document.insert_page_number_position(pos);
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn suppress_current_page(&mut self, mask: u8) {
        self.push_undo();
        self.selection_anchor = None;
        self.document.insert_suppress(mask);
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn insert_table(&mut self, cols: usize, rows: usize) {
        let c = cols.clamp(1, 32);
        let r = rows.clamp(1, 100);
        self.push_undo();
        self.delete_active_selection_inner();
        let cells = vec![Vec::new(); c * r];
        self.document.insert_table(c, r, None, &cells, None);
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(&format!("Inserted {c}x{r} table"));
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn set_columns(&mut self, col_type: ColumnType, num_cols: u8, gutter_in: f64) {
        let n = num_cols.clamp(2, 16);
        let gutter_wpu = Wpu::from_inches(gutter_in.clamp(0.0, 2.0)).0;
        self.push_undo();
        self.selection_anchor = None;
        self.document
            .insert_columns_define(col_type, n, gutter_wpu, None, 0x0001_0000);
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(&format!("Defined {n} columns"));
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn discontinue_columns(&mut self) {
        self.push_undo();
        self.selection_anchor = None;
        self.document.insert_columns_off();
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message("Columns discontinued");
        self.re_render();
        self.ensure_cursor_visible();
    }

    fn style_target_range(&self) -> (usize, usize) {
        if let Some((lo, hi)) = self.normalized_selection() {
            (lo, hi)
        } else {
            self.document.line_token_bounds(self.document.cursor())
        }
    }

    pub fn apply_builtin_heading(&mut self, level: u8) {
        self.push_undo();
        let (lo, hi) = self.style_target_range();
        let pid = self.document.ensure_builtin_heading_style(level);
        self.document.apply_style_to_range(pid, lo, hi);
        self.selection_anchor = None;
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(&format!("Applied Heading {}", level.clamp(1, 5)));
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn apply_style(&mut self, pid: u16) -> bool {
        let Some(def) = self
            .document
            .styles()
            .into_iter()
            .find(|s| s.pid == pid)
        else {
            return false;
        };
        self.push_undo();
        let ok = if def.kind == StyleKind::Open {
            self.document.insert_open_style(pid)
        } else {
            let (lo, hi) = if def.kind == StyleKind::Character {
                self.normalized_selection()
                    .unwrap_or((self.document.cursor(), self.document.cursor()))
            } else {
                self.style_target_range()
            };
            self.document.apply_style_to_range(pid, lo, hi)
        };
        if ok {
            self.selection_anchor = None;
            self.dirty = true;
            self.preferred_x_wpu = None;
            self.note_activity();
            self.set_status_message(&format!("Applied style {}", def.name));
            self.re_render();
            self.ensure_cursor_visible();
        }
        ok
    }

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
        self.push_undo();
        let clean_name = if name.trim().is_empty() {
            "Custom Style"
        } else {
            name.trim()
        };
        let pid = self.document.create_style(clean_name, kind, &on_tokens, &[]);
        if kind == StyleKind::Open {
            self.document.insert_open_style(pid);
        } else {
            let (lo, hi) = if kind == StyleKind::Character {
                self.normalized_selection()
                    .unwrap_or((self.document.cursor(), self.document.cursor()))
            } else {
                self.style_target_range()
            };
            self.document.apply_style_to_range(pid, lo, hi);
        }
        self.selection_anchor = None;
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(&format!("Created style {clean_name}"));
        self.re_render();
        self.ensure_cursor_visible();
        pid
    }

    pub fn copy(&mut self) -> Option<String> {
        let (lo, hi) = self.normalized_selection()?;
        let plain = self.document.plain_text_range(lo, hi);
        let tokens = self.document.tokens_range(lo, hi);
        self.internal_clipboard = Some((plain.clone(), tokens));
        self.set_status_message("Copied selection");
        Some(plain)
    }

    pub fn cut(&mut self) -> Option<String> {
        let (lo, hi) = self.normalized_selection()?;
        let plain = self.document.plain_text_range(lo, hi);
        let tokens = self.document.tokens_range(lo, hi);
        self.internal_clipboard = Some((plain.clone(), tokens));
        self.push_undo();
        self.document.delete_range(lo, hi);
        self.selection_anchor = None;
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message("Cut selection");
        self.re_render();
        self.ensure_cursor_visible();
        Some(plain)
    }

    pub fn paste(&mut self, os_text: &str) {
        let normalized = os_text.replace("\r\n", "\n").replace('\r', "\n");
        let rich = self
            .internal_clipboard
            .as_ref()
            .filter(|(plain, _)| plain == &normalized)
            .map(|(_, toks)| toks.clone());

        if rich.is_none() && normalized.is_empty() {
            return;
        }
        self.push_undo();
        self.delete_active_selection_inner();
        if let Some(tokens) = rich {
            self.document.insert_tokens(&tokens);
        } else {
            self.document.insert_str(&normalized);
        }
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(Snapshot {
            document: self.document.clone(),
            selection_anchor: self.selection_anchor,
        });
        self.document = prev.document;
        self.selection_anchor = prev.selection_anchor;
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message("Undo");
        self.re_render();
        self.ensure_cursor_visible();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(Snapshot {
            document: self.document.clone(),
            selection_anchor: self.selection_anchor,
        });
        self.document = next.document;
        self.selection_anchor = next.selection_anchor;
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message("Redo");
        self.re_render();
        self.ensure_cursor_visible();
        true
    }

    fn prepare_cursor_move(&mut self, extend: bool) {
        if extend {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.document.cursor());
            }
        } else {
            self.selection_anchor = None;
        }
    }

    fn finish_cursor_move(&mut self, clear_pref_x: bool) {
        if self.selection_anchor == Some(self.document.cursor()) {
            self.selection_anchor = None;
        }
        if clear_pref_x {
            self.preferred_x_wpu = None;
        }
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn move_left(&mut self, extend: bool) {
        if !extend {
            if let Some((lo, _)) = self.normalized_selection() {
                self.selection_anchor = None;
                self.document.set_cursor(lo);
                self.finish_cursor_move(true);
                return;
            }
        }
        self.prepare_cursor_move(extend);
        self.document.move_cursor_left();
        self.finish_cursor_move(true);
    }

    pub fn move_right(&mut self, extend: bool) {
        if !extend {
            if let Some((_, hi)) = self.normalized_selection() {
                self.selection_anchor = None;
                self.document.set_cursor(hi);
                self.finish_cursor_move(true);
                return;
            }
        }
        self.prepare_cursor_move(extend);
        self.document.move_cursor_right();
        self.finish_cursor_move(true);
    }

    pub fn move_word_left(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        self.document.move_cursor_word_left();
        self.finish_cursor_move(true);
    }

    pub fn move_word_right(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        self.document.move_cursor_word_right();
        self.finish_cursor_move(true);
    }

    pub fn move_line_start(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        let (start, _) = self
            .rendered
            .document_layout
            .visual_line_bounds(self.document.cursor(), self.document.min_cursor());
        self.document.set_cursor(start);
        self.finish_cursor_move(true);
    }

    pub fn move_line_end(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        let (_, end) = self
            .rendered
            .document_layout
            .visual_line_bounds(self.document.cursor(), self.document.min_cursor());
        self.document.set_cursor(end);
        self.finish_cursor_move(true);
    }

    pub fn move_doc_start(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        self.document.move_cursor_doc_start();
        self.finish_cursor_move(true);
    }

    pub fn move_doc_end(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        self.document.move_cursor_doc_end();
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
        let doc_h = self.rendered.split_y_px.max(24) as f32;
        let line_px = (18.67f32 * (self.config.dpi as f32 / 100.0) * self.rendered.scale).max(12.0);
        (doc_h / line_px).floor().max(1.0) as usize
    }

    fn move_vertical(&mut self, delta_lines: isize, extend: bool) {
        self.prepare_cursor_move(extend);
        let min = self.document.min_cursor();
        let cur = self.document.cursor();
        if let Some((new_tok, target_x)) = self
            .rendered
            .document_layout
            .move_cursor_vertical(cur, delta_lines, self.preferred_x_wpu, min)
        {
            self.preferred_x_wpu = Some(target_x);
            self.document.set_cursor(new_tok);
        } else if delta_lines < 0 {
            self.document.move_cursor_doc_start();
            self.preferred_x_wpu = None;
        } else if delta_lines > 0 {
            self.document.move_cursor_doc_end();
            self.preferred_x_wpu = None;
        }
        self.finish_cursor_move(false);
    }

    pub fn hit_test(&self, px_x: i32, px_y: i32) -> CanvasHit {
        self.rendered
            .hit_test_point(px_x, px_y, self.document.min_cursor())
    }

    pub fn click_at(&mut self, px_x: i32, px_y: i32, clicks: i32, shift: bool) -> CanvasHit {
        let hit = self.hit_test(px_x, px_y);
        let token_index = match hit {
            CanvasHit::SplitDivider => return hit,
            CanvasHit::Document { token_index } | CanvasHit::RevealCodes { token_index } => {
                token_index
            }
        };
        let min = self.document.min_cursor();
        if clicks == 1 {
            let (s, e) = self.document.word_bounds_at(token_index);
            self.selection_anchor = if s != e { Some(s) } else { None };
            self.document.set_cursor(e);
        } else if clicks >= 2 {
            let (s, e) = self.document.line_token_bounds(token_index);
            self.selection_anchor = if s != e { Some(s) } else { None };
            self.document.set_cursor(e);
        } else if shift {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.document.cursor());
            }
            self.document.set_cursor(token_index.max(min));
            if self.selection_anchor == Some(self.document.cursor()) {
                self.selection_anchor = None;
            }
        } else {
            self.selection_anchor = None;
            self.document.set_cursor(token_index.max(min));
        }
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        hit
    }

    pub fn drag_select_to(&mut self, px_x: i32, px_y: i32, anchor: usize, in_reveal: bool) {
        let min = self.document.min_cursor();
        let target = if in_reveal {
            match self.rendered.hit_test_point(px_x, px_y, min) {
                CanvasHit::RevealCodes { token_index } | CanvasHit::Document { token_index } => {
                    token_index
                }
                CanvasHit::SplitDivider => return,
            }
        } else {
            self.rendered.hit_test_document_only(px_x, px_y, min)
        };
        let clamped_anchor = anchor.clamp(min, self.document.tokens().len());
        let clamped_target = target.clamp(min, self.document.tokens().len());
        self.selection_anchor = if clamped_anchor == clamped_target {
            None
        } else {
            Some(clamped_anchor)
        };
        self.document.set_cursor(clamped_target);
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
    }

    pub fn set_reveal_codes_ratio_from_y(&mut self, px_y: i32) {
        let h = self.config.height_px.max(1) as f32;
        let ratio = (1.0 - (px_y as f32 / h)).clamp(0.12, 0.70);
        if (self.config.reveal_codes_ratio - ratio).abs() > 0.002 {
            self.config.reveal_codes_ratio = ratio;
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
        let viewport_w = self.config.width_px as i32;
        let viewport_h = self.rendered.split_y_px as i32;
        if self.config.view_mode == ViewMode::FitPage {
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
        let page_w = self.rendered.total_content_w_px;
        let page_h = self.rendered.total_content_h_px;
        let max_x = (page_w - viewport_w).max(0);
        let max_y = (page_h - viewport_h).max(0);
        ScrollMetrics {
            scroll_x: self.config.scroll_x_px.clamp(0, max_x),
            max_x,
            viewport_w,
            page_w,
            scroll_y: self.config.scroll_y_px.clamp(0, max_y),
            max_y,
            viewport_h,
            page_h,
        }
    }

    fn clamp_scroll(&mut self) {
        let m = self.scroll_metrics();
        self.config.scroll_x_px = self.config.scroll_x_px.clamp(0, m.max_x);
        self.config.scroll_y_px = self.config.scroll_y_px.clamp(0, m.max_y);
    }

    pub fn scroll_by(&mut self, dx: i32, dy: i32) {
        if self.config.view_mode == ViewMode::FitPage {
            return;
        }
        let m = self.scroll_metrics();
        let nx = (self.config.scroll_x_px + dx).clamp(0, m.max_x);
        let ny = (self.config.scroll_y_px + dy).clamp(0, m.max_y);
        if nx != self.config.scroll_x_px || ny != self.config.scroll_y_px {
            self.config.scroll_x_px = nx;
            self.config.scroll_y_px = ny;
            self.re_render();
        }
    }

    pub fn set_scroll_x(&mut self, x: i32) {
        if self.config.view_mode == ViewMode::FitPage {
            return;
        }
        let m = self.scroll_metrics();
        let nx = x.clamp(0, m.max_x);
        if nx != self.config.scroll_x_px {
            self.config.scroll_x_px = nx;
            self.re_render();
        }
    }

    pub fn set_scroll_y(&mut self, y: i32) {
        if self.config.view_mode == ViewMode::FitPage {
            return;
        }
        let m = self.scroll_metrics();
        let ny = y.clamp(0, m.max_y);
        if ny != self.config.scroll_y_px {
            self.config.scroll_y_px = ny;
            self.re_render();
        }
    }

    pub fn ensure_cursor_visible(&mut self) {
        if self.config.view_mode != ViewMode::PageDirect {
            return;
        }
        let Some((_cx, cy, _cw, ch)) = self.rendered.cursor_screen_rect() else {
            return;
        };
        let split_y = self.rendered.split_y_px as i32;
        if split_y <= 24 {
            return;
        }
        let top_pad = 8;
        let bot_pad = 8;
        let mut dy = 0;
        if cy < top_pad {
            dy = cy - top_pad;
        } else if cy + ch > split_y - bot_pad {
            dy = (cy + ch) - (split_y - bot_pad);
        }
        if dy != 0 {
            self.scroll_by(0, dy);
        }
    }

    pub fn toggle_reveal_codes(&mut self) {
        self.config.show_reveal_codes = !self.config.show_reveal_codes;
        self.macro_recorder
            .record(RecordedAction::RevealCodes(self.config.show_reveal_codes));
        self.note_activity();
        self.clamp_scroll();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn set_view_mode(&mut self, mode: ViewMode) {
        if self.config.view_mode != mode {
            self.config.view_mode = mode;
            if mode == ViewMode::FitPage {
                self.config.scroll_x_px = 0;
                self.config.scroll_y_px = 0;
            }
            self.clamp_scroll();
            self.re_render();
        }
    }

    pub fn toggle_margin_guides(&mut self) {
        self.config.show_margin_guides = !self.config.show_margin_guides;
        self.re_render();
    }

    pub fn set_zoom_percent(&mut self, pct: u16) {
        self.config.view_mode = ViewMode::PageDirect;
        self.config.zoom_percent = pct.clamp(25, 400);
        self.clamp_scroll();
        self.re_render();
    }

    pub fn set_left_margin_wpu(&mut self, wpu: i32) {
        let (page_w, _, _) = self.active_page_margins_wpu();
        let max_m = (page_w / 2 - 600).max(300);
        let clamped = wpu.clamp(300, max_m);
        self.push_undo();
        self.selection_anchor = None;
        if self.document.cursor() == self.document.min_cursor() {
            let old = *self.document.page();
            self.document.set_page_geometry(PageGeometry {
                margin_left: Wpu(clamped),
                ..old
            });
        }
        self.document.insert_token(Token::MarginLeft(Wpu(clamped)));
        self.macro_recorder.record(RecordedAction::Margin {
            side: 'l',
            inches: Wpu(clamped).to_inches(),
        });
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(format!("Left Margin: {:.2}\"", Wpu(clamped).to_inches()));
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn set_right_margin_wpu(&mut self, wpu: i32) {
        let (page_w, _, _) = self.active_page_margins_wpu();
        let max_m = (page_w / 2 - 600).max(300);
        let clamped = wpu.clamp(300, max_m);
        self.push_undo();
        self.selection_anchor = None;
        if self.document.cursor() == self.document.min_cursor() {
            let old = *self.document.page();
            self.document.set_page_geometry(PageGeometry {
                margin_right: Wpu(clamped),
                ..old
            });
        }
        self.document.insert_token(Token::MarginRight(Wpu(clamped)));
        self.macro_recorder.record(RecordedAction::Margin {
            side: 'r',
            inches: Wpu(clamped).to_inches(),
        });
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.set_status_message(format!("Right Margin: {:.2}\"", Wpu(clamped).to_inches()));
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn active_page_margins_wpu(&self) -> (i32, i32, i32) {
        let idx = self.current_page_index();
        let (pw, mut ml, mut mr, page_start) =
            if let Some(pg) = self.rendered.document_layout.pages.get(idx) {
                let start = pg.lines.first().map(|l| l.start_token).unwrap_or(0);
                (pg.page_width_wpu, pg.margin_left_wpu, pg.margin_right_wpu, start)
            } else {
                let pg = self.document.page();
                (pg.width.0, pg.margin_left.0, pg.margin_right.0, 0)
            };
        let tokens = self.document.tokens();
        let end = self.document.cursor().min(tokens.len());
        let lo = page_start.min(end);
        for tok in &tokens[lo..end] {
            match tok {
                Token::MarginLeft(w) => ml = w.0,
                Token::MarginRight(w) => mr = w.0,
                _ => {}
            }
        }
        (pw, ml, mr)
    }

    pub fn current_page_index(&self) -> usize {
        self.rendered
            .document_layout
            .cursor
            .map(|c| c.page_index)
            .unwrap_or(0)
            .min(self.rendered.document_layout.page_count().saturating_sub(1))
    }

    pub fn page_count(&self) -> usize {
        self.rendered.document_layout.page_count()
    }

    pub fn reset_view(&mut self) {
        self.config.view_mode = ViewMode::PageDirect;
        self.config.zoom_percent = 100;
        self.config.show_margin_guides = true;
        self.config.reveal_codes_ratio = 0.28;
        self.config.scroll_x_px = 0;
        self.config.scroll_y_px = 0;
        self.re_render();
    }

    pub fn re_render(&mut self) {
        self.config.selection = self.selection_pair();
        self.config.show_cursor = !self.suppress_cursor
            && self.has_focus
            && self.cursor_blink_on
            && self.config.selection.is_none();
        self.rendered = self.renderer.render_with_metrics(&self.document, &self.config);
    }

    pub fn new_document(&mut self) {
        self.document = Document::new();
        self.file_path = None;
        self.dirty = false;
        self.selection_anchor = None;
        self.preferred_x_wpu = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.config.scroll_x_px = 0;
        self.config.scroll_y_px = 0;
        self.note_activity();
        self.set_status_message("New document");
        self.re_render();
    }

    pub fn open_wpd_file(&mut self, path: &Path) -> Result<(), String> {
        let bytes = fs::read(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
        let doc = Document::from_wpd_bytes(&bytes)
            .map_err(|e| format!("Failed to parse {}: {e}", path.display()))?;
        self.document = doc;
        self.file_path = Some(path.to_path_buf());
        self.dirty = false;
        self.selection_anchor = None;
        self.preferred_x_wpu = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.config.scroll_x_px = 0;
        self.config.scroll_y_px = 0;
        self.note_activity();
        self.re_render();
        Ok(())
    }

    pub fn save_wpd_file(&mut self, path: &Path) -> Result<usize, String> {
        let bytes = self.document.to_wpd_bytes();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create directory {}: {e}", parent.display()))?;
            }
        }
        fs::write(path, &bytes)
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
        self.file_path = Some(path.to_path_buf());
        self.dirty = false;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("document.wpd");
        self.set_status_message(format!("Saved {name} ({} bytes)", bytes.len()));
        Ok(bytes.len())
    }

    pub fn export_ps_file(&self, path: &Path, options: &ExportOptions) -> Result<usize, String> {
        let layout = self.renderer.layout_document_with_options(
            &self.document,
            &LayoutOptions {
                enable_kerning: self.config.enable_kerning,
                size_ratios: self.config.size_ratios,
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
        fs::write(path, &bytes)
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
        Ok(bytes.len())
    }

    pub fn export_pdf_file(&self, path: &Path, options: &ExportOptions) -> Result<usize, String> {
        let layout = self.renderer.layout_document_with_options(
            &self.document,
            &LayoutOptions {
                enable_kerning: self.config.enable_kerning,
                size_ratios: self.config.size_ratios,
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
        fs::write(path, &bytes)
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
        Ok(bytes.len())
    }

    pub fn insert_paper_size(&mut self, width: Wpu, height: Wpu) {
        self.push_undo();
        self.document.insert_paper_size(width, height);
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.re_render();
    }

    // ---- Phase 5 M4: Preferences, Macros, Find/Replace, Case, Go To, Font, Summary ----

    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }

    pub fn set_preferences(&mut self, prefs: Preferences) {
        self.preferences = prefs;
        self.config.apply_preferences(&self.preferences);
        self.note_activity();
        self.clamp_scroll();
        self.re_render();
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
        self.set_preferences(prefs);
        self.set_status_message(format!("Loaded preferences from {}", path.display()));
        Ok(())
    }

    #[cfg(test)]
    pub fn save_preferences_file(&mut self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
            }
        }
        let ini = self.preferences.to_ini_string();
        fs::write(path, ini.as_bytes())
            .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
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

    pub fn last_macro_path(&self) -> Option<&Path> {
        self.last_macro_path.as_deref()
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

    pub fn stop_macro_recording(&mut self) -> Result<String, String> {
        let src = self.macro_recorder.stop();
        if let Some(path) = self.last_macro_path.clone() {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
                }
            }
            let bytes = encode_wcm_bytes(&src);
            fs::write(&path, &bytes)
                .map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("macro.wcm");
            self.set_status_message(format!("Saved macro {name} ({} bytes)", bytes.len()));
        } else {
            self.set_status_message("Macro recording stopped");
        }
        Ok(src)
    }

    pub fn play_macro_source(&mut self, source: &str) -> Result<MacroRunResult, String> {
        let was_recording = self.macro_recorder.is_recording();
        let was_paused = self.macro_recorder.is_paused();
        if was_recording && !was_paused {
            self.macro_recorder.pause();
        }
        self.push_undo();
        let mut clip_text = self
            .internal_clipboard
            .as_ref()
            .map(|(t, _)| t.clone())
            .unwrap_or_default();
        let mut messages = Vec::new();
        let doc_path_str = self
            .file_path
            .as_deref()
            .map(|p| p.to_string_lossy().into_owned());
        let res = {
            let mut host = GuiMacroHost {
                doc: &mut self.document,
                selection_anchor: &mut self.selection_anchor,
                show_reveal_codes: &mut self.config.show_reveal_codes,
                prefs: &self.preferences,
                doc_path: doc_path_str.as_deref(),
                clipboard: &mut clip_text,
                messages: &mut messages,
            };
            execute_macro(source, &mut host, DEFAULT_MAX_MACRO_STEPS)
        };
        if was_recording && !was_paused {
            self.macro_recorder.resume();
        }
        match res {
            Ok(run) => {
                if !clip_text.is_empty() {
                    let toks: Vec<Token> = clip_text.chars().map(Token::Char).collect();
                    self.internal_clipboard = Some((clip_text, toks));
                }
                self.dirty = true;
                self.preferred_x_wpu = None;
                self.note_activity();
                self.set_status_message(format!(
                    "Macro ran ({} commands)",
                    run.commands_executed
                ));
                self.re_render();
                self.ensure_cursor_visible();
                Ok(run)
            }
            Err(e) => Err(format!("Macro error: {e}")),
        }
    }

    pub fn play_macro_file(&mut self, path: &Path) -> Result<MacroRunResult, String> {
        let bytes = fs::read(path)
            .map_err(|e| format!("Failed to read macro {}: {e}", path.display()))?;
        let source = decode_wcm_source(&bytes)
            .map_err(|e| format!("Failed to decode macro {}: {e}", path.display()))?;
        self.last_macro_path = Some(path.to_path_buf());
        self.play_macro_source(&source)
    }

    pub fn find_next(&mut self, needle: &str, opts: FindOptions) -> bool {
        self.last_find = needle.to_string();
        let start = if let Some((lo, hi)) = self.normalized_selection() {
            if opts.backward { lo } else { hi }
        } else {
            self.document.cursor()
        };
        if let Some((lo, hi)) = self.document.find_text(needle, start, opts) {
            self.selection_anchor = Some(lo);
            self.document.set_cursor(hi);
            self.preferred_x_wpu = None;
            self.note_activity();
            self.re_render();
            self.ensure_cursor_visible();
            true
        } else {
            self.set_status_message(format!("Not found: \"{needle}\""));
            false
        }
    }

    pub fn replace_current(&mut self, needle: &str, replacement: &str, opts: FindOptions) -> bool {
        self.last_find = needle.to_string();
        self.last_replace = replacement.to_string();
        let span = self.normalized_selection().filter(|&(lo, hi)| {
            let txt = self.document.plain_text_range(lo, hi);
            if opts.case_sensitive {
                txt == needle
            } else {
                txt.to_lowercase() == needle.to_lowercase()
            }
        });
        let target = span.or_else(|| {
            let cur = self.document.cursor();
            self.document.find_text(needle, cur, opts)
        });
        if let Some((lo, hi)) = target {
            self.push_undo();
            self.document.replace_range_with_text(lo, hi, replacement);
            self.selection_anchor = None;
            self.dirty = true;
            self.preferred_x_wpu = None;
            self.note_activity();
            self.set_status_message("Replaced occurrence");
            self.re_render();
            self.ensure_cursor_visible();
            true
        } else {
            self.set_status_message(format!("Not found: \"{needle}\""));
            false
        }
    }

    pub fn replace_all(&mut self, needle: &str, replacement: &str, opts: FindOptions) -> usize {
        self.last_find = needle.to_string();
        self.last_replace = replacement.to_string();
        self.push_undo();
        let count = self.document.replace_all(needle, replacement, opts);
        if count > 0 {
            self.selection_anchor = None;
            self.dirty = true;
            self.preferred_x_wpu = None;
            self.note_activity();
            self.set_status_message(format!("Replaced {count} occurrence(s)"));
            self.re_render();
            self.ensure_cursor_visible();
        } else {
            self.undo_stack.pop();
            self.set_status_message(format!("Not found: \"{needle}\""));
        }
        count
    }

    pub fn convert_case(&mut self, mode: CaseMode) -> bool {
        let (lo, hi) = self
            .normalized_selection()
            .unwrap_or_else(|| self.document.word_bounds_at(self.document.cursor()));
        if lo == hi {
            return false;
        }
        self.push_undo();
        let changed = self.document.convert_case_range(lo, hi, mode);
        if changed {
            self.dirty = true;
            self.note_activity();
            self.re_render();
        } else {
            self.undo_stack.pop();
        }
        changed
    }

    fn go_to_page_index(&mut self, page_idx: usize) -> bool {
        let pages = &self.rendered.document_layout.pages;
        let Some(pg) = pages.get(page_idx) else {
            return false;
        };
        let min = self.document.min_cursor();
        let tok = pg
            .lines
            .first()
            .map(|l| l.start_token)
            .unwrap_or(min)
            .max(min);
        let disp_num = pg.displayed_page_number;
        self.selection_anchor = None;
        self.document.set_cursor(tok);
        self.preferred_x_wpu = None;
        if self.config.view_mode == ViewMode::FitPage {
            self.config.page_index = Some(page_idx);
        } else {
            let zoom_scale = if self.config.zoom_percent != 100 {
                (self.config.zoom_percent.clamp(25, 400) as f32) / 100.0
            } else {
                1.0
            };
            let mut target_y = 0i32;
            for (i, p) in pages.iter().enumerate() {
                if i == page_idx {
                    break;
                }
                let ph = ((Wpu(p.page_height_wpu).to_pixels(self.config.dpi) as f32) * zoom_scale)
                    .round() as i32;
                target_y += ph + wp_render::INTER_PAGE_GAP_PX;
            }
            self.config.scroll_y_px = target_y;
        }
        self.note_activity();
        self.clamp_scroll();
        self.re_render();
        self.set_status_message(format!("Page {disp_num}"));
        true
    }

    pub fn go_to_page(&mut self, page_num: usize) -> bool {
        let pages = &self.rendered.document_layout.pages;
        if pages.is_empty() {
            return false;
        }
        let target_idx = pages
            .iter()
            .position(|p| p.displayed_page_number as usize == page_num)
            .or_else(|| {
                let i = page_num.saturating_sub(1);
                if i < pages.len() {
                    Some(i)
                } else {
                    None
                }
            });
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
        self.push_undo();
        self.delete_active_selection_inner();
        self.document.insert_font_face(family, None);
        self.macro_recorder.record(RecordedAction::FontFace {
            family: family.to_string(),
            size_pt: None,
        });
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn set_font_size_only(&mut self, size_pt: f64) {
        let clamped_pt = size_pt.clamp(4.0, 144.0);
        let size_50pt = (clamped_pt * 50.0).round() as u32;
        self.push_undo();
        self.delete_active_selection_inner();
        self.document.insert_font_size(size_50pt);
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn insert_justification(&mut self, just: Justification) {
        self.push_undo();
        self.delete_active_selection_inner();
        self.document.insert_justification(just);
        self.macro_recorder
            .record(RecordedAction::Justification(just));
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn insert_line_spacing(&mut self, spacing: f64) {
        let sp = spacing.clamp(0.5, 8.0);
        self.push_undo();
        self.delete_active_selection_inner();
        self.document.insert_line_spacing(sp);
        self.macro_recorder.record(RecordedAction::LineSpacing(sp));
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn apply_font_selection(
        &mut self,
        family: &str,
        size_pt: f64,
        color_rgb: Option<[u8; 3]>,
        attrs: &[Attribute],
    ) {
        let clamped_pt = size_pt.clamp(4.0, 144.0);
        let size_50pt = (clamped_pt * 50.0).round() as u32;
        self.push_undo();
        let sel = self.normalized_selection();
        if let Some((lo, hi)) = sel {
            self.document.set_cursor(lo);
            self.document.insert_font_face(family, Some(size_50pt));
            if let Some([r, g, b]) = color_rgb {
                self.document.insert_text_color(r, g, b);
            }
            let shift = self.document.cursor().saturating_sub(lo);
            for &attr in attrs {
                self.document.apply_attribute_to_range(attr, lo + shift, hi + shift);
            }
            self.selection_anchor = None;
        } else {
            self.document.insert_font_face(family, Some(size_50pt));
            if let Some([r, g, b]) = color_rgb {
                self.document.insert_text_color(r, g, b);
            }
            for &attr in attrs {
                if !self.document.is_attribute_active(attr) {
                    self.document.toggle_attribute(attr);
                    self.macro_recorder.record(RecordedAction::ToggleAttr(attr));
                }
            }
        }
        self.macro_recorder.record(RecordedAction::FontFace {
            family: family.to_string(),
            size_pt: Some(clamped_pt),
        });
        if let Some([r, g, b]) = color_rgb {
            self.macro_recorder
                .record(RecordedAction::TextColor { r, g, b });
        }
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn document_summary(&self) -> Option<DocumentSummary> {
        self.document.document_summary()
    }

    pub fn set_document_summary(&mut self, summary: &DocumentSummary) {
        self.push_undo();
        self.document.set_document_summary(summary);
        self.dirty = true;
        self.set_status_message("Updated Document Summary");
    }

    pub fn window_title(&self) -> String {
        let name = self
            .file_path
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("Document1");
        let star = if self.dirty { " *" } else { "" };
        format!("wordexact — {name}{star}")
    }

    /// Left status bar well: active font family, size, and bold/italic/underline indicators.
    pub fn status_font_text(&self) -> String {
        let (family, size_50pt, _) = self.active_font_info();
        let pt = size_50pt as f32 / 50.0;
        let pt_str = if (pt - pt.round()).abs() < 0.05 {
            format!("{:.0}pt", pt.round())
        } else {
            format!("{pt:.1}pt")
        };
        let mut flags = String::new();
        if self.document.is_attribute_active(Attribute::Bold) {
            flags.push('B');
        }
        if self.document.is_attribute_active(Attribute::Italic) {
            if !flags.is_empty() {
                flags.push(' ');
            }
            flags.push('I');
        }
        if self.document.is_attribute_active(Attribute::Underline) {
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
        if self.typeover_mode {
            " Typeover"
        } else {
            " Insert"
        }
    }

    /// Center status bar well: transient message or mode + Reveal Codes state.
    pub fn status_mode_text(&self) -> String {
        let rec_prefix = if self.macro_recorder.is_recording() && self.preferences.app_bar.show_macro_status {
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
            let n = self.document.plain_text_range(lo, hi).chars().count();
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

    /// Right status bar well: position readout in the configured status bar unit.
    pub fn status_position_text(&self) -> String {
        let unit = self.preferences.display.status_bar_units;
        let (pg, ln_wpu, pos_wpu) = match self.rendered.document_layout.cursor {
            Some(dc) => (
                dc.displayed_page_number,
                Wpu(dc.cursor.y_top_wpu),
                Wpu(dc.cursor.x_wpu),
            ),
            None => (
                1,
                Wpu(self.document.page().margin_top.0),
                Wpu(self.document.page().margin_left.0),
            ),
        };
        format!(
            " Pg {pg}  Ln {}  Pos {}",
            unit.format_wpu(ln_wpu),
            unit.format_wpu(pos_wpu)
        )
    }

    pub fn word_count_stats(&self) -> DocumentStats {
        let plain = self.document.plain_text();
        let words = plain.split_whitespace().count();
        let characters = plain.chars().count();
        let pages = self.rendered.document_layout.page_count();
        let lines = self.rendered.document_layout.total_body_lines();
        let tokens = self.document.tokens().len();
        let formatting_codes = self
            .document
            .tokens()
            .iter()
            .filter(|t| !matches!(t, Token::Char(_)))
            .count();
        let packet_count = self
            .document
            .wpd_prefix()
            .map(|p| p.packets.len())
            .unwrap_or(0);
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
        sha256_hex(self.rendered.buffer.as_bytes())
    }
}

/// Convert header/footer dialog text into a WP subdocument token stream, expanding
/// `[Pg #]` and `[Total Pgs]` into `0xDA` inline display number pairs.
pub(crate) fn parse_hf_tokens(text: &str) -> Vec<Token> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = Vec::new();
    let mut rest = normalized.as_str();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("[Pg #]") {
            out.push(Token::RawVariable(RawVariableFunction::inline_number_on_code(
                InlineNumberKind::PageNumber,
            )));
            out.push(Token::Char('1'));
            out.push(Token::RawVariable(
                RawVariableFunction::inline_number_off_code(InlineNumberKind::PageNumber),
            ));
            rest = after;
        } else if let Some(after) = rest.strip_prefix("[Total Pgs]") {
            out.push(Token::RawVariable(RawVariableFunction::inline_number_on_code(
                InlineNumberKind::TotalPages,
            )));
            out.push(Token::Char('1'));
            out.push(Token::RawVariable(
                RawVariableFunction::inline_number_off_code(InlineNumberKind::TotalPages),
            ));
            rest = after;
        } else {
            let ch = rest.chars().next().unwrap();
            match ch {
                '\n' => out.push(Token::HardReturn),
                '\t' => out.push(Token::Tab),
                other => out.push(Token::Char(other)),
            }
            rest = &rest[ch.len_utf8()..];
        }
    }
    out
}

struct GuiMacroHost<'a> {
    doc: &'a mut Document,
    selection_anchor: &'a mut Option<usize>,
    show_reveal_codes: &'a mut bool,
    prefs: &'a Preferences,
    doc_path: Option<&'a str>,
    clipboard: &'a mut String,
    messages: &'a mut Vec<String>,
}

impl MacroHost for GuiMacroHost<'_> {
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
        self.doc_path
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
        let orig_ratio = state.config().reveal_codes_ratio;
        let hb = *state.rendered().reveal_hits.first().expect("reveal hit");
        assert!(matches!(
            state.click_at(hb.x + 1, hb.y + 4, 0, false),
            CanvasHit::RevealCodes { token_index: 0 }
        ));
        assert_eq!(state.document().cursor(), 0);

        state.set_reveal_codes_ratio_from_y(284);
        assert!(state.config().reveal_codes_ratio > orig_ratio);
        assert!((state.config().reveal_codes_ratio - 0.50).abs() < 0.02);
    }

    #[test]
    fn blinking_cursor_and_status_position_readout() {
        let mut state = test_state("Line one\nLine two", true);
        state.move_doc_start(false);
        assert_eq!(state.status_position_text(), " Pg 1  Ln 1.00\"  Pos 1.00\"");

        // Moving to line 2 advances Ln from 1.00" to 1.19" (224 WPU = 0.1867").
        state.move_down(false);
        assert_eq!(state.status_position_text(), " Pg 1  Ln 1.19\"  Pos 1.00\"");

        // Within 400ms idle grace period, cursor stays solid.
        assert!(state.is_cursor_visible());
        assert!(!state.tick_cursor_blink());

        // Past idle grace, focused + no selection blinks cursor off then back on.
        state.last_activity = Instant::now() - Duration::from_millis(500);
        assert!(state.tick_cursor_blink());
        assert!(!state.is_cursor_visible());
        assert!(state.tick_cursor_blink());
        assert!(state.is_cursor_visible());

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
}
