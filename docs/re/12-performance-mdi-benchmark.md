# Phase 7: Core Performance Architecture & MDI

> **Outdated in part:** `IncrementalLayoutCache` is replaced by `PagedLayout`, the gap buffer is now one
> allocation, and the head-to-head benchmark was withdrawn: it timed its own `sleep` calls on a 3-page
> file. Sizes and timings below are those of Phase 7. See [note 28](28-performance.md).

This note documents the Phase 7 low-memory architecture across `wp-core`, `wp-render`, `wp-gui`, and `wp-cli`, the stripped LTO release footprint and Motif MDI multi-document verification.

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

## 2. Binary Sizes & Shared Libraries

| Binary | Size | `text` | `data` | `bss` | Notes |
| --- | ---: | ---: | ---: | ---: | --- |
| `target/release/wp-gui` | **2.8 MiB** (`2,842,776 B`) | `2,744,618 B` | `94,424 B` | `14,289 B` | Stripped LTO, 44 dynamic libs (45 `ldd` entries incl. vDSO) |
| `target/release/wp-cli` | **2.6 MiB** (`2,695,816 B`) | `2,651,776 B` | `40,672 B` | `1,153 B` | Stripped LTO, headless CLI |
| `xwp` 8.1 (`i386`, ref) | **7.8 MiB** | — | — | — | 1997 `libc5`, X11/Motif statically linked |

`wp-gui` is **2.8× smaller** on disk than `xwp`. Its higher `RssFile` (`~12.6 MiB` vs `~6.8 MiB`) comes from FLTK's default Linux Pango/Cairo/HarfBuzz/GLib/fontconfig/FreeType shared-library stack (`44` `.so` files). Phase 8's optional Linux `no-pango` FLTK build is the planned lever to drop `RssFile`.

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

## 4. Work kept between pages (`crates/wp-core/src/layout/reuse.rs`)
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
