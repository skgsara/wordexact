# Phase 7: Core Performance Architecture, MDI & Head-to-Head Benchmark vs `xwp`

This note documents the Phase 7 low-memory architecture across `wp-core`, `wp-render`, `wp-gui`, and `wp-cli`, the stripped LTO release footprint, Motif MDI multi-document verification, and head-to-head constrained Docker benchmarks comparing `wordexact` against live 32-bit WordPerfect 8.1 (`xwp`).

> **Clean-Room Note:** All benchmark binaries, font mounts, screenshots, and raw JSON logs stay strictly under gitignored `reference/` (`reference/phase7_mdi_verify/`, `reference/phase7_bench/`, `reference/phase7_ci_parity/`). No proprietary Corel assets are committed.

## 1. Architecture Summary

### `crates/wp-core` (Zero GUI / OS Rendering Dependencies)
- **Gap Buffer (`src/gap_buffer.rs`):** Replaced `Vec<Token>` edits with a pure-safe two-stack `GapBuffer<T>` (`O(1)` amortized typing locality at the caret with flat `Serialize`/`Deserialize`, logical `PartialEq`, and `GapIter`), paired with streamed `encode_document_area_iter()` in `src/wpd/stream.rs`.
- **Compact Delta Undo Log (`src/undo.rs`):** Replaced full-document undo snapshots with bounded `UndoLog` (`DEFAULT_MAX_UNDO_ENTRIES = 256`, `DEFAULT_MAX_UNDO_BYTES = 2 MiB`, always retaining at least 1 entry). `PrefixDelta::Replace` stores `Option<Box<WpdPrefix>>` so unchanged-prefix keystroke entries avoid ~128+ bytes of inline struct overhead.
- **Dirty Tracking & Document Identity (`src/document.rs`):** Added monotonic `revision`, a 64-slot `edit_ring` with `FULL_DOC_DIRTY_SENTINEL` and `DirtyRange`, and process-unique `Document::doc_id()` (excluded from `PartialEq`/`Eq` and `serde`) to prevent stale pixel-buffer reuse when switching between freshly loaded `.wpd` documents with identical revision numbers and page geometry.
- **AFM Header Fast-Path (`src/afm.rs`):** Added `AfmHeader` and `AfmMetrics::parse_header_from_reader()` stopping before `StartCharMetrics`/`EndFontMetrics`, plus O(1) `ascii_widths: [i32; 128]` lookup and empty-kerning fast path.
- **Incremental Pagination (`src/layout.rs`):** Added `CachedPageCheckpoint`, `layout_single_page()`, token-offset shifting, and `IncrementalLayoutCache`, enabling single-page or localized rebuilds after edits and cursor-only relayout on navigation.

### `crates/wp-render` (Bounded Memory & Dirty-Rect Repaint)
- **Lazy AFM Indexing & Face LRU (`src/font.rs`):** Flat `FontSlot` catalog reads only `AfmHeader` (`BufReader::with_capacity(1024, ...)`) at startup, deferring full `.afm` parsing until a face is actually requested. Caps open FreeType faces at `MAX_CACHED_FACES = 8` and drops the full `.pfb` byte cache (reading `.pfb` on demand). Adds deterministic `BTreeMap` indices and a bounded 256-entry `resolve_cache` with a 1-entry MRU slot.
- **1-Bit Packed Glyph LRU (`src/font.rs`, `src/buffer.rs`):** Stores monochrome glyphs as compact MSB-first `GlyphPixels::Mono1Bit { row_stride: u16, bits: Box<[u8]> }` inside a pure-Rust `O(1)` intrusive arena `BoundedGlyphLru` (`DEFAULT_GLYPH_CACHE_MAX_ENTRIES = 4096`, `DEFAULT_GLYPH_CACHE_MAX_BYTES = 512 KiB`), with `with_cached_glyph()` / `blit_cached_glyph()`.
- **Persistent Framebuffer & Caret Dirty-Rect (`src/renderer.rs`):** Added `DirtyRect`, `CaretOverlay`, `RenderedView::set_caret_visible()`, and `PageRenderer::render_with_cache_into()`. Fast Path A updates only the `1 px` caret rect on blink; Fast Path B computes a per-page vertical dirty band (`pad = 24.max(max_lh)`) when reusing the persistent `PixelBuffer` (guarded by `RenderedView::last_doc_id == doc.doc_id()` and `invalidate_pixel_cache()`). Reveal Codes painting now uses an `O(visible_rows)` backward-windowed scan with early exit.

### `crates/wp-gui` (Single-Buffer MDI & Partial Blit)
- **Multi-Document Sessions (`src/state.rs`):** `DocumentSession` holds zero inactive pixel buffers. All open documents share one `PageRenderer` and one `RenderedView` (`PixelBuffer`). Blink ticks route through `set_caret_visible()` and `DocumentCanvas::redraw_dirty()` (`Damage::User1`) with a persistent `RefCell<Vec<u8>>` sub-rect scratch buffer.
- **Motif MDI Widgets (`src/mdi.rs`, `src/main.rs`):**
  - `MdiTabBar` (`DOC_TAB_H = 22`) is hidden at `0 px` overhead when only one document is open (unless `--tabs` or `View -> Document Tabs` is enabled), preserving exact Phase 3/6 canvas coordinates.
  - `MdiWorkspace` adds `0 px` overhead in `MdiMode::Maximized` and paints a `#808080` Motif backdrop, clickable inactive frames, and a `#000080` active titlebar (`[]` Maximize, `X` Close) in `MdiMode::Cascaded`.
  - Pure layout/hit-testing helpers (`compute_tab_rects`, `hit_test_tab_bar`, `compute_cascade_frames`) are unit-tested without X11.
  - Added multi-file CLI loading, `--tabs`, `--cascade`, `File -> Close`, `View -> Document Tabs`, active `Window -> Cascade / Maximize / Tabs / Next / Previous / Close / Reset Layout` plus dynamic numbered `Window/1 <name>` radio entries, `Ctrl+Tab`/`Ctrl+F6`, `Ctrl+Shift+Tab`/`Ctrl+Shift+F6`, and `Ctrl+W`/`Ctrl+F4`.
  - **FLTK Cascade Redraw Fix:** `MdiWorkspace` skips painting its `#808080` backdrop and frame chrome on `Damage::Child` so child canvas/caret repaints are never overwritten, and `ChromeHandles::sync()` relayouts and redraws the workspace whenever `docs_changed` occurs in `MdiMode::Cascaded`.

### Release Profile & Benchmark Harness
- Root `Cargo.toml` sets `[profile.release]` to `lto = true`, `codegen-units = 1`, `strip = true`.
- `wp-cli bench --pages <N> [--font-dir <dir>]` measures headless data-structure and rendering micro-benchmarks.
- `scripts/test_phase7_mdi_xvfb.py` verifies live Xvfb MDI tabs, switching, creation/typing/cycling, Cascade mode, and clean exit.
- `scripts/bench_phase7_vs_xwp.py` runs `wordexact` (release, staged with host `ldd` libraries and `ld-linux-x86-64.so.2`) and native 32-bit `xwp` side-by-side inside identical `debian:bookworm-slim` cgroup v2 containers.

## 2. Binary Sizes & Shared Libraries

| Binary | Size | `text` | `data` | `bss` | Notes |
| --- | ---: | ---: | ---: | ---: | --- |
| `target/release/wp-gui` | **2.8 MiB** (`2,842,776 B`) | `2,744,618 B` | `94,424 B` | `14,289 B` | Stripped LTO, 44 dynamic libs (45 `ldd` entries incl. vDSO) |
| `target/release/wp-cli` | **2.6 MiB** (`2,695,816 B`) | `2,651,776 B` | `40,672 B` | `1,153 B` | Stripped LTO, headless CLI |
| `xwp` 8.1 (`i386`, ref) | **7.8 MiB** | — | — | — | 1997 `libc5`, X11/Motif statically linked |

`wp-gui` is **2.8× smaller** on disk than `xwp`. Its higher `RssFile` (`~12.6 MiB` vs `~6.8 MiB`) comes from FLTK's default Linux Pango/Cairo/HarfBuzz/GLib/fontconfig/FreeType shared-library stack (`44` `.so` files). Phase 8's optional Linux `no-pango` FLTK build is the planned lever to drop `RssFile` and bring total Peak RSS below `16 MiB`.

## 3. Micro-Benchmarks (`target/release/wp-cli bench --pages 20`)

Synthetic 20-page document (`31,150` base tokens, `32` lines + bold section headings + `[HPg]` per page, `850×568` @ `100 DPI`, Reveal Codes on):

| Metric | Default System Fonts (`286` faces) | Corel 504 `.afm` Dir (`278` faces) |
| --- | ---: | ---: |
| Lazy AFM catalog init | `64.76 ms` (`0` AFMs parsed) | **`10.15 ms`** (`0` AFMs parsed) |
| First render (incl. lazy AFM load) | `132.93 ms` (`3` AFMs, `3` FT faces) | **`21.29 ms`** (`3` AFMs, `3` FT faces) |
| Gap buffer: `1,000` mid-doc inserts | `4.70 ms` (`4.70 µs/edit`) | **`0.56 ms`** (`0.56 µs/edit`) |
| Delta undo: `200` mid-doc edits | `49,600 B` vs `250.8 MB` (**`5,056×`** smaller) | `49,600 B` vs `250.8 MB` (**`5,056×`** smaller) |
| Undo `200` / Redo `200` | `0.059 ms` / `0.011 ms` | `0.464 ms` / `0.010 ms` |
| Incremental layout (cold 20p → 1-char edit) | `30.31 ms` → `0.68 ms` (`1` page, **`44.4×`**) | `9.88 ms` → `0.65 ms` (`1` page, **`15.3×`**) |
| Caret blink (`200` toggles) | `0.0007 ms` (`3.5 ns/blink`) | `0.0004 ms` (`2.1 ns/blink`) |
| 1-bit packed Glyph LRU | `90` entries, **`3,891 B`** (`873` hits / `90` misses, `0` evict) | `90` entries, **`3,891 B`** (`873` hits / `90` misses, `0` evict) |
| 20-page PS export (`532,026 B`) | `97.96 ms` | **`29.40 ms`** |
| 20-page PDF 1.4 export (`846,397 B`) | `37.76 ms` | **`25.18 ms`** |

*(Cold default-font run includes initial page-cache/CPU warm-up across host `/usr/share/fonts`; Corel run shows warm steady-state latency.)*

## 4. Head-to-Head Constrained Benchmark: `wordexact` vs Live 32-bit `xwp`

Run via `python3 scripts/bench_phase7_vs_xwp.py --cpu-cap 0.10 --mem-cap-mb 24 --trials 3` (identical `debian:bookworm-slim` cgroup v2 containers, `--cpus=0.10`, `--memory=24m`, `--memory-swap=24m`, `--tmpfs /work`, `--tmpfs /home/wp`, shared host `Xvfb` via `/tmp/.X11-unix`, Corel Type 1 fonts from `reference/sysroot/usr/X11R6/lib/X11/fonts/Type1`).

**Fairness fix during benchmarking:** An initial run matched `xwp`'s transient `"WordPerfect"` splash window (`0x200028`) and used `xdotool --window` (`XSendEvent`), causing `BadWindow` errors and leaving `xwp`'s saved file unchanged (`1448 B`). The harness was fixed to require `WIDTH >= 600` on editor titles (`"phase5_multipage"`/`"Document"`), record `window_title` and `saved_wpd_bytes`, and drive Xt/Motif focus with real pointer events (matching `scripts/diff_phase4_replay.py`). In the verified run below, **every trial produced zero `BadWindow` errors** and saved the typed 120 characters (`wordexact`: `1448 → 1568 B`; `xwp`: `1448 → 2026 B` including WP 8.1 undo/printer/timestamp metadata).

| Metric (median of 3 trials) | `wordexact` (release, x86_64) | `xwp` 8.1 (i386, libc5) | Comparison |
| --- | ---: | ---: | --- |
| Cold startup wall | **`1,286.68 ms`** | `3,601.35 ms` | **2.8× faster** |
| Cold startup CPU | **`120.00 ms`** | `240.00 ms` | **2.0× less CPU** |
| Cold startup Peak RSS (`VmHWM`) | `19.50 MiB` (`19,964 KiB`) | `8.88 MiB` (`9,096 KiB`) | Inside 24 MiB cap |
| Cold startup `RssAnon` / `RssFile` | `6.80 MiB` / `12.69 MiB` | `2.15 MiB` / `6.73 MiB` | Pango/Cairo/GLib libs |
| Open `phase5_multipage.wpd` wall | **`1,213.74 ms`** | `3,785.47 ms` | **3.1× faster** |
| Open `phase5_multipage.wpd` CPU | **`110.00 ms`** | `250.00 ms` | **2.3× less CPU** |
| Type 120 chars wall / CPU | `572.41 ms` / `60.00 ms` | `576.69 ms` / `60.00 ms` | Parity |
| Scroll (`PgDn`×3, `PgUp`×3) wall / CPU | `1,426.86 ms` / `130.00 ms` | `1,453.85 ms` / `130.00 ms` | Parity |
| Reveal Codes toggle (`Alt+F3`×2) wall / CPU | `1,173.99 ms` / `20.00 ms` | `1,176.76 ms` / `20.00 ms` | Parity |
| Save `.wpd` (`Ctrl+S`) wall / CPU | `1,037.15 ms` / `10.00 ms` | `1,038.52 ms` / `10.00 ms` | Parity |
| Interactive Peak RSS (`VmHWM`) | `19.68 MiB` (`20,148 KiB`) | `9.16 MiB` (`9,384 KiB`) | Inside 24 MiB cap |
| Interactive `RssAnon` / `RssFile` | `7.19 MiB` / `12.48 MiB` | `2.25 MiB` / `6.91 MiB` | — |
| 5-doc MDI Peak RSS (`VmHWM`) | `20.11 MiB` (`20,592 KiB`) | `10.12 MiB` (`10,360 KiB`) | **`+0.43 MiB` vs `+0.96 MiB`** |
| 5-doc MDI launch + cycle wall | **`4,136.64 ms`** | `7,011.78 ms` | **1.7× faster** |
| PDF export (`wp-cli`, container incl. boot) | `1,216.47 ms` (`15,358 B`) | N/A (`xwppmgr` SIGSEGV headless) | Working |
| PS export (`wp-cli`, container incl. boot) | `1,064.18 ms` (`10,792 B`) | N/A (`xwppmgr` SIGSEGV headless) | Working |

- **Speed:** `wordexact` beats `xwp` 8.1 by **2.8×** on cold startup, **3.1×** on opening `phase5_multipage.wpd`, and **1.7×** on 5-doc MDI open+cycle, while matching `xwp` to the 10 ms kernel tick across sustained typing, scrolling, Reveal Codes toggling, and `.wpd` saving.
- **Memory & MDI scaling:** `wordexact` completes every workload cleanly with **0 OOMs** inside the `24 MiB` budget (`19.50–20.11 MiB` `VmHWM`), and holding 4 extra open documents adds only **`+0.43 MiB` (`+444 KiB`)** vs `xwp`'s `+0.96 MiB` (`+976 KiB`). Because `RssFile` from FLTK's default Pango/Cairo/HarfBuzz stack is `~12.6 MiB`, the `16 MiB` sub-envelope test is deferred to Phase 8 (`no-pango` FLTK option).

### Work kept between pages (`crates/wp-core/src/layout/reuse.rs`)
Layout time must grow with the document, not with its square:
- Table rows are laid out as pages fill, and cells (also parallel columns) that continue on the next
  page are laid out once per pass. `slice_region` looks only at the lines near its segment.
- Each cell is kept with the state it was laid out with (font, alignment, attributes of its column and
  cell). Codes in one cell also apply to later cells: the state before the first cell of the next
  page is handed on, so that the rows already placed are not read again (`TableFlow`).
- The end of the line being filled is kept up to date item by item (`PendingLine`).
- Pages with the same watermark share its lines, and PDF/PostScript files hold it once.

Not covered: long headers and footers are still laid out and written for every page, and balanced
newspaper columns still lay out the rest of the region for every page.

## 5. Verification Summary
- **Unit & integration tests:** `cargo test --workspace` **83/83** passing (0 warnings) and `cargo test --workspace --release` **83/83** passing (0 warnings, `0.60 s`).
- **Live Xvfb GUI checks:**
  - `scripts/test_phase3_gui_xvfb.py`: **PASS** (`diff_pixels=0`, smoke `sha256` match, `Alt+F3` / selection / save OK).
  - `scripts/test_phase6_gui_xvfb.py`: **PASS 5/5** (`diff_px=0`, page jump `63,667 / 0 px`, Ruler toggle `10,797 px`, Prefs Hub `9` colors, QuickMenu `24,405 px`, `Ctrl+Q` exit `0`).
  - `scripts/test_phase7_mdi_xvfb.py` (debug & release): **PASS 5/5** (`win=870×718`, `tab_dark_px=755`, tab switch `1→2=14,232 px` / `2→1=0 px`, `Ctrl+N`/type/`Ctrl+F6` `typed_diff=567 px`, Cascade `backdrop_px=40,981`, `navy_px=16,868`, `c2_white_px=389,854`, `c1_c2_diff=20,891`, `Ctrl+F4` / `Ctrl+Q` exit `0`). Visually inspected `01_tabs_doc1.png` and `04b_cascade_doc2.png`.
- **Offline CI bit-exact parity suite (staged 2-file Bitstream Charter):** **All 58/58 checks passed** (fallback, Charter Type 1, native FLTK smoke `d1d7101be7864120...`, Phase 4 6/6 scenarios, Phase 5 M1–M4).
