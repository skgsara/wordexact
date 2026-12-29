//! Headless GUI state backing the FLTK shell (zero FLTK deps; testable without X11).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use wp_core::{Attribute, Document, PageGeometry, Token, Wpu};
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

    pub fn active_font_info(&self) -> (String, u32, Option<String>) {
        let family = self.rendered.layout.initial_font_family.clone();
        let size_50pt = self.rendered.layout.initial_size_50pt;
        let style = wp_core::FontStyle {
            family: family.clone(),
            bold: self.document.is_attribute_active(Attribute::Bold),
            italic: self.document.is_attribute_active(Attribute::Italic),
            size_50pt,
        };
        let resolved = self.renderer.catalog().resolved_font_name(&style);
        (family, size_50pt, resolved)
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
        self.delete_active_selection_inner();
        self.document.insert_str(&normalized);
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
    }

    pub fn insert_token(&mut self, token: Token) {
        self.push_undo();
        self.delete_active_selection_inner();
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
        }
        if r != old.margin_right {
            self.document.insert_token(Token::MarginRight(r));
        }
        if t != old.margin_top {
            self.document.insert_token(Token::MarginTop(t));
        }
        if b != old.margin_bottom {
            self.document.insert_token(Token::MarginBottom(b));
        }
        self.dirty = true;
        self.preferred_x_wpu = None;
        self.note_activity();
        self.re_render();
        self.ensure_cursor_visible();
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
            .layout
            .visual_line_bounds(self.document.cursor(), self.document.min_cursor());
        self.document.set_cursor(start);
        self.finish_cursor_move(true);
    }

    pub fn move_line_end(&mut self, extend: bool) {
        self.prepare_cursor_move(extend);
        let (_, end) = self
            .rendered
            .layout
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
        if let Some((new_tok, target_x)) =
            self.rendered
                .layout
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
        let page_w = self.rendered.sheet_w_px;
        let page_h = self.rendered.sheet_h_px;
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

    pub fn reset_view(&mut self) {
        self.config.view_mode = ViewMode::PageDirect;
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

    /// Center status bar well: transient message or mode + Reveal Codes state.
    pub fn status_mode_text(&self) -> String {
        if let Some(msg) = &self.status_message {
            return format!(" {msg}");
        }
        let reveal = if self.config.show_reveal_codes {
            "On"
        } else {
            "Off"
        };
        if let Some((lo, hi)) = self.normalized_selection() {
            let n = self.document.plain_text_range(lo, hi).chars().count();
            format!(" Select ({n} chars)  |  Reveal Codes: {reveal}")
        } else {
            format!(" Insert  |  Reveal Codes: {reveal}")
        }
    }

    /// Right status bar well: classic WP 8.1 inch position readout.
    pub fn status_position_text(&self) -> String {
        let (ln_in, pos_in) = match self.rendered.layout.cursor {
            Some(cur) => (
                Wpu(cur.y_top_wpu).to_inches(),
                Wpu(cur.x_wpu).to_inches(),
            ),
            None => (
                Wpu(self.document.page().margin_top.0).to_inches(),
                Wpu(self.document.page().margin_left.0).to_inches(),
            ),
        };
        format!(" Pg 1  Ln {ln_in:.2}\"  Pos {pos_in:.2}\"")
    }

    pub fn word_count_stats(&self) -> DocumentStats {
        let plain = self.document.plain_text();
        let words = plain.split_whitespace().count();
        let characters = plain.chars().count();
        let lines = self.rendered.layout.lines.len();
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

/// Pure-Rust RFC 6234 SHA-256 hex digest (zero external crate dependencies).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64) * 8;
    let mut padded = Vec::with_capacity((data.len() + 9 + 63) & !63);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in padded.chunks_exact(64) {
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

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
}
