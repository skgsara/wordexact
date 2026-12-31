//! What the window shows after random keys must be a complete layout painted from scratch, and
//! the parts sent to the window must add up to that picture.
//!
//! `PAINT_DOCS` names other directories of documents, `PAINT_ROUNDS` sets the steps per document,
//! `PAINT_FIRST_SEED` and `PAINT_SEEDS` choose the random sequences, `PAINT_FONTS` a font folder.
use crate::state::AppState;
use std::path::PathBuf;
use wp_core::Token;
use wp_render::{PageRenderer, RenderConfig, ViewMode};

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
    let op = r.below(24);
    // The window draws what was typed before it obeys any other key.
    if op > 9 {
        st.flush_render();
    }
    match op {
        0..=5 => {
            for _ in 0..=r.below(9) {
                st.insert_text(["a", " ", "e", "quick ", ". Mispeled wrd "][r.below(5)]);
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
        _ => {
            st.layout_step(r.below(7));
            "background"
        }
    }
}

fn run(path: &PathBuf, seed: usize, rounds: usize) -> Option<Result<(), String>> {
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
    let mut screen = st.framebuffer().as_bytes().to_vec();
    let (w, h) = (st.framebuffer().width(), st.framebuffer().height());
    st.take_last_dirty_rect();
    let mut r = Rng(0x2545_F491_4F6C_DD1D ^ bytes.len() as u64 ^ ((seed as u64) << 32));
    for round in 0..rounds {
        let op = step(&mut st, &mut r);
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
    Some(Ok(()))
}

#[test]
fn the_window_shows_a_complete_layout_painted_from_scratch() {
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
            let Some(result) = run(path, seed, setting("PAINT_ROUNDS", 30)) else {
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

/// Milliseconds per step without a window, for `PAINT_DOC` (with `--ignored --nocapture`).
#[test]
#[ignore = "prints times"]
fn time_the_steps() {
    let path = std::env::var("PAINT_DOC").expect("PAINT_DOC names a document");
    let doc = wp_core::Document::from_wpd_bytes(&std::fs::read(path).unwrap()).unwrap();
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
    let time = |name: &str, n: usize, f: &mut dyn FnMut()| {
        let start = std::time::Instant::now();
        (0..n).for_each(|_| f());
        let ms = start.elapsed().as_secs_f64() * 1000.0 / n as f64;
        println!("{name:<16} {ms:>9.3} ms   peak, anonymous KiB {:?}", rss());
    };
    let mut state = None;
    let mut parts = Some((doc, renderer));
    time("open", 1, &mut || {
        let (doc, renderer) = parts.take().unwrap();
        state = Some(AppState::with_renderer(doc, config, renderer));
    });
    let mut st = state.unwrap();
    if std::env::var_os("PAINT_SPELL").is_some() {
        time("spelling on", 1, &mut || st.toggle_spell_as_you_go());
    }
    time("background", 1, &mut || while st.layout_step(2) {});
    st.defer = true;
    for key in ["a", " "] {
        time("key", 50, &mut || {
            st.insert_text(key);
            st.flush_render();
        });
    }
    time("edit, end", 1, &mut || {
        st.insert_text("h");
        st.flush_render();
        st.move_doc_end(false);
    });
    time("home", 1, &mut || st.move_doc_start(false));
    time("page down", 10, &mut || st.move_page_down(false));
    time("reveal codes", 1, &mut || st.toggle_reveal_codes());
    time("reveal codes", 1, &mut || st.toggle_reveal_codes());
    time("end", 5, &mut || st.move_doc_end(false));
    time("home", 5, &mut || st.move_doc_start(false));
    let file = std::env::temp_dir().join(format!("time_{}.wpd", std::process::id()));
    time("save", 3, &mut || {
        st.save_document_file(&file, None, None).unwrap();
    });
    let _ = std::fs::remove_file(file);
}
