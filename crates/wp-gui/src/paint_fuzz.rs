//! What the window shows after random keys must be a complete layout painted from scratch, and
//! the parts sent to the window must add up to that picture.
//!
//! `PAINT_DOCS` names other directories of documents, `PAINT_ROUNDS` sets the steps per document,
//! `PAINT_FIRST_SEED` and `PAINT_SEEDS` choose the random sequences, `PAINT_FONTS` a font folder.
//! `PAINT_SYMBOLS` turns View > Show ¶ on, so that its marks are compared too.
use crate::state::AppState;
use std::path::PathBuf;
use wp_core::Token;
use wp_render::{PageRenderer, RenderConfig, ViewMode};

type Step = fn(&mut AppState, &mut Rng) -> &'static str;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn setting(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn step(st: &mut AppState, r: &mut Rng) -> &'static str {
    let (w, h) = (
        st.framebuffer().width() as usize,
        st.framebuffer().height() as usize,
    );
    let op = r.below(25);
    // The window draws what was typed before it obeys any other key, except the moves of the
    // caret that wait for the frame (`UiAction::waits_for_frame`).
    if op > 9 && !matches!(op, 10 | 11 | 12 | 18 | 24) {
        st.flush_render();
    }
    match op {
        0..=5 => {
            for _ in 0..=r.below(9) {
                st.insert_text(["a", " ", "e", "quick ", ". Mispeled wrd "][r.below(5)]);
            }
            // A held key: the moves that follow typed text are drawn in the same frame.
            match r.below(12) {
                0 => (0..3).for_each(|_| st.move_down(false)),
                1 => (0..2).for_each(|_| st.move_page_up(false)),
                2 => (0..2).for_each(|_| st.move_page_down(false)),
                _ => {}
            }
            "text"
        }
        6 => {
            st.insert_token(Token::HardReturn);
            "return"
        }
        7 => {
            st.delete_backward();
            "backspace"
        }
        8 => {
            st.delete_forward();
            "delete"
        }
        9 => {
            st.insert_token(Token::HardPage);
            "page break"
        }
        10 => {
            st.move_down(r.below(3) == 0);
            "down"
        }
        11 => {
            st.move_up(false);
            "up"
        }
        12 => {
            st.move_page_down(false);
            "page down"
        }
        13 | 14 => {
            st.scroll_by(0, r.below(900) as i32 - 300);
            "scroll"
        }
        15 => {
            st.click_at(r.below(w) as i32, r.below(h) as i32, 1, r.below(4) == 0);
            "click"
        }
        16 => {
            st.toggle_reveal_codes();
            "Reveal Codes"
        }
        17 => {
            st.undo();
            "undo"
        }
        18 => {
            st.move_doc_end(false);
            "end"
        }
        19 => {
            st.go_to_next_page();
            "next page"
        }
        20 => {
            st.go_to_prev_page();
            "previous page"
        }
        21 => {
            st.toggle_spell_as_you_go();
            "spelling"
        }
        22 => {
            let modes = [
                ViewMode::PageDirect,
                ViewMode::Draft,
                ViewMode::TwoPage,
                ViewMode::PageDirect,
            ];
            st.set_view_mode(modes[r.below(4)]);
            "view"
        }
        24 => {
            st.move_page_up(false);
            "page up"
        }
        _ => {
            st.layout_step(r.below(7));
            "background"
        }
    }
}

/// Selections of every kind and what is done to them, and parts that are edited on the page.
fn select_step(st: &mut AppState, r: &mut Rng) -> &'static str {
    let (w, h) = (st.framebuffer().width() as usize, st.framebuffer().height() as usize);
    let (x, y) = (r.below(w) as i32, r.below(h) as i32);
    let op = r.below(22);
    st.flush_render();
    match op {
        0..=4 => {
            if let wp_render::CanvasHit::Document { token_index } = st.click_at(x, y, 0, r.below(5) == 0) {
                if r.below(2) == 0 {
                    st.drag_select_to(r.below(w) as i32, r.below(h) as i32, token_index, false);
                }
            }
            "click and drag"
        }
        5 | 6 => {
            (0..1 + r.below(8)).for_each(|_| if r.below(4) == 0 { st.move_down(true) } else { st.move_right(true) });
            "extend"
        }
        7 => {
            let kind = [wp_core::SelectKind::Rectangle, wp_core::SelectKind::TabularColumn][r.below(2)];
            st.select_shape_of_lines(kind);
            "rectangle"
        }
        8 => {
            let at = st.document().cursor();
            st.select_cells_at(at, r.below(2) == 0, r.below(2) == 0);
            "cells"
        }
        9 => {
            let cells = [wp_core::CellCopy::Selection, wp_core::CellCopy::Row, wp_core::CellCopy::Column][r.below(3)];
            st.take_selection(r.below(2) == 0, cells);
            "cut"
        }
        10 | 11 => {
            let text = st.clipboard().map(|c| c.0.clone()).unwrap_or_default();
            st.paste(&text);
            "paste"
        }
        12 => {
            st.delete_backward();
            "backspace"
        }
        13 => {
            st.toggle_attribute(wp_core::Attribute::Bold);
            "bold"
        }
        14 => {
            st.set_font_size_only(18.0);
            "size"
        }
        15 => {
            st.insert_justification(wp_core::Justification::Center);
            "centre"
        }
        16 => {
            st.undo();
            "undo"
        }
        17 => {
            if let Some(place) = st.shadow_at_px(x, y) {
                st.go_to_shadow(place);
            }
            "shadow cursor"
        }
        18 => {
            st.leave_part();
            "leave the part"
        }
        19 => {
            st.insert_token([Token::HardReturn, Token::Tab][r.below(2)].clone());
            "return"
        }
        21 => {
            let now = st.config().view_mode == ViewMode::WebPage;
            st.set_view_mode(if now { ViewMode::PageDirect } else { ViewMode::WebPage });
            "web page"
        }
        _ => {
            ["a", " ", "1st ", "-", "*"].into_iter().take(1 + r.below(5)).for_each(|t| st.insert_text(t));
            "text"
        }
    }
}

fn run(path: &PathBuf, seed: usize, rounds: usize, step: Step) -> Option<Result<(), String>> {
    let bytes = std::fs::read(path).ok()?;
    let doc = wp_core::import_document(&bytes, None, Some(path), None)
        .ok()?
        .0;
    if doc.tokens().len() > setting("PAINT_MAX_TOKENS", 20_000) {
        return None;
    }
    let renderer = std::env::var_os("PAINT_FONTS").map_or_else(PageRenderer::new, |d| {
        PageRenderer::with_font_dirs(&[PathBuf::from(d)])
    });
    let config = RenderConfig {
        width_px: 700,
        height_px: 460,
        ..RenderConfig::default()
    };
    let mut st = AppState::with_renderer(doc, config, renderer);
    st.defer = true;
    let untouched: Vec<Token> = st.document().tokens().iter().cloned().collect();
    if std::env::var_os("PAINT_SYMBOLS").is_some() {
        st.toggle_show_symbols();
        st.flush_render();
    }
    let mut screen = st.framebuffer().as_bytes().to_vec();
    let (w, h) = (st.framebuffer().width(), st.framebuffer().height());
    st.take_last_dirty_rect();
    let mut r = Rng(0x2545_F491_4F6C_DD1D ^ bytes.len() as u64 ^ ((seed as u64) << 32));
    for round in 0..rounds {
        let op = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| step(&mut st, &mut r))) {
            Ok(op) => op,
            Err(_) => return Some(Err(format!("{} seed {seed} round {round}: stopped", path.display()))),
        };
        st.flush_render();
        let shown = st.framebuffer().as_bytes().to_vec();
        if let Some(d) = st.take_last_dirty_rect() {
            let d = d.clamp_to(w, h);
            for y in d.y..d.y + d.h {
                let a = (y as usize * w as usize + d.x as usize) * 4;
                let b = a + d.w as usize * 4;
                screen[a..b].copy_from_slice(&shown[a..b]);
            }
        }
        if st.on_page() {
            if shown != screen {
                let name = path.display();
                return Some(Err(format!("{name} seed {seed} round {round} ({op}): window wrong with a part open")));
            }
            continue;
        }
        let want = st.renderer().render(st.document(), st.config());
        let first = |a: &[u8], b: &[u8]| {
            let n = a.iter().zip(b).position(|(p, q)| p != q)? / 4;
            Some((n % w as usize, n / w as usize))
        };
        let name = path.file_name()?.to_string_lossy();
        if let Some(at) = first(&shown, want.as_bytes()) {
            return Some(Err(format!(
                "{name} seed {seed} round {round} ({op}): picture wrong at {at:?}"
            )));
        }
        if let Some(at) = first(&screen, want.as_bytes()) {
            return Some(Err(format!(
                "{name} seed {seed} round {round} ({op}): window wrong at {at:?}"
            )));
        }
    }
    st.leave_part();
    let bytes = st.document().to_wpd_bytes();
    let again = wp_core::Document::from_wpd_bytes(&bytes).map(|d| d.to_wpd_bytes());
    if again.ok().as_ref() != Some(&bytes) {
        return Some(Err(format!("{} seed {seed}: the saved file changes when it is read", path.display())));
    }
    while st.can_undo() {
        st.undo();
    }
    if !st.document().tokens().iter().eq(&untouched) {
        return Some(Err(format!("{} seed {seed}: Undo does not lead back to the file", path.display())));
    }
    Some(Ok(()))
}

#[test]
fn the_window_shows_a_complete_layout_painted_from_scratch() {
    compare(step, 30);
}

#[test]
fn selections_and_parts_keep_the_window_and_undo_right() {
    compare(select_step, 25);
}

fn compare(step: Step, rounds: usize) {
    let fixtures = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures"));
    let dirs = std::env::var("PAINT_DOCS").map_or_else(
        |_| vec![fixtures],
        |d| d.split(':').map(PathBuf::from).collect(),
    );
    let mut paths: Vec<PathBuf> = dirs
        .iter()
        .flat_map(|d| std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()))
        .collect();
    paths.retain(|p| p.is_file());
    paths.sort();
    let first = setting("PAINT_FIRST_SEED", 1);
    let (mut runs, mut bad) = (0, Vec::new());
    for path in &paths {
        for seed in first..first + setting("PAINT_SEEDS", 1) {
            let Some(result) = run(path, seed, setting("PAINT_ROUNDS", rounds), step) else {
                continue;
            };
            runs += 1;
            bad.extend(result.err());
        }
    }
    println!("{runs} runs");
    assert!(runs > 0);
    assert!(
        bad.is_empty(),
        "{} runs differ:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// Milliseconds, of them on the processor, and pages laid out per step without a window, for
/// `PAINT_DOC` (with `--ignored --nocapture`). Each step is done as the window does it: the command, then one frame.
/// `PAINT_ONLY` names the steps wanted, separated by commas; `PAINT_SPELL` turns spelling on.
#[test]
#[ignore = "prints times"]
fn time_the_steps() {
    let path = std::env::var("PAINT_DOC").expect("PAINT_DOC names a document");
    let only = std::env::var("PAINT_ONLY").unwrap_or_default();
    let doc = wp_core::Document::from_wpd_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let renderer = std::env::var_os("PAINT_FONTS").map_or_else(PageRenderer::new, |d| {
        PageRenderer::with_font_dirs(&[PathBuf::from(d)])
    });
    let config = RenderConfig {
        width_px: 850,
        height_px: 568,
        ..RenderConfig::default()
    };
    let rss = || {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let kib = |key: &str| {
            let line = status.lines().find(|l| l.starts_with(key))?;
            line.split_whitespace().nth(1)?.parse::<usize>().ok()
        };
        (kib("VmHWM:").unwrap_or(0), kib("RssAnon:").unwrap_or(0))
    };
    // Time this thread has run, which other programs on the machine disturb less.
    let cpu = || {
        let stat = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
        let ns = stat.split_whitespace().next().and_then(|v| v.parse::<u64>().ok());
        ns.unwrap_or(0) as f64 / 1e6
    };
    let start = std::time::Instant::now();
    let mut st = AppState::with_renderer(doc, config, renderer);
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    println!("{:<22} {ms:>9.3} ms  {:>4} pages laid out", "open", st.pages_laid_out());
    if st.show_spell_as_you_go() != std::env::var_os("PAINT_SPELL").is_some() {
        st.toggle_spell_as_you_go();
    }
    st.defer = true;
    let step = |name: &str, st: &mut AppState, f: &mut dyn FnMut(&mut AppState)| {
        if !only.is_empty() && !only.split(',').any(|o| o == name) {
            return;
        }
        let pages = st.pages_laid_out();
        let (start, on) = (std::time::Instant::now(), cpu());
        f(st);
        let (ms, on) = (start.elapsed().as_secs_f64() * 1000.0, cpu() - on);
        let pages = st.pages_laid_out() - pages;
        println!(
            "{name:<22} {ms:>9.3} ms {on:>9.3} cpu {pages:>4} pages laid out   peak, anonymous KiB {:?}",
            rss()
        );
    };
    let frame = |st: &mut AppState| {
        st.flush_render();
    };
    let home = |st: &mut AppState| {
        st.move_doc_start(false);
        st.flush_render();
    };
    let background = |st: &mut AppState| while st.layout_step(2) {};
    step("background", &mut st, &mut |st| background(st));
    let sentence = "The quick brown fox jumps over the lazy dog while benchmarking WordPerfect \
                    8.1 against wordexact under 486-class limits. ";
    step("type_600_frame_each", &mut st, &mut |st| {
        for c in sentence.repeat(5).chars() {
            st.insert_text(c.encode_utf8(&mut [0; 4]));
            frame(st);
        }
    });
    step("end_after_typing", &mut st, &mut |st| {
        st.move_doc_end(false);
        frame(st);
    });
    step("home", &mut st, &mut |st| home(st));
    step("background", &mut st, &mut |st| background(st));
    step("edit_then_end", &mut st, &mut |st| {
        st.insert_text("h");
        st.move_doc_end(false);
        frame(st);
    });
    step("home", &mut st, &mut |st| home(st));
    step("background", &mut st, &mut |st| background(st));
    // 600 characters at once move every page break; alone in `PAINT_ONLY` this is the step to profile.
    step("block_then_end", &mut st, &mut |st| {
        st.insert_text(&sentence.repeat(5));
        st.move_doc_end(false);
        frame(st);
    });
    step("home", &mut st, &mut |st| home(st));
    step("background", &mut st, &mut |st| background(st));
    step("pgdn_10_frame_each", &mut st, &mut |st| {
        for _ in 0..10 {
            st.move_page_down(false);
            frame(st);
        }
    });
    step("pgup_10_frame_each", &mut st, &mut |st| {
        for _ in 0..10 {
            st.move_page_up(false);
            frame(st);
        }
    });
    step("home", &mut st, &mut |st| home(st));
    step("pgdn_10_one_frame", &mut st, &mut |st| {
        (0..10).for_each(|_| st.move_page_down(false));
        frame(st);
    });
    step("home", &mut st, &mut |st| home(st));
    step("down_100_frame_each", &mut st, &mut |st| {
        for _ in 0..100 {
            st.move_down(false);
            frame(st);
        }
    });
    step("home", &mut st, &mut |st| home(st));
    step("down_100_one_frame", &mut st, &mut |st| {
        (0..100).for_each(|_| st.move_down(false));
        frame(st);
    });
    step("home", &mut st, &mut |st| home(st));
    step("right_100_frame_each", &mut st, &mut |st| {
        for _ in 0..100 {
            st.move_right(false);
            frame(st);
        }
    });
    step("home", &mut st, &mut |st| home(st));
    step("scroll_24px_x50", &mut st, &mut |st| {
        (0..50).for_each(|_| st.scroll_by(0, 24));
    });
    step("home", &mut st, &mut |st| home(st));
    step("reveal_on", &mut st, &mut |st| st.toggle_reveal_codes());
    step("reveal_off", &mut st, &mut |st| st.toggle_reveal_codes());
    step("end", &mut st, &mut |st| {
        st.move_doc_end(false);
        frame(st);
    });
    step("scroll_up_24px_x50", &mut st, &mut |st| {
        (0..50).for_each(|_| st.scroll_by(0, -24));
    });
    step("home", &mut st, &mut |st| home(st));
    let file = std::env::temp_dir().join(format!("time_{}.wpd", std::process::id()));
    step("save_as", &mut st, &mut |st| {
        st.save_document_file(&file, None, None).unwrap();
    });
    for _ in 0..3 {
        step("key_then_save", &mut st, &mut |st| {
            st.insert_text("x");
            frame(st);
            st.save_in_place(None).unwrap();
        });
    }
    let mut cut = String::new();
    step("cut_all", &mut st, &mut |st| {
        st.select_all();
        cut = st.cut().unwrap_or_default();
    });
    step("paste_all", &mut st, &mut |st| st.paste(&cut));
    let _ = std::fs::remove_file(file);
}
