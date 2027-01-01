//! Hybrid FLTK desktop shell for `wordexact`.
//!
//! Uses `fltk-rs` with the classic 1990s Motif-inspired `Base` scheme for window
//! chrome, menus, toolbar, scrollbars, dialogs, and status bar, while blitting
//! `wp-render`'s deterministic pure-Rust RGBA8 pixel buffer onto `DocumentCanvas`
//! via `fltk::draw::draw_image()`.

// A window program on Windows: no console opens beside it (see `console`).
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod backup;
mod block_format;
mod border_forms;
mod box_edit;
mod canvas;
mod console;
mod dialogs;
mod edit_actions;
mod expert;
mod format_actions;
mod format_dialogs;
mod format_forms;
mod help;
mod icons;
mod mdi;
mod menus;
mod note_forms;
mod ruler;
#[cfg(test)]
mod paint_fuzz;
mod part_dialogs;
mod quick_correct;
mod state;
mod table_dialogs;
mod toolbars;
mod windows;
mod wp_dialogs;

use canvas::{DocumentCanvas, UiAction, CANVAS_BEZEL_PX};
use fltk::app;
use fltk::button::{Button, ToggleButton};
use fltk::enums::{Align, Color, Event, Font, FrameType, Shortcut};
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
    Attribute, CondenseOptions, Document, Justification, Token,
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

/// The name the program was started by: packages install it as `wordexact`.
fn program_name() -> String {
    std::env::args_os()
        .next()
        .and_then(|a| Path::new(&a).file_stem().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "wp-gui".into())
}

fn parse_cli_args() -> Result<CliOptions, String> {
    let mut opts = CliOptions::default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        match arg.as_str() {
            "--version" | "-V" => {
                console::attach();
                println!("wordexact {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                console::attach();
                println!(
                    "Usage: {} [OPTIONS] [FILE.wpd ...]\n\n\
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
                       --smoke-dump-canvas <PNG>    Save framebuffer PNG when --smoke-exit-ms fires\n\
                       --version                    Print the version and exit",
                    program_name()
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

/// The document of a start without a file: blank, as in WP.
fn seed_document() -> Document {
    Document::new()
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

type FirstFile = (PathBuf, wp_core::DocumentFormat, state::FileMark, Option<state::DiskStamp>);

fn read_first_file(path: &Path) -> Result<(Document, FirstFile), String> {
    let (bytes, stamp) = state::read_stamped(path)
        .map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    let (mut doc, format) = wp_core::import_document(&bytes, None, Some(path), None)
        .map_err(|e| format!("Failed to parse {}: {e}", path.display()))?;
    wp_core::note_subdocument_files(&mut doc, path.parent().unwrap_or(Path::new("")));
    Ok((doc, (path.to_path_buf(), format, wp_core::content_mark(&bytes), stamp)))
}

struct Startup {
    state: AppState,
    /// To show once the window is open.
    warning: Option<String>,
    /// Files that could not be opened without the window: they need a password, or an error
    /// message that is seen.
    to_ask: Vec<PathBuf>,
}

fn build_initial_state(opts: &CliOptions) -> Result<Startup, String> {
    windows::join();
    // A test option or a macro must not run on without its file.
    let may_ask =
        opts.dump_canvas.is_none() && opts.smoke_exit_ms.is_none() && opts.macro_path.is_none();
    let mut to_ask = Vec::new();
    let renderer = if opts.font_dirs.is_empty() {
        PageRenderer::new()
    } else {
        PageRenderer::with_font_dirs(&opts.font_dirs)
    };
    let mut first_file = None;
    let doc = match opts.file_paths.first() {
        Some(path) => match read_first_file(path) {
            Ok((doc, file)) => {
                first_file = Some(file);
                doc
            }
            Err(_) if may_ask => {
                to_ask.push(path.clone());
                seed_document()
            }
            Err(e) => return Err(e),
        },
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
        guides: wp_render::Guides {
            table: opts.show_margin_guides,
            columns: opts.show_margin_guides,
            header_footer: opts.show_margin_guides,
        },
        show_spell_as_you_go: opts.show_spell_as_you_go,
        show_cursor: !opts.hide_cursor,
        ..RenderConfig::default()
    };
    let mut state = AppState::with_renderer(doc, config, renderer);
    if let Some((path, format, digest, stamp)) = first_file {
        state.set_opened_file(path, format, digest, stamp);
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
            match state.open_document_file(path, true, None) {
                Ok(_) => {}
                Err(_) if may_ask => to_ask.push(path.clone()),
                Err(
                    state::OpenDocError::NeedPassword(msg) | state::OpenDocError::Message(msg),
                ) => return Err(msg),
            }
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
    Ok(Startup { state, warning, to_ask })
}

/// Open a file as File > Open does, asking for a password or showing why it cannot be opened.
/// Tells whether the window shows something new.
fn open_asking(st_rc: &Rc<RefCell<AppState>>, path: &Path) -> bool {
    let replace_empty = st_rc.borrow().is_single_empty_untitled();
    let mut password: Option<String> = None;
    loop {
        let res =
            st_rc.borrow_mut().open_document_file(path, !replace_empty, password.as_deref());
        match res {
            Ok(_) => return true,
            Err(state::OpenDocError::NeedPassword(msg)) => {
                match dialogs::show_password_dialog("Open Password-Protected Document", &msg) {
                    Some(pw) => password = Some(pw),
                    None => return false,
                }
            }
            Err(state::OpenDocError::Message(err)) => {
                dialogs::show_error_dialog(&err);
                return false;
            }
        }
    }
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

/// FLTK finds a menu item only by its path as it was added, `&` marks included.
fn find_menu_item(menu: &MenuBar, path: &str) -> Option<fltk::menu::MenuItem> {
    menu.find_item(&menus::real_path(path))
}

fn set_menu_checked(menu: &mut MenuBar, path: &str, checked: bool) {
    if let Some(mut item) = find_menu_item(menu, path) {
        if checked {
            item.set();
        } else {
            item.clear();
        }
    }
}

fn set_menu_active(menu: &mut MenuBar, path: &str, active: bool) {
    if let Some(mut item) = find_menu_item(menu, path) {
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
    /// The other bars of View > Toolbars.
    more_bars: toolbars::Rows,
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
    let wait = frame_wait(cost, since);
    let (st, chrome) = (Rc::clone(st), Rc::clone(chrome));
    app::add_timeout3(wait, move |_| {
        FRAME.set(false);
        let start = WorkClock::now();
        if st.try_borrow_mut().is_ok_and(|mut s| s.flush_render()) {
            let handles = chrome.borrow().clone();
            if let Some(mut h) = handles {
                h.sync(&st);
                h.canvas.redraw_dirty();
                h.redraw_ruler(&st);
                app::flush();
            }
        }
        LAST_FRAME.set((Some(Instant::now()), start.elapsed_secs()));
        schedule_background(&st, &chrome);
    });
}

/// Seconds to wait before the next frame, `since` seconds after the last one, which took `cost`
/// seconds of work: three times its cost between frames, at least 15 ms and at most 250 ms.
fn frame_wait(cost: f64, since: f64) -> f64 {
    ((cost * 3.0).clamp(0.015, 0.25) - since).max(0.0)
}

/// Measures the work of a frame: the time this thread has run, where the system tells it, and
/// not the time that has passed. A program that is given a tenth of a processor (a container,
/// a busy machine) is stopped for 90 ms now and then; a frame that was stopped once would
/// otherwise count as a slow frame and hold the next one back by a quarter of a second.
struct WorkClock {
    started: Instant,
    ran_ns: Option<u64>,
}

impl WorkClock {
    /// Nanoseconds this thread has run (Linux; the first number of its `schedstat`).
    fn thread_ran_ns() -> Option<u64> {
        let stat = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
        stat.split_whitespace().next()?.parse().ok()
    }

    fn now() -> Self {
        Self { started: Instant::now(), ran_ns: Self::thread_ran_ns() }
    }

    fn elapsed_secs(&self) -> f64 {
        let passed = self.started.elapsed().as_secs_f64();
        match (self.ran_ns, Self::thread_ran_ns()) {
            // Never more than the time that has passed.
            (Some(a), Some(b)) => (b.saturating_sub(a) as f64 / 1e9).min(passed),
            _ => passed,
        }
    }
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
        if self.more_bars.has_table_buttons() {
            let in_table = shared_state.try_borrow().is_ok_and(|st| st.document().is_in_table());
            self.more_bars.sync(in_table);
        }
        if let Ok(st) = shared_state.try_borrow() {
            let (face, size, ..) = st.font_and_layout_at_cursor();
            self.more_bars.show_font(&face, size);
        }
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

        let (_, _, vis_rl, _) = self.bar_vis.get();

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
        let views = shared_state.try_borrow().map_or([true, false, false, true, true], |s| {
            let c = s.config();
            [
                c.show_graphics,
                c.table_gridlines,
                s.document().shows_hidden_text(),
                c.show_highlight,
                s.shadow_cursor(),
            ]
        });
        let (spell_ayg, show_comments, show_symbols) = shared_state.try_borrow().map_or((false, true, false), |s| {
            (s.show_spell_as_you_go(), s.config().show_comments, s.config().show_symbols)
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
                    show_comments,
                    show_symbols,
                    views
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
                "<None>",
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
        set_menu_checked(&mut self.menu, "Tools/Proofread/Off", !spell_ayg);
        set_menu_checked(&mut self.menu, "Tools/Proofread/Spell-As-You-Go", spell_ayg);
        set_menu_checked(&mut self.menu, "View/Ruler", vis_rl);
        set_menu_checked(&mut self.menu, "Window/Document Tabs", tabs_override || tabs_vis);
        set_menu_checked(&mut self.menu, "View/Reveal Codes", show_reveal);
        for (path, on) in ["View/Graphics", "View/Table Gridlines", "View/Hidden Text", "Tools/Highlight/Print\\/Show", "View/Shadow Cursor"]
            .into_iter()
            .zip(views)
        {
            set_menu_checked(&mut self.menu, path, on);
        }
        set_menu_checked(&mut self.menu, "View/Show Comments", show_comments);
        set_menu_checked(&mut self.menu, "View/Show \u{b6}", show_symbols);
        set_menu_checked(
            &mut self.menu,
            "View/Page",
            matches!(view_mode, ViewMode::PageDirect | ViewMode::FitPage),
        );
        set_menu_checked(
            &mut self.menu,
            "View/Draft",
            view_mode == ViewMode::Draft,
        );
        set_menu_checked(&mut self.menu, "View/Web Page", view_mode == ViewMode::WebPage);
        set_menu_checked(
            &mut self.menu,
            "View/Two Pages",
            view_mode == ViewMode::TwoPage,
        );
        set_menu_checked(&mut self.menu, "Window/Cascade", mdi_mode == MdiMode::Cascaded);
        set_menu_checked(
            &mut self.menu,
            "Window/Maximize",
            mdi_mode == MdiMode::Maximized,
        );
        set_menu_active(&mut self.menu, "Window/Next Document", tab_labels.len() > 1);
        set_menu_active(
            &mut self.menu,
            "Window/Previous Document",
            tab_labels.len() > 1,
        );
        // Rebuild dynamic numbered Window/1 <name> document list when labels or active doc change.
        let mut win_sig = tab_labels.clone();
        win_sig.push(format!("#{active_doc_idx}"));
        let docs_changed = *self.last_window_menu_sig.borrow() != win_sig;
        if docs_changed {
            for old_i in 0..self.last_window_menu_sig.borrow().len() {
                if let Some(prev) = self.last_window_menu_sig.borrow().get(old_i) {
                    if !prev.starts_with('#') {
                        let path = format!("&Window/{} {}", old_i + 1, escape_fltk_choice(prev));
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
                    &format!("&Window/{} {}", i + 1, escape_fltk_choice(lbl)),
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
        if tabs_changed || mode_changed || (mdi_mode != MdiMode::Maximized && docs_changed) {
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
        let names = shared_state.try_borrow().map(|st| st.preferences().display.toolbars.clone()).unwrap_or_default();
        let height = self.more_bars.show(&names, &PRESET_FONT_FAMILIES, &PRESET_FONT_SIZES);
        if height > 0 {
            self.more_bars.group.show();
        } else {
            self.more_bars.group.hide();
        }
        self.root_col.fixed(&self.more_bars.group, height);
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
    let target = wp_dialogs::save_file_dialog(suggested.as_deref())?;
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
            console::fatal(&e);
            std::process::exit(2);
        }
    };

    if opts.dump_canvas.is_some() || opts.smoke_exit_ms.is_some() {
        console::attach();
    }
    let startup = match build_initial_state(&opts) {
        Ok(s) => s,
        Err(e) => {
            console::fatal(&e);
            std::process::exit(1);
        }
    };

    let (initial_state, startup_warning, to_ask) = (startup.state, startup.warning, startup.to_ask);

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
            let stepping = action.waits_for_frame();
            if !typing && !stepping {
                st_rc.borrow_mut().flush_render();
            }
            if !typing && !moving {
                // A click on a button, list or check mark changes it, whatever the command does.
                CHROME_SIG.set(String::new());
            }
            // Paste Special waits for the text of the clipboard; any other command ends the wait.
            if !matches!(action, UiAction::PasteText(_) | UiAction::ShowPasteSpecialDialog) {
                st_rc.borrow_mut().forget_unformatted_paste();
            }
            // Select mode (F8): a typed character or Enter extends the selection through the
            // next such character, as in WP.
            if st_rc.borrow().select_mode() {
                let through = match &action {
                    UiAction::InsertText(t) if t.chars().count() == 1 => t.chars().next(),
                    UiAction::InsertHardReturn => Some('\n'),
                    _ => None,
                };
                if let Some(ch) = through {
                    st_rc.borrow_mut().extend_selection_through(ch);
                    if let Some(mut handles) = chrome_rc.borrow().clone() {
                        handles.sync(&st_rc);
                        handles.canvas.redraw();
                    }
                    return;
                }
            }
            if !moving && !matches!(action, UiAction::ToggleSelectMode) {
                st_rc.borrow_mut().end_select_mode();
            }
            let mut need_redraw = false;
            let mut need_full_redraw = false;
            // What editing windows hold goes into their documents before those are saved,
            // printed, left or closed.
            if matches!(
                action,
                UiAction::SaveDoc
                    | UiAction::SaveDocAs
                    | UiAction::SaveAll
                    | UiAction::SaveDocEncrypted
                    | UiAction::ExitApp
                    | UiAction::CloseAll
                    | UiAction::CloseDoc
                    | UiAction::CloseDocumentAt(_)
                    | UiAction::ExportPdf
                    | UiAction::ExportPostScript
                    | UiAction::SwitchDocument(_)
                    | UiAction::NextDocument
                    | UiAction::PrevDocument
                    | UiAction::ShowPrintExportDialog
            ) {
                let problem = st_rc.borrow_mut().store_part_views();
                if let Some(problem) = problem {
                    dialogs::show_error_dialog(&problem);
                }
            }
            // A part is never printed or exported by itself: the document it belongs to is.
            if matches!(
                action,
                UiAction::ExportPdf
                    | UiAction::ExportPostScript
                    | UiAction::ShowPrintExportDialog
                    | UiAction::SaveDocEncrypted
                    | UiAction::SaveAll
                    | UiAction::ExitApp
            ) {
                need_full_redraw |= st_rc.borrow_mut().show_whole_document();
            }
            match action {
                UiAction::CloseDoc if st_rc.borrow().on_page() => {
                    need_full_redraw = st_rc.borrow_mut().leave_part();
                }
                UiAction::NewDoc => {
                    st_rc.borrow_mut().new_document_tab();
                    need_full_redraw = true;
                }
                UiAction::OpenDoc => {
                    let doc_dir = st_rc.borrow().file_path().and_then(Path::parent).map(Path::to_path_buf);
                    if let Some(path) = wp_dialogs::open_file_dialog(doc_dir.as_deref()) {
                        need_full_redraw |= open_asking(&st_rc, &path);
                    }
                }
                UiAction::Edit(edit_actions::EditAction::NewWindow) => {
                    if let Err(e) = windows::open(&st_rc.borrow(), None) {
                        dialogs::show_error_dialog(&e);
                    }
                }
                UiAction::Edit(edit_actions::EditAction::OpenWindow) => {
                    let doc_dir = st_rc.borrow().file_path().and_then(Path::parent).map(Path::to_path_buf);
                    if let Some(path) = wp_dialogs::open_file_dialog(doc_dir.as_deref()) {
                        if let Err(e) = windows::open(&st_rc.borrow(), Some(&path)) {
                            dialogs::show_error_dialog(&e);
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
                UiAction::TileWindows(side_by_side) => {
                    st_rc.borrow_mut().set_mdi_mode(if side_by_side {
                        MdiMode::TiledColumns
                    } else {
                        MdiMode::TiledRows
                    });
                    need_full_redraw = true;
                }
                UiAction::MinimizeAll => {
                    st_rc.borrow_mut().set_mdi_mode(MdiMode::Minimized);
                    need_full_redraw = true;
                }
                UiAction::RestoreDocument(idx) => {
                    st_rc.borrow_mut().restore_document(idx);
                    need_full_redraw = true;
                }
                UiAction::CloseAll => {
                    // Ask about every changed document first; nothing closes if one is cancelled.
                    if confirm_exit_all(&st_rc) {
                        let mut st = st_rc.borrow_mut();
                        while st.document_count() > 1 {
                            st.close_document_at(0);
                        }
                        st.close_document_at(0);
                    }
                    need_full_redraw = true;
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
                UiAction::SaveDoc | UiAction::SaveDocAs if st_rc.borrow().on_page() => {
                    let place = st_rc.borrow_mut().suspend_part();
                    let _ = try_save_current(&st_rc, matches!(action, UiAction::SaveDocAs));
                    if let Some(place) = place {
                        st_rc.borrow_mut().resume_part(place);
                    }
                    need_full_redraw = true;
                }
                UiAction::SaveDoc | UiAction::SaveDocAs if st_rc.borrow().in_part_view() => {
                    // Save in an editing window saves the document it belongs to, as in WP.
                    let (back, parent) = {
                        let st = st_rc.borrow();
                        (st.active_document_index(), st.part_parent_index(st.active_document_index()))
                    };
                    if let Some(parent) = parent {
                        st_rc.borrow_mut().switch_document(parent);
                        let _ = try_save_current(&st_rc, matches!(action, UiAction::SaveDocAs));
                        st_rc.borrow_mut().switch_document(back);
                    }
                    need_full_redraw = true;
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
                UiAction::ShowHelpContents
                | UiAction::SearchHelp
                | UiAction::ShowMacroHelp
                | UiAction::OnlineHelp
                | UiAction::TogglePerfectExpert => {
                    let handles = chrome_rc.borrow().clone();
                    // Afterwards: the end of this function gives the keyboard back to the page,
                    // which would put its window in front.
                    app::add_timeout3(0.0, move |_| match &action {
                        UiAction::SearchHelp => help::search(),
                        UiAction::ShowMacroHelp => help::show(help::MACROS),
                        UiAction::OnlineHelp => help::online_help(),
                        UiAction::TogglePerfectExpert => {
                            if let Some(h) = &handles {
                                expert::toggle(&h.window, Rc::clone(&h.dispatch));
                            }
                        }
                        _ => help::show(help::CONTENTS),
                    });
                }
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
                    if let Some(req) = wp_dialogs::show_print_dialog(cur_pg, total_pg) {
                        let opts = wp_core::PrintJobOptions {
                            printer_name: req.printer_name,
                            copies: req.copies,
                            collate: req.collate,
                            // The dialog decides; left off, the document does.
                            duplex: match req.duplex {
                                wp_core::DuplexMode::Simplex => st_rc.borrow().document().duplex(),
                                chosen => chosen,
                            },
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
                    if let Some(text) = edit_actions::cut_or_copy(&st_rc, true) {
                        app::copy(&text);
                    }
                    need_redraw = true;
                }
                UiAction::Copy => {
                    if let Some(text) = edit_actions::cut_or_copy(&st_rc, false) {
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
                UiAction::SelectSentence => {
                    st_rc.borrow_mut().select_sentence();
                    need_redraw = true;
                }
                UiAction::SelectParagraph => {
                    st_rc.borrow_mut().select_paragraph();
                    need_redraw = true;
                }
                UiAction::SelectPage => {
                    st_rc.borrow_mut().select_page();
                    need_redraw = true;
                }
                UiAction::AppendToClipboard => {
                    if let Some(text) = st_rc.borrow_mut().append_to_clipboard() {
                        app::copy(&text);
                        need_redraw = true;
                    }
                }
                UiAction::ShowPasteSpecialDialog => {
                    if let Some(unformatted) = dialogs::show_paste_special_dialog() {
                        if unformatted {
                            st_rc.borrow_mut().paste_unformatted_next();
                        }
                        let maybe_canvas = chrome_rc.borrow().as_ref().map(|c| c.canvas.clone());
                        if let Some(canvas_w) = maybe_canvas {
                            app::paste_text(&*canvas_w);
                        }
                    }
                    return;
                }
                UiAction::ShowUndoHistoryDialog => {
                    loop {
                        // The dialog runs the event loop: nothing may stay borrowed meanwhile.
                        let (undo, redo) = st_rc.borrow().undo_history();
                        let request = dialogs::show_undo_history_dialog(&undo, &redo);
                        let Some(request) = request else { break };
                        st_rc.borrow_mut().undo_many(request.count, request.redo);
                        if let Some(mut handles) = chrome_rc.borrow().clone() {
                            handles.sync(&st_rc);
                        }
                        let maybe_canvas = chrome_rc.borrow().as_ref().map(|c| c.canvas.clone());
                        if let Some(mut canvas_w) = maybe_canvas {
                            canvas_w.redraw();
                        }
                        app::flush();
                    }
                    need_full_redraw = true;
                }
                UiAction::ShowRepeatDialog => {
                    if let Some(times) = dialogs::show_repeat_dialog() {
                        st_rc.borrow_mut().set_repeat_next(times);
                    }
                    need_redraw = true;
                }
                UiAction::SelectAll => {
                    st_rc.borrow_mut().select_all();
                    need_redraw = true;
                }
                UiAction::ClearSelection => {
                    let stopped = st_rc.borrow_mut().stop_quick_format();
                    need_redraw = st_rc.borrow_mut().clear_selection() || stopped;
                }
                UiAction::ToggleRevealCodes => {
                    st_rc.borrow_mut().toggle_reveal_codes();
                    need_redraw = true;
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
                UiAction::SetWebPageView => {
                    let warns = {
                        let st = st_rc.borrow();
                        st.preferences().display.web_page_warning && !st.document().is_web_page()
                    };
                    match if warns { format_forms::web_page_warning() } else { Some(false) } {
                        Some(no_more) => {
                            let mut st = st_rc.borrow_mut();
                            if no_more {
                                st.stop_web_page_warning();
                            }
                            st.set_view_mode(ViewMode::WebPage);
                        }
                        None => return,
                    }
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
                UiAction::InsertTabOrIndent => {
                    st_rc.borrow_mut().insert_tab_or_indent();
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
                UiAction::Undelete => {
                    use format_dialogs::UndeleteButton as B;
                    let count = st_rc.borrow().undelete_count();
                    if count == 0 {
                        st_rc.borrow_mut().set_status_message("Nothing to undelete");
                    } else {
                        // The deletion stands selected at the cursor while the bar is open.
                        let canvas = chrome_rc.borrow().as_ref().map(|h| h.canvas.clone());
                        let show = |n: usize| {
                            st_rc.borrow_mut().undelete_show(n);
                            if let Some(mut c) = canvas.clone() {
                                c.redraw();
                            }
                        };
                        let shown = Cell::new(0usize);
                        show(0);
                        let closed = format_dialogs::show_undelete_bar(|b| {
                            st_rc.borrow_mut().undelete_hide();
                            let step = if b == B::Next { 1 } else { count - 1 };
                            shown.set((shown.get() + step) % count);
                            show(shown.get());
                        });
                        match closed {
                            B::Restore => st_rc.borrow_mut().undelete_keep(),
                            _ => st_rc.borrow_mut().undelete_hide(),
                        }
                    }
                    need_full_redraw = true;
                }
                UiAction::InsertOutlineItem { bullet } => {
                    st_rc.borrow_mut().insert_outline_item(1, bullet, "");
                    need_redraw = true;
                }
                UiAction::ShowOtherCodesDialog => {
                    use format_dialogs::OtherCode as C;
                    if let Some(code) = format_dialogs::show_other_codes_dialog() {
                        let mut st = st_rc.borrow_mut();
                        match code {
                            C::HardTab(0, false) => st.insert_hard_left_tab(),
                            C::HardTab(kind, dot_leader) => st.insert_tab_action(match kind {
                                0 => wp_core::TabAction::LeftTab { dot_leader },
                                1 => wp_core::TabAction::CenterTab { dot_leader },
                                2 => wp_core::TabAction::RightTab { dot_leader },
                                _ => wp_core::TabAction::DecimalTab { dot_leader },
                            }),
                            C::Hyphen => st.insert_hard_hyphen(),
                            C::HyphenCharacter => st.insert_token(Token::Char('-')),
                            C::SoftHyphen => st.insert_soft_hyphen(),
                            C::HyphenationSoftReturn => st.insert_hyphenation_soft_return(),
                            C::CancelHyphenation => st.insert_cancel_hyphenation(),
                            C::HardSpace => st.insert_token(Token::HardSpace),
                            C::EndAlignment => {
                                st.insert_token(Token::RawSingleByte(wp_core::codes::END_CENTER_ALIGN));
                            }
                            C::ThousandsSeparator(ch) => st.insert_thousands_separator(ch),
                        }
                        need_redraw = true;
                    }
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
                UiAction::ShowFootnoteDialog | UiAction::ShowEndnoteDialog => {
                    // As in WP: the note is made empty and its text typed in the editing window.
                    let mut st = st_rc.borrow_mut();
                    if matches!(action, UiAction::ShowFootnoteDialog) {
                        st.insert_footnote("");
                    } else {
                        st.insert_endnote("");
                    }
                    st.open_part_before_cursor();
                    need_full_redraw = true;
                }
                UiAction::EditNoteDialog(kind) => {
                    let (count, next) = {
                        let st = st_rc.borrow();
                        let notes = st.document().list_notes(Some(kind));
                        let next = notes.iter().position(|n| n.0 >= st.document().cursor());
                        (notes.len(), next.unwrap_or(notes.len().saturating_sub(1)) + 1)
                    };
                    if let Some(number) = part_dialogs::show_edit_note_dialog(kind, next as u16) {
                        let at = {
                            let st = st_rc.borrow();
                            let notes = st.document().list_notes(Some(kind));
                            usize::from(number).checked_sub(1).and_then(|i| notes.get(i).map(|n| n.0))
                        };
                        match at {
                            Some(at) => {
                                st_rc.borrow_mut().open_part_view(at, false);
                                need_full_redraw = true;
                            }
                            None => dialogs::show_error_dialog(&format!(
                                "Note {number} does not exist. The document has {count}."
                            )),
                        }
                    }
                }
                UiAction::InsertEndnotePlacement => {
                    st_rc.borrow_mut().insert_endnote_placement(false);
                    need_redraw = true;
                }
                UiAction::ShowWatermarkDialog => {
                    let names = ["Watermark A", "Watermark B"];
                    if let Some(ans) = part_dialogs::show_select_part_dialog("Watermark", &names, true) {
                        let kind = match ans.which {
                            1 => wp_core::WatermarkKind::WatermarkB,
                            _ => wp_core::WatermarkKind::WatermarkA,
                        };
                        match ans.choice {
                            part_dialogs::PartChoice::Create => {
                                let mut st = st_rc.borrow_mut();
                                st.insert_watermark(kind, ans.occurrence, "", Some(ans.shading_pct));
                                st.open_part_before_cursor();
                            }
                            part_dialogs::PartChoice::Edit => {
                                box_edit::edit_part(&st_rc, box_edit::EditPart::Header(4 + ans.which as u8));
                            }
                            part_dialogs::PartChoice::Discontinue => {
                                st_rc.borrow_mut().discontinue_watermark(kind);
                            }
                        }
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowCommentDialog => {
                    // As in WP: an empty comment, typed in its own window.
                    let mut st = st_rc.borrow_mut();
                    st.insert_comment("");
                    st.open_part_before_cursor();
                    need_full_redraw = true;
                }
                UiAction::EditCommentAt(tok_idx) => {
                    if st_rc.borrow_mut().open_part_view(tok_idx, false) {
                        need_full_redraw = true;
                    }
                }
                UiAction::EditCommentNear | UiAction::ConvertCommentNear => {
                    let found = {
                        let st = st_rc.borrow();
                        let cursor = st.document().cursor();
                        let all = st.document().comments();
                        let before = all.iter().rev().find(|c| c.0 < cursor).map(|c| c.0);
                        before.or(all.first().map(|c| c.0))
                    };
                    match found {
                        None => dialogs::show_error_dialog("The document has no comment."),
                        Some(at) if matches!(action, UiAction::EditCommentNear) => {
                            st_rc.borrow_mut().open_part_view(at, false);
                            need_full_redraw = true;
                        }
                        Some(at) => {
                            st_rc.borrow_mut().convert_comment_to_text(at);
                            need_redraw = true;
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
                UiAction::ToggleShowSymbols => {
                    st_rc.borrow_mut().toggle_show_symbols();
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
                    st_rc.borrow_mut().create_text_box();
                    need_full_redraw = true;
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
                UiAction::InsertFilename(with_path) => {
                    st_rc.borrow_mut().insert_filename(with_path);
                    need_redraw = true;
                }
                UiAction::InsertFile => {
                    let doc_dir = st_rc.borrow().file_path().and_then(Path::parent).map(Path::to_path_buf);
                    if let Some(path) = wp_dialogs::open_file_dialog(doc_dir.as_deref()) {
                        let res = st_rc.borrow_mut().insert_file(&path);
                        if let Err(e) = res {
                            dialogs::show_error_dialog(&e);
                        }
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowLineHeightDialog => {
                    let now = st_rc.borrow().document().line_height_at_cursor();
                    if let Some(height) = dialogs::show_line_height_dialog(now) {
                        st_rc.borrow_mut().set_line_height(height);
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowForcePageDialog => {
                    if let Some(Some(force)) = dialogs::show_force_page_dialog() {
                        st_rc.borrow_mut().insert_force_page(force);
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowMakeItFitDialog => {
                    st_rc.borrow_mut().finish_layout();
                    let pages = st_rc.borrow().rendered().document_layout.page_count();
                    if let Some((desired, items)) = format_dialogs::show_make_it_fit_dialog(pages) {
                        let res = st_rc.borrow_mut().make_it_fit(desired, &items);
                        if let Err(msg) = res {
                            dialogs::show_error_dialog(&msg);
                        }
                        need_full_redraw = true;
                    }
                }
                UiAction::Edit(action) => need_full_redraw |= edit_actions::run(action, &st_rc),
                UiAction::Format(action) => need_full_redraw |= format_actions::run(action, &st_rc),
                UiAction::ShowParagraphFormatDialog => {
                    let now = st_rc.borrow().document().paragraph_format_at_cursor();
                    if let Some(spec) = dialogs::show_paragraph_format_dialog(&now) {
                        st_rc.borrow_mut().set_paragraph_format(&spec);
                        need_full_redraw = true;
                    }
                }
                UiAction::ShowZoomDialog => {
                    let now = st_rc.borrow().zoom_choice();
                    if let Some(choice) = dialogs::show_zoom_dialog(now) {
                        st_rc.borrow_mut().apply_zoom_choice(choice);
                        need_full_redraw = true;
                    }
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
                        "<None>" => st_rc.borrow_mut().set_status_message("Style: <None>"),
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
                    edit_actions::delete(&st_rc, false);
                    need_redraw = true;
                }
                UiAction::DeleteForward => {
                    edit_actions::delete(&st_rc, true);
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
                    let _ = resolved;
                    let faces = st_rc.borrow().font_faces();
                    let hidden = st_rc.borrow().in_hidden_text();
                    if let Some(res) = wp_dialogs::show_font_dialog_with(&faces, &family, size_50pt, &active_attrs, Some(hidden)) {
                        if res.hidden != hidden {
                            st_rc.borrow_mut().toggle_hidden_text();
                        }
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
                    let names = ["Header A", "Header B", "Footer A", "Footer B"];
                    if let Some(ans) = part_dialogs::show_select_part_dialog("Headers/Footers", &names, false) {
                        let kind = match ans.which {
                            1 => wp_core::HeaderFooterKind::HeaderB,
                            2 => wp_core::HeaderFooterKind::FooterA,
                            3 => wp_core::HeaderFooterKind::FooterB,
                            _ => wp_core::HeaderFooterKind::HeaderA,
                        };
                        match ans.choice {
                            part_dialogs::PartChoice::Create => {
                                let mut st = st_rc.borrow_mut();
                                st.insert_header_footer(kind, ans.occurrence, "");
                                st.open_part_before_cursor();
                            }
                            part_dialogs::PartChoice::Edit => {
                                box_edit::edit_part(&st_rc, box_edit::EditPart::Header(ans.which as u8));
                            }
                            part_dialogs::PartChoice::Discontinue => {
                                st_rc.borrow_mut().discontinue_header_footer(kind);
                            }
                        }
                        need_full_redraw = true;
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
                UiAction::ShowAboutDialog => dialogs::show_about_dialog(),
                UiAction::SaveDocEncrypted => {
                    if let Some(pw) = dialogs::show_password_dialog(
                        "Save Password-Protected Document",
                        "Enter password to encrypt this .wpd file:",
                    ) {
                        let suggested = st_rc.borrow().save_as_suggestion();
                        if let Some(path) = wp_dialogs::save_file_dialog(suggested.as_deref()) {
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
                UiAction::SetSpellAsYouGo(on) => {
                    let now = st_rc.borrow().preferences().proofing.spell_as_you_go;
                    if now != on {
                        st_rc.borrow_mut().toggle_spell_as_you_go();
                    }
                    need_full_redraw = true;
                }
                UiAction::ShowToolbarsDialog => {
                    let (tb, pb, rl, ab) = bar_vis_cb.get();
                    let shown = st_rc.borrow().preferences().display.toolbars.clone();
                    let mut bars = vec![("Property Bar", pb), ("Application Bar", ab), ("WordPerfect 8", tb)];
                    bars.extend(toolbars::BARS.iter().map(|b| (b.name, shown.iter().any(|n| n == b.name))));
                    if let Some(on) = dialogs::show_toolbars_dialog(&bars) {
                        bar_vis_cb.set((on[2], on[0], rl, on[1]));
                        let names = toolbars::BARS.iter().zip(&on[3..]).filter(|(_, &on)| on).map(|(b, _)| b.name.to_string());
                        st_rc.borrow_mut().set_toolbars(names.collect());
                        if let Some(mut handles) = chrome_rc.borrow().clone() {
                            handles.apply_bar_visibility(&st_rc);
                            handles.sync(&st_rc);
                        }
                    }
                    return;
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
                    let (entries, options) = {
                        let st = st_rc.borrow();
                        (st.quick_correct().entries().clone(), st.preferences().proofing.quick_correct_options())
                    };
                    if let Some(new) = quick_correct::show(&entries, &options) {
                        let mut st = st_rc.borrow_mut();
                        st.set_quick_correct(&entries, &new);
                        if new.check_document {
                            let n = st.run_quick_correct_batch();
                            st.set_status_message(format!("QuickCorrect: {n} replacement(s)"));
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
    // Edit > Repeat Next Action holds for commands from menus and buttons too.
    let dispatch: Rc<dyn Fn(UiAction)> = {
        let st_rc = Rc::clone(&shared_state);
        Rc::new(move |action: UiAction| {
            let times = st_rc.try_borrow_mut().map_or(1, |mut st| st.take_repeat_for(&action));
            if let UiAction::PasteText(text) = &action {
                windows::fetch_clipboard(&mut st_rc.borrow_mut(), text);
            }
            for _ in 1..times {
                dispatch(action.clone());
            }
            let copies = matches!(action, UiAction::Copy | UiAction::Cut | UiAction::AppendToClipboard);
            dispatch(action);
            if copies {
                windows::share_clipboard(&st_rc.borrow());
            }
        })
    };

    let mut wind = DoubleWindow::default()
        .with_size(win_w, win_h)
        .with_label(&shared_state.borrow().window_title());
    wind.make_resizable(true);
    wind.size_range(520, 360, 0, 0);
    // The desktop finds the menu entry of a window, and its icon, by this name.
    wind.set_xclass("wordexact");
    wind.set_icon(icons::program_icon());

    let mut root_col = Flex::default_fill().column();
    root_col.set_margin(0);
    root_col.set_pad(0);

    // One bar to the eye: File to Window on the left, Help at the right edge as in WP.
    let mut menu_row = Flex::default().row();
    menu_row.set_frame(FrameType::UpBox);
    menu_row.set_margins(2, 2, 2, 2);
    menu_row.set_pad(0);
    let mut menu = MenuBar::default();
    menu.set_frame(FrameType::FlatBox);
    menu.set_text_size(12);
    let mut help_menu = MenuBar::default();
    help_menu.set_frame(FrameType::FlatBox);
    help_menu.set_text_size(12);
    menu_row.fixed(&help_menu, 44);
    menu_row.end();
    root_col.fixed(&menu_row, MENU_H);

    // The toolbar in the order of WP 8.1's own (docs/re/30-menu-inventory.md): New to Redo without
    // a gap, the drawing buttons, Columns and Table, Spell Check and Zoom. WP's QuickFormat, Draw
    // object, Web view and PerfectExpert buttons have no command here yet. The buttons after the
    // wide gap are wordexact's own.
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
    tx += 26;
    let mut btn_cut = make_icon_btn(tx, ty, 24, th, IconId::Cut, "Cut (Ctrl+X)");
    tx += 26;
    let mut btn_copy = make_icon_btn(tx, ty, 24, th, IconId::Copy, "Copy (Ctrl+C)");
    tx += 26;
    let mut btn_paste = make_icon_btn(tx, ty, 24, th, IconId::Paste, "Paste (Ctrl+V)");
    tx += 26;
    let mut btn_undo = make_icon_btn(tx, ty, 24, th, IconId::Undo, "Undo (Ctrl+Z)");
    tx += 26;
    let mut btn_redo = make_icon_btn(tx, ty, 24, th, IconId::Redo, "Redo (Shift+Ctrl+R)");
    tx += 28;
    let _div1 = make_vdiv(tx, ty + 1, th - 2);
    tx += 6;
    let mut btn_draw = make_icon_btn(tx, ty, 24, th, IconId::DrawPicture, "Draw Picture");
    tx += 26;
    let mut btn_image =
        make_icon_btn(tx, ty, 24, th, IconId::Image, "Image from File (F11)");
    tx += 26;
    let mut btn_text_box =
        make_icon_btn(tx, ty, 24, th, IconId::TextBox, "Text Box (Alt+F11)");
    tx += 26;
    let mut btn_highlight = make_icon_btn(tx, ty, 24, th, IconId::Highlight, "Highlight");
    tx += 28;
    let _div2 = make_vdiv(tx, ty + 1, th - 2);
    tx += 6;
    let mut btn_columns = make_icon_btn(tx, ty, 24, th, IconId::Columns, "Columns...");
    tx += 26;
    let mut btn_table = make_icon_btn(tx, ty, 24, th, IconId::Table, "Insert Table (F12)");
    tx += 28;
    let _div3 = make_vdiv(tx, ty + 1, th - 2);
    tx += 6;
    let mut btn_spell =
        make_icon_btn(tx, ty, 24, th, IconId::SpellCheck, "Spell Check (Ctrl+F1)");
    tx += 26;
    let mut btn_zoom = make_icon_btn(tx, ty, 24, th, IconId::Zoom, "Zoom...");
    tx += 28;
    let _div4 = make_vdiv(tx, ty + 1, th - 2);
    tx += 18;
    // wordexact's own buttons.
    let mut btn_find = make_icon_btn(tx, ty, 24, th, IconId::Find, "Find and Replace (Ctrl+F2)");
    tx += 26;
    let mut btn_summary = make_icon_btn(tx, ty, 24, th, IconId::Summary, "Document Summary...");
    tx += 26;
    let mut btn_prefs = make_icon_btn(tx, ty, 24, th, IconId::Preferences, "Preferences...");
    tx += 26;
    let mut btn_hf = make_icon_btn(tx, ty, 24, th, IconId::HeaderFooter, "Header / Footer...");
    tx += 26;
    let mut btn_pgnum = make_icon_btn(tx, ty, 24, th, IconId::PageNumber, "Page Numbering...");
    tx += 28;
    let _div5 = make_vdiv(tx, ty + 1, th - 2);
    tx += 6;
    let mut btn_page_view =
        make_icon_toggle(tx, ty, 24, th, IconId::PageView, "Page View (Shift+Ctrl+F5)");
    tx += 26;
    let mut btn_fit_view =
        make_icon_toggle(tx, ty, 24, th, IconId::FitPage, "Full Page (Shift+F5)");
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
        make_icon_btn(tx, ty, 24, th, IconId::MacroPlay, "Play Macro (Shift+Ctrl+F10)");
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
    let more_bars = toolbars::Rows::new(0, MENU_H + TOOLBAR_H, win_w, Rc::clone(&dispatch));
    root_col.fixed(&more_bars.group, 0);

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

    // As in WP's property bar the style box follows the justification buttons, and the font
    // colour and Symbols buttons follow it. WP shows "<None>" where no style is in force.
    let mut ch_style = Choice::new(px, py, 112, ph, "");
    ch_style.set_text_size(11);
    ch_style.visible_focus(false);
    ch_style.set_tooltip("Styles");
    for built_in in [
        "<None>",
        "Heading 1",
        "Heading 2",
        "Heading 3",
        "Heading 4",
        "Heading 5",
    ] {
        ch_style.add_choice(&escape_fltk_choice(built_in));
    }
    ch_style.set_value(0);
    px += 116;
    let _pdiv2 = make_vdiv(px, py + 1, ph - 2);
    px += 6;

    let mut btn_font_dlg =
        make_icon_btn(px, py, 24, ph, IconId::FontDialog, "Font & Color (F9)");
    px += 26;
    let mut btn_symbols = make_icon_btn(px, py, 24, ph, IconId::Symbols, "Symbols (Ctrl+W)");
    px += 28;
    let _pdiv3 = make_vdiv(px, py + 1, ph - 2);
    px += 18;

    // wordexact's own: WP has these two in dialogs only.
    let mut ch_spacing = Choice::new(px, py, 54, ph, "");
    ch_spacing.set_text_size(11);
    ch_spacing.visible_focus(false);
    ch_spacing.set_tooltip("Line Spacing");
    for (lbl, _) in PRESET_SPACINGS {
        ch_spacing.add_choice(lbl);
    }
    ch_spacing.set_value(0);
    px += 58;

    let mut ch_zoom = Choice::new(px, py, 76, ph, "");
    ch_zoom.set_text_size(11);
    ch_zoom.visible_focus(false);
    ch_zoom.set_tooltip("Zoom Level");
    for (lbl, _) in PRESET_ZOOMS {
        ch_zoom.add_choice(lbl);
    }
    ch_zoom.set_value(2);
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

    // The application bar in WP 8.1's order: the mode ("Insert"), then the position
    // (`Pg 1 Ln 1" Pos 1"`). The message well and the font well after them are wordexact's own;
    // WP has two buttons (shadow cursor, printer) in front that have no counterpart here.
    let mut status_row = Flex::default().row();
    status_row.set_margins(2, 2, 2, 2);
    status_row.set_pad(3);
    let mut status_insert =
        make_app_well("Click or press Insert to toggle Insert/Typeover mode");
    status_row.fixed(&status_insert, 74);

    let mut status_pos = make_app_well("Click to open Go To dialog (Ctrl+G)");
    status_row.fixed(&status_pos, 195);

    let mut status_mode = make_app_well("Click to toggle Reveal Codes (Shift+Ctrl+F3)");

    let mut status_font = make_app_well("Click to open Font dialog (F9)");
    status_row.fixed(&status_font, 220);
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

    for entry in menus::menu_entries() {
        let bar = if entry.path.starts_with("&Help/") {
            &mut help_menu
        } else {
            &mut menu
        };
        // The Ctrl of WP's menus is the Command key on a Mac.
        let key = if accel != Shortcut::Ctrl && entry.key.contains(Shortcut::Ctrl) {
            (entry.key ^ Shortcut::Ctrl) | accel
        } else {
            entry.key
        };
        add_item(bar, entry.path, key, entry.flags, entry.action);
    }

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
    bind_btn(&mut btn_draw, UiAction::ShowVectorDrawDialog);
    bind_btn(&mut btn_image, UiAction::ShowInsertImageBoxDialog);
    bind_btn(&mut btn_text_box, UiAction::ShowTextBoxDialog);
    bind_btn(&mut btn_highlight, UiAction::Highlight);
    bind_btn(&mut btn_spell, UiAction::ShowSpellCheckerDialog);
    bind_btn(&mut btn_zoom, UiAction::ShowZoomDialog);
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
    bind_btn(&mut btn_symbols, UiAction::ShowWpCharsDialog);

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
            // The canvas moves the rows it shows and is sent only the strip that comes in.
            c.redraw_dirty();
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
        more_bars,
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
                "{{\"ok\":true,\"mode\":\"smoke\",\"gui_drawn\":{},\"draw_count\":{},\"frames_moved\":{},\"width\":{},\"height\":{},\"dpi\":{},\"resolved_font\":\"{}\",\"freetype_version\":\"{}\",\"show_reveal_codes\":{},\"rgba_sha256\":\"{}\"}}",
                draws > 0,
                draws,
                canvas::FRAMES_MOVED_IN_WINDOW.load(std::sync::atomic::Ordering::Relaxed),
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

    help::watch_for_f1();
    if let Some(w) = startup_warning {
        dialogs::show_error_dialog(&w);
    }
    let mut opened = false;
    for path in &to_ask {
        opened |= open_asking(&shared_state, path);
    }
    let more_bars = !shared_state.borrow().preferences().display.toolbars.is_empty();
    if (interactive && offer_leftover_backups(&shared_state)) || opened || more_bars {
        let handles = chrome_cell.borrow().clone();
        if let Some(mut h) = handles {
            h.apply_bar_visibility(&shared_state);
            h.sync(&shared_state);
            h.workspace.layout_children(&shared_state.borrow());
            h.workspace.redraw();
            h.canvas.redraw();
        }
        let _ = canvas.clone().take_focus();
    }

    app.run().expect("FLTK event loop exited with error");
    windows::leave();
}

#[cfg(test)]
mod frame_tests {
    use super::{frame_wait, WorkClock};

    #[test]
    fn frames_keep_three_times_their_cost_apart() {
        assert_eq!(frame_wait(0.001, 0.0), 0.015);
        assert_eq!(frame_wait(0.001, 0.020), 0.0);
        assert!((frame_wait(0.020, 0.010) - 0.050).abs() < 1e-9);
        assert_eq!(frame_wait(2.0, 0.0), 0.25);
    }

    /// A frame during which the program was stopped is not a slow frame: the time it waited
    /// is not work. (Where the system does not tell the two apart, the time that passed counts.)
    #[test]
    fn a_frame_costs_the_time_the_program_ran() {
        let clock = WorkClock::now();
        std::thread::sleep(std::time::Duration::from_millis(120));
        let cost = clock.elapsed_secs();
        if WorkClock::thread_ran_ns().is_some() {
            assert!(cost < 0.06, "{cost} s for a frame that slept");
            assert_eq!(frame_wait(cost, 0.12), 0.0);
        } else {
            // A sleep may end a little early by the clock that measures it (Windows).
            assert!(cost >= 0.1, "{cost} s for a frame that slept 0.12 s");
        }
        // Work counts.
        let clock = WorkClock::now();
        let mut sum = 0u64;
        let spin = std::time::Instant::now();
        while spin.elapsed().as_millis() < 30 {
            sum = sum.wrapping_mul(31).wrapping_add(7);
        }
        assert!(sum != 1 && clock.elapsed_secs() > 0.001, "{}", clock.elapsed_secs());
    }
}
