# WordPerfect 8.1 for Linux — Rust Rewrite Roadmap

## Architectural Rules
- **Core Parity:** `.wpd` binary output, Reveal Codes stream, pagination, and PostScript/PDF export MUST be bit-for-bit/layout-identical across macOS, Windows, and Linux.
- **UI Strategy:** Hybrid — `fltk-rs` for Motif-style window chrome/dialogs; custom pure-Rust pixel buffer (`wp-render`) for the document view and Reveal Codes pane.
- **Verification:** Every feature milestone must be verified against the real WP 8.1 binary running in `Xvfb` (via `xwp8users.com` compatibility setup) or via Ghidra decompilation notes in `docs/re/`.
- **Supported Platform Targets:**
  - **macOS:** `x86_64`, `arm64` *(CI opt-in until GitHub restores hosted macOS runner capacity)*
  - **Linux:** `x86` (`i686`), `x86_64`, `arm` (`armv7`), `arm64` (`aarch64`)
  - **Windows:** `x86` (`i686`), `x86_64`, `arm64` (`aarch64`)
- **Long-Term Performance & Memory Benchmark:** Under the hardware performance/memory envelope of WordPerfect 8.1 for Linux's minimum requirements (486/Pentium-class CPU cap, 16–24 MB RAM budget), `wordexact` must match or exceed original 32-bit `xwp` speed and stay within budget across startup, open, sustained typing, scrolling, Reveal Codes toggle, and PS/PDF export.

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

## Phase 6: Authentic WP 8.1 FLTK GUI & Clean-Room Motif Icon Set (`wp-gui`)
- [x] Add cohesive clean-room 16-color Motif pixel-art icons (`crates/wp-gui/src/icons.rs`: 30× `16×16` toolbar/property-bar icons + 10× `24×24` Preferences Hub icons + classic etched disabled variants).
- [x] Implement two-tier **Toolbar** (icon buttons, Motif dividers, pale-yellow QuickTips) and context-sensitive **Property Bar** (Font Face, Font Size, B/I/U, Justification, Line Spacing, QuickStyle, Zoom, Font dialog).
- [x] Implement toggleable **Ruler Bar** (`View -> Ruler Bar` / `Alt+Shift+F3` / `--ruler`) aligned to paper geometry with inch/metric ticks, default tab markers, and draggable Left/Right margin triangles.
- [x] Add vertical scrollbar **Page Up / Page Down** jump buttons, interactive clickable 4-well **Application Bar** (honoring `Preferences::app_bar`), **QuickMenus** (right-click context menus on Document & Reveal Codes panes), and illustrated 10-icon **Preferences Hub**.
- [x] **Gate:** Pass `cargo test --workspace`, updated `scripts/test_phase3_gui_xvfb.py`, new `scripts/test_phase6_gui_xvfb.py` (including visual inspection), and preserve all 58/58 offline CI bit-exact parity digests.

## Phase 7: Core Performance Architecture, MDI & Head-to-Head Benchmark vs `xwp`
- [x] Replace `Vec<Token>` edits with a **gap buffer** for `O(1)` typing locality and replace whole-document undo snapshots with a compact **delta undo log**.
- [x] Cache `DocumentLayout` incrementally, reuse a persistent `PixelBuffer` with dirty-rect repaint (decoupling cursor blink to a tiny caret rect), add lazy AFM indexing and a bounded 1-bit packed glyph LRU cache.
- [x] Implement **MDI multi-document tabs/windows** (`Window -> Cascade`, multiple open `.wpd` buffers) on top of the low-memory architecture.
- [x] Tune `[profile.release]` (`lto`, `codegen-units = 1`, `strip`) and build an automated speed + Peak RSS benchmark harness comparing `wordexact` directly against live 32-bit `xwp` under identical constrained CPU/RAM caps.

## Phase 8: 9-Platform Build & Bit-Exact Parity Matrix
- [x] Convert remaining `f32` rounding in `wp-render` (`renderer.rs`, `buffer.rs`) to pure integer arithmetic to eliminate x87/FMA drift across `i686`/`armv7`/`aarch64`/`x86_64`.
- [x] Pin/vendor a single FreeType version across all platforms and complete a 32-bit overflow audit (`checked_mul` / `try_from`).
- [x] Enable optional Linux `no-pango` FLTK build and expand CI matrix to Linux (`i686`, `x86_64`, `armv7`, `aarch64`) and Windows (`i686`, `x86_64`, `aarch64`), with macOS (`x86_64`, `arm64`) ready to enable once GitHub restores hosted macOS runners.

## Phase 9: Complete WordPerfect 8.1 Feature Parity (Iterative Milestones M1–M4)
- [x] **M1 (Typography & Layout Completeness):** Fixed known M2/M3 layout deltas (`0xD3 0x05` mid-line flush → `f1_1px=0.8863`; fixed-pitch `0 WPU` auto-leading + truncating `size_50pt / 3` → `f1_1px=0.8765`, up from `0.7100`), custom tab stops & dot leaders (`0xD3 0x04`, `0xE0`, `0xD4 0x00`/`0x1E`, inline `TabTarget` same-line `CenterOnMargins`+`FlushRight`, multi-tab `Decimal`/`Right`/`Center` wrap math), Left/Hanging/Double indents (line-1 right margin) & Back Tab, hyphenation (`0xD3 0x02/03/06`, `0x82/84/86/90`, clean-room H-Zone engine), Keep Together / Widow-Orphan / Center Page, Advance (6 modes), Delay Codes (`0xD1 0x15` + `0x08`), Draft & Two-Page Views, all 15 WP Character Sets (`Ctrl+W`, verified Set 3/6/7/8 indices, zero-float procedural fallbacks, Box Drawing vector + conditional Base-14 `Symbol`/`/ToUnicode` export). Verified **91/91** debug & release tests (0 warnings), **64/64 `[MATCH]`** determinism digests, live WP 8.1 cross-open & M2/M3 oracles, GUI `Xvfb` suites, `no-pango` (`FT_SYMBOLS=0`), and 49/49 `--embed-fonts` corpus PDFs (`1,331` pages). *(See [`docs/re/14-typography-layout-charsets.md`](docs/re/14-typography-layout-charsets.md).)*
- [x] **M2 (Long-Document & Legal/Academic Tools):** Footnotes & Endnotes (`0xD7 0x00..=0x03`, `0xDA 0x0E..=0x11`, Endnote Placement `0xD3 0x14/15`), Watermarks A/B (`0xD6 0x04/05`, `0xD4 0x19` 25% shading, `SUPPRESS_WATERMARK_A = 0x40`), Comments (`0xD4 0x1D` → `0x1B` → `0x08`, `#FFFFC8` bubble, excluded from `pdftotext`), Bookmarks & QuickMark (`0xD4 0x25` → `0x09`), Hyperlinks (`0xDB 0x40/41`, button bevel, PDF `/Annots` `/URI`/`/Dest`), Outlines / Bullets & Numbering / Counters (`0xDC 0x50..=0x55`, remapped off WP 6–8 `0xDC 0x11` collision), Generated Lists (TOC, Index w/ `2-4` collapsing, TOA w/ `passim`, Cross-References, idempotent fixed-point `generate_document`), Master/Subdocuments (PID remap & cycle guard), and Document Compare (LCS/Myers Word/Phrase/Sentence/Paragraph, `[Redln]`/`[Stkout]`, Accept/Reject). Verified **95/95** debug & release tests (0 warnings), **0** floats in `wp-render`, **70/70 `[MATCH]`** determinism digests (`65/65` unchanged vs M1 baseline), live WP 8.1 cross-open (`p1_ink_px=4500`), 7-page `[0,0,0,0,0,0,0]` GS parity, all 5 `Xvfb` GUI suites, `no-pango` (`FT_COUNT=0`), and 49/49 `--embed-fonts` corpus PDFs (`1,415` pages). *(See [`docs/re/15-longdoc-legal-academic.md`](docs/re/15-longdoc-legal-academic.md).)*
- [x] **M3 (Graphics Boxes, Images, Full Tables & Equations):** Graphics Boxes (`0xDB 0x80`, anchors, authentic WP `SquareLeft`/`SquareRight` wrap, borders, shading, captions), 7 pure-Rust codecs (PNG, BMP, JPEG, TIFF, EPS, WPG 1.0/2.0) & PS/PDF `/XObject /Image` embedding, clean-room Vector Draw & Chart tool (`WEV1` in `0x6F`), WP Equation Editor (pure-integer 2D math layout), Table Pro (`0xDB 0x82..=0x84`, `Tab`/`Shift+Tab`/`Ctrl+Tab`, row/col insert/delete w/ ref shifting, repeating header rows, custom borders/shading, spreadsheet formulas w/ `#CYCLE!` detection) & inline Floating Cells (`0xDB 0x85/86`), plus Windows `pdftotext -enc UTF-8` CI fix. Verified **105/105** debug & release tests (0 warnings), **0** floats in `wp-render`, `no-pango` (`FT_COUNT=0`, `25` libs), 3-page `[0, 0, 0]` GS parity, all 8 offline diff scripts, all 6 `Xvfb` GUI suites, **49/49** `--embed-fonts` corpus PDFs (`1,416` pages), **183/183** real corpus `0x6F` WPG 2.0 packets decoded cleanly (`0` panics), and live GitHub Actions CI run [`52765625235`](https://github.com/skgsara/wordexact/actions/runs/52765625235) (`5bb5f54`): **76/76 `[MATCH]`** across all 7 Linux & Windows runners (`71/71` unchanged vs M2 CI baseline `52755813661`). *(See [`docs/re/16-graphics-equations-table-pro.md`](docs/re/16-graphics-equations-table-pro.md).)*
- [x] **M4 (Proofing, Mail Merge, Converters & Native Printing):** Clean-room Spell-As-You-Go & Spell Checker (English lexicon + morphology + Hunspell `.dic`/`.aff`, pure-integer wavy red squiggle `[220,20,20,255]`, `spell_dict_rev` invalidation), QuickCorrect (as-you-type + batch), Thesaurus (+ custom `.ths`, recursive drill-down UI), Mail Merge (`0xDB 0x90..=0x9B`, `.wpd`/table/delimited, `IF`/`IFBLANK`/`IFNOTBLANK`/`ELSE`/`ENDIF`/`NEXTRECORD`/`DATE`, `--fixed-date`, blank-line removal), #10–DL Envelopes (pure-integer USPS POSTNET WPG 2.0 barcode), Avery 5160–5167 Labels, Multi-Key Sort, Converters (OLE2 CFBF v3/v4, WP 4.2/5.0/5.1, bidirectional RTF 1.5/HTML5/Plain Text UTF-8/UTF-16/CP1252, XOR-encrypted `.wpd`), Native OS Printing (CUPS `lp`/`lpr`/`lpstat`, Win32/PowerShell raw spooling, `--dry-run`, `--spool-file`), full M1–M4 PerfectScript macro coverage, and `wp-cli` 8 MiB main-thread stack fix (`fc23cd3`). Verified **120/120** debug & release tests (0 warnings), **0** floats in `wp-render`, `no-pango` (`5.8 MiB`, `FT_SYMBOLS=0`, `25` libs), **9/9** offline diff suites (`[0]` GS on M4 envelope, `[0,0,0]` on M3), **7/7** `Xvfb` GUI suites, `335`-file `test_wpd_corpus.py`, **284/286** legacy corpus conversions (`wp50` 10/10, `wp51` 272/272, `wp42_and_mac` 2/4, `0` panics), and live GitHub Actions CI run [`52778553250`](https://github.com/skgsara/wordexact/actions/runs/52778553250) (`fc23cd3`): **82/82 `[MATCH]`** across all 7 Linux & Windows runners (`76/76` unchanged vs M3 CI baseline `52765625235`; macOS opt-in via `include_macos=true`). *(See [`docs/re/17-proofing-merge-converters-printing.md`](docs/re/17-proofing-merge-converters-printing.md).)*
