# WordPerfect 8.1 for Linux — Rust Rewrite Roadmap

## Architectural Rules
- **Core Parity:** `.wpd` binary output, Reveal Codes stream, pagination, and PostScript/PDF export MUST be bit-for-bit/layout-identical across macOS, Windows, and Linux.
- **UI Strategy:** Hybrid — `fltk-rs` for Motif-style window chrome/dialogs; custom pure-Rust pixel buffer (`wp-render`) for the document view and Reveal Codes pane.
- **Verification:** Every feature milestone must be verified against the real WP 8.1 binary running in `Xvfb` (via `xwp8users.com` compatibility setup) or via Ghidra decompilation notes in `docs/re/`.

---

## Phase 0: Reference Lab & Binary Triage
- [x] Run `scripts/setup_reference.sh` to extract `wp-full_8.1-12_i386.deb` and `fonts-*` into `reference/`.
- [x] Run triage (`file`, `ldd`, `nm`, `strings`) on `xwp` and its shared libraries; log findings in `docs/re/00-triage.md`.
- [x] Verify the real WP 8.1 binary launches in headless `Xvfb` and can open/save a `.wpd` file.
- [x] Set up headless Ghidra (`analyzeHeadless`) to generate an initial function/symbol map in `docs/re/01-symbols.md`.

## Phase 1: Minimal `.wpd` & Reveal Codes Engine (`wp-core`)
- [x] Implement `.wpd` prefix header, document area, and index packet parser/writer (cross-referencing `libwpd` and Ghidra).
- [x] Model WordPerfect's linear streaming token buffer (characters + paired/unpaired Reveal Codes: `[Bold On]`, `[Bold Off]`, `[HRt]`, `[SRt]`, `[Tab]`, `[Margin]`).
- [x] Implement cursor navigation and basic text insertion/deletion over the token stream.
- [x] **Gate:** Round-trip test — open a real WP 8.1 `.wpd` file in `wp-cli`, save it back out, and verify the real WP 8.1 opens it cleanly.

## Phase 2: Font Metrics & Pixel-Exact Canvas (`wp-render`)
- [x] Load extracted Corel Type 1 fonts (`.pfb`/`.afm`) in `wp-render` using FreeType with fixed hinting/rasterization settings across all OSes.
- [x] Reverse-engineer WP 8.1's line-breaking, word-wrap, and WPU (WordPerfect Units, 1200 units/inch) coordinate math.
- [x] Render a single-page document and the bottom **Reveal Codes** split pane to an in-memory RGBA buffer (`PNG` exportable via `wp-cli`).
- [x] **Gate:** Visual diff of a 1-page formatted document rendered by `wp-cli` vs. a screenshot of real WP 8.1 in `Xvfb`.

## Phase 3: Hybrid FLTK Desktop Shell (`wp-gui`)
- [x] Build the main `fltk-rs` window with classic 1990s Motif-style bevels, menu bar (`File`, `Edit`, `View`, `Insert`, `Format`, `Tools`, `Window`, `Help`), and status bar.
- [x] Embed a custom FLTK widget that blits `wp-render`'s RGBA framebuffer via `fl_draw_image()`.
- [x] Wire keyboard events, blinking cursor, mouse selection, and `Alt+F3` (toggle Reveal Codes).
- [x] **Gate:** Compile and run natively on Linux, macOS, and Windows with identical document canvas rendering. *(Linux & Windows CI bit-exact parity verified across all 5 cases; macOS CI opt-in via `workflow_dispatch` until GitHub resolves the Dec 2026 hosted macOS runner outage.)*

## Phase 4: Automated Differential Testing (`wp-cli`)
- [x] Build a JSON command interface in `wp-cli` (open, type, apply format code, save `.wpd`, dump PNG, export PS/PDF).
- [x] Write a test runner script that replays identical keystroke sequences in both real WP 8.1 (`Xvfb` + `xdotool`) and `wp-cli`, then compares `.wpd` bytes and rendered pixels.

## Phase 5: Feature Parity Expansion (Iterative)
- [x] Multi-page pagination, headers/footers, and page numbering.
- [x] Tables, columns, and styles.
- [x] PostScript / PDF export engine matching WP 8.1's exact page layout.
- [x] Macro engine & remaining preference dialogs.
