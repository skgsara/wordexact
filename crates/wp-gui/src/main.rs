//! Hybrid FLTK desktop shell for `wordexact`.
//!
//! Uses `fltk-rs` with the classic 1990s Motif-inspired `Base` scheme for window
//! chrome, menus, toolbar, scrollbars, dialogs, and status bar, while blitting
//! `wp-render`'s deterministic pure-Rust RGBA8 pixel buffer onto `DocumentCanvas`
//! via `fltk::draw::draw_image()`.

mod backup;
mod box_edit;
mod canvas;
mod dialogs;
mod icons;
mod mdi;
mod ruler;
#[cfg(test)]
mod paint_fuzz;
mod state;
mod table_dialogs;

use canvas::{DocumentCanvas, UiAction, CANVAS_BEZEL_PX};
use fltk::app;
use fltk::button::{Button, ToggleButton};
use fltk::enums::{Align, Color, Event, Font, FrameType, Key, Shortcut};
use fltk::frame::Frame;
use fltk::group::{Flex, Group};
use fltk::menu::{Choice, MenuBar, MenuFlag};
use fltk::misc::Tooltip;
use fltk::prelude::*;
use fltk::valuator::{Scrollbar, ScrollbarType};
use fltk::window::DoubleWindow;
use icons::{apply_icon, IconId};
use mdi::{MdiTabBar, MdiWorkspace, DOC_TAB_H};
use ruler::RulerBar;
use state::{AppState, MdiMode, SaveNeed};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;
use wp_core::{
    Attribute, CondenseOptions, Document, InlineNumberKind, Justification, PartNumber, Token,
};
use wp_render::{PageRenderer, RenderConfig, ViewMode};

pub const MENU_H: i32 = 26;
pub const TOOLBAR_H: i32 = 30;
pub const PROPBAR_H: i32 = 28;
pub const RULER_H: i32 = ruler::RULER_H;
pub const SCROLL_W: i32 = 16;
pub const STATUS_H: i32 = 24;
const DEFAULT_CANVAS_W: u32 = 850;
const DEFAULT_CANVAS_H: u32 = 568;

const MOTIF_BG: (u8, u8, u8) = (211, 211, 211);
const MOTIF_WHITE: (u8, u8, u8) = (255, 255, 255);
const MOTIF_FG: (u8, u8, u8) = (0, 0, 0);

const PRESET_FONT_FAMILIES: [&str; 6] = [
    "Times New Roman Regular",
    "Roman-WP",
    "Helve-WP",
    "Courier-WP",
    "Helvetica",
    "Courier",
];
const PRESET_FONT_SIZES: [u32; 14] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72];
const PRESET_SPACINGS: [(&str, f64); 5] = [
    ("1.0", 1.0),
    ("1.15", 1.15),
    ("1.25", 1.25),
    ("1.5", 1.5),
    ("2.0", 2.0),
];
const PRESET_ZOOMS: [(&str, Option<u16>); 7] = [
    ("50%", Some(50)),
    ("75%", Some(75)),
    ("100%", Some(100)),
    ("125%", Some(125)),
    ("150%", Some(150)),
    ("200%", Some(200)),
    ("Fit Page", None),
];

#[derive(Debug)]
struct CliOptions {
    file_paths: Vec<PathBuf>,
    macro_path: Option<PathBuf>,
    prefs_path: Option<PathBuf>,
    font_dirs: Vec<PathBuf>,
    dpi: u32,
    canvas_w: u32,
    canvas_h: u32,
    show_reveal_codes: bool,
    show_ruler: bool,
    show_tabs: bool,
    cascade: bool,
    fit_page: bool,
    draft: bool,
    two_page: bool,
    show_margin_guides: bool,
    show_spell_as_you_go: bool,
    hide_cursor: bool,
    dump_canvas: Option<PathBuf>,
    smoke_exit_ms: Option<u64>,
    smoke_dump_canvas: Option<PathBuf>,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            file_paths: Vec::new(),
            macro_path: None,
            prefs_path: None,
            font_dirs: Vec::new(),
            dpi: 100,
            canvas_w: DEFAULT_CANVAS_W,
            canvas_h: DEFAULT_CANVAS_H,
            show_reveal_codes: true,
            show_ruler: false,
            show_tabs: false,
            cascade: false,
            fit_page: false,
            draft: false,
            two_page: false,
            show_margin_guides: true,
            show_spell_as_you_go: false,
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
                    "Usage: wp-gui [OPTIONS] [FILE.wpd ...]\n\n\
                     Options:\n\
                       --font-dir <DIR>             Add Type 1 (.pfb/.afm) font directory (repeatable)\n\
                       --prefs <FILE.ini>           Load preferences INI file explicitly\n\
                       --macro <FILE.wcm>           Execute a PerfectScript .wcm macro after startup\n\
                       --dpi <DPI>                  Render DPI (default: 100)\n\
                       --canvas-size <WxH>          Inner RGBA canvas size in pixels (default: 850x568)\n\
                       --reveal-codes               Start with Reveal Codes pane shown (default)\n\
                       --no-reveal-codes            Start with Reveal Codes pane hidden\n\
                       --ruler                      Start with horizontal Ruler Bar shown\n\
                       --tabs                       Force Document Tabs bar visible with 1 document\n\
                       --cascade                    Start in Motif Cascaded MDI window mode\n\
                       --fit-page                   Start in Fit Page zoom mode\n\
                       --draft                      Start in continuous Draft View mode\n\
                       --two-page                   Start in side-by-side Two Page spread mode\n\
                       --no-margin-guides           Hide #CCCCCC margin guide lines\n\
                       --spell-as-you-go            Highlight misspelled words with wavy red squiggles\n\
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
            "--ruler" => opts.show_ruler = true,
            "--tabs" => opts.show_tabs = true,
            "--cascade" => opts.cascade = true,
            "--fit-page" => opts.fit_page = true,
            "--draft" => opts.draft = true,
            "--two-page" => opts.two_page = true,
            "--no-margin-guides" => opts.show_margin_guides = false,
            "--spell-as-you-go" => opts.show_spell_as_you_go = true,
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
                opts.file_paths.push(PathBuf::from(other));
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

/// Also returns a warning to show once the window is open.
fn build_initial_state(opts: &CliOptions) -> Result<(AppState, Option<String>), String> {
    let renderer = if opts.font_dirs.is_empty() {
        PageRenderer::new()
    } else {
        PageRenderer::with_font_dirs(&opts.font_dirs)
    };
    let mut first_file = None;
    let doc = match opts.file_paths.first() {
        Some(path) => {
            let bytes = std::fs::read(path)
                .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
            let (mut doc, format) = wp_core::import_document(&bytes, None, Some(path), None)
                .map_err(|e| format!("Failed to parse {}: {e}", path.display()))?;
            wp_core::note_subdocument_files(&mut doc, path.parent().unwrap_or(Path::new("")));
            first_file = Some((path.clone(), format, wp_core::sha256_hex(&bytes)));
            doc
        }
        None => seed_document(),
    };
    let config = RenderConfig {
        dpi: opts.dpi,
        width_px: opts.canvas_w,
        height_px: opts.canvas_h,
        show_reveal_codes: opts.show_reveal_codes,
        view_mode: if opts.two_page {
            ViewMode::TwoPage
        } else if opts.draft {
            ViewMode::Draft
        } else if opts.fit_page {
            ViewMode::FitPage
        } else {
            ViewMode::PageDirect
        },
        show_margin_guides: opts.show_margin_guides,
        show_spell_as_you_go: opts.show_spell_as_you_go,
        show_cursor: !opts.hide_cursor,
        ..RenderConfig::default()
    };
    let mut state = AppState::with_renderer(doc, config, renderer);
    if let Some((path, format, digest)) = first_file {
        state.set_opened_file(path, format, digest);
    }
    let mut warning = None;
    if let Some(prefs_path) = &opts.prefs_path {
        state.load_preferences_file(prefs_path)?;
        state.prefs_path = Some(prefs_path.clone());
    } else if opts.dump_canvas.is_none() && opts.smoke_exit_ms.is_none() {
        // Captures and smoke tests must not depend on who runs them.
        warning = state.load_default_preferences(&AppState::default_prefs_path());
        // Options on the command line win over the saved preferences.
        if opts.two_page || opts.draft || opts.fit_page {
            state.set_view_mode(config.view_mode);
        }
        if !opts.show_margin_guides && state.config().show_margin_guides {
            state.toggle_margin_guides();
        }
    }
    if opts.show_spell_as_you_go && !state.show_spell_as_you_go() {
        state.toggle_spell_as_you_go();
    }
    if opts.file_paths.len() > 1 {
        for path in &opts.file_paths[1..] {
            state
                .open_document_file(path, true, None)
                .map_err(|e| match e {
                    state::OpenDocError::NeedPassword(msg)
                    | state::OpenDocError::Message(msg) => msg,
                })?;
        }
        state.switch_document(0);
    }
    if opts.show_tabs {
        state.set_show_tabs_override(true);
    }
    if opts.cascade {
        state.set_mdi_mode(MdiMode::Cascaded);
    }
    if let Some(macro_path) = &opts.macro_path {
        state.play_macro_file(macro_path)?;
        warning = warning.or(state.take_save_warning());
    }
    Ok((state, warning))
}

/// Show the result of an export or print, warning when some text lies off the paper.
fn report_output_done(st_rc: &Rc<RefCell<AppState>>, message: String) {
    let warning = st_rc.borrow().off_page_warning();
    st_rc.borrow_mut().set_status_message(message);
    if let Some(w) = warning {
        dialogs::show_error_dialog(&w);
    }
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

fn make_icon_btn(x: i32, y: i32, w: i32, h: i32, icon: IconId, tip: &str) -> Button {
    let mut b = Button::new(x, y, w, h, None);
    b.set_frame(FrameType::UpBox);
    b.set_align(Align::Center | Align::Inside | Align::ImageBackdrop);
    b.visible_focus(false);
    b.set_tooltip(tip);
    apply_icon(&mut b, icon);
    b
}

fn make_icon_toggle(x: i32, y: i32, w: i32, h: i32, icon: IconId, tip: &str) -> ToggleButton {
    let mut b = ToggleButton::new(x, y, w, h, None);
    b.set_frame(FrameType::UpBox);
    b.set_down_frame(FrameType::DownBox);
    b.set_align(Align::Center | Align::Inside | Align::ImageBackdrop);
    b.visible_focus(false);
    b.set_tooltip(tip);
    apply_icon(&mut b, icon);
    b
}

fn make_vdiv(x: i32, y: i32, h: i32) -> Frame {
    let mut f = Frame::new(x, y, 2, h, "");
    f.set_frame(FrameType::EngravedFrame);
    f
}

fn make_app_well(tip: &str) -> Button {
    let mut b = Button::default();
    b.set_frame(FrameType::ThinDownBox);
    b.set_down_frame(FrameType::DownBox);
    b.set_align(Align::Left | Align::Inside | Align::Clip);
    b.set_label_size(11);
    b.visible_focus(false);
    b.set_tooltip(tip);
    b
}

fn escape_fltk_choice(s: &str) -> String {
    s.replace('\\', "\\\\").replace('/', "\\/")
}

#[derive(Clone)]
struct ChromeHandles {
    window: DoubleWindow,
    root_col: Flex,
    menu: MenuBar,
    toolbar: Group,
    propbar: Group,
    ruler_bar: RulerBar,
    doc_tabs: MdiTabBar,
    workspace: MdiWorkspace,
    canvas: DocumentCanvas,
    vscroll: Scrollbar,
    hscroll: Scrollbar,
    btn_prev_page: Button,
    btn_next_page: Button,
    status_row: Flex,
    status_font: Button,
    status_insert: Button,
    status_mode: Button,
    status_pos: Button,
    btn_cut: Button,
    btn_copy: Button,
    btn_undo: Button,
    btn_redo: Button,
    btn_page_view: ToggleButton,
    btn_fit_view: ToggleButton,
    btn_ruler: ToggleButton,
    btn_reveal: ToggleButton,
    btn_macro_rec: ToggleButton,
    ch_font: Choice,
    ch_size: Choice,
    btn_bold: ToggleButton,
    btn_italic: ToggleButton,
    btn_underline: ToggleButton,
    btn_just_left: ToggleButton,
    btn_just_center: ToggleButton,
    btn_just_right: ToggleButton,
    btn_just_full: ToggleButton,
    ch_spacing: Choice,
    ch_style: Choice,
    ch_zoom: Choice,
    bar_vis: Rc<Cell<(bool, bool, bool, bool)>>,
    syncing_chrome: Rc<Cell<bool>>,
    last_styles_sig: Rc<RefCell<Vec<String>>>,
    last_window_menu_sig: Rc<RefCell<Vec<String>>>,
    last_tabs_shown: Rc<Cell<bool>>,
    last_mdi_mode: Rc<Cell<MdiMode>>,
    dispatch: Rc<dyn Fn(UiAction)>,
}

thread_local! {
    /// A frame, or a piece of background layout, is on its way.
    static FRAME: Cell<bool> = const { Cell::new(false) };
    static BACKGROUND: Cell<bool> = const { Cell::new(false) };
    /// When the last frame ended, and how many seconds it took.
    static LAST_FRAME: Cell<(Option<Instant>, f64)> = const { Cell::new((None, 0.0)) };
    /// What the ruler, the bars and menus, and the scroll bars show.
    static RULER_SIG: RefCell<String> = const { RefCell::new(String::new()) };
    static CHROME_SIG: RefCell<String> = const { RefCell::new(String::new()) };
    static SCROLL_SIG: Cell<[i32; 8]> = const { Cell::new([-1; 8]) };
}

/// Draw typed text once the waiting keys are in, and leave at least three times the cost of the
/// last frame between frames, so that a slow machine spends its time on keys, not on pictures.
fn schedule_frame(st: &Rc<RefCell<AppState>>, chrome: &Rc<RefCell<Option<ChromeHandles>>>) {
    if FRAME.replace(true) {
        return;
    }
    let (last, cost) = LAST_FRAME.get();
    let since = last.map_or(1.0, |t| t.elapsed().as_secs_f64());
    let wait = ((cost * 3.0).clamp(0.015, 0.25) - since).max(0.0);
    let (st, chrome) = (Rc::clone(st), Rc::clone(chrome));
    app::add_timeout3(wait, move |_| {
        FRAME.set(false);
        let start = Instant::now();
        if st.try_borrow_mut().is_ok_and(|mut s| s.flush_render()) {
            let handles = chrome.borrow().clone();
            if let Some(mut h) = handles {
                h.sync(&st);
                h.canvas.redraw_dirty();
                h.redraw_ruler(&st);
                app::flush();
            }
        }
        LAST_FRAME.set((Some(Instant::now()), start.elapsed().as_secs_f64()));
        schedule_background(&st, &chrome);
    });
}

/// Finish the layout of the rest of the document while the user is not typing.
fn schedule_background(st: &Rc<RefCell<AppState>>, chrome: &Rc<RefCell<Option<ChromeHandles>>>) {
    if st.try_borrow().map_or(true, |s| s.layout_complete()) || BACKGROUND.replace(true) {
        return;
    }
    let (st, chrome) = (Rc::clone(st), Rc::clone(chrome));
    app::add_timeout3(0.5, move |timer| {
        let Ok(mut s) = st.try_borrow_mut() else {
            app::repeat_timeout3(0.5, timer);
            return;
        };
        if s.frame_pending() || s.idle_for().as_millis() < 2000 {
            app::repeat_timeout3(0.5, timer);
            return;
        }
        let pages = s.page_count();
        if s.layout_step(2) {
            app::repeat_timeout3(0.02, timer);
            return;
        }
        BACKGROUND.set(false);
        s.re_render();
        let changed = s.page_count() != pages;
        drop(s);
        let handles = chrome.borrow().clone();
        if let Some(mut h) = handles {
            h.sync(&st);
            if changed {
                h.canvas.redraw();
            } else {
                h.canvas.redraw_dirty();
            }
        }
    });
}

/// Turn a button on or off, if it is not already so.
fn set_active(button: &mut Button, on: bool) {
    match (on, button.active()) {
        (true, false) => button.activate(),
        (false, true) => button.deactivate(),
        _ => {}
    }
}

impl ChromeHandles {
    /// Draw the ruler again if it shows something else.
    fn redraw_ruler(&mut self, st: &Rc<RefCell<AppState>>) {
        if !self.ruler_bar.visible() {
            return;
        }
        let Ok(s) = st.try_borrow() else { return };
        let rv = s.rendered();
        let sig = format!(
            "{:?}",
            (
                s.active_page_margins_wpu(),
                s.active_tab_set_at_cursor(),
                rv.scale,
                rv.sheet_x_px,
                rv.sheet_w_px
            )
        );
        if RULER_SIG.with_borrow(|old| *old == sig) {
            return;
        }
        RULER_SIG.set(sig);
        self.ruler_bar.redraw();
    }

    fn sync(&mut self, shared_state: &Rc<RefCell<AppState>>) {
        let snapshot = shared_state.try_borrow().ok().map(|st| {
            let doc = st.document();
            let cfg = st.config();
            let prefs = st.preferences();
            let (cur_fam, cur_sz, cur_just, cur_spacing) = st.font_and_layout_at_cursor();
            let custom_styles: Vec<String> = doc
                .styles()
                .into_iter()
                .filter(|s| {
                    !matches!(
                        s.name.as_str(),
                        "InitialStyle" | "Heading 1" | "Heading 2" | "Heading 3" | "Heading 4" | "Heading 5"
                    )
                })
                .map(|s| s.name)
                .collect();
            let fmt = st.caret_format();
            let has = |a| {
                fmt.as_ref()
                    .map_or_else(|| doc.is_attribute_active(a), |f| f.has(a))
            };
            (
                st.window_title(),
                st.status_font_text(),
                st.status_insert_mode_text(),
                st.status_mode_text(),
                st.status_position_text(),
                st.scroll_metrics(),
                st.can_undo(),
                st.can_redo(),
                st.selection_pair().is_some(),
                cfg.show_reveal_codes,
                cfg.show_margin_guides,
                cfg.view_mode,
                cfg.zoom_percent,
                cur_fam,
                cur_sz,
                cur_just,
                cur_spacing,
                custom_styles,
                has(Attribute::Bold),
                has(Attribute::Italic),
                has(Attribute::Underline),
                has(Attribute::DoubleUnderline),
                has(Attribute::Strikeout),
                has(Attribute::Redline),
                has(Attribute::SmallCaps),
                has(Attribute::Superscript),
                has(Attribute::Subscript),
                st.is_macro_recording(),
                st.is_macro_paused(),
                st.current_page_index(),
                st.page_count(),
                prefs.app_bar.show_font,
                prefs.app_bar.show_mode,
                prefs.app_bar.show_position,
                st.tab_bar_visible(),
                st.show_tabs_override(),
                st.mdi_mode(),
                st.document_tab_labels(),
                st.active_document_index(),
            )
        });
        let Some((
            title,
            font_txt,
            ins_txt,
            mode_txt,
            pos_txt,
            scroll,
            can_undo,
            can_redo,
            has_sel,
            show_reveal,
            show_guides,
            view_mode,
            zoom_pct,
            cur_fam,
            cur_sz,
            cur_just,
            cur_spacing,
            custom_styles,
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
            cur_page,
            total_pages,
            ab_font,
            ab_mode,
            ab_pos,
            tabs_vis,
            tabs_override,
            mdi_mode,
            tab_labels,
            active_doc_idx,
        )) = snapshot
        else {
            return;
        };

        let (vis_tb, vis_pb, vis_rl, vis_ab) = self.bar_vis.get();

        let scroll_sig = [
            scroll.max_y,
            scroll.scroll_y,
            scroll.viewport_h,
            scroll.page_h,
            scroll.max_x,
            scroll.scroll_x,
            scroll.viewport_w,
            scroll.page_w,
        ];
        if SCROLL_SIG.replace(scroll_sig) != scroll_sig {
            self.sync_scrollbars(&scroll);
        }
        if self.status_pos.label() != pos_txt {
            self.status_pos.set_label(&pos_txt);
        }
        set_active(&mut self.btn_prev_page, cur_page > 0);
        set_active(&mut self.btn_next_page, cur_page + 1 < total_pages);
        let (spell_ayg, show_comments) = shared_state.try_borrow().map_or((false, true), |s| {
            (s.show_spell_as_you_go(), s.config().show_comments)
        });

        // Everything else on the bars and menus. Nothing below runs unless one of these changed.
        let sig = format!(
            "{:?}",
            (
                (&title, &font_txt, &ins_txt, &mode_txt, can_undo, can_redo, has_sel),
                (
                    show_reveal,
                    show_guides,
                    view_mode,
                    zoom_pct,
                    spell_ayg,
                    show_comments
                ),
                (&cur_fam, cur_sz, cur_just, cur_spacing, &custom_styles),
                (bold, italic, underline, dbl_und, strike, redline, sm_caps, sup, sub),
                (
                    macro_recording,
                    macro_paused,
                    ab_font,
                    ab_mode,
                    ab_pos,
                    self.bar_vis.get()
                ),
                (
                    tabs_vis,
                    tabs_override,
                    mdi_mode,
                    &tab_labels,
                    active_doc_idx
                ),
            )
        );
        if CHROME_SIG.with_borrow(|old| *old == sig) {
            return;
        }
        CHROME_SIG.set(sig);

        self.window.set_label(&title);
        self.status_font.set_label(&font_txt);
        self.status_insert.set_label(ins_txt);
        self.status_mode.set_label(&mode_txt);

        // Apply Application Bar well visibility preferences dynamically.
        let mut status_layout_dirty = false;
        let apply_well = |row: &mut Flex, w: &mut Button, show: bool, fixed_w: i32| -> bool {
            let was = w.visible();
            if show && !was {
                w.show();
                row.fixed(w, fixed_w);
                true
            } else if !show && was {
                w.hide();
                row.fixed(w, 0);
                true
            } else {
                false
            }
        };
        status_layout_dirty |= apply_well(&mut self.status_row, &mut self.status_font, ab_font, 220);
        status_layout_dirty |= apply_well(&mut self.status_row, &mut self.status_insert, ab_mode, 74);
        if ab_mode && !self.status_mode.visible() {
            self.status_mode.show();
            status_layout_dirty = true;
        } else if !ab_mode && self.status_mode.visible() {
            self.status_mode.hide();
            status_layout_dirty = true;
        }
        status_layout_dirty |= apply_well(&mut self.status_row, &mut self.status_pos, ab_pos, 195);
        if status_layout_dirty {
            self.status_row.layout();
        }

        // Toolbar buttons & Motif etched disabled states.
        if can_undo {
            self.btn_undo.activate();
        } else {
            self.btn_undo.deactivate();
        }
        if can_redo {
            self.btn_redo.activate();
        } else {
            self.btn_redo.deactivate();
        }
        if has_sel {
            self.btn_cut.activate();
            self.btn_copy.activate();
        } else {
            self.btn_cut.deactivate();
            self.btn_copy.deactivate();
        }
        self.btn_page_view
            .set_value(view_mode == ViewMode::PageDirect);
        self.btn_fit_view.set_value(view_mode == ViewMode::FitPage);
        self.btn_ruler.set_value(vis_rl);
        self.btn_reveal.set_value(show_reveal);
        self.btn_macro_rec.set_value(macro_recording);

        // Property Bar toggles & guarded dropdown choices.
        self.btn_bold.set_value(bold);
        self.btn_italic.set_value(italic);
        self.btn_underline.set_value(underline);
        self.btn_just_left.set_value(cur_just == Justification::Left);
        self.btn_just_center
            .set_value(cur_just == Justification::Center);
        self.btn_just_right
            .set_value(cur_just == Justification::Right);
        self.btn_just_full
            .set_value(cur_just == Justification::Full || cur_just == Justification::All);

        self.syncing_chrome.set(true);

        // Font family dropdown (add dynamically if document uses an unlisted face).
        let fam_lo = cur_fam.to_ascii_lowercase();
        let mut found_idx: Option<i32> = None;
        for idx in 0..self.ch_font.size() {
            if let Some(txt) = self.ch_font.text(idx) {
                if txt.eq_ignore_ascii_case(&cur_fam)
                    || (fam_lo.contains("times") && txt == "Times New Roman Regular")
                {
                    found_idx = Some(idx);
                    break;
                }
            }
        }
        if found_idx.is_none() && !cur_fam.trim().is_empty() {
            self.ch_font.add_choice(&escape_fltk_choice(&cur_fam));
            found_idx = Some(self.ch_font.size() - 1);
        }
        if let Some(idx) = found_idx {
            self.ch_font.set_value(idx);
        }

        // Font size dropdown (nearest preset).
        let pt = cur_sz as f64 / 50.0;
        let sz_idx = PRESET_FONT_SIZES
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                ((**a as f64) - pt)
                    .abs()
                    .partial_cmp(&((**b as f64) - pt).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i as i32)
            .unwrap_or(4);
        self.ch_size.set_value(sz_idx);

        // Line spacing dropdown (nearest preset).
        let sp_idx = PRESET_SPACINGS
            .iter()
            .enumerate()
            .min_by(|(_, (_, a)), (_, (_, b))| {
                (a - cur_spacing)
                    .abs()
                    .partial_cmp(&(b - cur_spacing).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(i, _)| i as i32)
            .unwrap_or(0);
        self.ch_spacing.set_value(sp_idx);

        // QuickStyle dropdown (rebuild only when custom styles list changes).
        if *self.last_styles_sig.borrow() != custom_styles {
            let prev_sel = self.ch_style.value();
            self.ch_style.clear();
            for built_in in [
                "Normal",
                "Heading 1",
                "Heading 2",
                "Heading 3",
                "Heading 4",
                "Heading 5",
            ] {
                self.ch_style.add_choice(built_in);
            }
            for cname in &custom_styles {
                self.ch_style.add_choice(&escape_fltk_choice(cname));
            }
            let max_i = (self.ch_style.size() - 1).max(0);
            self.ch_style.set_value(prev_sel.clamp(0, max_i));
            *self.last_styles_sig.borrow_mut() = custom_styles;
        }

        // Zoom dropdown.
        let zoom_idx = if view_mode == ViewMode::FitPage {
            (PRESET_ZOOMS.len() - 1) as i32
        } else {
            PRESET_ZOOMS
                .iter()
                .enumerate()
                .filter_map(|(i, (_, pct))| pct.map(|p| (i, (p as i32 - zoom_pct as i32).abs())))
                .min_by_key(|(_, d)| *d)
                .map(|(i, _)| i as i32)
                .unwrap_or(2)
        };
        self.ch_zoom.set_value(zoom_idx);

        self.syncing_chrome.set(false);

        set_menu_active(&mut self.menu, "Edit/Undo", can_undo);
        set_menu_active(&mut self.menu, "Edit/Redo", can_redo);
        set_menu_active(&mut self.menu, "Tools/Macro/Pause", macro_recording);
        set_menu_checked(&mut self.menu, "Tools/Macro/Pause", macro_paused);
        set_menu_checked(&mut self.menu, "Tools/Spell-As-You-Go", spell_ayg);
        set_menu_checked(&mut self.menu, "View/Toolbar", vis_tb);
        set_menu_checked(&mut self.menu, "View/Property Bar", vis_pb);
        set_menu_checked(&mut self.menu, "View/Ruler Bar", vis_rl);
        set_menu_checked(&mut self.menu, "View/Document Tabs", tabs_override || tabs_vis);
        set_menu_checked(&mut self.menu, "View/Application Bar", vis_ab);
        set_menu_checked(&mut self.menu, "View/Reveal Codes", show_reveal);
        set_menu_checked(&mut self.menu, "View/Margin Guides", show_guides);
        set_menu_checked(&mut self.menu, "View/Show Comments", show_comments);
        set_menu_checked(
            &mut self.menu,
            "View/Page View",
            view_mode == ViewMode::PageDirect,
        );
        set_menu_checked(
            &mut self.menu,
            "View/Draft",
            view_mode == ViewMode::Draft,
        );
        set_menu_checked(
            &mut self.menu,
            "View/Fit Page",
            view_mode == ViewMode::FitPage,
        );
        set_menu_checked(
            &mut self.menu,
            "View/Two Page",
            view_mode == ViewMode::TwoPage,
        );
        set_menu_checked(&mut self.menu, "Window/Cascade", mdi_mode == MdiMode::Cascaded);
        set_menu_checked(
            &mut self.menu,
            "Window/Maximize \\/ Tabs",
            mdi_mode == MdiMode::Maximized,
        );
        set_menu_active(&mut self.menu, "Window/Next Document", tab_labels.len() > 1);
        set_menu_active(
            &mut self.menu,
            "Window/Previous Document",
            tab_labels.len() > 1,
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

        // Rebuild dynamic numbered Window/1 <name> document list when labels or active doc change.
        let mut win_sig = tab_labels.clone();
        win_sig.push(format!("#{active_doc_idx}"));
        let docs_changed = *self.last_window_menu_sig.borrow() != win_sig;
        if docs_changed {
            for old_i in 0..self.last_window_menu_sig.borrow().len() {
                if let Some(prev) = self.last_window_menu_sig.borrow().get(old_i) {
                    if !prev.starts_with('#') {
                        let path = format!("Window/{} {}", old_i + 1, escape_fltk_choice(prev));
                        let idx = self.menu.find_index(&path);
                        if idx >= 0 {
                            self.menu.remove(idx);
                        }
                    }
                }
            }
            for (i, lbl) in tab_labels.iter().enumerate() {
                let path = format!("&Window/{} {}", i + 1, escape_fltk_choice(lbl));
                let flag = MenuFlag::Radio;
                let d = Rc::clone(&self.dispatch);
                self.menu.add(&path, Shortcut::None, flag, move |_| {
                    d(UiAction::SwitchDocument(i));
                });
                set_menu_checked(
                    &mut self.menu,
                    &format!("Window/{} {}", i + 1, escape_fltk_choice(lbl)),
                    i == active_doc_idx,
                );
            }
            *self.last_window_menu_sig.borrow_mut() = win_sig;
        }

        // Toggle tab strip and workspace frame geometry when tab count, MDI mode, or active Cascade doc changes.
        let tabs_changed = self.last_tabs_shown.get() != tabs_vis;
        let mode_changed = self.last_mdi_mode.get() != mdi_mode;
        if tabs_changed {
            self.last_tabs_shown.set(tabs_vis);
            if tabs_vis {
                self.doc_tabs.show();
                self.root_col.fixed(&*self.doc_tabs, DOC_TAB_H);
            } else {
                self.doc_tabs.hide();
                self.root_col.fixed(&*self.doc_tabs, 0);
            }
            self.root_col.layout();
        }
        if tabs_changed || mode_changed || (mdi_mode == MdiMode::Cascaded && docs_changed) {
            self.last_mdi_mode.set(mdi_mode);
            if let Ok(st) = shared_state.try_borrow() {
                self.workspace.layout_children(&st);
            }
            self.workspace.redraw();
        }
        if tabs_vis {
            self.doc_tabs.redraw();
        }
    }

    fn sync_scrollbars(&mut self, scroll: &state::ScrollMetrics) {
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

    fn apply_bar_visibility(&mut self, shared_state: &Rc<RefCell<AppState>>) {
        let (vis_tb, vis_pb, vis_rl, vis_ab) = self.bar_vis.get();
        if vis_tb {
            self.toolbar.show();
            self.root_col.fixed(&self.toolbar, TOOLBAR_H);
        } else {
            self.toolbar.hide();
            self.root_col.fixed(&self.toolbar, 0);
        }
        if vis_pb {
            self.propbar.show();
            self.root_col.fixed(&self.propbar, PROPBAR_H);
        } else {
            self.propbar.hide();
            self.root_col.fixed(&self.propbar, 0);
        }
        if vis_rl {
            self.ruler_bar.show();
            self.root_col.fixed(&*self.ruler_bar, RULER_H);
        } else {
            self.ruler_bar.hide();
            self.root_col.fixed(&*self.ruler_bar, 0);
        }
        let show_tabs = shared_state
            .try_borrow()
            .map(|st| st.tab_bar_visible())
            .unwrap_or(false);
        self.last_tabs_shown.set(show_tabs);
        if show_tabs {
            self.doc_tabs.show();
            self.root_col.fixed(&*self.doc_tabs, DOC_TAB_H);
        } else {
            self.doc_tabs.hide();
            self.root_col.fixed(&*self.doc_tabs, 0);
        }
        if vis_ab {
            self.status_row.show();
            self.root_col.fixed(&self.status_row, STATUS_H);
        } else {
            self.status_row.hide();
            self.root_col.fixed(&self.status_row, 0);
        }
        self.root_col.layout();
        if let Ok(st) = shared_state.try_borrow() {
            self.workspace.layout_children(&st);
        }
        self.ruler_bar.redraw();
        self.doc_tabs.redraw();
        self.workspace.redraw();
        self.canvas.redraw();
        self.window.redraw();
    }
}

fn try_save_current(state: &Rc<RefCell<AppState>>, force_save_as: bool) -> bool {
    let mut need = if force_save_as {
        SaveNeed::FileName
    } else {
        state.borrow().save_need()
    };
    if need != SaveNeed::FileName && state.borrow().file_changed_on_disk() {
        let name = {
            let st = state.borrow();
            st.document_display_name(st.active_document_index())
        };
        match dialogs::show_changed_file_dialog(&name) {
            dialogs::ChangedFileChoice::SaveAs => need = SaveNeed::FileName,
            dialogs::ChangedFileChoice::Overwrite => {}
            dialogs::ChangedFileChoice::Cancel => return false,
        }
    }
    let res = match need {
        SaveNeed::Nothing => state.borrow_mut().save_in_place(None),
        SaveNeed::FileName => match save_as(state) {
            Some(r) => r,
            None => return false,
        },
        SaveNeed::Format(original) => {
            let (name, can_keep, protected) = {
                let st = state.borrow();
                (
                    st.document_display_name(st.active_document_index()),
                    st.can_keep_disk_format(),
                    st.file_password().is_some(),
                )
            };
            match dialogs::show_save_format_dialog(&name, original, can_keep) {
                Some(dialogs::SaveFormatChoice::WordPerfect68) => {
                    let format = if protected {
                        wp_core::DocumentFormat::WpdEncrypted
                    } else {
                        wp_core::DocumentFormat::Wpd68
                    };
                    state.borrow_mut().save_in_place(Some(format))
                }
                Some(dialogs::SaveFormatChoice::Original) => {
                    state.borrow_mut().save_in_place(None)
                }
                Some(dialogs::SaveFormatChoice::Other) => match save_as(state) {
                    Some(r) => r,
                    None => return false,
                },
                None => return false,
            }
        }
    };
    finish_save(state, res)
}

/// Save every changed document, asking for a name where one is missing. Stops at the first
/// document whose save is cancelled or fails.
fn save_all(state: &Rc<RefCell<AppState>>) -> bool {
    let back = state.borrow().active_document_index();
    let dirty = state.borrow().dirty_document_indices();
    let mut all = true;
    for index in dirty {
        state.borrow_mut().switch_document(index);
        if !try_save_current(state, false) {
            all = false;
            break;
        }
    }
    state.borrow_mut().switch_document(back);
    all
}

/// Report the outcome of a save. Only a successful one may let a document close.
fn finish_save(state: &Rc<RefCell<AppState>>, res: Result<usize, String>) -> bool {
    match res {
        Ok(_) => {
            let warning = state.borrow_mut().take_save_warning();
            if let Some(w) = warning {
                dialogs::show_error_dialog(&w);
            }
            true
        }
        Err(err) => {
            dialogs::show_error_dialog(&err);
            false
        }
    }
}

/// Run the Save As dialog; `None` when it was cancelled.
fn save_as(state: &Rc<RefCell<AppState>>) -> Option<Result<usize, String>> {
    let (suggested, password, name) = {
        let st = state.borrow();
        (
            st.save_as_suggestion(),
            st.file_password(),
            st.document_display_name(st.active_document_index()),
        )
    };
    let target = dialogs::save_file_dialog(suggested.as_deref())?;
    let ext_format = target
        .extension()
        .and_then(|e| e.to_str())
        .and_then(wp_core::DocumentFormat::from_name);
    // Only the WordPerfect 6/7/8 writer can encrypt.
    let keep = match password {
        Some(pw) if matches!(ext_format, None | Some(wp_core::DocumentFormat::Wpd68)) => {
            dialogs::confirm_keep_password_dialog(&name)?.then_some(pw)
        }
        Some(_) => {
            let format = ext_format.unwrap_or(wp_core::DocumentFormat::Wpd68);
            if !dialogs::confirm_drop_password_dialog(&name, format) {
                return None;
            }
            None
        }
        None => None,
    };
    let res = state
        .borrow_mut()
        .save_document_file(&target, None, keep.as_deref());
    Some(res)
}

/// Stop recording. A macro that cannot be written stays available until it is saved under
/// another name or thrown away on purpose.
fn finish_macro_recording(state: &Rc<RefCell<AppState>>) {
    let res = state.borrow_mut().stop_macro_recording();
    let Err(state::UnsavedMacro {
        source,
        mut message,
    }) = res
    else {
        return;
    };
    while let Some(path) = dialogs::show_unsaved_recording_dialog(&message) {
        let res = state.borrow_mut().save_macro_source(&path, &source);
        match res {
            Ok(()) => return,
            Err(e) => message = e,
        }
    }
}

/// Report what went wrong in a macro, or with a file it saved.
fn report_macro_problems(state: &Rc<RefCell<AppState>>, error: Option<String>) {
    let warning = state.borrow_mut().take_save_warning();
    for msg in [warning, error].into_iter().flatten() {
        dialogs::show_error_dialog(&msg);
    }
}

/// What a dialog wants to create, after carrying out a request to edit something instead.
fn created<T>(
    st: &Rc<RefCell<AppState>>,
    answer: Option<dialogs::Created<T>>,
    need_redraw: &mut bool,
) -> Option<T> {
    match answer? {
        dialogs::Created::New(res) => Some(res),
        dialogs::Created::Edit(part) => {
            *need_redraw |= box_edit::edit_part(st, part);
            None
        }
    }
}

/// Offer the documents that crashed instances left in the Timed Backup folder.
fn offer_leftover_backups(state: &Rc<RefCell<AppState>>) -> bool {
    let leftovers = state.borrow().find_leftover_backups();
    let mut opened = false;
    for left in leftovers {
        if left.missing {
            if dialogs::show_missing_backup_dialog(&left.title, left.data_path()) {
                left.forget();
            }
            continue;
        }
        let age = left.saved_at.elapsed().ok();
        match dialogs::show_recover_dialog(&left.title, left.original.as_deref(), age) {
            dialogs::RecoverChoice::Later => {}
            dialogs::RecoverChoice::Delete => {
                if dialogs::confirm_delete_backup_dialog(&left.title) {
                    left.delete();
                }
            }
            dialogs::RecoverChoice::Open => {
                let mut password: Option<String> = None;
                loop {
                    let res = state
                        .borrow_mut()
                        .open_leftover_backup(&left, password.as_deref());
                    match res {
                        Ok(()) => {
                            opened = true;
                            // This instance takes over: drop the old copy once it has its own.
                            let problem = state.borrow_mut().write_backups();
                            if state.borrow().active_is_backed_up() {
                                left.delete();
                            } else if let Some(msg) = problem {
                                dialogs::show_error_dialog(&msg);
                            }
                            break;
                        }
                        Err(state::OpenDocError::NeedPassword(msg)) => {
                            match dialogs::show_password_dialog(
                                "Open Password-Protected Document",
                                &msg,
                            ) {
                                Some(pw) => password = Some(pw),
                                None => break,
                            }
                        }
                        Err(state::OpenDocError::Message(err)) => {
                            dialogs::show_error_dialog(&err);
                            break;
                        }
                    }
                }
            }
        }
    }
    opened
}

fn confirm_close_index(state: &Rc<RefCell<AppState>>, index: usize) -> bool {
    let (dirty, title) = {
        let st = state.borrow();
        let is_dirty = st.dirty_document_indices().contains(&index);
        (is_dirty, st.document_prompt_name(index))
    };
    if !dirty {
        return true;
    }
    state.borrow_mut().switch_document(index);
    match dialogs::confirm_unsaved_dialog(&title) {
        dialogs::UnsavedChoice::Save => try_save_current(state, false),
        dialogs::UnsavedChoice::Discard => true,
        dialogs::UnsavedChoice::Cancel => false,
    }
}

fn confirm_exit_all(state: &Rc<RefCell<AppState>>) -> bool {
    let dirty_indices = state.borrow().dirty_document_indices();
    for idx in dirty_indices {
        if !confirm_close_index(state, idx) {
            return false;
        }
    }
    true
}

/// Do what the Merge dialog asked for.
fn run_merge_request(st_rc: &Rc<RefCell<AppState>>, request: dialogs::MailMergeDialogResult) {
    use dialogs::MailMergeDialogResult as Request;
    match request {
        Request::InsertCommand { command, params } => {
            st_rc.borrow_mut().insert_merge_command(command, &params);
        }
        Request::Display(display) => st_rc.borrow_mut().set_merge_display(display),
        Request::RunMerge { data_path, remove_blank_lines } => {
            let options = wp_core::MergeOptions {
                remove_blank_lines_from_empty_fields: remove_blank_lines,
                ..wp_core::MergeOptions::default()
            };
            // The merge can ask questions, so the state must not stay borrowed.
            let form = st_rc.borrow().document().clone();
            let folder = st_rc.borrow().file_path().and_then(|p| p.parent().map(PathBuf::from));
            let folder = folder.or_else(|| data_path.parent().map(PathBuf::from));
            let mut host =
                dialogs::DialogMergeHost(wp_core::merge_engine::FolderMergeHost(folder.unwrap_or_default()));
            let merged = std::fs::read(&data_path).map_err(|e| e.to_string()).and_then(|bytes| {
                let prefs = st_rc.borrow().preferences().convert.clone();
                let data = wp_core::MergeDataSource::from_file_bytes(&bytes, Some(&data_path), &prefs);
                wp_core::execute_mail_merge_with_host(&form, &data, &options, &mut host)
                    .map_err(|e| e.to_string())
            });
            match merged {
                Ok((merged, report)) => {
                    st_rc.borrow_mut().open_merged_document(merged, &report);
                    if !report.warnings.is_empty() {
                        dialogs::show_error_dialog(&report.warnings.join("\n"));
                    }
                }
                Err(err) => dialogs::show_error_dialog(&err),
            }
        }
    }
}

fn main() {
    wp_render::local_time::use_local_time();
    let opts = match parse_cli_args() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    };

    let (initial_state, startup_warning) = match build_initial_state(&opts) {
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
        let ft_ver = initial_state.freetype_version_string();
        println!(
            "{{\"ok\":true,\"mode\":\"dump_canvas\",\"width\":{},\"height\":{},\"dpi\":{},\"resolved_font\":\"{}\",\"freetype_version\":\"{}\",\"show_reveal_codes\":{},\"rgba_sha256\":\"{}\"}}",
            fb.width(),
            fb.height(),
            initial_state.config().dpi,
            json_escape(&faces),
            json_escape(&ft_ver),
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

    // Classic WP 8.1 pale-yellow QuickTips.
    Tooltip::set_delay(0.45);
    Tooltip::set_font(Font::Helvetica);
    Tooltip::set_font_size(11);
    Tooltip::set_color(Color::from_rgb(255, 255, 224));
    Tooltip::set_text_color(Color::Black);

    let initial_ruler_h = if opts.show_ruler { RULER_H } else { 0 };
    let initial_tabs_shown = initial_state.tab_bar_visible();
    let initial_tabs_h = if initial_tabs_shown { DOC_TAB_H } else { 0 };
    let initial_mdi_mode = initial_state.mdi_mode();
    let win_w = opts.canvas_w as i32 + CANVAS_BEZEL_PX * 2 + SCROLL_W;
    let win_h = MENU_H
        + TOOLBAR_H
        + PROPBAR_H
        + initial_ruler_h
        + initial_tabs_h
        + opts.canvas_h as i32
        + CANVAS_BEZEL_PX * 2
        + SCROLL_W
        + STATUS_H;

    let shared_state = Rc::new(RefCell::new(initial_state));
    let draw_counter = Rc::new(Cell::new(0u64));
    let chrome_cell: Rc<RefCell<Option<ChromeHandles>>> = Rc::new(RefCell::new(None));
    let bar_vis = Rc::new(Cell::new((true, true, opts.show_ruler, true)));
    let syncing_chrome = Rc::new(Cell::new(false));
    let last_styles_sig: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let last_window_menu_sig: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let last_tabs_shown = Rc::new(Cell::new(initial_tabs_shown));
    let last_mdi_mode = Rc::new(Cell::new(initial_mdi_mode));

    // Centralized UI action dispatcher (never holds a RefCell borrow across dialogs/redraws).
    let dispatch: Rc<dyn Fn(UiAction)> = {
        let st_rc = Rc::clone(&shared_state);
        let chrome_rc = Rc::clone(&chrome_cell);
        let bar_vis_cb = Rc::clone(&bar_vis);
        Rc::new(move |action: UiAction| {
            let from_canvas = matches!(action, UiAction::SyncChrome);
            let typing = matches!(
                action,
                UiAction::InsertText(_)
                    | UiAction::InsertHardReturn
                    | UiAction::InsertTab
                    | UiAction::InsertHardSpace
                    | UiAction::DeleteBackward
                    | UiAction::DeleteForward
            );
            let moving = matches!(
                action,
                UiAction::MoveLeft(_)
                    | UiAction::MoveRight(_)
                    | UiAction::MoveWordLeft(_)
                    | UiAction::MoveWordRight(_)
                    | UiAction::MoveUp(_)
                    | UiAction::MoveDown(_)
                    | UiAction::MoveLineStart(_)
                    | UiAction::MoveLineEnd(_)
                    | UiAction::MoveDocStart(_)
                    | UiAction::MoveDocEnd(_)
                    | UiAction::MovePageUp(_)
                    | UiAction::MovePageDown(_)
                    | UiAction::SyncChrome
            );
            // These need the picture only once they are done. Many of them may wait in the queue.
            let stepping = matches!(
                action,
                UiAction::MoveLeft(_)
                    | UiAction::MoveRight(_)
                    | UiAction::MoveWordLeft(_)
                    | UiAction::MoveWordRight(_)
                    | UiAction::MoveUp(_)
                    | UiAction::MoveDown(_)
                    | UiAction::MoveDocStart(_)
                    | UiAction::MoveDocEnd(_)
            );
            if !typing && !stepping {
                st_rc.borrow_mut().flush_render();
            }
            if !typing && !moving {
                // A click on a button, list or check mark changes it, whatever the command does.
                CHROME_SIG.set(String::new());
            }
            if !moving && !matches!(action, UiAction::ToggleSelectMode) {
                st_rc.borrow_mut().end_select_mode();
            }
            let mut need_redraw = false;
            let mut need_full_redraw = false;
            match action {
                UiAction::NewDoc => {
                    st_rc.borrow_mut().new_document_tab();
                    need_full_redraw = true;
                }
                UiAction::OpenDoc => {
                    if let Some(path) = dialogs::open_file_dialog() {
                        let replace_empty = st_rc.borrow().is_single_empty_untitled();
                        let mut password: Option<String> = None;
                        loop {
                            let res = st_rc.borrow_mut().open_document_file(
                                &path,
                                !replace_empty,
                                password.as_deref(),
                            );
                            match res {
                                Ok(_) => {
                                    need_full_redraw = true;
                                    break;
                                }
                                Err(state::OpenDocError::NeedPassword(msg)) => {
                                    match dialogs::show_password_dialog(
                                        "Open Password-Protected Document",
                                        &msg,
                                    ) {
                                        Some(pw) => password = Some(pw),
                                        None => break,
                                    }
                                }
                                Err(state::OpenDocError::Message(err)) => {
                                    dialogs::show_error_dialog(&err);
                                    break;
                                }
                            }
                        }
                    }
                }
                UiAction::CloseDoc => {
                    let active = st_rc.borrow().active_document_index();
                    if confirm_close_index(&st_rc, active) {
                        st_rc.borrow_mut().close_document_at(active);
                        need_full_redraw = true;
                    }
                }
                UiAction::CloseDocumentAt(idx) => {
                    if confirm_close_index(&st_rc, idx) {
                        st_rc.borrow_mut().close_document_at(idx);
                        need_full_redraw = true;
                    }
                }
                UiAction::SwitchDocument(idx) => {
                    if st_rc.borrow_mut().switch_document(idx) {
                        need_full_redraw = true;
                    }
                }
                UiAction::NextDocument => {
                    if st_rc.borrow_mut().next_document() {
                        need_full_redraw = true;
                    }
                }
                UiAction::PrevDocument => {
                    if st_rc.borrow_mut().prev_document() {
                        need_full_redraw = true;
                    }
                }
                UiAction::SetMdiCascade => {
                    st_rc.borrow_mut().set_mdi_mode(MdiMode::Cascaded);
                    need_full_redraw = true;
                }
                UiAction::SetMdiMaximized => {
                    st_rc.borrow_mut().set_mdi_mode(MdiMode::Maximized);
                    need_full_redraw = true;
                }
                UiAction::ToggleDocTabs => {
                    let next = !st_rc.borrow().show_tabs_override();
                    st_rc.borrow_mut().set_show_tabs_override(next);
                    if let Some(mut handles) = chrome_rc.borrow().clone() {
                        handles.sync(&st_rc);
                        handles.apply_bar_visibility(&st_rc);
                    }
                    return;
                }
                UiAction::SaveDoc => {
                    let _ = try_save_current(&st_rc, false);
                    need_redraw = true;
                }
                UiAction::SaveDocAs => {
                    let _ = try_save_current(&st_rc, true);
                    need_redraw = true;
                }
                UiAction::SaveAll => {
                    save_all(&st_rc);
                    need_full_redraw = true;
                }
                UiAction::ToggleSelectMode => {
                    st_rc.borrow_mut().toggle_select_mode();
                    need_redraw = true;
                }
                UiAction::ToggleFullPageZoom => {
                    st_rc.borrow_mut().toggle_full_page_zoom();
                    need_full_redraw = true;
                }
                UiAction::InsertDateText => {
                    st_rc.borrow_mut().insert_date_text();
                    need_redraw = true;
                }
                UiAction::ShowHelpContents => dialogs::show_shortcuts_dialog(),
                UiAction::ShowPrintExportDialog => {
                    st_rc.borrow_mut().finish_layout();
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
                                        Ok(n) => report_output_done(&st_rc, format!(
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
                                        Ok(n) => report_output_done(&st_rc, format!(
                                            "Exported PostScript ({n} bytes)"
                                        )),
                                        Err(e) => dialogs::show_error_dialog(&e),
                                    }
                                    need_redraw = true;
                                }
                            }
                            dialogs::ExportFormatChoice::NativePrinter => {
                                let opts = wp_core::PrintJobOptions {
                                    printer_name: req.printer_name,
                                    copies: req.copies,
                                    collate: req.collate,
                                    duplex: req.duplex,
                                    job_title: base_name.clone(),
                                    payload_format: wp_core::PrintPayloadFormat::PostScript,
                                    export_options: req.options,
                                    dry_run: false,
                                    spool_to_file: req.spool_to_file,
                                };
                                let res = st_rc.borrow().print_active_document(&opts);
                                match res {
                                    Ok(rep) => report_output_done(&st_rc, format!(
                                        "Printed ({} bytes, {})",
                                        rep.payload_bytes,
                                        &rep.payload_sha256[..rep.payload_sha256.len().min(8)]
                                    )),
                                    Err(e) => dialogs::show_error_dialog(&e),
                                }
                                need_redraw = true;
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
                            Ok(n) => report_output_done(&st_rc, format!("Exported PDF ({n} bytes)")),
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
                            Ok(n) => report_output_done(&st_rc, format!("Exported PostScript ({n} bytes)")),
                            Err(e) => dialogs::show_error_dialog(&e),
                        }
                        need_redraw = true;
                    }
                }
                UiAction::ExitApp => {
                    if confirm_exit_all(&st_rc) {
                        st_rc.borrow_mut().close_backups();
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
                UiAction::ToggleToolbar => {
                    let (mut tb, pb, rl, ab) = bar_vis_cb.get();
                    tb = !tb;
                    bar_vis_cb.set((tb, pb, rl, ab));
                    if let Some(mut handles) = chrome_rc.borrow().clone() {
                        handles.apply_bar_visibility(&st_rc);
                        handles.sync(&st_rc);
                    }
                    return;
                }
                UiAction::TogglePropertyBar => {
                    let (tb, mut pb, rl, ab) = bar_vis_cb.get();
                    pb = !pb;
                    bar_vis_cb.set((tb, pb, rl, ab));
                    if let Some(mut handles) = chrome_rc.borrow().clone() {
                        handles.apply_bar_visibility(&st_rc);
                        handles.sync(&st_rc);
                    }
                    return;
                }
                UiAction::ToggleRulerBar => {
                    let (tb, pb, mut rl, ab) = bar_vis_cb.get();
                    rl = !rl;
                    bar_vis_cb.set((tb, pb, rl, ab));
                    if let Some(mut handles) = chrome_rc.borrow().clone() {
                        handles.apply_bar_visibility(&st_rc);
                        handles.sync(&st_rc);
                    }
                    return;
                }
                UiAction::ToggleAppBar => {
                    let (tb, pb, rl, mut ab) = bar_vis_cb.get();
                    ab = !ab;
                    bar_vis_cb.set((tb, pb, rl, ab));
                    if let Some(mut handles) = chrome_rc.borrow().clone() {
                        handles.apply_bar_visibility(&st_rc);
                        handles.sync(&st_rc);
                    }
                    return;
                }
                UiAction::SetPageDirectView => {
                    st_rc.borrow_mut().set_view_mode(ViewMode::PageDirect);
                    need_full_redraw = true;
                }
                UiAction::SetFitPageView => {
                    st_rc.borrow_mut().set_view_mode(ViewMode::FitPage);
                    need_full_redraw = true;
                }
                UiAction::SetDraftView => {
                    st_rc.borrow_mut().set_view_mode(ViewMode::Draft);
                    need_full_redraw = true;
                }
                UiAction::SetTwoPageView => {
                    st_rc.borrow_mut().set_view_mode(ViewMode::TwoPage);
                    need_full_redraw = true;
                }
                UiAction::InsertTabAction(act) => {
                    st_rc.borrow_mut().insert_tab_action(act);
                    need_redraw = true;
                }
                UiAction::InsertHangingIndent => {
                    st_rc.borrow_mut().insert_hanging_indent();
                    need_redraw = true;
                }
                UiAction::InsertSoftHyphen => {
                    st_rc.borrow_mut().insert_soft_hyphen();
                    need_redraw = true;
                }
                UiAction::InsertHardHyphen => {
                    st_rc.borrow_mut().insert_hard_hyphen();
                    need_redraw = true;
                }
                UiAction::InsertHyphSoftReturn => {
                    st_rc.borrow_mut().insert_hyphenation_soft_return();
                    need_redraw = true;
                }
                UiAction::InsertCancelHyph => {
                    st_rc.borrow_mut().insert_cancel_hyphenation();
                    need_redraw = true;
                }
                UiAction::ApplyTabSet(def) => {
                    st_rc.borrow_mut().insert_tab_set(&def);
                    need_redraw = true;
                }
                UiAction::ShowWpCharsDialog => {
                    let st_ins = Rc::clone(&st_rc);
                    let ch_ins = Rc::clone(&chrome_rc);
                    dialogs::show_wp_chars_dialog(Rc::new(move |set, char_num| {
                        st_ins.borrow_mut().insert_wp_char(set, char_num);
                        if let Some(mut handles) = ch_ins.borrow().clone() {
                            handles.sync(&st_ins);
                            handles.canvas.redraw_dirty();
                            handles.ruler_bar.redraw();
                        }
                    }));
                    need_redraw = true;
                }
                UiAction::ShowTabSetDialog => {
                    let current = st_rc.borrow().active_tab_set_at_cursor();
                    if let Some(res) = dialogs::show_tab_set_dialog(&current) {
                        let mut st = st_rc.borrow_mut();
                        st.insert_tab_set(&res.tab_set);
                        if let Some(dc) = res.decimal_char {
                            if dc != '.' {
                                st.insert_decimal_align_char(dc);
                            }
                        }
                        if let Some((lc, sp)) = res.dot_leader {
                            if lc != '.' || sp != 0 {
                                st.insert_dot_leader(lc, sp);
                            }
                        }
                        need_redraw = true;
                    }
                }
                UiAction::ShowHyphenationDialog => {
                    if let Some(res) = dialogs::show_hyphenation_dialog() {
                        let mut st = st_rc.borrow_mut();
                        st.insert_hyphenation(res.enabled);
                        st.insert_hzone(res.left_pct, res.right_pct);
                        need_redraw = true;
                    }
                }
                UiAction::ShowKeepTogetherDialog => {
                    if let Some(res) = dialogs::show_keep_together_dialog() {
                        let mut st = st_rc.borrow_mut();
                        if let Some(wo) = res.widow_orphan {
                            st.insert_widow_orphan(wo);
                        }
                        if let Some(lines) = res.cond_eop_lines {
                            st.insert_cond_eop(lines);
                        }
                        if let Some(bp) = res.block_protect {
                            st.insert_block_protect(bp);
                        }
                        need_redraw = true;
                    }
                }
                UiAction::ShowCenterPageDialog => {
                    if let Some(mode) = dialogs::show_center_page_dialog() {
                        st_rc.borrow_mut().insert_center_page(mode);
                        need_redraw = true;
                    }
                }
                UiAction::ShowAdvanceDialog => {
                    if let Some(res) = dialogs::show_advance_dialog() {
                        st_rc.borrow_mut().insert_advance(res.kind, res.amount_wpu);
                        need_redraw = true;
                    }
                }
                UiAction::ShowDelayCodesDialog => {
                    if let Some(res) = dialogs::show_delay_codes_dialog() {
                        st_rc
                            .borrow_mut()
                            .insert_delay_codes(res.pages, &res.deferred_tokens);
                        need_redraw = true;
                    }
                }
                UiAction::ShowFootnoteDialog => {
                    let res = dialogs::show_footnote_endnote_dialog(wp_core::NoteKind::Footnote);
                    if let Some(res) = created(&st_rc, res, &mut need_redraw) {
                        let mut st = st_rc.borrow_mut();
                        if let Some(opts) = res.footnote_options {
                            st.set_footnote_options(opts);
                        }
                        if let Some(method) = res.method {
                            st.set_note_method(wp_core::NoteKind::Footnote, method);
                        }
                        if let Some(val) = res.set_number {
                            st.set_note_number(wp_core::NoteKind::Footnote, val);
                        }
                        if let Some(body) = res.body_text {
                            st.insert_footnote(&body);
                        }
                        need_redraw = true;
                    }
                }
                UiAction::ShowEndnoteDialog => {
                    let res = dialogs::show_footnote_endnote_dialog(wp_core::NoteKind::Endnote);
                    if let Some(res) = created(&st_rc, res, &mut need_redraw) {
                        let mut st = st_rc.borrow_mut();
                        if let Some(method) = res.method {
                            st.set_note_method(wp_core::NoteKind::Endnote, method);
                        }
                        if let Some(val) = res.set_number {
                            st.set_note_number(wp_core::NoteKind::Endnote, val);
                        }
                        if let Some(body) = res.body_text {
                            st.insert_endnote(&body);
                        }
                        need_redraw = true;
                    }
                }
                UiAction::InsertEndnotePlacement => {
                    st_rc.borrow_mut().insert_endnote_placement(false);
                    need_redraw = true;
                }
                UiAction::ShowWatermarkDialog => {
                    let res = dialogs::show_watermark_dialog();
                    if let Some(res) = created(&st_rc, res, &mut need_redraw) {
                        let mut st = st_rc.borrow_mut();
                        if res.occurrence == wp_core::HeaderFooterOccurrence::Discontinue {
                            st.discontinue_watermark(res.kind);
                        } else {
                            st.insert_watermark(
                                res.kind,
                                res.occurrence,
                                &res.text,
                                Some(res.shading_pct),
                            );
                        }
                        need_redraw = true;
                    }
                }
                UiAction::ShowCommentDialog => {
                    if let Some(dialogs::CommentDialogResult::Save(txt)) =
                        dialogs::show_comment_dialog(None)
                    {
                        st_rc.borrow_mut().insert_comment(&txt);
                        need_redraw = true;
                    }
                }
                UiAction::EditCommentAt(tok_idx) => {
                    let info = {
                        let st = st_rc.borrow();
                        st.document()
                            .comments()
                            .into_iter()
                            .find(|(idx, _, _)| *idx == tok_idx)
                    };
                    if let Some((idx, pid, text)) = info {
                        match dialogs::show_comment_dialog(Some(&text)) {
                            Some(dialogs::CommentDialogResult::Save(new_txt)) => {
                                st_rc.borrow_mut().edit_comment(pid, &new_txt);
                                need_redraw = true;
                            }
                            Some(dialogs::CommentDialogResult::ConvertToText) => {
                                st_rc.borrow_mut().convert_comment_to_text(idx);
                                need_redraw = true;
                            }
                            None => {}
                        }
                    }
                }
                UiAction::ShowBookmarkDialog => {
                    let existing: Vec<String> = st_rc
                        .borrow()
                        .document()
                        .bookmarks()
                        .into_iter()
                        .filter(|(_, _, bm)| !bm.is_quickmark && !bm.is_selected_end)
                        .map(|(_, _, bm)| bm.name)
                        .collect();
                    match dialogs::show_bookmark_dialog(&existing) {
                        Some(dialogs::BookmarkDialogResult::Create(name)) => {
                            st_rc.borrow_mut().insert_bookmark(&name);
                            need_redraw = true;
                        }
                        Some(dialogs::BookmarkDialogResult::GoTo(name)) => {
                            st_rc.borrow_mut().goto_bookmark(&name);
                            need_redraw = true;
                        }
                        Some(dialogs::BookmarkDialogResult::Delete(name)) => {
                            st_rc.borrow_mut().delete_bookmark(&name);
                            need_redraw = true;
                        }
                        None => {}
                    }
                }
                UiAction::SetQuickMark => {
                    st_rc.borrow_mut().set_quickmark();
                    need_redraw = true;
                }
                UiAction::FindQuickMark => {
                    if st_rc.borrow_mut().find_quickmark() {
                        need_redraw = true;
                    }
                }
                UiAction::ShowHyperlinkDialog => {
                    let existing: Vec<String> = st_rc
                        .borrow()
                        .document()
                        .bookmarks()
                        .into_iter()
                        .filter(|(_, _, bm)| !bm.is_quickmark && !bm.is_selected_end)
                        .map(|(_, _, bm)| bm.name)
                        .collect();
                    match dialogs::show_hyperlink_dialog(&existing) {
                        Some(dialogs::HyperlinkDialogResult::Apply { def, label }) => {
                            st_rc.borrow_mut().insert_or_apply_hyperlink(&def, &label);
                            need_redraw = true;
                        }
                        Some(dialogs::HyperlinkDialogResult::Remove) => {
                            st_rc.borrow_mut().remove_hyperlink_at_cursor();
                            need_redraw = true;
                        }
                        None => {}
                    }
                }
                UiAction::FollowHyperlink(hl) => {
                    if hl.target.is_empty() && !hl.bookmark.is_empty() {
                        st_rc.borrow_mut().goto_bookmark(&hl.bookmark);
                        need_redraw = true;
                    } else if hl.target.to_ascii_lowercase().ends_with(".wpd") {
                        let resolved = {
                            let direct = std::path::PathBuf::from(&hl.target);
                            if direct.is_file() {
                                Some(direct)
                            } else {
                                st_rc
                                    .borrow()
                                    .file_path()
                                    .and_then(|p| p.parent())
                                    .map(|d| d.join(&hl.target))
                                    .filter(|p| p.is_file())
                            }
                        };
                        if let Some(p) = resolved {
                            let res = st_rc.borrow_mut().open_wpd_in_new_tab(&p);
                            match res {
                                Ok(_) => {
                                    if !hl.bookmark.is_empty() {
                                        st_rc.borrow_mut().goto_bookmark(&hl.bookmark);
                                    }
                                    need_full_redraw = true;
                                }
                                Err(err) => dialogs::show_error_dialog(&err),
                            }
                        } else {
                            st_rc
                                .borrow_mut()
                                .set_status_message(format!("Hyperlink: {}", hl.target));
                        }
                    } else {
                        let msg = if hl.bookmark.is_empty() {
                            format!("Hyperlink: {}", hl.target)
                        } else {
                            format!("Hyperlink: {}#{}", hl.target, hl.bookmark)
                        };
                        st_rc.borrow_mut().set_status_message(msg);
                    }
                }
                UiAction::ShowOutlineBulletsDialog => {
                    match dialogs::show_outline_bullets_dialog() {
                        Some(dialogs::OutlineBulletsDialogResult::Define(preset)) => {
                            st_rc.borrow_mut().insert_outline_define(preset, None);
                            need_redraw = true;
                        }
                        Some(dialogs::OutlineBulletsDialogResult::InsertItem {
                            level,
                            is_bullet,
                        }) => {
                            let marker = if is_bullet {
                                wp_core::OutlinePreset::bullet_for_level(level).to_string()
                            } else {
                                "1.".to_string()
                            };
                            st_rc
                                .borrow_mut()
                                .insert_outline_item(level, is_bullet, &marker);
                            need_redraw = true;
                        }
                        None => {}
                    }
                }
                UiAction::PromoteOutline => {
                    if st_rc.borrow_mut().promote_outline() {
                        need_redraw = true;
                    }
                }
                UiAction::DemoteOutline => {
                    if st_rc.borrow_mut().demote_outline() {
                        need_redraw = true;
                    }
                }
                UiAction::ShowCounterDialog => match dialogs::show_counter_dialog() {
                    Some(dialogs::CounterDialogResult::Define(def)) => {
                        st_rc.borrow_mut().define_counter(&def);
                        need_redraw = true;
                    }
                    Some(dialogs::CounterDialogResult::Op {
                        name,
                        level,
                        action,
                    }) => {
                        st_rc.borrow_mut().insert_counter_op(&name, level, action);
                        need_redraw = true;
                    }
                    None => {}
                },
                UiAction::ShowMarkTextDialog => {
                    if let Some(res) = dialogs::show_mark_text_dialog() {
                        let mut st = st_rc.borrow_mut();
                        match res {
                            dialogs::MarkTextDialogResult::MarkToc { level } => {
                                st.mark_toc_selection(level);
                            }
                            dialogs::MarkTextDialogResult::MarkIndex {
                                heading,
                                subheading,
                            } => st.insert_index_mark(&heading, &subheading),
                            dialogs::MarkTextDialogResult::MarkToaFull {
                                section,
                                short_form,
                                full_text,
                            } => st.insert_toa_full(&section, &short_form, &full_text),
                            dialogs::MarkTextDialogResult::MarkToaShort { short_form } => {
                                st.insert_toa_short(&short_form);
                            }
                            dialogs::MarkTextDialogResult::CrossRefTarget(name) => {
                                st.insert_cross_ref_target(&name);
                            }
                            dialogs::MarkTextDialogResult::CrossRef { kind, target } => {
                                st.insert_cross_ref(&kind, &target);
                            }
                            dialogs::MarkTextDialogResult::MarkList { name } => {
                                st.mark_list_selection(&name);
                            }
                            dialogs::MarkTextDialogResult::DefList(def) => st.insert_def_list(&def),
                            dialogs::MarkTextDialogResult::DefToc(def) => st.insert_def_toc(&def),
                            dialogs::MarkTextDialogResult::DefIndex(fmt) => {
                                st.insert_def_index(fmt);
                            }
                            dialogs::MarkTextDialogResult::DefToa(def) => st.insert_def_toa(&def),
                        }
                        need_redraw = true;
                    }
                }
                UiAction::RunGenerate => {
                    st_rc.borrow_mut().generate_all();
                    need_full_redraw = true;
                }
                UiAction::ShowMasterDocDialog => {
                    if let Some(res) = dialogs::show_master_doc_dialog() {
                        match res {
                            dialogs::MasterDocDialogResult::InsertLink(path) => {
                                st_rc.borrow_mut().insert_subdoc_link(&path);
                                need_redraw = true;
                            }
                            dialogs::MasterDocDialogResult::Expand => {
                                if let Err(err) = st_rc.borrow_mut().expand_master() {
                                    dialogs::show_error_dialog(&err);
                                } else {
                                    need_full_redraw = true;
                                }
                            }
                            dialogs::MasterDocDialogResult::Condense { save_subdocs } => {
                                let mut options = CondenseOptions { save_subdocs, ..Default::default() };
                                let mut res = st_rc.borrow_mut().condense_master(options);
                                let mut keep = false;
                                let unsaved = res.as_ref().map_or(&[][..], |r| &r.unsaved_paths);
                                if !unsaved.is_empty() {
                                    match dialogs::show_unsaved_subdocuments_dialog(unsaved) {
                                        dialogs::UnsavedSubdocs::Save => options.save_subdocs = true,
                                        dialogs::UnsavedSubdocs::Discard => options.discard_unsaved = true,
                                        dialogs::UnsavedSubdocs::Keep => keep = true,
                                    }
                                    if !keep {
                                        res = st_rc.borrow_mut().condense_master(options);
                                    }
                                }
                                let changed = res.as_ref().map_or(&[][..], |r| &r.changed_paths);
                                if !changed.is_empty()
                                    && dialogs::show_changed_subdocuments_dialog(changed)
                                {
                                    options.overwrite_changed = true;
                                    res = st_rc.borrow_mut().condense_master(options);
                                }
                                match res {
                                    Ok(rep) if !rep.problems.is_empty() && !keep => {
                                        dialogs::show_error_dialog(&format!(
                                            "Subdocument(s) left expanded:\n{}",
                                            rep.problems.join("\n")
                                        ));
                                    }
                                    Ok(_) => {}
                                    Err(err) => dialogs::show_error_dialog(&err),
                                }
                                need_full_redraw = true;
                            }
                        }
                    }
                }
                UiAction::ShowCompareDialog => {
                    if let Some(res) = dialogs::show_document_compare_dialog() {
                        match st_rc
                            .borrow_mut()
                            .compare_with_file(&res.original_path, res.options)
                        {
                            Ok(_) => need_full_redraw = true,
                            Err(err) => dialogs::show_error_dialog(&err),
                        }
                    }
                }
                UiAction::RemoveCompareMarkings(mode) => {
                    st_rc.borrow_mut().remove_compare_markings(mode);
                    need_full_redraw = true;
                }
                UiAction::ToggleShowComments => {
                    st_rc.borrow_mut().toggle_show_comments();
                    need_redraw = true;
                }
                UiAction::ShowInsertImageBoxDialog => {
                    if let Some(res) = dialogs::show_insert_image_box_dialog() {
                        if let Err(err) = st_rc.borrow_mut().insert_image_box(
                            &res.bytes,
                            res.def,
                            res.caption.as_deref(),
                        ) {
                            dialogs::show_error_dialog(&err);
                        } else {
                            need_full_redraw = true;
                        }
                    }
                }
                UiAction::ShowTextBoxDialog => {
                    if let Some(res) = dialogs::show_text_box_dialog() {
                        st_rc.borrow_mut().insert_text_box(
                            &res.body,
                            res.def,
                            res.caption.as_deref(),
                        );
                        need_full_redraw = true;
                    }
                }
                UiAction::InsertGraphicsLine(vertical) => {
                    st_rc.borrow_mut().insert_graphics_line(vertical);
                    need_full_redraw = true;
                }
                UiAction::EditBox(at) => {
                    need_full_redraw |= box_edit::edit_box(&st_rc, at);
                }
                UiAction::DeleteSelectedBox => {
                    st_rc.borrow_mut().delete_selected_box();
                    need_full_redraw = true;
                }
                UiAction::ShowVectorDrawDialog => {
                    let st_p = st_rc.clone();
                    let render_cb = Rc::new(move |d: &wp_core::Document, w: u32, h: u32| {
                        let st = st_p.borrow();
                        dialogs::render_box_preview_rgba(st.renderer(), d, w, h)
                    });
                    if let Some(res) = dialogs::show_vector_draw_dialog(render_cb) {
                        st_rc.borrow_mut().insert_vector_box(
                            &res.scene,
                            res.def,
                            res.caption.as_deref(),
                        );
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowChartDialog => {
                    let table_grid = st_rc.borrow().document().current_table_grid_text();
                    let st_p = st_rc.clone();
                    let render_cb = Rc::new(move |d: &wp_core::Document, w: u32, h: u32| {
                        let st = st_p.borrow();
                        dialogs::render_box_preview_rgba(st.renderer(), d, w, h)
                    });
                    if let Some(res) = dialogs::show_chart_dialog(render_cb, table_grid) {
                        st_rc.borrow_mut().insert_chart_box(
                            &res.chart,
                            res.def,
                            res.caption.as_deref(),
                        );
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowEquationDialog => {
                    let st_p = st_rc.clone();
                    let render_cb = Rc::new(move |d: &wp_core::Document, w: u32, h: u32| {
                        let st = st_p.borrow();
                        dialogs::render_box_preview_rgba(st.renderer(), d, w, h)
                    });
                    if let Some(res) = dialogs::show_equation_dialog(render_cb) {
                        st_rc.borrow_mut().insert_equation_box(
                            &res.source,
                            res.def,
                            res.inline,
                            res.caption.as_deref(),
                        );
                        need_full_redraw = true;
                    }
                }
                UiAction::TableNextCell => {
                    st_rc.borrow_mut().table_next_cell();
                    need_full_redraw = true;
                }
                UiAction::TablePrevCell => {
                    st_rc.borrow_mut().table_prev_cell();
                    need_full_redraw = true;
                }
                UiAction::TableInsertRow => {
                    st_rc.borrow_mut().table_insert_row(false);
                    need_full_redraw = true;
                }
                UiAction::TableDeleteRow => {
                    st_rc.borrow_mut().table_delete_row();
                    need_full_redraw = true;
                }
                UiAction::TableInsertCol => {
                    st_rc.borrow_mut().table_insert_col(false);
                    need_full_redraw = true;
                }
                UiAction::TableDeleteCol => {
                    st_rc.borrow_mut().table_delete_col();
                    need_full_redraw = true;
                }
                UiAction::TableMergeCells => {
                    st_rc.borrow_mut().table_merge_cells();
                    need_full_redraw = true;
                }
                UiAction::TableSplitCell => {
                    st_rc.borrow_mut().table_split_cell(2, 1);
                    need_full_redraw = true;
                }
                UiAction::TableToggleHeaderRow => {
                    st_rc.borrow_mut().table_toggle_header_row();
                    need_full_redraw = true;
                }
                UiAction::ShowTableFormatDialog => {
                    let current = st_rc.borrow_mut().table_formats();
                    if let Some(new) = current.as_ref().and_then(table_dialogs::show_table_format_dialog) {
                        st_rc.borrow_mut().table_set_formats(&new);
                    }
                    need_full_redraw = true;
                }
                UiAction::ShowTableBordersShadingDialog => {
                    if let Some(res) = dialogs::show_table_borders_shading_dialog() {
                        st_rc
                            .borrow_mut()
                            .table_set_borders_shading(res.meta, res.cell_style);
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowTableFormulaDialog => {
                    if let Some(res) = dialogs::show_table_formula_dialog() {
                        st_rc
                            .borrow_mut()
                            .table_set_formula(&res.formula, res.num_format);
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowFloatingCellDialog => {
                    if let Some(res) = dialogs::show_floating_cell_dialog() {
                        st_rc.borrow_mut().insert_floating_cell(
                            &res.name,
                            &res.formula,
                            res.num_format,
                        );
                        need_full_redraw = true;
                    }
                }
                UiAction::RecalculateTables => {
                    st_rc.borrow_mut().recalculate_tables();
                    need_full_redraw = true;
                }
                UiAction::SetZoomPercent(pct) => {
                    st_rc.borrow_mut().set_zoom_percent(pct);
                    need_full_redraw = true;
                }
                UiAction::ResetView => {
                    st_rc.borrow_mut().reset_view();
                    bar_vis_cb.set((true, true, false, true));
                    if let Some(mut handles) = chrome_rc.borrow().clone() {
                        handles.apply_bar_visibility(&st_rc);
                    }
                    need_full_redraw = true;
                }
                UiAction::ToggleTypeover => {
                    st_rc.borrow_mut().toggle_typeover();
                    need_redraw = true;
                }
                UiAction::PrevPage => {
                    if st_rc.borrow_mut().go_to_prev_page() {
                        need_redraw = true;
                    }
                }
                UiAction::NextPage => {
                    if st_rc.borrow_mut().go_to_next_page() {
                        need_redraw = true;
                    }
                }
                UiAction::SetFontFace(family) => {
                    st_rc.borrow_mut().set_font_face_only(&family);
                    need_redraw = true;
                }
                UiAction::SetFontSizePt(pt) => {
                    st_rc.borrow_mut().set_font_size_only(pt);
                    need_redraw = true;
                }
                UiAction::ApplyQuickStyle(name) => {
                    match name.as_str() {
                        "Heading 1" => st_rc.borrow_mut().apply_builtin_heading(1),
                        "Heading 2" => st_rc.borrow_mut().apply_builtin_heading(2),
                        "Heading 3" => st_rc.borrow_mut().apply_builtin_heading(3),
                        "Heading 4" => st_rc.borrow_mut().apply_builtin_heading(4),
                        "Heading 5" => st_rc.borrow_mut().apply_builtin_heading(5),
                        "Normal" => st_rc.borrow_mut().set_status_message("Style: Normal"),
                        other => {
                            let pid = st_rc
                                .borrow()
                                .document()
                                .styles()
                                .into_iter()
                                .find(|s| s.name == other)
                                .map(|s| s.pid);
                            if let Some(pid) = pid {
                                st_rc.borrow_mut().apply_style(pid);
                            }
                        }
                    }
                    need_redraw = true;
                }
                UiAction::SetLeftMarginWpu(wpu) => {
                    st_rc.borrow_mut().set_left_margin_wpu(wpu);
                    need_redraw = true;
                }
                UiAction::SetRightMarginWpu(wpu) => {
                    st_rc.borrow_mut().set_right_margin_wpu(wpu);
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
                    let mut st = st_rc.borrow_mut();
                    let token = st.document().break_token_at_cursor();
                    st.insert_token(token);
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
                UiAction::Highlight => {
                    if !st_rc.borrow_mut().highlight_selection() {
                        dialogs::show_error_dialog("Select the text to highlight first.");
                    }
                    need_redraw = true;
                }
                UiAction::RemoveHighlight => {
                    st_rc.borrow_mut().remove_highlight();
                    need_redraw = true;
                }
                UiAction::ShowHighlightColorDialog => {
                    let current = st_rc.borrow().highlight_color;
                    if let Some(color) = dialogs::show_highlight_color_dialog(current) {
                        st_rc.borrow_mut().highlight_color = color;
                    }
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
                    let def_path = st_rc.borrow().prefs_path.clone().unwrap_or_else(AppState::default_prefs_path);
                    if let Some(next) = dialogs::show_preferences_hub_dialog(&cur, &def_path) {
                        let mut st = st_rc.borrow_mut();
                        st.set_preferences(next);
                        // WP keeps preferences from the moment they are set.
                        let saved = st.save_preferences_file(&def_path);
                        drop(st);
                        if let Err(e) = saved {
                            dialogs::show_error_dialog(&format!("The preferences apply only to this session.\n{e}"));
                        }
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
                    st_rc.borrow_mut().finish_layout();
                    let (cur_pg, total_pg, bookmarks) = {
                        let st = st_rc.borrow();
                        let dl = &st.rendered().document_layout;
                        let bms: Vec<String> = st
                            .document()
                            .bookmarks()
                            .into_iter()
                            .filter(|(_, _, bm)| !bm.is_quickmark && !bm.is_selected_end)
                            .map(|(_, _, bm)| bm.name)
                            .collect();
                        (
                            dl.cursor.map(|c| c.displayed_page_number).unwrap_or(1),
                            dl.page_count(),
                            bms,
                        )
                    };
                    match dialogs::show_go_to_dialog(cur_pg as usize, total_pg, &bookmarks) {
                        Some(dialogs::GoToDialogResult::Page(pg)) => {
                            if st_rc.borrow_mut().go_to_page(pg) {
                                need_redraw = true;
                            }
                        }
                        Some(dialogs::GoToDialogResult::Bookmark(name)) => {
                            if st_rc.borrow_mut().goto_bookmark(&name) {
                                need_redraw = true;
                            }
                        }
                        None => {}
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
                UiAction::SetLineSpacing(sp) => {
                    st_rc.borrow_mut().insert_line_spacing(sp);
                    need_redraw = true;
                }
                UiAction::InsertJustification(just) => {
                    st_rc.borrow_mut().insert_justification(just);
                    need_redraw = true;
                }
                UiAction::ShowMacroPlayDialog => {
                    let dir = st_rc.borrow().preferences().files.macros_dir.clone();
                    if let Some(path) = dialogs::show_macro_play_dialog(&dir) {
                        let res = st_rc.borrow_mut().play_macro_file(&path);
                        report_macro_problems(&st_rc, res.err());
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowMacroRecordDialog => {
                    let recording = st_rc.borrow().is_macro_recording();
                    if recording {
                        finish_macro_recording(&st_rc);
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
                    let (last_path, initial_src, loaded) = {
                        let st = st_rc.borrow();
                        let p = st.last_macro_path().map(|x| x.to_path_buf());
                        let file = p
                            .as_deref()
                            .and_then(|path| std::fs::read(path).ok())
                            .and_then(|b| Some((wp_core::decode_wcm_source(&b).ok()?, b)));
                        match file {
                            Some((src, bytes)) => (p, src, Some(bytes)),
                            None => (p, "Application (A1; \"WordPerfect\"; Default; \"US\")\nType ({Text: \"Hello from macro\"})\n".to_string(), None),
                        }
                    };
                    if let Some(action) =
                        dialogs::show_macro_editor_dialog(&initial_src, last_path.as_deref(), loaded)
                    {
                        match action {
                            dialogs::MacroEditorAction::Play(src) => {
                                let res = st_rc.borrow_mut().play_macro_source(&src);
                                report_macro_problems(&st_rc, res.err());
                                need_full_redraw = true;
                            }
                            dialogs::MacroEditorAction::Saved { path, bytes } => {
                                st_rc.borrow_mut().set_status_message(format!(
                                    "Saved macro {} ({bytes} bytes)",
                                    path.display()
                                ));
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
                    let res = dialogs::show_header_footer_dialog();
                    if let Some(res) = created(&st_rc, res, &mut need_redraw) {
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
                UiAction::ShowNumberValuesDialog => {
                    if let Some(codes) = dialogs::show_number_values_dialog() {
                        st_rc.borrow_mut().change_numbers(&codes);
                        need_redraw = true;
                    }
                }
                UiAction::InsertNumber(kind) => {
                    st_rc.borrow_mut().insert_number(kind);
                    need_redraw = true;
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
                UiAction::SaveDocEncrypted => {
                    if let Some(pw) = dialogs::show_password_dialog(
                        "Save Password-Protected Document",
                        "Enter password to encrypt this .wpd file:",
                    ) {
                        let suggested = st_rc.borrow().save_as_suggestion();
                        if let Some(path) = dialogs::save_file_dialog(suggested.as_deref()) {
                            let res = st_rc.borrow_mut().save_document_file(
                                &path,
                                Some(wp_core::DocumentFormat::WpdEncrypted),
                                Some(&pw),
                            );
                            let _ = finish_save(&st_rc, res);
                            need_redraw = true;
                        }
                    }
                }
                UiAction::ToggleSpellAsYouGo => {
                    st_rc.borrow_mut().toggle_spell_as_you_go();
                    need_full_redraw = true;
                }
                UiAction::SpellReplace {
                    start,
                    end,
                    replacement,
                } => {
                    st_rc
                        .borrow_mut()
                        .spell_replace_span(start, end, &replacement);
                    need_full_redraw = true;
                }
                UiAction::SpellAddWord(w) => {
                    st_rc.borrow_mut().spell_add_word(&w);
                    need_full_redraw = true;
                }
                UiAction::SpellIgnoreWord(w) => {
                    st_rc.borrow_mut().spell_ignore_word(&w);
                    need_full_redraw = true;
                }
                UiAction::ShowSpellCheckerDialog => {
                    loop {
                        let issues = st_rc.borrow().spell_issues();
                        let Some(act) = dialogs::show_spell_checker_dialog(&issues) else {
                            break;
                        };
                        match act {
                            dialogs::SpellDialogAction::Replace {
                                start,
                                end,
                                replacement,
                            } => {
                                st_rc
                                    .borrow_mut()
                                    .spell_replace_span(start, end, &replacement);
                            }
                            dialogs::SpellDialogAction::AddWord(w) => {
                                st_rc.borrow_mut().spell_add_word(&w);
                            }
                            dialogs::SpellDialogAction::IgnoreAll(w) => {
                                st_rc.borrow_mut().spell_ignore_word(&w);
                            }
                            dialogs::SpellDialogAction::LoadHunspell { dic_path, aff_path } => {
                                if let Err(err) = st_rc
                                    .borrow_mut()
                                    .spell_load_hunspell(&dic_path, aff_path.as_deref())
                                {
                                    dialogs::show_error_dialog(&err);
                                }
                            }
                        }
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowQuickCorrectDialog => {
                    loop {
                        let (entries, enabled) = {
                            let st = st_rc.borrow();
                            let qc = st.quick_correct();
                            (qc.entries().clone(), qc.options.enabled)
                        };
                        let Some(res) = dialogs::show_quick_correct_dialog(&entries, enabled)
                        else {
                            break;
                        };
                        match res {
                            dialogs::QuickCorrectDialogResult::Add { from, to } => {
                                st_rc.borrow_mut().quick_correct_mut().add_entry(&from, &to);
                            }
                            dialogs::QuickCorrectDialogResult::Delete(from) => {
                                st_rc.borrow_mut().quick_correct_mut().remove_entry(&from);
                            }
                            dialogs::QuickCorrectDialogResult::ToggleEnabled(en) => {
                                let mut prefs = st_rc.borrow().preferences().clone();
                                prefs.proofing.quick_correct_enabled = en;
                                let mut st = st_rc.borrow_mut();
                                st.set_preferences(prefs);
                                st.quick_correct_mut().options.enabled = en;
                            }
                            dialogs::QuickCorrectDialogResult::RunBatch => {
                                let n = st_rc.borrow_mut().run_quick_correct_batch();
                                st_rc
                                    .borrow_mut()
                                    .set_status_message(format!("QuickCorrect: {n} replacement(s)"));
                                need_full_redraw = true;
                                break;
                            }
                        }
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowThesaurusDialog => {
                    let (span, th) = {
                        let st = st_rc.borrow();
                        (st.current_word_span(), st.thesaurus().clone())
                    };
                    let initial_word = span
                        .as_ref()
                        .map(|(_, _, w)| w.as_str())
                        .unwrap_or("");
                    if let Some(rep) = dialogs::show_thesaurus_dialog(&th, initial_word) {
                        if let Some((start, end, _)) = span {
                            st_rc.borrow_mut().replace_word_span(start, end, &rep);
                        } else {
                            st_rc.borrow_mut().insert_text(&rep);
                        }
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowMailMergeDialog => {
                    let display = st_rc.borrow().document().merge_display();
                    if let Some(res) = dialogs::show_mail_merge_dialog(display) {
                        run_merge_request(&st_rc, res);
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowSubdivideDialog => {
                    let (_, old) = st_rc.borrow().document().sheet_at_cursor();
                    if let Some((cols, rows)) = dialogs::show_subdivide_dialog(old) {
                        st_rc.borrow_mut().subdivide_page(cols, rows);
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowDateDialog => {
                    let format = st_rc.borrow().document().date_format_at_cursor();
                    if let Some(req) = dialogs::show_date_dialog(&format) {
                        st_rc.borrow_mut().insert_date(&req);
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowEnvelopeDialog => {
                    let detected = wp_core::detect_mailing_address(st_rc.borrow().document());
                    if let Some(req) = dialogs::show_envelope_dialog(detected.as_deref()) {
                        st_rc
                            .borrow_mut()
                            .create_envelope(&req.spec, req.append_to_active);
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowLabelsDialog => {
                    let req = dialogs::show_labels_dialog();
                    if let Some(req) = &req {
                        match &req.form {
                            Some(form) if req.new_document => {
                                st_rc.borrow_mut().create_labels_into_new_tab(form, &req.entries);
                            }
                            form => st_rc.borrow_mut().insert_labels(form.as_ref()),
                        }
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowSortDialog => {
                    if let Some(opts) = dialogs::show_sort_dialog() {
                        if let Err(err) = st_rc.borrow_mut().sort_active_document(&opts) {
                            dialogs::show_error_dialog(&err);
                        }
                        need_full_redraw = true;
                    }
                }
                UiAction::SyncChrome => {}
            }

            // Dialogs, menus and toolbars give the keyboard back to the document.
            let refocus = |canvas: &mut DocumentCanvas| {
                if !from_canvas && !canvas.has_focus() {
                    let _ = canvas.take_focus();
                }
            };
            if (typing || moving) && st_rc.borrow().frame_pending() {
                schedule_frame(&st_rc, &chrome_rc);
                let canvas = chrome_rc.borrow().as_ref().map(|h| h.canvas.clone());
                if let Some(mut canvas) = canvas {
                    refocus(&mut canvas);
                }
                return;
            }
            let maybe_handles = chrome_rc.borrow().clone();
            if let Some(mut handles) = maybe_handles {
                handles.sync(&st_rc);
                if need_full_redraw {
                    handles.canvas.redraw();
                    handles.ruler_bar.redraw();
                } else if need_redraw {
                    handles.canvas.redraw_dirty();
                    handles.redraw_ruler(&st_rc);
                }
                refocus(&mut handles.canvas);
                schedule_background(&st_rc, &chrome_rc);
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

    // Classic WP 8.1 22-icon Motif Toolbar with etched vertical separators and QuickTips.
    let mut toolbar = Group::new(0, MENU_H, win_w, TOOLBAR_H, "");
    toolbar.set_frame(FrameType::UpBox);
    toolbar.set_color(Color::from_rgb(MOTIF_BG.0, MOTIF_BG.1, MOTIF_BG.2));
    let ty = MENU_H + 3;
    let th = TOOLBAR_H - 6;
    let mut tx = 4;
    let mut btn_new = make_icon_btn(tx, ty, 24, th, IconId::New, "New Document (Ctrl+N)");
    tx += 26;
    let mut btn_open = make_icon_btn(tx, ty, 24, th, IconId::Open, "Open Document (F4)");
    tx += 26;
    let mut btn_save = make_icon_btn(tx, ty, 24, th, IconId::Save, "Save Document (Ctrl+S)");
    tx += 26;
    let mut btn_print = make_icon_btn(tx, ty, 24, th, IconId::Print, "Print / Export (F5)");
    tx += 28;
    let _div1 = make_vdiv(tx, ty + 1, th - 2);
    tx += 6;
    let mut btn_cut = make_icon_btn(tx, ty, 24, th, IconId::Cut, "Cut (Ctrl+X)");
    tx += 26;
    let mut btn_copy = make_icon_btn(tx, ty, 24, th, IconId::Copy, "Copy (Ctrl+C)");
    tx += 26;
    let mut btn_paste = make_icon_btn(tx, ty, 24, th, IconId::Paste, "Paste (Ctrl+V)");
    tx += 28;
    let _div2 = make_vdiv(tx, ty + 1, th - 2);
    tx += 6;
    let mut btn_undo = make_icon_btn(tx, ty, 24, th, IconId::Undo, "Undo (Ctrl+Z)");
    tx += 26;
    let mut btn_redo = make_icon_btn(tx, ty, 24, th, IconId::Redo, "Redo (Shift+Ctrl+R)");
    tx += 28;
    let _div3 = make_vdiv(tx, ty + 1, th - 2);
    tx += 6;
    let mut btn_find = make_icon_btn(tx, ty, 24, th, IconId::Find, "Find and Replace (Ctrl+F2)");
    tx += 26;
    let mut btn_summary = make_icon_btn(tx, ty, 24, th, IconId::Summary, "Document Summary...");
    tx += 26;
    let mut btn_prefs = make_icon_btn(tx, ty, 24, th, IconId::Preferences, "Preferences...");
    tx += 28;
    let _div4 = make_vdiv(tx, ty + 1, th - 2);
    tx += 6;
    let mut btn_table = make_icon_btn(tx, ty, 24, th, IconId::Table, "Insert Table (F12)");
    tx += 26;
    let mut btn_columns = make_icon_btn(tx, ty, 24, th, IconId::Columns, "Columns...");
    tx += 26;
    let mut btn_hf = make_icon_btn(tx, ty, 24, th, IconId::HeaderFooter, "Header / Footer...");
    tx += 26;
    let mut btn_pgnum = make_icon_btn(tx, ty, 24, th, IconId::PageNumber, "Page Numbering...");
    tx += 28;
    let _div5 = make_vdiv(tx, ty + 1, th - 2);
    tx += 6;
    let mut btn_page_view =
        make_icon_toggle(tx, ty, 24, th, IconId::PageView, "Page View");
    tx += 26;
    let mut btn_fit_view = make_icon_toggle(tx, ty, 24, th, IconId::FitPage, "Fit Page");
    tx += 26;
    let mut btn_ruler =
        make_icon_toggle(tx, ty, 24, th, IconId::Ruler, "Ruler Bar (Alt+Shift+F3)");
    tx += 26;
    let mut btn_reveal =
        make_icon_toggle(tx, ty, 24, th, IconId::RevealCodes, "Reveal Codes (Shift+Ctrl+F3)");
    tx += 28;
    let _div6 = make_vdiv(tx, ty + 1, th - 2);
    tx += 6;
    let mut btn_macro_play =
        make_icon_btn(tx, ty, 24, th, IconId::MacroPlay, "Play Macro (Alt+F10)");
    tx += 26;
    let mut btn_macro_rec = make_icon_toggle(
        tx,
        ty,
        24,
        th,
        IconId::MacroRecord,
        "Record / Stop Macro (Ctrl+F10)",
    );
    toolbar.end();
    root_col.fixed(&toolbar, TOOLBAR_H);

    // Classic WP 8.1 context-sensitive Property Bar.
    let prop_y = MENU_H + TOOLBAR_H;
    let mut propbar = Group::new(0, prop_y, win_w, PROPBAR_H, "");
    propbar.set_frame(FrameType::UpBox);
    propbar.set_color(Color::from_rgb(MOTIF_BG.0, MOTIF_BG.1, MOTIF_BG.2));
    let py = prop_y + 3;
    let ph = PROPBAR_H - 6;
    let mut px = 4;

    let mut ch_font = Choice::new(px, py, 184, ph, "");
    ch_font.set_text_size(11);
    ch_font.visible_focus(false);
    ch_font.set_tooltip("Font Face");
    for fam in PRESET_FONT_FAMILIES {
        ch_font.add_choice(fam);
    }
    ch_font.set_value(0);
    px += 188;

    let mut ch_size = Choice::new(px, py, 54, ph, "");
    ch_size.set_text_size(11);
    ch_size.visible_focus(false);
    ch_size.set_tooltip("Font Size (pt)");
    for sz in PRESET_FONT_SIZES {
        ch_size.add_choice(&sz.to_string());
    }
    ch_size.set_value(4);
    px += 60;

    let mut btn_bold = make_icon_toggle(px, py, 24, ph, IconId::Bold, "Bold (F6)");
    px += 26;
    let mut btn_italic = make_icon_toggle(px, py, 24, ph, IconId::Italic, "Italic (Ctrl+I)");
    px += 26;
    let mut btn_underline =
        make_icon_toggle(px, py, 24, ph, IconId::Underline, "Underline (Ctrl+U)");
    px += 28;
    let _pdiv1 = make_vdiv(px, py + 1, ph - 2);
    px += 6;

    let mut btn_just_left =
        make_icon_toggle(px, py, 24, ph, IconId::AlignLeft, "Left Justification");
    px += 26;
    let mut btn_just_center =
        make_icon_toggle(px, py, 24, ph, IconId::AlignCenter, "Center Justification");
    px += 26;
    let mut btn_just_right =
        make_icon_toggle(px, py, 24, ph, IconId::AlignRight, "Right Justification");
    px += 26;
    let mut btn_just_full =
        make_icon_toggle(px, py, 24, ph, IconId::AlignFull, "Full Justification");
    px += 28;

    let mut ch_spacing = Choice::new(px, py, 54, ph, "");
    ch_spacing.set_text_size(11);
    ch_spacing.visible_focus(false);
    ch_spacing.set_tooltip("Line Spacing");
    for (lbl, _) in PRESET_SPACINGS {
        ch_spacing.add_choice(lbl);
    }
    ch_spacing.set_value(0);
    px += 58;
    let _pdiv2 = make_vdiv(px, py + 1, ph - 2);
    px += 6;

    let mut ch_style = Choice::new(px, py, 112, ph, "");
    ch_style.set_text_size(11);
    ch_style.visible_focus(false);
    ch_style.set_tooltip("QuickStyle");
    for built_in in [
        "Normal",
        "Heading 1",
        "Heading 2",
        "Heading 3",
        "Heading 4",
        "Heading 5",
    ] {
        ch_style.add_choice(built_in);
    }
    ch_style.set_value(0);
    px += 116;
    let _pdiv3 = make_vdiv(px, py + 1, ph - 2);
    px += 6;

    let mut ch_zoom = Choice::new(px, py, 76, ph, "");
    ch_zoom.set_text_size(11);
    ch_zoom.visible_focus(false);
    ch_zoom.set_tooltip("Zoom Level");
    for (lbl, _) in PRESET_ZOOMS {
        ch_zoom.add_choice(lbl);
    }
    ch_zoom.set_value(2);
    px += 80;

    let mut btn_font_dlg =
        make_icon_btn(px, py, 24, ph, IconId::FontDialog, "Font & Color (F9)");
    propbar.end();
    root_col.fixed(&propbar, PROPBAR_H);

    // Optional WP 8.1 horizontal Ruler Bar (hidden by default; Alt+Shift+F3 or --ruler).
    let mut ruler_bar = RulerBar::new(
        0,
        0,
        win_w,
        initial_ruler_h,
        Rc::clone(&shared_state),
        Rc::clone(&dispatch),
    );
    if !opts.show_ruler {
        ruler_bar.hide();
    }
    root_col.fixed(&*ruler_bar, initial_ruler_h);

    // Classic Motif MDI document tab bar (0 px / hidden when only one doc is open).
    let mut doc_tabs = MdiTabBar::new(
        0,
        0,
        win_w,
        initial_tabs_h,
        Rc::clone(&shared_state),
        Rc::clone(&dispatch),
    );
    if !initial_tabs_shown {
        doc_tabs.hide();
    }
    root_col.fixed(&*doc_tabs, initial_tabs_h);

    // MDI workspace container (0 px overhead in Maximized; cascaded child frames in Cascaded).
    let mid_h = opts.canvas_h as i32 + CANVAS_BEZEL_PX * 2;
    let ws_h = mid_h + SCROLL_W;
    let workspace_grp = MdiWorkspace::begin_new(0, 0, win_w, ws_h);

    // Center row: [DocumentCanvas + Vertical Scrollbar w/ Page Up/Down jump buttons]
    let mut mid_row = Flex::new(0, 0, win_w, mid_h, "").row();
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

    let mut vscroll_col = Flex::default().column();
    vscroll_col.set_margin(0);
    vscroll_col.set_pad(0);
    let mut vscroll = Scrollbar::default().with_type(ScrollbarType::Vertical);
    vscroll.set_linesize(24);
    vscroll.visible_focus(false);
    let mut btn_prev_page = Button::default().with_label("@-38|>");
    btn_prev_page.set_frame(FrameType::UpBox);
    btn_prev_page.visible_focus(false);
    btn_prev_page.set_tooltip("Previous Page");
    let mut btn_next_page = Button::default().with_label("@-32|>");
    btn_next_page.set_frame(FrameType::UpBox);
    btn_next_page.visible_focus(false);
    btn_next_page.set_tooltip("Next Page");
    vscroll_col.fixed(&btn_prev_page, SCROLL_W);
    vscroll_col.fixed(&btn_next_page, SCROLL_W);
    vscroll_col.end();

    mid_row.fixed(&vscroll_col, SCROLL_W);
    mid_row.end();

    // Horizontal scrollbar row with bottom-right corner filler.
    let mut hscroll_row = Flex::new(0, mid_h, win_w, SCROLL_W, "").row();
    hscroll_row.set_margin(0);
    hscroll_row.set_pad(0);
    let mut hscroll = Scrollbar::default().with_type(ScrollbarType::Horizontal);
    hscroll.set_linesize(24);
    hscroll.visible_focus(false);
    let mut corner = Frame::default();
    corner.set_frame(FrameType::UpBox);
    hscroll_row.fixed(&corner, SCROLL_W);
    hscroll_row.end();

    let mut workspace = MdiWorkspace::new(
        workspace_grp.clone(),
        mid_row,
        hscroll_row,
        Rc::clone(&shared_state),
        Rc::clone(&dispatch),
    );
    workspace_grp.end();

    // Interactive 4-well Motif Application Bar matching WordPerfect 8.1.
    let mut status_row = Flex::default().row();
    status_row.set_margins(2, 2, 2, 2);
    status_row.set_pad(3);
    let mut status_font = make_app_well("Click to open Font dialog (F9)");
    status_row.fixed(&status_font, 220);

    let mut status_insert =
        make_app_well("Click or press Insert to toggle Insert/Typeover mode");
    status_row.fixed(&status_insert, 74);

    let mut status_mode = make_app_well("Click to toggle Reveal Codes (Shift+Ctrl+F3)");

    let mut status_pos = make_app_well("Click to open Go To dialog (Ctrl+G)");
    status_row.fixed(&status_pos, 195);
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
    add_item(&mut menu, "&File/&Open...", Shortcut::from_key(Key::F4), MenuFlag::Normal, UiAction::OpenDoc);
    add_item(
        &mut menu,
        "&File/&Close",
        accel | Shortcut::from_key(Key::F4),
        MenuFlag::MenuDivider,
        UiAction::CloseDoc,
    );
    add_item(&mut menu, "&File/&Save", accel | 's', MenuFlag::Normal, UiAction::SaveDoc);
    add_item(
        &mut menu,
        "&File/Save &As...",
        Shortcut::from_key(Key::F3),
        MenuFlag::Normal,
        UiAction::SaveDocAs,
    );
    add_item(
        &mut menu,
        "&File/Save Password-&Protected...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::SaveDocEncrypted,
    );
    add_item(
        &mut menu,
        "&File/&Print \\/ Export...",
        Shortcut::from_key(Key::F5),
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
        "&File/&Document/Add Compare &Markings...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowCompareDialog,
    );
    add_item(
        &mut menu,
        "&File/&Document/&Remove Compare Markings (Accept All)",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::RemoveCompareMarkings(wp_core::RemoveMarkingsMode::RemoveRedlineAndStrikeout),
    );
    add_item(
        &mut menu,
        "&File/&Document/Remove &Strikeout Only",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::RemoveCompareMarkings(wp_core::RemoveMarkingsMode::RemoveStrikeoutOnly),
    );
    add_item(
        &mut menu,
        "&File/&Document/Re&ject Compare Changes",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::RemoveCompareMarkings(wp_core::RemoveMarkingsMode::RejectChanges),
    );
    add_item(
        &mut menu,
        "&File/Pre&ferences...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ShowPreferencesDialog,
    );
    add_item(&mut menu, "&File/&Exit", Shortcut::Ctrl | Shortcut::Shift | Shortcut::from_key(Key::F4), MenuFlag::Normal, UiAction::ExitApp);

    add_item(&mut menu, "&Edit/&Undo", accel | 'z', MenuFlag::Normal, UiAction::Undo);
    add_item(&mut menu, "&Edit/&Redo", Shortcut::Ctrl | Shortcut::Shift | 'r', MenuFlag::MenuDivider, UiAction::Redo);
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
        "&View/&Toolbar",
        Shortcut::None,
        MenuFlag::Toggle,
        UiAction::ToggleToolbar,
    );
    add_item(
        &mut menu,
        "&View/Propert&y Bar",
        Shortcut::None,
        MenuFlag::Toggle,
        UiAction::TogglePropertyBar,
    );
    add_item(
        &mut menu,
        "&View/Ruler &Bar",
        Shortcut::Alt | Shortcut::Shift | Shortcut::from_key(Key::F3),
        MenuFlag::Toggle,
        UiAction::ToggleRulerBar,
    );
    add_item(
        &mut menu,
        "&View/&Document Tabs",
        Shortcut::None,
        MenuFlag::Toggle,
        UiAction::ToggleDocTabs,
    );
    add_item(
        &mut menu,
        "&View/&Application Bar",
        Shortcut::None,
        MenuFlag::Toggle | MenuFlag::MenuDivider,
        UiAction::ToggleAppBar,
    );
    add_item(
        &mut menu,
        "&View/&Reveal Codes",
        Shortcut::Ctrl | Shortcut::Shift | Shortcut::from_key(Key::F3),
        MenuFlag::Toggle,
        UiAction::ToggleRevealCodes,
    );
    add_item(
        &mut menu,
        "&View/&Margin Guides",
        Shortcut::None,
        MenuFlag::Toggle,
        UiAction::ToggleMarginGuides,
    );
    add_item(
        &mut menu,
        "&View/Show &Comments",
        Shortcut::None,
        MenuFlag::Toggle | MenuFlag::MenuDivider,
        UiAction::ToggleShowComments,
    );
    add_item(
        &mut menu,
        "&View/&Draft",
        Shortcut::Ctrl | Shortcut::from_key(Key::F5),
        MenuFlag::Radio,
        UiAction::SetDraftView,
    );
    add_item(
        &mut menu,
        "&View/&Page View",
        Shortcut::Ctrl | Shortcut::Shift | Shortcut::from_key(Key::F5),
        MenuFlag::Radio,
        UiAction::SetPageDirectView,
    );
    add_item(
        &mut menu,
        "&View/&Fit Page",
        Shortcut::None,
        MenuFlag::Radio,
        UiAction::SetFitPageView,
    );
    add_item(
        &mut menu,
        "&View/T&wo Page",
        Shortcut::None,
        MenuFlag::Radio | MenuFlag::MenuDivider,
        UiAction::SetTwoPageView,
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
        "&Insert/S&ymbol...",
        accel | 'w',
        MenuFlag::Normal,
        UiAction::ShowWpCharsDialog,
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
        MenuFlag::MenuDivider,
        UiAction::ShowCreateTableDialog,
    );
    add_item(
        &mut menu,
        "&Insert/Foot&note...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowFootnoteDialog,
    );
    add_item(
        &mut menu,
        "&Insert/&Endnote...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowEndnoteDialog,
    );
    add_item(
        &mut menu,
        "&Insert/Endnote &Placement",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::InsertEndnotePlacement,
    );
    add_item(
        &mut menu,
        "&Insert/&Watermark...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowWatermarkDialog,
    );
    add_item(
        &mut menu,
        "&Insert/&Comment...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ShowCommentDialog,
    );
    add_item(
        &mut menu,
        "&Insert/&Bookmark...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowBookmarkDialog,
    );
    add_item(
        &mut menu,
        "&Insert/Set &QuickMark",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::SetQuickMark,
    );
    add_item(
        &mut menu,
        "&Insert/Find Q&uickMark",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::FindQuickMark,
    );
    add_item(
        &mut menu,
        "&Insert/Hyper&link...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ShowHyperlinkDialog,
    );
    add_item(
        &mut menu,
        "&Insert/&Outline \\/ Bullets...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowOutlineBulletsDialog,
    );
    add_item(
        &mut menu,
        "&Insert/Cou&nter...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ShowCounterDialog,
    );
    add_item(
        &mut menu,
        "&Insert/&Graphics/&Image from File...",
        Shortcut::from_key(Key::F11),
        MenuFlag::Normal,
        UiAction::ShowInsertImageBoxDialog,
    );
    add_item(
        &mut menu,
        "&Insert/&Graphics/&Text Box...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowTextBoxDialog,
    );
    add_item(
        &mut menu,
        "&Insert/&Graphics/&Edit Box...",
        Shortcut::Shift | Shortcut::from_key(Key::F11),
        MenuFlag::Normal,
        UiAction::EditBox(None),
    );
    add_item(
        &mut menu,
        "&Insert/&Graphics/&Horizontal Line",
        Shortcut::Ctrl | Key::F11,
        MenuFlag::Normal,
        UiAction::InsertGraphicsLine(false),
    );
    add_item(
        &mut menu,
        "&Insert/&Graphics/&Vertical Line",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::InsertGraphicsLine(true),
    );
    add_item(
        &mut menu,
        "&Insert/&Graphics/&Draw Vector...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowVectorDrawDialog,
    );
    add_item(
        &mut menu,
        "&Insert/&Graphics/&Chart...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowChartDialog,
    );
    add_item(
        &mut menu,
        "&Insert/E&quation...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowEquationDialog,
    );
    add_item(
        &mut menu,
        "&Insert/F&loating Cell...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowFloatingCellDialog,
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
        Shortcut::Ctrl | Shortcut::from_key(Key::F8),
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
        "&Format/&Envelope...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowEnvelopeDialog,
    );
    add_item(
        &mut menu,
        "&Format/&Labels...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowLabelsDialog,
    );
    add_item(
        &mut menu,
        "&Format/S&ubdivide Page...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ShowSubdivideDialog,
    );
    add_item(
        &mut menu,
        "&Insert/Date &Time...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowDateDialog,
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
        "&Format/&Line/Tab &Set...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowTabSetDialog,
    );
    add_item(
        &mut menu,
        "&Format/&Line/&Center",
        Shortcut::Shift | Shortcut::from_key(Key::F7),
        MenuFlag::Normal,
        UiAction::InsertTabAction(wp_core::TabAction::CenterOnMargins {
            dot_leader: false,
        }),
    );
    add_item(
        &mut menu,
        "&Format/&Line/&Flush Right",
        Shortcut::Ctrl | Shortcut::Shift | Shortcut::from_key(Key::F7),
        MenuFlag::MenuDivider,
        UiAction::InsertTabAction(wp_core::TabAction::FlushRight {
            dot_leader: false,
        }),
    );
    add_item(
        &mut menu,
        "&Format/&Line/&Hyphenation...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowHyphenationDialog,
    );
    add_item(
        &mut menu,
        "&Format/&Line/Breakable &Hyphen",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::InsertHardHyphen,
    );
    add_item(
        &mut menu,
        "&Format/&Line/Soft H&yphen",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::InsertSoftHyphen,
    );
    add_item(
        &mut menu,
        "&Format/&Line/Hyphenation Soft &Return",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::InsertHyphSoftReturn,
    );
    add_item(
        &mut menu,
        "&Format/&Line/Cancel Hyphenat&ion",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::InsertCancelHyph,
    );
    add_item(
        &mut menu,
        "&Format/&Paragraph/&Indent",
        Shortcut::from_key(Key::F7),
        MenuFlag::Normal,
        UiAction::InsertTabAction(wp_core::TabAction::LeftIndent),
    );
    add_item(
        &mut menu,
        "&Format/&Paragraph/&Hanging Indent",
        accel | Shortcut::from_key(Key::F7),
        MenuFlag::Normal,
        UiAction::InsertHangingIndent,
    );
    add_item(
        &mut menu,
        "&Format/&Paragraph/&Double Indent",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::InsertTabAction(wp_core::TabAction::DoubleIndent),
    );
    add_item(
        &mut menu,
        "&Format/&Paragraph/&Back Tab",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::InsertTabAction(wp_core::TabAction::BackTab),
    );
    add_item(
        &mut menu,
        "&Format/Pa&ge/&Center...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowCenterPageDialog,
    );
    add_item(
        &mut menu,
        "&Format/Pa&ge/&Delay Codes...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowDelayCodesDialog,
    );
    add_item(
        &mut menu,
        "&Format/&Keep Text Together...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowKeepTogetherDialog,
    );
    add_item(
        &mut menu,
        "&Format/&Typesetting/&Advance...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowAdvanceDialog,
    );
    add_item(
        &mut menu,
        "&Format/&Justification/&Left",
        Shortcut::Ctrl | 'l',
        MenuFlag::Normal,
        UiAction::InsertJustification(wp_core::Justification::Left),
    );
    add_item(
        &mut menu,
        "&Format/&Justification/&Full",
        Shortcut::Ctrl | 'j',
        MenuFlag::Normal,
        UiAction::InsertJustification(wp_core::Justification::Full),
    );
    add_item(
        &mut menu,
        "&Format/&Justification/&Center",
        Shortcut::Ctrl | 'e',
        MenuFlag::Normal,
        UiAction::InsertJustification(wp_core::Justification::Center),
    );
    add_item(
        &mut menu,
        "&Format/&Justification/&Right",
        Shortcut::Ctrl | 'r',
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
        "&Format/Number &Values...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowNumberValuesDialog,
    );
    for (label, kind) in [
        ("&Page Number", InlineNumberKind::PageNumber),
        ("&Secondary Number", InlineNumberKind::Part(PartNumber::SecondaryPage)),
        ("&Chapter Number", InlineNumberKind::Part(PartNumber::Chapter)),
        ("&Volume Number", InlineNumberKind::Part(PartNumber::Volume)),
        ("&Total Pages", InlineNumberKind::TotalPages),
    ] {
        add_item(
            &mut menu,
            &format!("&Format/&Insert Page Number/{label}"),
            Shortcut::None,
            MenuFlag::Normal,
            UiAction::InsertNumber(kind),
        );
    }
    add_item(
        &mut menu,
        "&Format/&Suppress...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ShowSuppressDialog,
    );
    add_item(
        &mut menu,
        "&Format/Ta&ble/Insert &Row",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::TableInsertRow,
    );
    add_item(
        &mut menu,
        "&Format/Ta&ble/Delete Ro&w",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::TableDeleteRow,
    );
    add_item(
        &mut menu,
        "&Format/Ta&ble/Insert &Column",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::TableInsertCol,
    );
    add_item(
        &mut menu,
        "&Format/Ta&ble/Delete Co&lumn",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::TableDeleteCol,
    );
    add_item(
        &mut menu,
        "&Format/Ta&ble/&Merge Cells",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::TableMergeCells,
    );
    add_item(
        &mut menu,
        "&Format/Ta&ble/&Split Cell",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::TableSplitCell,
    );
    add_item(
        &mut menu,
        "&Format/Ta&ble/Toggle &Header Row",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::TableToggleHeaderRow,
    );
    add_item(
        &mut menu,
        "&Format/Ta&ble/F&ormat...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowTableFormatDialog,
    );
    add_item(
        &mut menu,
        "&Format/Ta&ble/&Borders\\/Fill...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowTableBordersShadingDialog,
    );
    add_item(
        &mut menu,
        "&Format/Ta&ble/&Formula...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowTableFormulaDialog,
    );
    add_item(
        &mut menu,
        "&Format/Ta&ble/&Recalculate All",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::RecalculateTables,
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
        accel | 'i',
        MenuFlag::Toggle,
        UiAction::ToggleAttr(Attribute::Italic),
    );
    add_item(
        &mut menu,
        "&Format/&Underline",
        accel | 'u',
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
        "&Tools/&Spell Check...",
        accel | Shortcut::from_key(Key::F1),
        MenuFlag::Normal,
        UiAction::ShowSpellCheckerDialog,
    );
    add_item(
        &mut menu,
        "&Tools/Spell-As-You-&Go",
        Shortcut::None,
        MenuFlag::Toggle,
        UiAction::ToggleSpellAsYouGo,
    );
    add_item(
        &mut menu,
        "&Tools/&Thesaurus...",
        Shortcut::Ctrl | Shortcut::Shift | Shortcut::from_key(Key::F1),
        MenuFlag::Normal,
        UiAction::ShowThesaurusDialog,
    );
    add_item(
        &mut menu,
        "&Tools/&QuickCorrect...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ShowQuickCorrectDialog,
    );
    add_item(
        &mut menu,
        "&Tools/&Merge...",
        Shortcut::Shift | Shortcut::from_key(Key::F9),
        MenuFlag::Normal,
        UiAction::ShowMailMergeDialog,
    );
    add_item(
        &mut menu,
        "&Tools/So&rt...",
        Shortcut::Ctrl | Shortcut::Shift | Shortcut::from_key(Key::F9),
        MenuFlag::MenuDivider,
        UiAction::ShowSortDialog,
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
        "&Tools/Outline &Promote",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::PromoteOutline,
    );
    add_item(
        &mut menu,
        "&Tools/Outline &Demote",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::DemoteOutline,
    );
    for (label, action) in [
        ("&Tools/&Highlight/&On", UiAction::Highlight),
        ("&Tools/&Highlight/&Remove", UiAction::RemoveHighlight),
        ("&Tools/&Highlight/&Color...", UiAction::ShowHighlightColorDialog),
    ] {
        add_item(&mut menu, label, Shortcut::None, MenuFlag::Normal, action);
    }
    add_item(
        &mut menu,
        "&Tools/&Reference \\/ Mark Text...",
        Shortcut::None,
        MenuFlag::Normal,
        UiAction::ShowMarkTextDialog,
    );
    add_item(
        &mut menu,
        "&Tools/&Generate",
        Shortcut::Ctrl | Shortcut::from_key(Key::F9),
        MenuFlag::Normal,
        UiAction::RunGenerate,
    );
    add_item(
        &mut menu,
        "&Tools/Master &Document...",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ShowMasterDocDialog,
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
        "&Window/&Cascade",
        Shortcut::None,
        MenuFlag::Radio,
        UiAction::SetMdiCascade,
    );
    add_item(
        &mut menu,
        "&Window/&Maximize \\/ Tabs",
        Shortcut::None,
        MenuFlag::Radio | MenuFlag::MenuDivider,
        UiAction::SetMdiMaximized,
    );
    add_item(
        &mut menu,
        "&Window/&Next Document",
        accel | Shortcut::from_key(Key::F6),
        MenuFlag::Normal,
        UiAction::NextDocument,
    );
    add_item(
        &mut menu,
        "&Window/&Previous Document",
        accel | Shortcut::Shift | Shortcut::from_key(Key::F6),
        MenuFlag::Normal,
        UiAction::PrevDocument,
    );
    add_item(
        &mut menu,
        "&Window/&Close Document",
        accel | Shortcut::from_key(Key::F4),
        MenuFlag::MenuDivider,
        UiAction::CloseDoc,
    );
    add_item(
        &mut menu,
        "&Window/&Reset Layout",
        Shortcut::None,
        MenuFlag::MenuDivider,
        UiAction::ResetView,
    );

    add_item(
        &mut menu,
        "&Help/&Keyboard Shortcuts...",
        Shortcut::from_key(Key::F1),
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
    bind_btn(&mut btn_undo, UiAction::Undo);
    bind_btn(&mut btn_redo, UiAction::Redo);
    bind_btn(&mut btn_find, UiAction::ShowFindReplaceDialog);
    bind_btn(&mut btn_summary, UiAction::ShowDocumentSummaryDialog);
    bind_btn(&mut btn_prefs, UiAction::ShowPreferencesDialog);
    bind_btn(&mut btn_table, UiAction::ShowCreateTableDialog);
    bind_btn(&mut btn_columns, UiAction::ShowColumnsDialog);
    bind_btn(&mut btn_hf, UiAction::ShowHeaderFooterDialog);
    bind_btn(&mut btn_pgnum, UiAction::ShowPageNumberingDialog);
    bind_toggle(&mut btn_page_view, UiAction::SetPageDirectView);
    bind_toggle(&mut btn_fit_view, UiAction::SetFitPageView);
    bind_toggle(&mut btn_ruler, UiAction::ToggleRulerBar);
    bind_toggle(&mut btn_reveal, UiAction::ToggleRevealCodes);
    bind_btn(&mut btn_macro_play, UiAction::ShowMacroPlayDialog);
    bind_toggle(&mut btn_macro_rec, UiAction::ShowMacroRecordDialog);

    // Wire Property Bar button callbacks.
    bind_toggle(&mut btn_bold, UiAction::ToggleAttr(Attribute::Bold));
    bind_toggle(&mut btn_italic, UiAction::ToggleAttr(Attribute::Italic));
    bind_toggle(&mut btn_underline, UiAction::ToggleAttr(Attribute::Underline));
    bind_toggle(
        &mut btn_just_left,
        UiAction::InsertJustification(Justification::Left),
    );
    bind_toggle(
        &mut btn_just_center,
        UiAction::InsertJustification(Justification::Center),
    );
    bind_toggle(
        &mut btn_just_right,
        UiAction::InsertJustification(Justification::Right),
    );
    bind_toggle(
        &mut btn_just_full,
        UiAction::InsertJustification(Justification::Full),
    );
    bind_btn(&mut btn_font_dlg, UiAction::ShowFontDialog);

    // Wire Property Bar choice callbacks (guarded against programmatic ChromeHandles::sync updates).
    {
        let d = Rc::clone(&dispatch);
        let guard = Rc::clone(&syncing_chrome);
        ch_font.set_callback(move |ch| {
            if guard.get() {
                return;
            }
            if let Some(fam) = ch.choice() {
                d(UiAction::SetFontFace(fam));
            }
        });
    }
    {
        let d = Rc::clone(&dispatch);
        let guard = Rc::clone(&syncing_chrome);
        ch_size.set_callback(move |ch| {
            if guard.get() {
                return;
            }
            let idx = ch.value();
            if let Some(&sz) = usize::try_from(idx).ok().and_then(|i| PRESET_FONT_SIZES.get(i)) {
                d(UiAction::SetFontSizePt(sz as f64));
            }
        });
    }
    {
        let d = Rc::clone(&dispatch);
        let guard = Rc::clone(&syncing_chrome);
        ch_spacing.set_callback(move |ch| {
            if guard.get() {
                return;
            }
            let idx = ch.value();
            if let Some(&(_, sp)) = usize::try_from(idx).ok().and_then(|i| PRESET_SPACINGS.get(i)) {
                d(UiAction::SetLineSpacing(sp));
            }
        });
    }
    {
        let d = Rc::clone(&dispatch);
        let guard = Rc::clone(&syncing_chrome);
        ch_style.set_callback(move |ch| {
            if guard.get() {
                return;
            }
            if let Some(name) = ch.choice() {
                d(UiAction::ApplyQuickStyle(name));
            }
        });
    }
    {
        let d = Rc::clone(&dispatch);
        let guard = Rc::clone(&syncing_chrome);
        ch_zoom.set_callback(move |ch| {
            if guard.get() {
                return;
            }
            let idx = ch.value();
            if let Some(&(_, maybe_pct)) = usize::try_from(idx).ok().and_then(|i| PRESET_ZOOMS.get(i))
            {
                match maybe_pct {
                    Some(pct) => d(UiAction::SetZoomPercent(pct)),
                    None => d(UiAction::SetFitPageView),
                }
            }
        });
    }

    // Wire vertical scrollbar Page Up / Page Down jump buttons & Application Bar wells.
    bind_btn(&mut btn_prev_page, UiAction::PrevPage);
    bind_btn(&mut btn_next_page, UiAction::NextPage);
    bind_btn(&mut status_font, UiAction::ShowFontDialog);
    bind_btn(&mut status_insert, UiAction::ToggleTypeover);
    bind_btn(&mut status_mode, UiAction::ToggleRevealCodes);
    bind_btn(&mut status_pos, UiAction::ShowGoToDialog);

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
        let mut rb = ruler_bar.clone();
        hscroll.set_callback(move |s| {
            let val = s.value().round() as i32;
            if let Ok(mut guard) = st.try_borrow_mut() {
                guard.set_scroll_x(val);
            }
            c.redraw();
            rb.redraw();
        });
    }

    // Store handles for chrome syncing.
    let mut handles = ChromeHandles {
        window: wind.clone(),
        root_col: root_col.clone(),
        menu,
        toolbar,
        propbar,
        ruler_bar,
        doc_tabs,
        workspace: workspace.clone(),
        canvas: canvas.clone(),
        vscroll,
        hscroll,
        btn_prev_page,
        btn_next_page,
        status_row,
        status_font,
        status_insert,
        status_mode,
        status_pos,
        btn_cut,
        btn_copy,
        btn_undo,
        btn_redo,
        btn_page_view,
        btn_fit_view,
        btn_ruler,
        btn_reveal,
        btn_macro_rec,
        ch_font,
        ch_size,
        btn_bold,
        btn_italic,
        btn_underline,
        btn_just_left,
        btn_just_center,
        btn_just_right,
        btn_just_full,
        ch_spacing,
        ch_style,
        ch_zoom,
        bar_vis,
        syncing_chrome,
        last_styles_sig,
        last_window_menu_sig,
        last_tabs_shown,
        last_mdi_mode,
        dispatch: Rc::clone(&dispatch),
    };
    root_col.layout();
    {
        let st = shared_state.borrow();
        workspace.layout_children(&st);
    }
    shared_state.borrow_mut().defer = true;
    handles.sync(&shared_state);
    *chrome_cell.borrow_mut() = Some(handles);
    schedule_background(&shared_state, &chrome_cell);

    // Confirm unsaved changes on window close (ignore Escape).
    {
        let d = Rc::clone(&dispatch);
        wind.set_callback(move |_| {
            if app::event() == Event::Close {
                d(UiAction::ExitApp);
            }
        });
    }

    // Blinking cursor timer (530ms classic interval) — blits only the 1px caret rect.
    {
        let blink_state = Rc::clone(&shared_state);
        let mut blink_canvas = canvas.clone();
        app::add_timeout3(0.53, move |handle| {
            let changed = blink_state
                .try_borrow_mut()
                .map(|mut st| st.tick_cursor_blink())
                .unwrap_or(false);
            if changed {
                blink_canvas.redraw_dirty();
            }
            app::repeat_timeout3(0.53, handle);
        });
    }

    // Timed Backup: a cheap check every few seconds against the interval in the preferences.
    let interactive = opts.smoke_exit_ms.is_none();
    if interactive {
        shared_state
            .borrow_mut()
            .enable_backups(backup::default_recovery_dir());
        let backup_state = Rc::clone(&shared_state);
        let backup_chrome = Rc::clone(&chrome_cell);
        app::add_timeout3(5.0, move |handle| {
            let has_message = backup_state
                .try_borrow_mut()
                .is_ok_and(|mut st| st.tick_timed_backup());
            if has_message {
                let handles = backup_chrome.borrow().clone();
                if let Some(mut h) = handles {
                    h.sync(&backup_state);
                }
            }
            app::repeat_timeout3(5.0, handle);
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
            let ft_ver = st.freetype_version_string();
            println!(
                "{{\"ok\":true,\"mode\":\"smoke\",\"gui_drawn\":{},\"draw_count\":{},\"width\":{},\"height\":{},\"dpi\":{},\"resolved_font\":\"{}\",\"freetype_version\":\"{}\",\"show_reveal_codes\":{},\"rgba_sha256\":\"{}\"}}",
                draws > 0,
                draws,
                fb.width(),
                fb.height(),
                st.config().dpi,
                json_escape(&resolved),
                json_escape(&ft_ver),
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

    if let Some(w) = startup_warning {
        dialogs::show_error_dialog(&w);
    }
    if interactive && offer_leftover_backups(&shared_state) {
        let handles = chrome_cell.borrow().clone();
        if let Some(mut h) = handles {
            h.sync(&shared_state);
            h.apply_bar_visibility(&shared_state);
            h.workspace.layout_children(&shared_state.borrow());
            h.workspace.redraw();
            h.canvas.redraw();
        }
        let _ = canvas.clone().take_focus();
    }

    app.run().expect("FLTK event loop exited with error");
}
