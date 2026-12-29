//! Stateful JSON line-protocol session for `wp-cli json` and differential replay.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use wp_core::layout::FontStyle;
use wp_core::{
    export_pdf, export_postscript, sha256_hex, Attribute, Document, Justification,
    RawVariableFunction, Token, Wpu,
};
use wp_render::{PageRenderer, RasterMode, RenderConfig, ViewMode};

/// JSON command protocol accepted by `wp-cli json` (one JSON object per line).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    NewDoc,
    OpenWpd {
        path: PathBuf,
    },
    SaveWpd {
        path: PathBuf,
    },
    /// Backwards-compatible raw text insertion (`'-'` encodes as ASCII `0x2D`).
    InsertText {
        text: String,
    },
    /// Simulate live WP 8.1 keyboard typing (`'-'` encodes as breakable hyphen `0x84`).
    TypeText {
        text: String,
    },
    InsertTab,
    InsertHardSpace,
    InsertHardPage,
    ToggleAttr {
        attr: Attribute,
    },
    ApplyAttrRange {
        attr: Attribute,
        start: usize,
        end: usize,
    },
    InsertMargin {
        side: String,
        inches: f64,
    },
    InsertJustification {
        mode: String,
    },
    InsertLineSpacing {
        spacing: f64,
    },
    MoveCursor {
        direction: String,
        #[serde(default)]
        extend: bool,
    },
    SetCursor {
        pos: usize,
    },
    SetSelection {
        anchor: usize,
        cursor: usize,
    },
    ClearSelection,
    DeleteBackward,
    DeleteForward,
    PressKey {
        key: String,
    },
    ToggleRevealCodes,
    SetRenderConfig {
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        dpi: Option<u32>,
        #[serde(default)]
        show_reveal_codes: Option<bool>,
        #[serde(default)]
        reveal_codes_ratio: Option<f32>,
        #[serde(default)]
        show_margin_guides: Option<bool>,
        #[serde(default)]
        show_cursor: Option<bool>,
        #[serde(default)]
        fit_page: Option<bool>,
        #[serde(default)]
        raster_mode: Option<String>,
        #[serde(default)]
        page_origin_x: Option<Option<i32>>,
        #[serde(default)]
        page_origin_y: Option<Option<i32>>,
        #[serde(default)]
        scroll_x: Option<i32>,
        #[serde(default)]
        scroll_y: Option<i32>,
        #[serde(default)]
        enable_kerning: Option<bool>,
    },
    RenderPng {
        out: PathBuf,
        #[serde(default)]
        reveal_codes: Option<bool>,
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        dpi: Option<u32>,
        #[serde(default)]
        show_cursor: Option<bool>,
        #[serde(default)]
        page_origin_x: Option<Option<i32>>,
        #[serde(default)]
        page_origin_y: Option<Option<i32>>,
        #[serde(default)]
        reveal_codes_ratio: Option<f32>,
    },
    ExportPs {
        out: PathBuf,
    },
    ExportPdf {
        out: PathBuf,
    },
    DumpRevealCodes,
    DumpLayout,
    GetState,
}

/// Stateful headless editing/rendering/export session driven by `Command`s.
pub struct JsonSession {
    pub doc: Document,
    pub selection_anchor: Option<usize>,
    pub preferred_x_wpu: Option<i32>,
    pub config: RenderConfig,
    pub renderer: PageRenderer,
}

impl JsonSession {
    pub fn new(config: RenderConfig, renderer: PageRenderer) -> Self {
        Self {
            doc: Document::new(),
            selection_anchor: None,
            preferred_x_wpu: None,
            config,
            renderer,
        }
    }

    pub fn normalized_selection(&self) -> Option<(usize, usize)> {
        let anchor = self.selection_anchor?;
        let cursor = self.doc.cursor();
        if anchor == cursor {
            None
        } else {
            Some((anchor.min(cursor), anchor.max(cursor)))
        }
    }

    fn delete_active_selection(&mut self) -> Option<usize> {
        let (lo, hi) = self.normalized_selection()?;
        let removed = self.doc.delete_range(lo, hi);
        self.selection_anchor = None;
        self.preferred_x_wpu = None;
        Some(removed.len())
    }

    fn sync_render_selection(&mut self) {
        self.config.selection = self.normalized_selection();
    }

    fn ensure_parent_dir(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        Ok(())
    }

    fn parse_justification(mode: &str) -> Result<Justification, Box<dyn std::error::Error>> {
        match mode.to_ascii_lowercase().as_str() {
            "left" => Ok(Justification::Left),
            "full" => Ok(Justification::Full),
            "center" | "centre" => Ok(Justification::Center),
            "right" => Ok(Justification::Right),
            "all" => Ok(Justification::All),
            other => Err(format!("unknown justification mode '{other}'").into()),
        }
    }

    fn insert_typed_text(&mut self, text: &str) {
        self.delete_active_selection();
        for ch in text.chars() {
            match ch {
                '\n' => self.doc.insert_token(Token::HardReturn),
                '\t' => self.doc.insert_token(Token::Tab),
                // Live WP 8.1 keyboard '-' emits breakable hyphen 0x84, not ASCII 0x2D.
                '-' => self.doc.insert_token(Token::RawSingleByte(0x84)),
                other => self.doc.insert_token(Token::Char(other)),
            }
        }
        self.preferred_x_wpu = None;
    }

    fn move_cursor(
        &mut self,
        direction: &str,
        extend: bool,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let before = self.doc.cursor();
        let min = self.doc.min_cursor();

        // Collapse active selection cleanly when moving left/right without Shift?
        // In WordPerfect, non-Shift navigation simply clears selection and moves.
        let moved = match direction {
            "left" => {
                self.preferred_x_wpu = None;
                self.doc.move_cursor_left()
            }
            "right" => {
                self.preferred_x_wpu = None;
                self.doc.move_cursor_right()
            }
            "home" => {
                self.preferred_x_wpu = None;
                let layout = self.renderer.layout(&self.doc, self.config.enable_kerning);
                let (line_start, _) = layout.visual_line_bounds(before, min);
                self.doc.set_cursor(line_start);
                self.doc.cursor() != before
            }
            "end" => {
                self.preferred_x_wpu = None;
                let layout = self.renderer.layout(&self.doc, self.config.enable_kerning);
                let (_, line_end) = layout.visual_line_bounds(before, min);
                self.doc.set_cursor(line_end);
                self.doc.cursor() != before
            }
            "doc_start" => {
                self.preferred_x_wpu = None;
                self.doc.move_cursor_doc_start();
                self.doc.cursor() != before
            }
            "doc_end" => {
                self.preferred_x_wpu = None;
                self.doc.move_cursor_doc_end();
                self.doc.cursor() != before
            }
            "word_left" => {
                self.preferred_x_wpu = None;
                self.doc.move_cursor_word_left()
            }
            "word_right" => {
                self.preferred_x_wpu = None;
                self.doc.move_cursor_word_right()
            }
            "up" | "down" => {
                let delta = if direction == "up" { -1 } else { 1 };
                let layout = self.renderer.layout(&self.doc, self.config.enable_kerning);
                if let Some((new_tok, target_x)) =
                    layout.move_cursor_vertical(before, delta, self.preferred_x_wpu, min)
                {
                    self.preferred_x_wpu = Some(target_x);
                    self.doc.set_cursor(new_tok);
                    self.doc.cursor() != before
                } else {
                    false
                }
            }
            other => return Err(format!("unknown cursor direction '{other}'").into()),
        };

        if extend {
            let anchor = self.selection_anchor.unwrap_or(before);
            if anchor == self.doc.cursor() {
                self.selection_anchor = None;
            } else {
                self.selection_anchor = Some(anchor);
            }
        } else {
            self.selection_anchor = None;
        }
        Ok(moved)
    }

    fn press_key(&mut self, key: &str) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        let lower = key.trim().to_ascii_lowercase();
        let cmd = match lower.as_str() {
            "return" | "enter" => {
                self.delete_active_selection();
                self.doc.insert_token(Token::HardReturn);
                self.preferred_x_wpu = None;
                return Ok(self.state_json());
            }
            "tab" => {
                self.delete_active_selection();
                let min = self.doc.min_cursor();
                let mut has_text_before = false;
                for tok in self.doc.tokens()[min..self.doc.cursor()].iter().rev() {
                    if tok.is_line_break() {
                        break;
                    }
                    if matches!(tok, Token::Tab)
                        || matches!(tok, Token::RawVariable(v) if v.is_hard_left_indent())
                    {
                        continue;
                    }
                    if tok.to_plain_text().is_some() {
                        has_text_before = true;
                        break;
                    }
                }
                if has_text_before {
                    self.doc
                        .insert_token(Token::RawVariable(RawVariableFunction::hard_left_indent()));
                } else {
                    self.doc.insert_token(Token::Tab);
                }
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                return Ok(self.state_json());
            }
            "backspace" => Command::DeleteBackward,
            "delete" => Command::DeleteForward,
            "left" => Command::MoveCursor {
                direction: "left".to_string(),
                extend: false,
            },
            "right" => Command::MoveCursor {
                direction: "right".to_string(),
                extend: false,
            },
            "up" => Command::MoveCursor {
                direction: "up".to_string(),
                extend: false,
            },
            "down" => Command::MoveCursor {
                direction: "down".to_string(),
                extend: false,
            },
            "home" => Command::MoveCursor {
                direction: "home".to_string(),
                extend: false,
            },
            "end" => Command::MoveCursor {
                direction: "end".to_string(),
                extend: false,
            },
            "ctrl+home" => Command::MoveCursor {
                direction: "doc_start".to_string(),
                extend: false,
            },
            "ctrl+end" => Command::MoveCursor {
                direction: "doc_end".to_string(),
                extend: false,
            },
            "ctrl+left" => Command::MoveCursor {
                direction: "word_left".to_string(),
                extend: false,
            },
            "ctrl+right" => Command::MoveCursor {
                direction: "word_right".to_string(),
                extend: false,
            },
            "shift+left" => Command::MoveCursor {
                direction: "left".to_string(),
                extend: true,
            },
            "shift+right" => Command::MoveCursor {
                direction: "right".to_string(),
                extend: true,
            },
            "shift+up" => Command::MoveCursor {
                direction: "up".to_string(),
                extend: true,
            },
            "shift+down" => Command::MoveCursor {
                direction: "down".to_string(),
                extend: true,
            },
            "shift+home" => Command::MoveCursor {
                direction: "home".to_string(),
                extend: true,
            },
            "shift+end" => Command::MoveCursor {
                direction: "end".to_string(),
                extend: true,
            },
            "ctrl+shift+home" => Command::MoveCursor {
                direction: "doc_start".to_string(),
                extend: true,
            },
            "ctrl+shift+end" => Command::MoveCursor {
                direction: "doc_end".to_string(),
                extend: true,
            },
            "ctrl+b" => Command::ToggleAttr {
                attr: Attribute::Bold,
            },
            "ctrl+i" => Command::ToggleAttr {
                attr: Attribute::Italic,
            },
            "ctrl+u" => Command::ToggleAttr {
                attr: Attribute::Underline,
            },
            "ctrl+l" => Command::InsertJustification {
                mode: "left".to_string(),
            },
            "ctrl+j" => Command::InsertJustification {
                mode: "full".to_string(),
            },
            "ctrl+e" => Command::InsertJustification {
                mode: "center".to_string(),
            },
            "ctrl+r" => Command::InsertJustification {
                mode: "right".to_string(),
            },
            "ctrl+space" => Command::InsertHardSpace,
            "ctrl+return" | "ctrl+enter" => Command::InsertHardPage,
            "alt+f3" => Command::ToggleRevealCodes,
            other => return Err(format!("unsupported key '{other}'").into()),
        };
        self.execute(cmd)
    }

    pub fn layout_json(&self) -> serde_json::Value {
        let page = self.renderer.layout(&self.doc, self.config.enable_kerning);
        let init_style = FontStyle {
            family: page.initial_font_family.clone(),
            bold: false,
            italic: false,
            size_50pt: page.initial_size_50pt,
        };
        let resolved_font = self.renderer.catalog().resolved_font_name(&init_style);
        let lines_json: Vec<serde_json::Value> = page
            .lines
            .iter()
            .map(|line| {
                serde_json::json!({
                    "line_index": line.line_index,
                    "text": line.text(),
                    "x_start_wpu": line.x_start_wpu,
                    "y_top_wpu": line.y_top_wpu,
                    "baseline_y_wpu": line.baseline_y_wpu,
                    "line_height_wpu": line.line_height_wpu,
                    "width_wpu": line.width_wpu,
                    "y_top_px": Wpu(line.y_top_wpu).to_pixels(self.config.dpi),
                    "baseline_y_px": Wpu(line.baseline_y_wpu).to_pixels(self.config.dpi),
                    "justification": line.justification,
                    "ended_by": line.ended_by,
                })
            })
            .collect();
        serde_json::json!({
            "ok": true,
            "dpi": self.config.dpi,
            "loaded_faces": self.renderer.catalog().face_count(),
            "initial_font_family": page.initial_font_family,
            "initial_size_50pt": page.initial_size_50pt,
            "resolved_font": resolved_font,
            "page_width_wpu": page.page_width_wpu,
            "page_height_wpu": page.page_height_wpu,
            "margin_left_wpu": page.margin_left_wpu,
            "margin_right_wpu": page.margin_right_wpu,
            "margin_top_wpu": page.margin_top_wpu,
            "margin_bottom_wpu": page.margin_bottom_wpu,
            "cursor": page.cursor,
            "line_count": page.lines.len(),
            "lines": lines_json,
        })
    }

    pub fn state_json(&self) -> serde_json::Value {
        let sel = self.normalized_selection().map(|(lo, hi)| [lo, hi]);
        serde_json::json!({
            "ok": true,
            "cursor": self.doc.cursor(),
            "min_cursor": self.doc.min_cursor(),
            "token_count": self.doc.tokens().len(),
            "selection": sel,
            "active_attributes": self.doc.active_attributes(),
            "show_reveal_codes": self.config.show_reveal_codes,
        })
    }

    pub fn execute(&mut self, cmd: Command) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        match cmd {
            Command::NewDoc => {
                self.doc = Document::new();
                self.selection_anchor = None;
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(self.state_json())
            }
            Command::OpenWpd { path } => {
                let bytes = fs::read(&path)?;
                self.doc = Document::from_wpd_bytes(&bytes)?;
                self.selection_anchor = None;
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                let packet_count = self.doc.wpd_prefix().map(|p| p.packets.len()).unwrap_or(0);
                Ok(serde_json::json!({
                    "ok": true,
                    "path": path,
                    "packet_count": packet_count,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::SaveWpd { path } => {
                let bytes = self.doc.to_wpd_bytes();
                Self::ensure_parent_dir(&path)?;
                fs::write(&path, &bytes)?;
                let packet_count = self.doc.wpd_prefix().map(|p| p.packets.len()).unwrap_or(0);
                Ok(serde_json::json!({
                    "ok": true,
                    "path": path,
                    "bytes": bytes.len(),
                    "sha256": sha256_hex(&bytes),
                    "token_count": self.doc.tokens().len(),
                    "packet_count": packet_count,
                }))
            }
            Command::InsertText { text } => {
                self.delete_active_selection();
                self.doc.insert_str(&text);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::TypeText { text } => {
                self.insert_typed_text(&text);
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertTab => {
                self.delete_active_selection();
                self.doc.insert_token(Token::Tab);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertHardSpace => {
                self.delete_active_selection();
                self.doc.insert_token(Token::HardSpace);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertHardPage => {
                self.delete_active_selection();
                self.doc.insert_token(Token::HardPage);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::ToggleAttr { attr } => {
                if let Some((lo, hi)) = self.normalized_selection() {
                    self.doc.apply_attribute_to_range(attr, lo, hi);
                    self.selection_anchor = None;
                    self.sync_render_selection();
                    Ok(serde_json::json!({
                        "ok": true,
                        "attr": attr,
                        "wrapped_selection": [lo, hi],
                        "active": self.doc.is_attribute_active(attr),
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                } else {
                    self.doc.toggle_attribute(attr);
                    Ok(serde_json::json!({
                        "ok": true,
                        "attr": attr,
                        "active": self.doc.is_attribute_active(attr),
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                }
            }
            Command::ApplyAttrRange { attr, start, end } => {
                self.doc.apply_attribute_to_range(attr, start, end);
                self.selection_anchor = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "attr": attr,
                    "start": start,
                    "end": end,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertMargin { side, inches } => {
                self.delete_active_selection();
                let wpu = Wpu::from_inches(inches);
                let token = match side.as_str() {
                    "left" => Token::MarginLeft(wpu),
                    "right" => Token::MarginRight(wpu),
                    "top" => Token::MarginTop(wpu),
                    "bottom" => Token::MarginBottom(wpu),
                    other => return Err(format!("unknown margin side '{other}'").into()),
                };
                self.doc.insert_token(token);
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "side": side,
                    "wpu": wpu.0,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertJustification { mode } => {
                self.delete_active_selection();
                let just = Self::parse_justification(&mode)?;
                let code = just.to_wpd_code();
                self.doc
                    .insert_token(Token::RawVariable(RawVariableFunction::justification(code)));
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "mode": mode,
                    "code": code,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::InsertLineSpacing { spacing } => {
                if !spacing.is_finite() || spacing <= 0.0 {
                    return Err(format!("line spacing must be positive and finite, got {spacing}").into());
                }
                self.delete_active_selection();
                let fp16 = ((spacing * 65_536.0).round() as i64).clamp(1, u32::MAX as i64) as u32;
                self.doc
                    .insert_token(Token::RawVariable(RawVariableFunction::line_spacing(fp16)));
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "spacing": spacing,
                    "fp16": fp16,
                    "cursor": self.doc.cursor(),
                    "token_count": self.doc.tokens().len(),
                }))
            }
            Command::MoveCursor { direction, extend } => {
                let moved = self.move_cursor(&direction, extend)?;
                self.sync_render_selection();
                let sel = self.normalized_selection().map(|(lo, hi)| [lo, hi]);
                Ok(serde_json::json!({
                    "ok": true,
                    "moved": moved,
                    "cursor": self.doc.cursor(),
                    "selection": sel,
                }))
            }
            Command::SetCursor { pos } => {
                self.doc.set_cursor(pos);
                self.selection_anchor = None;
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                }))
            }
            Command::SetSelection { anchor, cursor } => {
                let min = self.doc.min_cursor();
                let max = self.doc.tokens().len();
                let a = anchor.clamp(min, max);
                let c = cursor.clamp(min, max);
                self.doc.set_cursor(c);
                self.selection_anchor = if a == c { None } else { Some(a) };
                self.preferred_x_wpu = None;
                self.sync_render_selection();
                let sel = self.normalized_selection().map(|(lo, hi)| [lo, hi]);
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "selection": sel,
                }))
            }
            Command::ClearSelection => {
                self.selection_anchor = None;
                self.sync_render_selection();
                Ok(serde_json::json!({
                    "ok": true,
                    "cursor": self.doc.cursor(),
                    "selection": serde_json::Value::Null,
                }))
            }
            Command::DeleteBackward => {
                if let Some(count) = self.delete_active_selection() {
                    self.sync_render_selection();
                    Ok(serde_json::json!({
                        "ok": true,
                        "deleted_selection_tokens": count,
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                } else {
                    let deleted = self.doc.delete_backward().map(|t| t.to_string());
                    self.preferred_x_wpu = None;
                    Ok(serde_json::json!({
                        "ok": true,
                        "deleted": deleted,
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                }
            }
            Command::DeleteForward => {
                if let Some(count) = self.delete_active_selection() {
                    self.sync_render_selection();
                    Ok(serde_json::json!({
                        "ok": true,
                        "deleted_selection_tokens": count,
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                } else {
                    let deleted = self.doc.delete_forward().map(|t| t.to_string());
                    self.preferred_x_wpu = None;
                    Ok(serde_json::json!({
                        "ok": true,
                        "deleted": deleted,
                        "cursor": self.doc.cursor(),
                        "token_count": self.doc.tokens().len(),
                    }))
                }
            }
            Command::PressKey { key } => self.press_key(&key),
            Command::ToggleRevealCodes => {
                self.config.show_reveal_codes = !self.config.show_reveal_codes;
                Ok(serde_json::json!({
                    "ok": true,
                    "show_reveal_codes": self.config.show_reveal_codes,
                }))
            }
            Command::SetRenderConfig {
                width,
                height,
                dpi,
                show_reveal_codes,
                reveal_codes_ratio,
                show_margin_guides,
                show_cursor,
                fit_page,
                raster_mode,
                page_origin_x,
                page_origin_y,
                scroll_x,
                scroll_y,
                enable_kerning,
            } => {
                if let Some(w) = width {
                    self.config.width_px = w;
                }
                if let Some(h) = height {
                    self.config.height_px = h;
                }
                if let Some(d) = dpi {
                    self.config.dpi = d;
                }
                if let Some(rc) = show_reveal_codes {
                    self.config.show_reveal_codes = rc;
                }
                if let Some(ratio) = reveal_codes_ratio {
                    self.config.reveal_codes_ratio = ratio;
                }
                if let Some(guides) = show_margin_guides {
                    self.config.show_margin_guides = guides;
                }
                if let Some(sc) = show_cursor {
                    self.config.show_cursor = sc;
                }
                if let Some(fp) = fit_page {
                    self.config.view_mode = if fp {
                        ViewMode::FitPage
                    } else {
                        ViewMode::PageDirect
                    };
                }
                if let Some(rm) = raster_mode {
                    self.config.raster_mode = match rm.to_ascii_lowercase().as_str() {
                        "mono" | "monochrome" => RasterMode::Monochrome,
                        "gray" | "grayscale" => RasterMode::Grayscale,
                        other => return Err(format!("unknown raster_mode '{other}'").into()),
                    };
                }
                if let Some(ox) = page_origin_x {
                    self.config.page_origin_x_px = ox;
                }
                if let Some(oy) = page_origin_y {
                    self.config.page_origin_y_px = oy;
                }
                if let Some(sx) = scroll_x {
                    self.config.scroll_x_px = sx;
                }
                if let Some(sy) = scroll_y {
                    self.config.scroll_y_px = sy;
                }
                if let Some(ek) = enable_kerning {
                    self.config.enable_kerning = ek;
                }
                Ok(serde_json::json!({
                    "ok": true,
                    "width": self.config.width_px,
                    "height": self.config.height_px,
                    "dpi": self.config.dpi,
                    "show_reveal_codes": self.config.show_reveal_codes,
                    "reveal_codes_ratio": self.config.reveal_codes_ratio,
                    "show_margin_guides": self.config.show_margin_guides,
                    "show_cursor": self.config.show_cursor,
                    "page_origin_x": self.config.page_origin_x_px,
                    "page_origin_y": self.config.page_origin_y_px,
                    "enable_kerning": self.config.enable_kerning,
                }))
            }
            Command::RenderPng {
                out,
                reveal_codes,
                width,
                height,
                dpi,
                show_cursor,
                page_origin_x,
                page_origin_y,
                reveal_codes_ratio,
            } => {
                let mut cfg = self.config;
                cfg.selection = self.normalized_selection();
                if let Some(rc) = reveal_codes {
                    cfg.show_reveal_codes = rc;
                }
                if let Some(w) = width {
                    cfg.width_px = w;
                }
                if let Some(h) = height {
                    cfg.height_px = h;
                }
                if let Some(d) = dpi {
                    cfg.dpi = d;
                }
                if let Some(sc) = show_cursor {
                    cfg.show_cursor = sc;
                }
                if let Some(ox) = page_origin_x {
                    cfg.page_origin_x_px = ox;
                }
                if let Some(oy) = page_origin_y {
                    cfg.page_origin_y_px = oy;
                }
                if let Some(r) = reveal_codes_ratio {
                    cfg.reveal_codes_ratio = r;
                }
                let view = self.renderer.render_with_metrics(&self.doc, &cfg);
                Self::ensure_parent_dir(&out)?;
                view.buffer.save_png(&out)?;
                let init_style = FontStyle {
                    family: view.layout.initial_font_family.clone(),
                    bold: false,
                    italic: false,
                    size_50pt: view.layout.initial_size_50pt,
                };
                let resolved_font = self.renderer.catalog().resolved_font_name(&init_style);
                Ok(serde_json::json!({
                    "ok": true,
                    "out": out,
                    "width": view.buffer.width(),
                    "height": view.buffer.height(),
                    "rgba_sha256": sha256_hex(view.buffer.as_bytes()),
                    "resolved_font": resolved_font,
                }))
            }
            Command::ExportPs { out } => {
                let layout = self.renderer.layout(&self.doc, self.config.enable_kerning);
                let bytes = export_postscript(&layout);
                Self::ensure_parent_dir(&out)?;
                fs::write(&out, &bytes)?;
                Ok(serde_json::json!({
                    "ok": true,
                    "out": out,
                    "bytes": bytes.len(),
                    "sha256": sha256_hex(&bytes),
                    "pages": 1,
                }))
            }
            Command::ExportPdf { out } => {
                let layout = self.renderer.layout(&self.doc, self.config.enable_kerning);
                let bytes = export_pdf(&layout);
                Self::ensure_parent_dir(&out)?;
                fs::write(&out, &bytes)?;
                Ok(serde_json::json!({
                    "ok": true,
                    "out": out,
                    "bytes": bytes.len(),
                    "sha256": sha256_hex(&bytes),
                    "pages": 1,
                }))
            }
            Command::DumpRevealCodes => {
                let sel = self.normalized_selection().map(|(lo, hi)| [lo, hi]);
                Ok(serde_json::json!({
                    "ok": true,
                    "plain_text": self.doc.plain_text(),
                    "reveal_codes": self.doc.reveal_codes_string(),
                    "cursor": self.doc.cursor(),
                    "selection": sel,
                    "token_count": self.doc.tokens().len(),
                    "active_attributes": self.doc.active_attributes(),
                }))
            }
            Command::DumpLayout => Ok(self.layout_json()),
            Command::GetState => Ok(self.state_json()),
        }
    }
}
