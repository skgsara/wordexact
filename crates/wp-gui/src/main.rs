//! Hybrid FLTK desktop shell for `wordexact`.
//!
//! Uses `fltk-rs` with the classic 1990s Motif-inspired `Base` scheme for window
//! chrome, menus, toolbar, scrollbars, dialogs, and status bar, while blitting
//! `wp-render`'s deterministic pure-Rust RGBA8 pixel buffer onto `DocumentCanvas`
//! via `fltk::draw::draw_image()`.

mod canvas;
mod dialogs;
mod state;

use canvas::{DocumentCanvas, UiAction, CANVAS_BEZEL_PX};
use fltk::app;
use fltk::button::{Button, ToggleButton};
use fltk::enums::{Align, Color, Event, Font, FrameType, Key, Shortcut};
use fltk::frame::Frame;
use fltk::group::{Flex, Group};
use fltk::menu::{MenuBar, MenuFlag};
use fltk::prelude::*;
use fltk::valuator::{Scrollbar, ScrollbarType};
use fltk::window::DoubleWindow;
use state::AppState;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wp_core::{Attribute, Document, Token};
use wp_render::{PageRenderer, RenderConfig, ViewMode};

pub const MENU_H: i32 = 26;
pub const TOOLBAR_H: i32 = 28;
pub const SCROLL_W: i32 = 16;
pub const STATUS_H: i32 = 24;
const DEFAULT_CANVAS_W: u32 = 850;
const DEFAULT_CANVAS_H: u32 = 568;

const MOTIF_BG: (u8, u8, u8) = (211, 211, 211);
const MOTIF_WHITE: (u8, u8, u8) = (255, 255, 255);
const MOTIF_FG: (u8, u8, u8) = (0, 0, 0);

#[derive(Debug)]
struct CliOptions {
    file_path: Option<PathBuf>,
    macro_path: Option<PathBuf>,
    prefs_path: Option<PathBuf>,
    font_dirs: Vec<PathBuf>,
    dpi: u32,
    canvas_w: u32,
    canvas_h: u32,
    show_reveal_codes: bool,
    fit_page: bool,
    show_margin_guides: bool,
    hide_cursor: bool,
    dump_canvas: Option<PathBuf>,
    smoke_exit_ms: Option<u64>,
    smoke_dump_canvas: Option<PathBuf>,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            file_path: None,
            macro_path: None,
            prefs_path: None,
            font_dirs: Vec::new(),
            dpi: 100,
            canvas_w: DEFAULT_CANVAS_W,
            canvas_h: DEFAULT_CANVAS_H,
            show_reveal_codes: true,
            fit_page: false,
            show_margin_guides: true,
            hide_cursor: false,
            dump_canvas: None,
            smoke_exit_ms: None,
            smoke_dump_canvas: None,
        }
    }
}

fn parse_cli_args() -> Result<CliOptions, String> {
    let mut opts = CliOptions::default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "--help" | "-h" => {
                println!(
                    "Usage: wp-gui [OPTIONS] [FILE.wpd]\n\n\
                     Options:\n\
                       --font-dir <DIR>             Add Type 1 (.pfb/.afm) font directory (repeatable)\n\
                       --prefs <FILE.ini>           Load preferences INI file explicitly\n\
                       --macro <FILE.wcm>           Execute a PerfectScript .wcm macro after startup\n\
                       --dpi <DPI>                  Render DPI (default: 100)\n\
                       --canvas-size <WxH>          Inner RGBA canvas size in pixels (default: 850x568)\n\
                       --reveal-codes               Start with Reveal Codes pane shown (default)\n\
                       --no-reveal-codes            Start with Reveal Codes pane hidden\n\
                       --fit-page                   Start in Fit Page zoom mode\n\
                       --no-margin-guides           Hide #CCCCCC margin guide lines\n\
                       --hide-cursor                Suppress document caret for deterministic captures\n\
                       --dump-canvas <OUT.png>      Render headlessly without X11/GUI and emit JSON SHA-256\n\
                       --smoke-exit-ms <MS>         Launch native window, paint, emit JSON, exit after MS\n\
                       --smoke-dump-canvas <PNG>    Save framebuffer PNG when --smoke-exit-ms fires"
                );
                std::process::exit(0);
            }
            "--font-dir" => {
                i += 1;
                let val = args.get(i).ok_or("--font-dir requires a directory path")?;
                opts.font_dirs.push(PathBuf::from(val));
            }
            "--prefs" => {
                i += 1;
                let val = args.get(i).ok_or("--prefs requires an INI file path")?;
                opts.prefs_path = Some(PathBuf::from(val));
            }
            "--macro" => {
                i += 1;
                let val = args.get(i).ok_or("--macro requires a .wcm file path")?;
                opts.macro_path = Some(PathBuf::from(val));
            }
            "--dpi" => {
                i += 1;
                let val = args.get(i).ok_or("--dpi requires an integer")?;
                opts.dpi = val
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --dpi value: {val}"))?
                    .max(24);
            }
            "--canvas-size" => {
                i += 1;
                let val = args.get(i).ok_or("--canvas-size requires WxH")?;
                let (ws, hs) = val
                    .split_once('x')
                    .or_else(|| val.split_once('X'))
                    .ok_or_else(|| format!("invalid --canvas-size '{val}', expected WxH"))?;
                opts.canvas_w = ws
                    .parse::<u32>()
                    .map_err(|_| format!("invalid canvas width: {ws}"))?
                    .max(100);
                opts.canvas_h = hs
                    .parse::<u32>()
                    .map_err(|_| format!("invalid canvas height: {hs}"))?
                    .max(100);
            }
            "--reveal-codes" => opts.show_reveal_codes = true,
            "--no-reveal-codes" => opts.show_reveal_codes = false,
            "--fit-page" => opts.fit_page = true,
            "--no-margin-guides" => opts.show_margin_guides = false,
            "--hide-cursor" => opts.hide_cursor = true,
            "--dump-canvas" => {
                i += 1;
                let val = args.get(i).ok_or("--dump-canvas requires an output path")?;
                opts.dump_canvas = Some(PathBuf::from(val));
            }
            "--smoke-exit-ms" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or("--smoke-exit-ms requires milliseconds")?;
                opts.smoke_exit_ms = Some(
                    val.parse::<u64>()
                        .map_err(|_| format!("invalid --smoke-exit-ms value: {val}"))?,
                );
            }
            "--smoke-dump-canvas" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or("--smoke-dump-canvas requires an output path")?;
                opts.smoke_dump_canvas = Some(PathBuf::from(val));
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option: {other}"));
            }
            other => {
                opts.file_path = Some(PathBuf::from(other));
            }
        }
        i += 1;
    }
    Ok(opts)
}

fn seed_document() -> Document {
    let mut doc = Document::new();
    doc.insert_token(Token::AttrOn(Attribute::Bold));
    doc.insert_str("wordexact");
    doc.insert_token(Token::AttrOff(Attribute::Bold));
    doc.insert_str(" — WordPerfect 8.1 Hybrid Desktop Shell");
    doc.insert_char('\n');
    doc.insert_char('\n');
    doc.insert_str(
        "Type directly on the page, drag to select text, or press Alt+F3 to toggle Reveal Codes.",
    );
    doc.insert_char('\n');
    doc.insert_str("Shortcuts: F6 Bold, F7 Italic, F8 Underline, Ctrl+S Save, Ctrl+O Open.");
    doc
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn build_initial_state(opts: &CliOptions) -> Result<AppState, String> {
    let renderer = if opts.font_dirs.is_empty() {
        PageRenderer::new()
    } else {
        PageRenderer::with_font_dirs(&opts.font_dirs)
    };
    let doc = match &opts.file_path {
        Some(path) => {
            let bytes = std::fs::read(path)
                .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
            Document::from_wpd_bytes(&bytes)
                .map_err(|e| format!("Failed to parse {}: {e}", path.display()))?
        }
        None => seed_document(),
    };
    let config = RenderConfig {
        dpi: opts.dpi,
        width_px: opts.canvas_w,
        height_px: opts.canvas_h,
        show_reveal_codes: opts.show_reveal_codes,
        view_mode: if opts.fit_page {
            ViewMode::FitPage
        } else {
            ViewMode::PageDirect
        },
        show_margin_guides: opts.show_margin_guides,
        show_cursor: !opts.hide_cursor,
        ..RenderConfig::default()
    };
    let mut state = AppState::with_renderer(doc, config, renderer);
    if let Some(path) = &opts.file_path {
        state.set_file_path(Some(path.clone()));
    }
    if let Some(prefs_path) = &opts.prefs_path {
        state.load_preferences_file(prefs_path)?;
    }
    if let Some(macro_path) = &opts.macro_path {
        state.play_macro_file(macro_path)?;
    }
    Ok(state)
}

fn save_png_creating_parent(state: &AppState, out: &Path) -> Result<(), String> {
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
        }
    }
    state
        .framebuffer()
        .save_png(out)
        .map_err(|e| format!("Failed to write {}: {e}", out.display()))
}

fn set_menu_checked(menu: &mut MenuBar, path: &str, checked: bool) {
    if let Some(mut item) = menu.find_item(path) {
        if checked {
            item.set();
        } else {
            item.clear();
        }
    }
}

fn set_menu_active(menu: &mut MenuBar, path: &str, active: bool) {
    if let Some(mut item) = menu.find_item(path) {
        if active {
            item.activate();
        } else {
            item.deactivate();
        }
    }
}

fn make_toolbar_btn(x: i32, y: i32, w: i32, h: i32, label: &str) -> Button {
    let mut b = Button::new(x, y, w, h, "");
    b.set_label(label);
    b.set_frame(FrameType::UpBox);
    b.set_label_size(11);
    b.visible_focus(false);
    b
}

fn make_toolbar_toggle(x: i32, y: i32, w: i32, h: i32, label: &str) -> ToggleButton {
    let mut b = ToggleButton::new(x, y, w, h, "");
    b.set_label(label);
    b.set_frame(FrameType::UpBox);
    b.set_down_frame(FrameType::DownBox);
    b.set_label_size(11);
    b.visible_focus(false);
    b
}

#[derive(Clone)]
struct ChromeHandles {
    window: DoubleWindow,
    menu: MenuBar,
    canvas: DocumentCanvas,
    vscroll: Scrollbar,
    hscroll: Scrollbar,
    status_font: Frame,
    status_mode: Frame,
    status_pos: Frame,
    btn_bold: ToggleButton,
    btn_italic: ToggleButton,
    btn_underline: ToggleButton,
    btn_page_view: ToggleButton,
    btn_fit_view: ToggleButton,
    btn_reveal: ToggleButton,
}

impl ChromeHandles {
    fn sync(&mut self, shared_state: &Rc<RefCell<AppState>>) {
        let snapshot = shared_state.try_borrow().ok().map(|st| {
            let doc = st.document();
            let cfg = st.config();
            (
                st.window_title(),
                st.status_font_text(),
                st.status_mode_text(),
                st.status_position_text(),
                st.scroll_metrics(),
                st.can_undo(),
                st.can_redo(),
                cfg.show_reveal_codes,
                cfg.show_margin_guides,
                cfg.view_mode,
                doc.is_attribute_active(Attribute::Bold),
                doc.is_attribute_active(Attribute::Italic),
                doc.is_attribute_active(Attribute::Underline),
                doc.is_attribute_active(Attribute::DoubleUnderline),
                doc.is_attribute_active(Attribute::Strikeout),
                doc.is_attribute_active(Attribute::Redline),
                doc.is_attribute_active(Attribute::SmallCaps),
                doc.is_attribute_active(Attribute::Superscript),
                doc.is_attribute_active(Attribute::Subscript),
                st.is_macro_recording(),
                st.is_macro_paused(),
            )
        });
        let Some((
            title,
            font_txt,
            mode_txt,
            pos_txt,
            scroll,
            can_undo,
            can_redo,
            show_reveal,
            show_guides,
            view_mode,
            bold,
            italic,
            underline,
            dbl_und,
            strike,
            redline,
            sm_caps,
            sup,
            sub,
            macro_recording,
            macro_paused,
        )) = snapshot
        else {
            return;
        };

        self.window.set_label(&title);
        self.status_font.set_label(&font_txt);
        self.status_mode.set_label(&mode_txt);
        self.status_pos.set_label(&pos_txt);

        self.btn_bold.set_value(bold);
        self.btn_italic.set_value(italic);
        self.btn_underline.set_value(underline);
        self.btn_page_view
            .set_value(view_mode == ViewMode::PageDirect);
        self.btn_fit_view.set_value(view_mode == ViewMode::FitPage);
        self.btn_reveal.set_value(show_reveal);

        set_menu_active(&mut self.menu, "Edit/Undo", can_undo);
        set_menu_active(&mut self.menu, "Edit/Redo", can_redo);
        set_menu_active(&mut self.menu, "Tools/Macro/Pause", macro_recording);
        set_menu_checked(&mut self.menu, "Tools/Macro/Pause", macro_paused);
        set_menu_checked(&mut self.menu, "View/Reveal Codes", show_reveal);
        set_menu_checked(&mut self.menu, "View/Margin Guides", show_guides);
        set_menu_checked(
            &mut self.menu,
            "View/Page View",
            view_mode == ViewMode::PageDirect,
        );
        set_menu_checked(
            &mut self.menu,
            "View/Fit Page",
            view_mode == ViewMode::FitPage,
        );
        set_menu_checked(&mut self.menu, "Format/Bold", bold);
        set_menu_checked(&mut self.menu, "Format/Italic", italic);
        set_menu_checked(&mut self.menu, "Format/Underline", underline);
        set_menu_checked(&mut self.menu, "Format/Double Underline", dbl_und);
        set_menu_checked(&mut self.menu, "Format/Strikeout", strike);
        set_menu_checked(&mut self.menu, "Format/Redline", redline);
        set_menu_checked(&mut self.menu, "Format/Small Caps", sm_caps);
        set_menu_checked(&mut self.menu, "Format/Superscript", sup);
        set_menu_checked(&mut self.menu, "Format/Subscript", sub);

        if scroll.max_y > 0 {
            self.vscroll.activate();
            self.vscroll
                .scroll_value(scroll.scroll_y, scroll.viewport_h.max(1), 0, scroll.page_h.max(1));
        } else {
            self.vscroll.scroll_value(0, 1, 0, 1);
            self.vscroll.deactivate();
        }
        if scroll.max_x > 0 {
            self.hscroll.activate();
            self.hscroll
                .scroll_value(scroll.scroll_x, scroll.viewport_w.max(1), 0, scroll.page_w.max(1));
        } else {
            self.hscroll.scroll_value(0, 1, 0, 1);
            self.hscroll.deactivate();
        }
    }
}

fn try_save_current(state: &Rc<RefCell<AppState>>, force_save_as: bool) -> bool {
    let existing_path = state
        .borrow()
        .file_path()
        .map(|p| p.to_path_buf());
    let target = if force_save_as || existing_path.is_none() {
        let preset = existing_path
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str());
        match dialogs::save_file_dialog(preset) {
            Some(p) => p,
            None => return false,
        }
    } else {
        existing_path.unwrap()
    };

    let res = state.borrow_mut().save_wpd_file(&target);
    match res {
        Ok(_) => true,
        Err(err) => {
            dialogs::show_error_dialog(&err);
            false
        }
    }
}

fn confirm_discard_or_save(state: &Rc<RefCell<AppState>>) -> bool {
    let (dirty, title) = {
        let st = state.borrow();
        let name = st
            .file_path()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("Document1")
            .to_string();
        (st.is_dirty(), name)
    };
    if !dirty {
        return true;
    }
    match dialogs::confirm_unsaved_dialog(&title) {
        dialogs::UnsavedChoice::Save => try_save_current(state, false),
        dialogs::UnsavedChoice::Discard => true,
        dialogs::UnsavedChoice::Cancel => false,
    }
}

fn main() {
    let opts = match parse_cli_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    };

    let initial_state = match build_initial_state(&opts) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    };

    // Pure headless render mode (no X11/display initialization).
    if let Some(out_path) = &opts.dump_canvas {
        if let Err(e) = save_png_creating_parent(&initial_state, out_path) {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        let fb = initial_state.framebuffer();
        let sha = initial_state.rgba_sha256_hex();
        let faces = initial_state
            .active_font_info()
            .2
            .unwrap_or_default();
        println!(
            "{{\"ok\":true,\"mode\":\"dump_canvas\",\"width\":{},\"height\":{},\"dpi\":{},\"resolved_font\":\"{}\",\"show_reveal_codes\":{},\"rgba_sha256\":\"{}\"}}",
            fb.width(),
            fb.height(),
            initial_state.config().dpi,
            json_escape(&faces),
            initial_state.config().show_reveal_codes,
            sha
        );
        return;
    }

    let app = app::App::default().with_scheme(app::Scheme::Base);
    app::set_background_color(MOTIF_BG.0, MOTIF_BG.1, MOTIF_BG.2);
    app::set_background2_color(MOTIF_WHITE.0, MOTIF_WHITE.1, MOTIF_WHITE.2);
    app::set_foreground_color(MOTIF_FG.0, MOTIF_FG.1, MOTIF_FG.2);
    app::set_font(Font::Helvetica);
    app::set_font_size(12);

    let win_w = opts.canvas_w as i32 + CANVAS_BEZEL_PX * 2 + SCROLL_W;
    let win_h =
        MENU_H + TOOLBAR_H + opts.canvas_h as i32 + CANVAS_BEZEL_PX * 2 + SCROLL_W + STATUS_H;

    let shared_state = Rc::new(RefCell::new(initial_state));
    let draw_counter = Rc::new(Cell::new(0u64));
    let chrome_cell: Rc<RefCell<Option<ChromeHandles>>> = Rc::new(RefCell::new(None));

    // Centralized UI action dispatcher (never holds a RefCell borrow across dialogs/redraws).
    let dispatch: Rc<dyn Fn(UiAction)> = {
        let st_rc = Rc::clone(&shared_state);
        let chrome_rc = Rc::clone(&chrome_cell);
        Rc::new(move |action: UiAction| {
            let mut need_redraw = false;
            match action {
                UiAction::NewDoc => {
                    if confirm_discard_or_save(&st_rc) {
                        st_rc.borrow_mut().new_document();
                        need_redraw = true;
                    }
                }
                UiAction::OpenDoc => {
                    if confirm_discard_or_save(&st_rc) {
                        if let Some(path) = dialogs::open_file_dialog() {
                            if let Err(err) = st_rc.borrow_mut().open_wpd_file(&path) {
                                dialogs::show_error_dialog(&err);
                            }
                            need_redraw = true;
                        }
                    }
                }
                UiAction::SaveDoc => {
                    let _ = try_save_current(&st_rc, false);
                    need_redraw = true;
                }
                UiAction::SaveDocAs => {
                    let _ = try_save_current(&st_rc, true);
                    need_redraw = true;
                }
                UiAction::ShowPrintExportDialog => {
                    let (cur_pg, total_pg, base_name) = {
                        let st = st_rc.borrow();
                        let total = st.rendered().document_layout.page_count();
                        let cur = st
                            .rendered()
                            .document_layout
                            .cursor
                            .map(|c| c.page_index + 1)
                            .unwrap_or(1);
                        let stem = st
                            .file_path()
                            .and_then(|p| p.file_stem())
                            .and_then(|n| n.to_str())
                            .unwrap_or("document")
                            .to_string();
                        (cur, total, stem)
                    };
                    if let Some(req) = dialogs::show_print_export_dialog(cur_pg, total_pg) {
                        match req.format {
                            dialogs::ExportFormatChoice::Pdf => {
                                let preset = format!("{base_name}.pdf");
                                if let Some(path) = dialogs::save_pdf_file_dialog(Some(&preset)) {
                                    let res = st_rc.borrow().export_pdf_file(&path, &req.options);
                                    match res {
                                        Ok(n) => st_rc.borrow_mut().set_status_message(format!(
                                            "Exported PDF ({n} bytes)"
                                        )),
                                        Err(e) => dialogs::show_error_dialog(&e),
                                    }
                                    need_redraw = true;
                                }
                            }
                            dialogs::ExportFormatChoice::PostScript => {
                                let preset = format!("{base_name}.ps");
                                if let Some(path) = dialogs::save_ps_file_dialog(Some(&preset)) {
                                    let res = st_rc.borrow().export_ps_file(&path, &req.options);
                                    match res {
                                        Ok(n) => st_rc.borrow_mut().set_status_message(format!(
                                            "Exported PostScript ({n} bytes)"
                                        )),
                                        Err(e) => dialogs::show_error_dialog(&e),
                                    }
                                    need_redraw = true;
                                }
                            }
                        }
                    }
                }
                UiAction::ExportPdf => {
                    let preset = st_rc
                        .borrow()
                        .file_path()
                        .and_then(|p| p.file_stem())
                        .and_then(|n| n.to_str())
                        .map(|s| format!("{s}.pdf"))
                        .unwrap_or_else(|| "document.pdf".to_string());
                    if let Some(path) = dialogs::save_pdf_file_dialog(Some(&preset)) {
                        let opts = wp_core::ExportOptions {
                            font_embed_mode: wp_core::FontEmbedMode::EmbedType1,
                            ..wp_core::ExportOptions::default()
                        };
                        let res = st_rc.borrow().export_pdf_file(&path, &opts);
                        match res {
                            Ok(n) => st_rc
                                .borrow_mut()
                                .set_status_message(format!("Exported PDF ({n} bytes)")),
                            Err(e) => dialogs::show_error_dialog(&e),
                        }
                        need_redraw = true;
                    }
                }
                UiAction::ExportPostScript => {
                    let preset = st_rc
                        .borrow()
                        .file_path()
                        .and_then(|p| p.file_stem())
                        .and_then(|n| n.to_str())
                        .map(|s| format!("{s}.ps"))
                        .unwrap_or_else(|| "document.ps".to_string());
                    if let Some(path) = dialogs::save_ps_file_dialog(Some(&preset)) {
                        let opts = wp_core::ExportOptions {
                            font_embed_mode: wp_core::FontEmbedMode::EmbedType1,
                            ..wp_core::ExportOptions::default()
                        };
                        let res = st_rc.borrow().export_ps_file(&path, &opts);
                        match res {
                            Ok(n) => st_rc
                                .borrow_mut()
                                .set_status_message(format!("Exported PostScript ({n} bytes)")),
                            Err(e) => dialogs::show_error_dialog(&e),
                        }
                        need_redraw = true;
                    }
                }
                UiAction::ExitApp => {
                    if confirm_discard_or_save(&st_rc) {
                        app::quit();
                        return;
                    }
                }
                UiAction::Undo => {
                    st_rc.borrow_mut().undo();
                    need_redraw = true;
                }
                UiAction::Redo => {
                    st_rc.borrow_mut().redo();
                    need_redraw = true;
                }
                UiAction::Cut => {
                    if let Some(text) = st_rc.borrow_mut().cut() {
                        app::copy(&text);
                        need_redraw = true;
                    }
                }
                UiAction::Copy => {
                    if let Some(text) = st_rc.borrow_mut().copy() {
                        app::copy(&text);
                    }
                }
                UiAction::RequestPaste => {
                    let maybe_canvas = chrome_rc.borrow().as_ref().map(|c| c.canvas.clone());
                    if let Some(canvas_w) = maybe_canvas {
                        app::paste_text(&*canvas_w);
                    }
                    return;
                }
                UiAction::PasteText(text) => {
                    st_rc.borrow_mut().paste(&text);
                    need_redraw = true;
                }
                UiAction::SelectAll => {
                    st_rc.borrow_mut().select_all();
                    need_redraw = true;
                }
                UiAction::ClearSelection => {
                    need_redraw = st_rc.borrow_mut().clear_selection();
                }
                UiAction::ToggleRevealCodes => {
                    st_rc.borrow_mut().toggle_reveal_codes();
                    need_redraw = true;
                }
                UiAction::ToggleMarginGuides => {
                    st_rc.borrow_mut().toggle_margin_guides();
                    need_redraw = true;
                }
                UiAction::SetPageDirectView => {
                    st_rc.borrow_mut().set_view_mode(ViewMode::PageDirect);
                    need_redraw = true;
                }
                UiAction::SetFitPageView => {
                    st_rc.borrow_mut().set_view_mode(ViewMode::FitPage);
                    need_redraw = true;
                }
                UiAction::ResetView => {
                    st_rc.borrow_mut().reset_view();
                    need_redraw = true;
                }
                UiAction::InsertText(text) => {
                    st_rc.borrow_mut().insert_text(&text);
                    need_redraw = true;
                }
                UiAction::InsertHardReturn => {
                    st_rc.borrow_mut().insert_token(Token::HardReturn);
                    need_redraw = true;
                }
                UiAction::InsertTab => {
                    st_rc.borrow_mut().insert_token(Token::Tab);
                    need_redraw = true;
                }
                UiAction::InsertHardSpace => {
                    st_rc.borrow_mut().insert_token(Token::HardSpace);
                    need_redraw = true;
                }
                UiAction::InsertHardPage => {
                    st_rc.borrow_mut().insert_token(Token::HardPage);
                    need_redraw = true;
                }
                UiAction::DeleteBackward => {
                    st_rc.borrow_mut().delete_backward();
                    need_redraw = true;
                }
                UiAction::DeleteForward => {
                    st_rc.borrow_mut().delete_forward();
                    need_redraw = true;
                }
                UiAction::MoveLeft(ext) => {
                    st_rc.borrow_mut().move_left(ext);
                    need_redraw = true;
                }
                UiAction::MoveRight(ext) => {
                    st_rc.borrow_mut().move_right(ext);
                    need_redraw = true;
                }
                UiAction::MoveWordLeft(ext) => {
                    st_rc.borrow_mut().move_word_left(ext);
                    need_redraw = true;
                }
                UiAction::MoveWordRight(ext) => {
                    st_rc.borrow_mut().move_word_right(ext);
                    need_redraw = true;
                }
                UiAction::MoveUp(ext) => {
                    st_rc.borrow_mut().move_up(ext);
                    need_redraw = true;
                }
                UiAction::MoveDown(ext) => {
                    st_rc.borrow_mut().move_down(ext);
                    need_redraw = true;
                }
                UiAction::MoveLineStart(ext) => {
                    st_rc.borrow_mut().move_line_start(ext);
                    need_redraw = true;
                }
                UiAction::MoveLineEnd(ext) => {
                    st_rc.borrow_mut().move_line_end(ext);
                    need_redraw = true;
                }
                UiAction::MoveDocStart(ext) => {
                    st_rc.borrow_mut().move_doc_start(ext);
                    need_redraw = true;
                }
                UiAction::MoveDocEnd(ext) => {
                    st_rc.borrow_mut().move_doc_end(ext);
                    need_redraw = true;
                }
                UiAction::MovePageUp(ext) => {
                    st_rc.borrow_mut().move_page_up(ext);
                    need_redraw = true;
                }
                UiAction::MovePageDown(ext) => {
                    st_rc.borrow_mut().move_page_down(ext);
                    need_redraw = true;
                }
                UiAction::ToggleAttr(attr) => {
                    st_rc.borrow_mut().toggle_attribute(attr);
                    need_redraw = true;
                }
                UiAction::ShowFontDialog => {
                    let (family, size_50pt, resolved, active_attrs) = {
                        let st = st_rc.borrow();
                        let (f, s, r) = st.active_font_info();
                        (f, s, r, st.document().active_attributes())
                    };
                    if let Some(res) =
                        dialogs::show_font_dialog(&family, size_50pt, resolved.as_deref(), &active_attrs)
                    {
                        st_rc.borrow_mut().apply_font_selection(
                            &res.family,
                            res.size_pt,
                            res.color_rgb,
                            &res.attrs,
                        );
                        need_redraw = true;
                    }
                }
                UiAction::ShowDocumentSummaryDialog => {
                    let cur = st_rc.borrow().document_summary().unwrap_or_default();
                    if let Some(next) = dialogs::show_document_summary_dialog(&cur) {
                        st_rc.borrow_mut().set_document_summary(&next);
                        need_redraw = true;
                    }
                }
                UiAction::ShowPreferencesDialog => {
                    let cur = st_rc.borrow().preferences().clone();
                    let def_path = AppState::default_prefs_path();
                    if let Some(next) = dialogs::show_preferences_hub_dialog(&cur, &def_path) {
                        st_rc.borrow_mut().set_preferences(next);
                        need_redraw = true;
                    }
                }
                UiAction::ShowFindReplaceDialog => {
                    let (def_f, def_r) = {
                        let st = st_rc.borrow();
                        (st.last_find().to_string(), st.last_replace().to_string())
                    };
                    if let Some(res) = dialogs::show_find_replace_dialog(&def_f, &def_r) {
                        let mut st = st_rc.borrow_mut();
                        match res.action {
                            dialogs::FindReplaceAction::FindNext
                            | dialogs::FindReplaceAction::FindPrev => {
                                st.find_next(&res.find, res.opts);
                            }
                            dialogs::FindReplaceAction::Replace => {
                                st.replace_current(&res.find, &res.replace, res.opts);
                            }
                            dialogs::FindReplaceAction::ReplaceAll => {
                                st.replace_all(&res.find, &res.replace, res.opts);
                            }
                        }
                        need_redraw = true;
                    }
                }
                UiAction::ShowGoToDialog => {
                    let (cur_pg, total_pg) = {
                        let st = st_rc.borrow();
                        let dl = &st.rendered().document_layout;
                        (
                            dl.cursor.map(|c| c.displayed_page_number).unwrap_or(1),
                            dl.page_count(),
                        )
                    };
                    if let Some(pg) = dialogs::show_go_to_dialog(cur_pg as usize, total_pg) {
                        if st_rc.borrow_mut().go_to_page(pg) {
                            need_redraw = true;
                        }
                    }
                }
                UiAction::ConvertCase(mode) => {
                    if st_rc.borrow_mut().convert_case(mode) {
                        need_redraw = true;
                    }
                }
                UiAction::ShowLineSpacingDialog => {
                    if let Some(sp) = dialogs::show_line_spacing_dialog(1.0) {
                        st_rc.borrow_mut().insert_line_spacing(sp);
                        need_redraw = true;
                    }
                }
                UiAction::InsertJustification(just) => {
                    st_rc.borrow_mut().insert_justification(just);
                    need_redraw = true;
                }
                UiAction::ShowMacroPlayDialog => {
                    let dir = st_rc.borrow().preferences().files.macros_dir.clone();
                    if let Some(path) = dialogs::show_macro_play_dialog(&dir) {
                        if let Err(e) = st_rc.borrow_mut().play_macro_file(&path) {
                            dialogs::show_error_dialog(&e);
                        }
                        need_redraw = true;
                    }
                }
                UiAction::ShowMacroRecordDialog => {
                    let recording = st_rc.borrow().is_macro_recording();
                    if recording {
                        if let Err(e) = st_rc.borrow_mut().stop_macro_recording() {
                            dialogs::show_error_dialog(&e);
                        }
                        need_redraw = true;
                    } else {
                        let dir = st_rc.borrow().preferences().files.macros_dir.clone();
                        if let Some(path) = dialogs::show_macro_record_dialog(&dir) {
                            st_rc.borrow_mut().start_macro_recording(Some(path));
                            need_redraw = true;
                        }
                    }
                }
                UiAction::ToggleMacroPause => {
                    st_rc.borrow_mut().toggle_macro_pause();
                    need_redraw = true;
                }
                UiAction::ShowMacroEditorDialog => {
                    let (last_path, initial_src) = {
                        let st = st_rc.borrow();
                        let p = st.last_macro_path().map(|x| x.to_path_buf());
                        let src = p
                            .as_deref()
                            .and_then(|path| std::fs::read(path).ok())
                            .and_then(|b| wp_core::decode_wcm_source(&b).ok())
                            .unwrap_or_else(|| {
                                "Application (A1; \"WordPerfect\"; Default; \"US\")\nType ({Text: \"Hello from macro\"})\n".to_string()
                            });
                        (p, src)
                    };
                    if let Some(action) =
                        dialogs::show_macro_editor_dialog(&initial_src, last_path.as_deref())
                    {
                        match action {
                            dialogs::MacroEditorAction::Play(src) => {
                                if let Err(e) = st_rc.borrow_mut().play_macro_source(&src) {
                                    dialogs::show_error_dialog(&e);
                                }
                                need_redraw = true;
                            }
                            dialogs::MacroEditorAction::SaveAndClose { path, source } => {
                                let bytes = wp_core::encode_wcm_bytes(&source);
                                if let Some(parent) = path.parent() {
                                    let _ = std::fs::create_dir_all(parent);
                                }
                                match std::fs::write(&path, &bytes) {
                                    Ok(()) => st_rc.borrow_mut().set_status_message(format!(
                                        "Saved macro {} ({} bytes)",
                                        path.display(),
                                        bytes.len()
                                    )),
                                    Err(e) => dialogs::show_error_dialog(&format!(
                                        "Failed to save {}: {e}",
                                        path.display()
                                    )),
                                }
                                need_redraw = true;
                            }
                        }
                    }
                }
                UiAction::ShowMarginsDialog => {
                    let page = *st_rc.borrow().document().page();
                    if let Some((l, r, t, b)) = dialogs::show_margins_dialog(
                        page.margin_left.to_inches(),
                        page.margin_right.to_inches(),
                        page.margin_top.to_inches(),
                        page.margin_bottom.to_inches(),
                    ) {
                        st_rc.borrow_mut().insert_margins(l, r, t, b);
                        need_redraw = true;
                    }
                }
                UiAction::ShowPageSizeDialog => {
                    let page = *st_rc.borrow().document().page();
                    if let Some((w_wpu, h_wpu)) = dialogs::show_page_size_dialog(
                        page.width.to_inches(),
                        page.height.to_inches(),
                    ) {
                        st_rc
                            .borrow_mut()
                            .insert_paper_size(wp_core::Wpu(w_wpu), wp_core::Wpu(h_wpu));
                        need_redraw = true;
                    }
                }
                UiAction::ShowHeaderFooterDialog => {
                    if let Some(res) = dialogs::show_header_footer_dialog() {
                        if res.occurrence == wp_core::HeaderFooterOccurrence::Discontinue {
                            st_rc.borrow_mut().discontinue_header_footer(res.kind);
                        } else {
                            st_rc
                                .borrow_mut()
                                .insert_header_footer(res.kind, res.occurrence, &res.text);
                        }
                        need_redraw = true;
                    }
                }
                UiAction::ShowPageNumberingDialog => {
                    if let Some(res) = dialogs::show_page_numbering_dialog() {
                        st_rc.borrow_mut().set_page_numbering(
                            res.position,
                            res.method,
                            res.new_page_number,
                            res.format.as_deref(),
                        );
                        need_redraw = true;
                    }
                }
                UiAction::ShowSuppressDialog => {
                    if let Some(mask) = dialogs::show_suppress_dialog() {
                        st_rc.borrow_mut().suppress_current_page(mask);
                        need_redraw = true;
                    }
                }
                UiAction::ShowCreateTableDialog => {
                    if let Some((cols, rows)) = dialogs::show_create_table_dialog() {
                        st_rc.borrow_mut().insert_table(cols, rows);
                        need_redraw = true;
                    }
                }
                UiAction::ShowColumnsDialog => {
                    if let Some(res) = dialogs::show_columns_dialog() {
                        match res {
                            dialogs::ColumnsDialogResult::Define {
                                col_type,
                                num_cols,
                                gutter_in,
                            } => st_rc.borrow_mut().set_columns(col_type, num_cols, gutter_in),
                            dialogs::ColumnsDialogResult::Discontinue => {
                                st_rc.borrow_mut().discontinue_columns()
                            }
                        }
                        need_redraw = true;
                    }
                }
                UiAction::ShowStylesDialog => {
                    let existing = st_rc.borrow().document().styles();
                    if let Some(res) = dialogs::show_styles_dialog(&existing) {
                        match res {
                            dialogs::StylesDialogResult::ApplyHeading(lvl) => {
                                st_rc.borrow_mut().apply_builtin_heading(lvl);
                            }
                            dialogs::StylesDialogResult::ApplyExisting(pid) => {
                                st_rc.borrow_mut().apply_style(pid);
                            }
                            dialogs::StylesDialogResult::CreateAndApply {
                                name,
                                kind,
                                bold,
                                italic,
                                underline,
                                justification,
                            } => {
                                st_rc.borrow_mut().create_and_apply_style(
                                    &name,
                                    kind,
                                    bold,
                                    italic,
                                    underline,
                                    justification,
                                );
                            }
                        }
                        need_redraw = true;
                    }
                }
                UiAction::ShowWordCount => {
                    let stats = st_rc.borrow().word_count_stats();
                    dialogs::show_word_count_dialog(stats);
                }
                UiAction::ShowDocumentInfo => {
                    let (path, stats, wpu_info) = {
                        let st = st_rc.borrow();
                        let pg = st.document().page();
                        let info = format!(
                            "Page: {:.2}\" x {:.2}\" ({} x {} WPU)\nMargins (L/R/T/B): {:.2}\" / {:.2}\" / {:.2}\" / {:.2}\"",
                            pg.width.to_inches(),
                            pg.height.to_inches(),
                            pg.width.0,
                            pg.height.0,
                            pg.margin_left.to_inches(),
                            pg.margin_right.to_inches(),
                            pg.margin_top.to_inches(),
                            pg.margin_bottom.to_inches()
                        );
                        (
                            st.file_path().map(|p| p.display().to_string()),
                            st.word_count_stats(),
                            info,
                        )
                    };
                    dialogs::show_document_info_dialog(path.as_deref(), stats, &wpu_info);
                }
                UiAction::ShowShortcutsDialog => dialogs::show_shortcuts_dialog(),
                UiAction::ShowAboutDialog => dialogs::show_about_dialog(),
                UiAction::SyncChrome => {}
            }

            let maybe_handles = chrome_rc.borrow().clone();
            if let Some(mut handles) = maybe_handles {
                handles.sync(&st_rc);
                if need_redraw {
                    handles.canvas.redraw();
                }
            }
        })
    };

    let mut wind = DoubleWindow::default()
        .with_size(win_w, win_h)
        .with_label(&shared_state.borrow().window_title());
    wind.make_resizable(true);
    wind.size_range(520, 360, 0, 0);

    let mut root_col = Flex::default_fill().column();
    root_col.set_margin(0);
    root_col.set_pad(0);

    let mut menu = MenuBar::new(0, 0, win_w, MENU_H, "");
    menu.set_frame(FrameType::UpBox);
    menu.set_text_size(12);
    root_col.fixed(&menu, MENU_H);

    // Classic 1990s Motif toolbar with formatting toggles.
    let mut toolbar = Group::new(0, MENU_H, win_w, TOOLBAR_H, "");
    toolbar.set_frame(FrameType::UpBox);
    toolbar.set_color(Color::from_rgb(MOTIF_BG.0, MOTIF_BG.1, MOTIF_BG.2));
    let ty = MENU_H + 3;
    let th = TOOLBAR_H - 6;
    let mut tx = 4;
    let mut btn_new = make_toolbar_btn(tx, ty, 42, th, "New");
    tx += 44;
    let mut btn_open = make_toolbar_btn(tx, ty, 44, th, "Open");
    tx += 46;
    let mut btn_save = make_toolbar_btn(tx, ty, 44, th, "Save");
    tx += 46;
    let mut btn_print = make_toolbar_btn(tx, ty, 46, th, "Print");
    tx += 54;
    let mut btn_cut = make_toolbar_btn(tx, ty, 38, th, "Cut");
    tx += 40;
    let mut btn_copy = make_toolbar_btn(tx, ty, 44, th, "Copy");
    tx += 46;
    let mut btn_paste = make_toolbar_btn(tx, ty, 46, th, "Paste");
    tx += 54;
    let mut btn_bold = make_toolbar_toggle(tx, ty, 26, th, "B");
    btn_bold.set_label_font(Font::HelveticaBold);
    tx += 28;
    let mut btn_italic = make_toolbar_toggle(tx, ty, 26, th, "I");
    btn_italic.set_label_font(Font::HelveticaItalic);
    tx += 28;
    let mut btn_underline = make_toolbar_toggle(tx, ty, 26, th, "U");
    btn_underline.set_label_font(Font::HelveticaBold);
    tx += 34;
    let mut btn_page_view = make_toolbar_toggle(tx, ty, 44, th, "Page");
    tx += 46;
    let mut btn_fit_view = make_toolbar_toggle(tx, ty, 36, th, "Fit");
    tx += 44;
    let mut btn_reveal = make_toolbar_toggle(tx, ty, 92, th, "Reveal Codes");
    toolbar.end();
    root_col.fixed(&toolbar, TOOLBAR_H);

    // Center row: [DocumentCanvas + Vertical Scrollbar]
    let mid_h = opts.canvas_h as i32 + CANVAS_BEZEL_PX * 2;
    let mut mid_row = Flex::default().row();
    mid_row.set_margin(0);
    mid_row.set_pad(0);

    let canvas = DocumentCanvas::new(
        0,
        0,
        opts.canvas_w as i32 + CANVAS_BEZEL_PX * 2,
        mid_h,
        Rc::clone(&shared_state),
        Rc::clone(&draw_counter),
        Rc::clone(&dispatch),
    );
    let mut vscroll = Scrollbar::default().with_type(ScrollbarType::Vertical);
    vscroll.set_linesize(24);
    vscroll.visible_focus(false);
    mid_row.fixed(&vscroll, SCROLL_W);
    mid_row.end();

    // Horizontal scrollbar row with bottom-right corner filler.
    let mut hscroll_row = Flex::default().row();
    hscroll_row.set_margin(0);
    hscroll_row.set_pad(0);
    let mut hscroll = Scrollbar::default().with_type(ScrollbarType::Horizontal);
    hscroll.set_linesize(24);
    hscroll.visible_focus(false);
    let mut corner = Frame::default();
    corner.set_frame(FrameType::UpBox);
    hscroll_row.fixed(&corner, SCROLL_W);
    hscroll_row.end();
    root_col.fixed(&hscroll_row, SCROLL_W);

    // 3-well Motif status bar matching WordPerfect 8.1.
    let mut status_row = Flex::default().row();
    status_row.set_margins(2, 2, 2, 2);
    status_row.set_pad(3);
    let mut status_font = Frame::default();
    status_font.set_frame(FrameType::ThinDownBox);
    status_font.set_align(Align::Left | Align::Inside | Align::Clip);
    status_font.set_label_size(11);
    status_row.fixed(&status_font, 245);

    let mut status_mode = Frame::default();
    status_mode.set_frame(FrameType::ThinDownBox);
    status_mode.set_align(Align::Left | Align::Inside | Align::Clip);
    status_mode.set_label_size(11);

    let mut status_pos = Frame::default();
    status_pos.set_frame(FrameType::ThinDownBox);
    status_pos.set_align(Align::Left | Align::Inside | Align::Clip);
    status_pos.set_label_size(11);
    status_row.fixed(&status_pos, 200);
    status_row.end();
    root_col.fixed(&status_row, STATUS_H);

    root_col.end();

    // Wire classic WordPerfect 8.1 8-menu bar.
    let accel = if cfg!(target_os = "macos") {
        Shortcut::Command
    } else {
        Shortcut::Ctrl
    };
    let add_item = |menu: &mut MenuBar,
                    label: &str,
                    shortcut: Shortcut,
                    flags: MenuFlag,
                    action: UiAction| {
        let d = Rc::clone(&dispatch);
        menu.add(label, shortcut, flags, move |_| d(action.clone()));
    };

    add_item(&mut menu, "&File/&New", accel | 'n', MenuFlag::Normal, UiAction::NewDoc);
    add_item(&mut menu, "&File/&Open...", accel | 'o', MenuFlag::Normal, UiAction::OpenDoc);
    add_item(&mut menu, "&File/&Save", accel | 's', MenuFlag::Normal, UiAction::SaveDoc);
    add_item(
        &mut menu,
        "&File/Save &As...",
        accel | Shortcut::Shift | 's',
        MenuFlag::MenuDivider,
        UiAction::SaveDocAs,
    );
    add_item(
        &mut menu,
        "&File/&Print \\/ Export...",
        accel | 'p',
        MenuFlag::Normal,
        UiAction::ShowPrintExportDialog,
    );
    add_item(
        &mut menu,
        "&File/Export &PDF...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ExportPdf,
    );
    add_item(
        &mut menu,
        "&File/Export Post&Script...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ExportPostScript,
    );
    add_item(
        &mut menu,
        "&File/Properties/Document &Summary...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowDocumentSummaryDialog,
    );
    add_item(
        &mut menu,
        "&File/Properties/Document &Info...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowDocumentInfo,
    );
    add_item(
        &mut menu,
        "&File/Pre&ferences...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ShowPreferencesDialog,
    );
    add_item(&mut menu, "&File/&Exit", accel | 'q', MenuFlag::Normal, UiAction::ExitApp);

    add_item(&mut menu, "&Edit/&Undo", accel | 'z', MenuFlag::Normal, UiAction::Undo);
    add_item(&mut menu, "&Edit/&Redo", accel | 'y', MenuFlag::MenuDivider, UiAction::Redo);
    add_item(&mut menu, "&Edit/Cu&t", accel | 'x', MenuFlag::Normal, UiAction::Cut);
    add_item(&mut menu, "&Edit/&Copy", accel | 'c', MenuFlag::Normal, UiAction::Copy);
    add_item(
        &mut menu,
        "&Edit/&Paste",
        accel | 'v',
        MenuFlag::MenuDivider,
        UiAction::RequestPaste,
    );
    add_item(
        &mut menu,
        "&Edit/&Find and Replace...",
        accel | Shortcut::from_key(Key::F2),
        MenuFlag::Normal,
        UiAction::ShowFindReplaceDialog,
    );
    add_item(
        &mut menu,
        "&Edit/&Go To...",
        accel | 'g',
        MenuFlag::Normal,
        UiAction::ShowGoToDialog,
    );
    add_item(
        &mut menu,
        "&Edit/Convert Case/&Uppercase",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ConvertCase(wp_core::CaseMode::Upper),
    );
    add_item(
        &mut menu,
        "&Edit/Convert Case/&Lowercase",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ConvertCase(wp_core::CaseMode::Lower),
    );
    add_item(
        &mut menu,
        "&Edit/Convert Case/&Initial Caps",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ConvertCase(wp_core::CaseMode::InitialCap),
    );
    add_item(
        &mut menu,
        "&Edit/Select &All",
        accel | 'a',
        MenuFlag::Normal,
        UiAction::SelectAll,
    );

    add_item(
        &mut menu,
        "&View/&Reveal Codes",
        Shortcut::Alt | Shortcut::from_key(Key::F3),
        MenuFlag::Toggle,
        UiAction::ToggleRevealCodes,
    );
    add_item(
        &mut menu,
        "&View/&Margin Guides",
        Shortcut::None,
        MenuFlag::Toggle | MenuFlag::MenuDivider,
        UiAction::ToggleMarginGuides,
    );
    add_item(
        &mut menu,
        "&View/&Page View",
        Shortcut::None,
        MenuFlag::Radio,
        UiAction::SetPageDirectView,
    );
    add_item(
        &mut menu,
        "&View/&Fit Page",
        Shortcut::None,
        MenuFlag::Radio | MenuFlag::MenuDivider,
        UiAction::SetFitPageView,
    );
    add_item(
        &mut menu,
        "&View/Reset &View",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ResetView,
    );

    add_item(
        &mut menu,
        "&Insert/&Hard Return",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::InsertHardReturn,
    );
    add_item(&mut menu, "&Insert/&Tab", Shortcut::None, MenuFlag::Normal, UiAction::InsertTab);
    add_item(
        &mut menu,
        "&Insert/Hard &Space",
        accel | ' ',
        MenuFlag::Normal,
        UiAction::InsertHardSpace,
    );
    add_item(
        &mut menu,
        "&Insert/Hard &Page",
        accel | Shortcut::from_key(Key::Enter),
        MenuFlag::MenuDivider,
        UiAction::InsertHardPage,
    );
    add_item(
        &mut menu,
        "&Insert/Header\\/&Footer...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowHeaderFooterDialog,
    );
    add_item(
        &mut menu,
        "&Insert/&Table...",
        Shortcut::from_key(Key::F12),
        MenuFlag::Normal,
        UiAction::ShowCreateTableDialog,
    );

    add_item(
        &mut menu,
        "&Format/&Font...",
        Shortcut::from_key(Key::F9),
        MenuFlag::Normal,
        UiAction::ShowFontDialog,
    );
    add_item(
        &mut menu,
        "&Format/&Margins...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowMarginsDialog,
    );
    add_item(
        &mut menu,
        "&Format/Page Si&ze...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowPageSizeDialog,
    );
    add_item(
        &mut menu,
        "&Format/Line &Spacing...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowLineSpacingDialog,
    );
    add_item(
        &mut menu,
        "&Format/&Justification/&Left",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::InsertJustification(wp_core::Justification::Left),
    );
    add_item(
        &mut menu,
        "&Format/&Justification/&Full",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::InsertJustification(wp_core::Justification::Full),
    );
    add_item(
        &mut menu,
        "&Format/&Justification/&Center",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::InsertJustification(wp_core::Justification::Center),
    );
    add_item(
        &mut menu,
        "&Format/&Justification/&Right",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::InsertJustification(wp_core::Justification::Right),
    );
    add_item(
        &mut menu,
        "&Format/&Justification/&All",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::InsertJustification(wp_core::Justification::All),
    );
    add_item(
        &mut menu,
        "&Format/Colu&mns...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowColumnsDialog,
    );
    add_item(
        &mut menu,
        "&Format/&Styles...",
        accel | Shortcut::Shift | Shortcut::from_key(Key::F8),
        MenuFlag::Normal,
        UiAction::ShowStylesDialog,
    );
    add_item(
        &mut menu,
        "&Format/Page &Numbering...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowPageNumberingDialog,
    );
    add_item(
        &mut menu,
        "&Format/&Suppress...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ShowSuppressDialog,
    );
    add_item(
        &mut menu,
        "&Format/&Bold",
        Shortcut::from_key(Key::F6),
        MenuFlag::Toggle,
        UiAction::ToggleAttr(Attribute::Bold),
    );
    add_item(
        &mut menu,
        "&Format/&Italic",
        Shortcut::from_key(Key::F7),
        MenuFlag::Toggle,
        UiAction::ToggleAttr(Attribute::Italic),
    );
    add_item(
        &mut menu,
        "&Format/&Underline",
        Shortcut::from_key(Key::F8),
        MenuFlag::Toggle,
        UiAction::ToggleAttr(Attribute::Underline),
    );
    add_item(
        &mut menu,
        "&Format/Double &Underline",
        Shortcut::None,
        MenuFlag::Toggle,
        UiAction::ToggleAttr(Attribute::DoubleUnderline),
    );
    add_item(
        &mut menu,
        "&Format/&Strikeout",
        Shortcut::None,
        MenuFlag::Toggle,
        UiAction::ToggleAttr(Attribute::Strikeout),
    );
    add_item(
        &mut menu,
        "&Format/Red&line",
        Shortcut::None,
        MenuFlag::Toggle,
        UiAction::ToggleAttr(Attribute::Redline),
    );
    add_item(
        &mut menu,
        "&Format/Small &Caps",
        Shortcut::None,
        MenuFlag::Toggle,
        UiAction::ToggleAttr(Attribute::SmallCaps),
    );
    add_item(
        &mut menu,
        "&Format/Super&script",
        Shortcut::None,
        MenuFlag::Toggle,
        UiAction::ToggleAttr(Attribute::Superscript),
    );
    add_item(
        &mut menu,
        "&Format/Su&bscript",
        Shortcut::None,
        MenuFlag::Toggle,
        UiAction::ToggleAttr(Attribute::Subscript),
    );

    add_item(
        &mut menu,
        "&Tools/&Macro/&Play...",
        accel | Shortcut::Shift | Shortcut::from_key(Key::F10),
        MenuFlag::Normal,
        UiAction::ShowMacroPlayDialog,
    );
    add_item(
        &mut menu,
        "&Tools/&Macro/&Record...",
        accel | Shortcut::from_key(Key::F10),
        MenuFlag::Normal,
        UiAction::ShowMacroRecordDialog,
    );
    add_item(
        &mut menu,
        "&Tools/&Macro/Pa&use",
        Shortcut::None,
        MenuFlag::Inactive,
        UiAction::ToggleMacroPause,
    );
    add_item(
        &mut menu,
        "&Tools/&Macro/&Edit...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ShowMacroEditorDialog,
    );
    add_item(
        &mut menu,
        "&Tools/&Word Count...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowWordCount,
    );
    add_item(
        &mut menu,
        "&Tools/&Document Information...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowDocumentInfo,
    );

    add_item(
        &mut menu,
        "&Window/&Reset Layout",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ResetView,
    );
    add_item(
        &mut menu,
        "&Window/&Cascade",
        Shortcut::None,
        MenuFlag::Inactive,
        UiAction::SyncChrome,
    );

    add_item(
        &mut menu,
        "&Help/&Keyboard Shortcuts...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowShortcutsDialog,
    );
    add_item(
        &mut menu,
        "&Help/&About wordexact...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowAboutDialog,
    );

    // Wire toolbar callbacks.
    let bind_btn = |btn: &mut Button, action: UiAction| {
        let d = Rc::clone(&dispatch);
        btn.set_callback(move |_| d(action.clone()));
    };
    let bind_toggle = |btn: &mut ToggleButton, action: UiAction| {
        let d = Rc::clone(&dispatch);
        btn.set_callback(move |_| d(action.clone()));
    };
    bind_btn(&mut btn_new, UiAction::NewDoc);
    bind_btn(&mut btn_open, UiAction::OpenDoc);
    bind_btn(&mut btn_save, UiAction::SaveDoc);
    bind_btn(&mut btn_print, UiAction::ShowPrintExportDialog);
    bind_btn(&mut btn_cut, UiAction::Cut);
    bind_btn(&mut btn_copy, UiAction::Copy);
    bind_btn(&mut btn_paste, UiAction::RequestPaste);
    bind_toggle(&mut btn_bold, UiAction::ToggleAttr(Attribute::Bold));
    bind_toggle(&mut btn_italic, UiAction::ToggleAttr(Attribute::Italic));
    bind_toggle(&mut btn_underline, UiAction::ToggleAttr(Attribute::Underline));
    bind_toggle(&mut btn_page_view, UiAction::SetPageDirectView);
    bind_toggle(&mut btn_fit_view, UiAction::SetFitPageView);
    bind_toggle(&mut btn_reveal, UiAction::ToggleRevealCodes);

    // Wire scrollbar callbacks.
    {
        let st = Rc::clone(&shared_state);
        let mut c = canvas.clone();
        vscroll.set_callback(move |s| {
            let val = s.value().round() as i32;
            if let Ok(mut guard) = st.try_borrow_mut() {
                guard.set_scroll_y(val);
            }
            c.redraw();
        });
    }
    {
        let st = Rc::clone(&shared_state);
        let mut c = canvas.clone();
        hscroll.set_callback(move |s| {
            let val = s.value().round() as i32;
            if let Ok(mut guard) = st.try_borrow_mut() {
                guard.set_scroll_x(val);
            }
            c.redraw();
        });
    }

    // Store handles for chrome syncing.
    let mut handles = ChromeHandles {
        window: wind.clone(),
        menu,
        canvas: canvas.clone(),
        vscroll,
        hscroll,
        status_font,
        status_mode,
        status_pos,
        btn_bold,
        btn_italic,
        btn_underline,
        btn_page_view,
        btn_fit_view,
        btn_reveal,
    };
    handles.sync(&shared_state);
    *chrome_cell.borrow_mut() = Some(handles);

    // Confirm unsaved changes on window close (ignore Escape).
    {
        let d = Rc::clone(&dispatch);
        wind.set_callback(move |_| {
            if app::event() == Event::Close {
                d(UiAction::ExitApp);
            }
        });
    }

    // Blinking cursor timer (530ms classic interval).
    {
        let blink_state = Rc::clone(&shared_state);
        let mut blink_canvas = canvas.clone();
        app::add_timeout3(0.53, move |handle| {
            let changed = blink_state
                .try_borrow_mut()
                .map(|mut st| st.tick_cursor_blink())
                .unwrap_or(false);
            if changed {
                blink_canvas.redraw();
            }
            app::repeat_timeout3(0.53, handle);
        });
    }

    // Optional automated smoke test exit timer for CI across Linux/macOS/Windows.
    if let Some(exit_ms) = opts.smoke_exit_ms {
        let smoke_state = Rc::clone(&shared_state);
        let smoke_draws = Rc::clone(&draw_counter);
        let smoke_dump = opts.smoke_dump_canvas.clone();
        let delay = (exit_ms as f64 / 1000.0).max(0.05);
        app::add_timeout3(delay, move |_| {
            let st = smoke_state.borrow();
            if let Some(path) = &smoke_dump {
                if let Err(e) = save_png_creating_parent(&st, path) {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
            let fb = st.framebuffer();
            let draws = smoke_draws.get();
            let sha = st.rgba_sha256_hex();
            let resolved = st.active_font_info().2.unwrap_or_default();
            println!(
                "{{\"ok\":true,\"mode\":\"smoke\",\"gui_drawn\":{},\"draw_count\":{},\"width\":{},\"height\":{},\"dpi\":{},\"resolved_font\":\"{}\",\"show_reveal_codes\":{},\"rgba_sha256\":\"{}\"}}",
                draws > 0,
                draws,
                fb.width(),
                fb.height(),
                st.config().dpi,
                json_escape(&resolved),
                st.config().show_reveal_codes,
                sha
            );
            drop(st);
            app::quit();
        });
    }

    wind.end();
    wind.show();
    let _ = canvas.clone().take_focus();

    app.run().expect("FLTK event loop exited with error");
}
