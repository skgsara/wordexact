# Phase 3 Hybrid FLTK Desktop Shell (`wp-gui`)

Clean-room architecture and verification notes for `wordexact`'s hybrid desktop shell combining `fltk-rs` 1.5 (classic 1990s Motif-style chrome via `Scheme::Base`) with `wp-render`'s deterministic pure-Rust RGBA8 software framebuffer blitted through `fl_draw_image()`.

No proprietary Corel binaries, fonts, or screenshots are committed to Git. All local verification captures live inside gitignored `reference/phase3_verify/`.

## 1. Motif Chrome Architecture & Layout

`crates/wp-gui` separates headless editor logic from FLTK UI widgets:

| Module | Role |
| --- | --- |
| [`crates/wp-gui/src/state.rs`](../../crates/wp-gui/src/state.rs) | Pure headless `AppState` (zero FLTK imports): editing, selection, undo/redo (`MAX_UNDO_HISTORY = 200`), rich/plain clipboard, scrolling, blinking cursor timer, `.wpd` I/O, `Pg`/`Ln`/`Pos` status formatting, and pure-Rust RFC 6234 SHA-256 digest (`sha256_hex`). |
| [`crates/wp-gui/src/canvas.rs`](../../crates/wp-gui/src/canvas.rs) | Custom `DocumentCanvas` widget (`fltk::widget_extends!`) drawing the sunken Motif bezel (`CANVAS_BEZEL_PX = 2`), blitting `wp-render`'s RGBA8 buffer via `fltk::draw::draw_image(..., ColorDepth::Rgba8)`, and dispatching keyboard, mouse, wheel, focus, and paste events. |
| [`crates/wp-gui/src/dialogs.rs`](../../crates/wp-gui/src/dialogs.rs) | Classic Motif modal dialogs: `FileDialog` Open/Save As, unsaved-changes confirmation (`choice2_default`), Margins (inches), Font Info, Word Count, Document Information, Keyboard Shortcuts, and About. |
| [`crates/wp-gui/src/main.rs`](../../crates/wp-gui/src/main.rs) | CLI parsing, Motif theme palette, `DoubleWindow` + `Flex` shell, 8-menu `MenuBar`, formatting toolbar, vertical/horizontal `Scrollbar`s, 3-well status bar, 530 ms blinking caret timer, and centralized `UiAction` dispatcher. |

### Palette & Geometry Constants
- FLTK scheme: `app::Scheme::Base` with `background = #D3D3D3`, `background2 = #FFFFFF`, `foreground = #000000`, `Font::Helvetica` (`12 pt`).
- Chrome heights/widths: `MENU_H = 26 px`, `TOOLBAR_H = 28 px`, `SCROLL_W = 16 px`, `STATUS_H = 24 px`, `CANVAS_BEZEL_PX = 2 px`.
- Default inner canvas: **`850x568 px`** (exact `8.50"` US Letter width at 100 DPI matching Phase 2 live WP 8.1 Page View measurements), yielding an `870x666 px` client window.
- 8 classic WP 8.1 menus: `File`, `Edit`, `View`, `Insert`, `Format`, `Tools`, `Window`, `Help`.
- 3-well Motif status bar (`ThinDownBox` with `Align::Left | Align::Inside | Align::Clip`):
  - Left (`245 px`): active font family, point size, and `[B I U]` flags (e.g., `Times New Roman Regular 12pt`).
  - Center (flex): transient action messages, `Select (N chars)  |  Reveal Codes: On/Off`, or `Insert  |  Reveal Codes: On/Off`.
  - Right (`200 px`): WP 8.1 inch coordinate readout computed from `PageLayout::cursor` (`Pg 1  Ln 1.00"  Pos 1.00"`, advancing to `Ln 1.19"` on line 2 at 12 pt / `224 WPU`).

## 2. `fl_draw_image()` Blit & Re-Entrancy Invariants

1. **Single bezel constant:** `CANVAS_BEZEL_PX = 2` is shared between `DocumentCanvas::draw` (inside `FrameType::DownBox`) and `DocumentCanvas::handle` (`local_x = event_x() - x - 2`, `local_y = event_y() - y - 2`), preventing click/hit-test drift.
2. **Clipped RGBA8 blit:** `draw::push_clip` + `draw::draw_image(buf.as_bytes(), x + 2, y + 2, w, h, ColorDepth::Rgba8)` + `draw::pop_clip` copies `wp-render`'s buffer straight to screen without scaling or OS text shaping.
3. **Borrow safety:** `draw` and `handle` use `try_borrow_mut()` / `try_borrow()` on `Rc<RefCell<AppState>>`, and `UiAction` drops borrows before calling FLTK dialogs, `app::paste_text`, `redraw()`, or `ChromeHandles::sync`.
4. **Async paste path:** `Ctrl+V` / `Edit -> Paste` triggers `app::paste_text(&*canvas_w)`, which delivers clipboard contents asynchronously via `Event::Paste` -> `UiAction::PasteText`. If the normalized clipboard text matches `internal_clipboard`, `AppState::paste` inserts balanced rich `Token`s (retaining paired WP formatting attributes); otherwise it inserts plain text.
5. **Menu/canvas shortcut isolation:** `DocumentCanvas::handle` consumes `Alt+F3`, `F6`–`F9`, and `Ctrl`/`Cmd` shortcuts in `Event::KeyDown` (returning `true`) so `MenuBar` does not double-fire when the canvas has focus, while keeping menu shortcuts active when focus is elsewhere.

6. **Scrolling (2027-01-01):** a frame that `wp-render` made by moving the rows of the frame before (`RenderedView::moved`) is shown by FLTK's `fl_scroll()`, which copies the rows inside the display server, and `draw_image` calls for the strip that comes in and the few rectangles painted afterwards; every other frame is sent as in point 2. `fltk-sys` 1.5.24 does not bind `fl_scroll`, so `canvas.rs` declares the C++ symbol by its mangled name (Itanium for Linux, macOS and MinGW; the two MSVC spellings were taken from `clang++ -target` and have not been linked on Windows yet). `scripts/test_phase3_gui_xvfb.py` step 5 compares the screen after 16 scroll steps with the program's picture: 0 pixels differ, with the default build and with `no-pango`. See [note 28](28-performance.md).

## 3. Editing, Selection, Cursor Blink & Reveal Codes

- **Paired-attribute-safe editing (`wp-core`):** `Document::delete_range` removes paired `AttrOn`/`AttrOff` tokens only when both ends fall inside `[lo, hi)` and preserves boundary `AttrOff`/`AttrOn` codes that balance unselected text outside the range. `Document::tokens_range` emits self-contained balanced token slices for Copy/Cut.
- **Soft-wrap boundary cursor ownership (`wp-core`):** `layout_document` assigns a cursor positioned at the first token of a soft-wrapped continuation line to the **next** visual line (`cursor_tok < end_tok` for `LineBreakKind::SoftReturn`).
- **Document selection & Reveal Codes `[Select]` marker (`wp-render`):**
  - Selected ranges render as crisp black (`#000000`) line rects with white-inverted glyphs (and reverse-video glyphs inverted back to black on white).
  - The document I-beam caret is suppressed while a selection is active.
  - Reveal Codes draws a crimson-bordered `[Select]` chip (`#B00000`) at the selection anchor, a slate-blue backdrop (`#B8CCE4`) over selected tokens, and preserves the solid `5x13` red block cursor (`#FF0000`) at `doc.cursor()`.
  - `RenderedView::hit_test_point` maps canvas clicks to `Document { token_index }`, `SplitDivider` (draggable between `12%` and `70%` height ratio with `Cursor::NS`), or `RevealCodes { token_index }`.
- **Keyboard & mouse bindings:**
  - `Alt+F3`: toggle Reveal Codes pane (resets blink timer via `note_activity()` so the caret stays solid).
  - `F6` / `Ctrl+B`: Bold; `F7` / `Ctrl+I`: Italic; `F8` / `Ctrl+U`: Underline; `F9`: Font Information.
  - `Ctrl+Space`: Hard Space (`[HSpc]`); `Ctrl+Enter`: Hard Page (`[HPg]`).
  - `Shift+Arrows` / `Home` / `End` / `Ctrl+Home` / `Ctrl+End` / `PageUp` / `PageDown`: visual-line selection and vertical `preferred_x_wpu` preservation.
  - Single-click places caret, double-click selects word/whitespace run, triple-click selects paragraph/line, drag extends selection.
- **Blinking caret timer:** `app::add_timeout3(0.53, ...)` toggles the document caret every `530 ms` only when focused, idle for `>= 400 ms`, not suppressed (`--hide-cursor`), and without an active selection.

## 4. Live `Xvfb` Verification Results

Harness: `python3 scripts/test_phase3_gui_xvfb.py` (using `Xvfb :89 -screen 0 1024x768x24`, `xdotool`, and ImageMagick against `target/debug/wp-gui` on `tests/fixtures/phase2_gate.wpd` and a fresh scratch `.wpd`).

| Check | Result |
| --- | --- |
| Headless `--dump-canvas` (`850x568`, Reveal Codes, `--hide-cursor`) | `rgba_sha256 = 9004f39cc50119e0...` |
| Live X11 `fl_draw_image()` blit parity (`870x666` window, crop `850x568+2+56`) | **`diff_pixels = 0` (bit-exact across all 482,800 pixels)** |
| Native FLTK `--smoke-exit-ms 600` under `Xvfb` | `gui_drawn = true`, `draw_count = 1`, exact SHA-256 match |
| Interactive `Alt+F3` Reveal Codes toggle (off -> on) | `diff = 12,842 px`; red cursor & divider cleanly removed (`0` red px when OFF) |
| Interactive bold typing, mouse drag selection, `Ctrl+S`, `Ctrl+Q` | `selection black_px = 1,609`, `[Select] crimson_px = 206`, saved `.wpd` verified via `wp-cli inspect`: `"Hello [Bold On]Motif[Bold Off][HRt]Selection test"` |

Visual inspection of `reference/phase3_verify/01_initial_reveal.png` and `05_selected.png` confirmed clean Motif bevels, zero status-bar clipping (`Times New Roman Regular 12pt`, `Select (14 chars) | Reveal Codes: On`, `Pg 1  Ln 1.19"  Pos 1.97"`), crisp bold text, black-inverted selection, and aligned Reveal Codes chips.

## 5. Cross-Platform CI Parity Gate

[`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) runs `ubuntu-latest` and `windows-latest` by default (with macOS opt-in via `workflow_dispatch` inputs `include_macos=true` and `macos_runner`):
1. `prepare-test-font` emits the OS matrix and stages permissive Bitstream Charter (`c0648bt_.{pfb,afm}`) as a temporary artifact (never committed to Git).
2. `build-and-test` installs native FreeType/FLTK build deps on each OS, runs `cargo test --workspace`, builds `wp-gui`, captures 4 headless `--dump-canvas` SHA-256 digests (`fallback_plain`, `fallback_reveal`, `type1_plain`, `type1_reveal`) plus a native FLTK window smoke draw (`native_gui_smoke`, under `xvfb-run` on Linux and natively on Windows/macOS; `--smoke-exit-ms 1500`) on `tests/fixtures/phase2_gate.wpd`.
3. `verify-canvas-parity` asserts exact `rgba_sha256` equality across every OS in the matrix for all 5 cases.

### Verified Linux ↔ Windows Bit-Exact Parity Results

Verified end-to-end on green GitHub Actions run [`52596285112`](https://github.com/skgsara/wordexact/actions/runs/52596285112) (`eb77c95`, where `Verify Cross-Platform Bit-Exact Canvas Parity` ran and passed across `ubuntu-latest` and `windows-latest`), consistent with runs [`52587444557`](https://github.com/skgsara/wordexact/actions/runs/52587444557) (`8a8bcee`) and [`52590571646`](https://github.com/skgsara/wordexact/actions/runs/52590571646) (`0aea8d8`), at `850x600`, `100 DPI`, `--hide-cursor` on `tests/fixtures/phase2_gate.wpd`:

| Case | Resolved Font | Linux (`ubuntu-latest`) & Windows (`windows-latest`) `rgba_sha256` | Parity |
| --- | --- | --- | :---: |
| `fallback_plain` | *(fallback)* | `b58a765e696f9df8e9be86781de30ac61ab85ac42eae67b674ded204266afad1` | **MATCH** |
| `fallback_reveal` | *(fallback)* | `e92b555f5a42f97b3c10dac37cb4e4e0c244c60c2a48eb3241fcb848b9c83353` | **MATCH** |
| `type1_plain` | `CharterBT-Roman` | `8da70f078f4408fa2dee3505a2f979b86dee55f7f90422ee3189bd29672bec26` | **MATCH** |
| `type1_reveal` | `CharterBT-Roman` | `82678a3902819bd995d940f4538775d04f02bfc630a07afc45db0361a4e9afd9` | **MATCH** |
| `native_gui_smoke` | `CharterBT-Roman` | `82678a3902819bd995d940f4538775d04f02bfc630a07afc45db0361a4e9afd9` | **MATCH** |

Both `ubuntu-latest` and `windows-latest` passed `cargo test --workspace`, built `wp-gui`, and reported `gui_drawn: true`, `draw_count: 1` matching `type1_reveal` bit-for-bit.

### Deferred macOS CI Note
Both `macos-latest` (arm64, run `52587444557`) and `macos-15-intel` (x86_64, run `52590571646`) were cancelled after 15m 01s queued with zero steps executed (`"The job was not acquired by Runner of type hosted even after multiple attempts"`) due to the December 2026 GitHub-wide hosted macOS runner capacity outage. macOS CI is temporarily opt-in (`include_macos=true`) and can be re-run once GitHub restores hosted macOS runner availability:

```bash
gh workflow run ci.yml -R skgsara/wordexact --ref main -f include_macos=true
```
