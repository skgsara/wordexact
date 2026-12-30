# wordexact

Clean-room-style Rust reimplementation of **WordPerfect 8.1 for Linux**, targeting **bit-for-bit `.wpd` / PDF parity** and **pixel-exact document canvas rendering** across macOS, Windows, and Linux.

Uses a **Hybrid UI architecture**: `fltk-rs` provides the classic Motif-style window chrome, menus, and dialogs, while `wp-render` renders the document page and Reveal Codes split pane into a pure-Rust RGBA pixel buffer blitted via `fl_draw_image()`.

> **Status: in development, not ready for release.** wordexact does not yet reach WP 8.1 parity. A check against the real program found large gaps in file compatibility, display, speed and features: see [the audit](docs/AUDIT-2026-12-30.md) and [ROADMAP.md](ROADMAP.md) Phases 10-15.

## Workspace Crates

| Crate | Role | Rendering / GUI Deps |
| --- | --- | --- |
| [`crates/wp-core`](crates/wp-core) | Headless document model, Reveal Codes token stream, WPU (1200 units/inch) geometry, `.wpd` binary I/O (`0x12` Document Summary), 10-category preferences INI codec, PerfectScript macro engine/recorder, Graphics Boxes, WPG/raster/EPS codecs, vector draw/charts, Equation Editor, Table Pro/formulas, Spell/QuickCorrect/Thesaurus, Mail Merge/Envelopes/Labels/Sort, OLE2/WP4.2–5.1/RTF/HTML5/Plain Text/XOR converters, native OS print planning/spooling, deterministic PostScript/PDF 1.4 export, and SHA-256 | **None** (`serde`, `serde_json`, `thiserror`, `png` only — zero GUI/OS rendering deps) |
| [`crates/wp-render`](crates/wp-render) | FreeType Type 1 (`.pfb`/`.afm`) font loader and pure-Rust RGBA8 software renderer + PNG export | FreeType, `png` (no OS GUI) |
| [`crates/wp-gui`](crates/wp-gui) | `fltk-rs` Motif-style desktop shell (`Scheme::Base`) blitting `wp-render`'s framebuffer | `fltk` |
| [`crates/wp-cli`](crates/wp-cli) | Headless CLI (`info`, `inspect`, `layout`, `roundtrip`, `render`, `export-ps`, `export-pdf`, `diff-wpd`, `play-macro`, `inspect-macro`, `encode-macro`, `generate`, `compare`, `recalc`, `inspect-graphic`, `spell-check`, `thesaurus`, `mail-merge`, `sort`, `convert`, `print`, `bench`) and stateful JSON line-protocol harness (`json`) for differential testing | `clap`, `serde_json` |

## Quick Start

```bash
cargo build --workspace
cargo test --workspace

# Inspect engine metadata or a .wpd file's header/packets/tokens
cargo run -p wp-cli -- info --wpd tests/fixtures/minimal_hello.wpd
cargo run -p wp-cli -- inspect --wpd tests/fixtures/margins_and_attrs.wpd

# Lay out a .wpd document in WPU coordinates (JSON line breaks & metrics)
cargo run -p wp-cli -- layout --wpd tests/fixtures/phase2_gate.wpd

# Round-trip a .wpd file and verify token/text equality
cargo run -p wp-cli -- roundtrip --in tests/fixtures/minimal_hello.wpd --out /tmp/out.wpd

# Export deterministic PostScript (DSC 3.0) or PDF 1.4 (optional Type 1 embedding, page subsets, metadata), or canonically diff two .wpd files
cargo run -p wp-cli -- export-ps --wpd tests/fixtures/phase5_m3_export_layout.wpd --out /tmp/out.ps --embed-fonts
cargo run -p wp-cli -- export-pdf --wpd tests/fixtures/phase5_m3_export_layout.wpd --out /tmp/out.pdf --embed-fonts --pages 2-3 --reverse --title "Export Gate" --author "wordexact"
cargo run -p wp-cli -- diff-wpd --a tests/fixtures/minimal_hello.wpd --b /tmp/out.wpd

# Inspect or replay a clean-room PerfectScript .wcm macro
cargo run -p wp-cli -- inspect-macro --macro tests/macros/01_formatting_and_layout.wcm
cargo run -p wp-cli -- play-macro --macro tests/macros/01_formatting_and_layout.wcm --out /tmp/macro_out.wpd

# Render a document + Reveal Codes pane headlessly to PNG
cargo run -p wp-cli -- render --wpd tests/fixtures/phase2_gate.wpd --out /tmp/preview.png --reveal-codes

# Run Phase 7 20-page headless micro-benchmarks (gap buffer, delta undo, incremental layout, lazy AFM, glyph LRU, PS/PDF)
cargo run --release -p wp-cli -- bench --pages 20

# Launch the Motif-style hybrid FLTK desktop shell (accepts multiple .wpd files for MDI tabs)
cargo run -p wp-gui -- tests/fixtures/phase2_gate.wpd

# Deterministic headless canvas dump / smoke test (flags: --font-dir, --dpi, --canvas-size WxH,
# --prefs <ini>, --macro <wcm>, --ruler, --tabs, --cascade, --draft, --two-page, --reveal-codes / --no-reveal-codes,
# --fit-page, --no-margin-guides, --hide-cursor, --dump-canvas <png>, --smoke-exit-ms <ms>, --smoke-dump-canvas <png>)
cargo run -p wp-gui -- --canvas-size 850x568 --hide-cursor --dump-canvas /tmp/gui_canvas.png tests/fixtures/phase2_gate.wpd
```

### Real-World WP `<= 8.1` Test Corpus (`corpus-v1`)

Download the pinned public-domain / permissively licensed [corpus-v1 release](https://github.com/skgsara/wordexact/releases/tag/corpus-v1) (335 unique files, 8.24 MiB compressed) into gitignored `reference/corpus/` and run the `wp-cli` differential stress test:

```bash
python3 scripts/fetch_wpd_corpus.py --from-release
cargo build -p wp-cli
python3 scripts/test_wpd_corpus.py
```

## Reference Lab & Live WP 8.1 Oracle

All copyrighted reference assets live strictly inside `/reference/` (gitignored except [reference/NOTES.md](reference/NOTES.md)). Clean-room analysis notes live in [docs/re/](docs/re/README.md).

```bash
# 1. Download/extract Corel Linux 1.2 WP 8.1 + fonts into reference/wp81/
./scripts/setup_reference.sh

# 2. Launch native 32-bit WP 8.1 in Docker (--tmpfs) against host Xvfb
./scripts/run_wp81_xvfb.sh --screenshot reference/wp81_shot.png [optional.wpd]

# 3. Run Phase 2 line-wrap & visual diff against live WP 8.1
python3 scripts/diff_phase2_visual.py tests/fixtures/phase2_gate.wpd tests/fixtures/minimal_hello.wpd tests/fixtures/margins_and_attrs.wpd

# 4. Run Phase 3 live Xvfb GUI verification (fl_draw_image blit parity, Alt+F3, typing, drag select, Ctrl+S)
cargo build -p wp-gui -p wp-cli
python3 scripts/test_phase3_gui_xvfb.py

# 5. Run Phase 4 automated differential replay (live WP 8.1 vs wp-cli json, or offline CI mode)
python3 scripts/diff_phase4_replay.py
python3 scripts/diff_phase4_replay.py --wp-cli-only

# 6. Run Phase 5 Milestone 1 (multi-page, headers/footers, page numbers) verification
python3 scripts/diff_phase5_multipage.py
python3 scripts/diff_phase5_multipage.py --wp-cli-only

# 7. Run Phase 5 Milestone 2 (tables, columns, styles) verification
python3 scripts/diff_phase5_m2.py
python3 scripts/diff_phase5_m2.py --wp-cli-only

# 8. Run Phase 5 Milestone 3 (PostScript/PDF export engine & Type 1 embedding) verification
python3 scripts/diff_phase5_m3.py --cross-open-check
python3 scripts/diff_phase5_m3.py --wp-cli-only

# 9. Run Phase 5 Milestone 4 (macros, preferences, find/replace, case, summary 0x12) verification
python3 scripts/diff_phase5_m4.py --live-cross-play
python3 scripts/diff_phase5_m4.py --wp-cli-only

# 10. Run Phase 6 live Xvfb GUI verification (icons, Property Bar, Ruler Bar, page jump, QuickMenu, Preferences Hub)
python3 scripts/test_phase6_gui_xvfb.py

# 11. Run Phase 7 live Xvfb MDI verification & constrained Docker benchmark vs live 32-bit xwp
cargo build --release --workspace
python3 scripts/test_phase7_mdi_xvfb.py
python3 scripts/bench_phase7_vs_xwp.py --cpu-cap 0.10 --mem-cap-mb 24 --trials 3

# 12. Phase 8 optional Linux no-pango build (< 16 MiB RSS) & 3-arch local parity check
cargo build --release -p wp-gui --features no-pango
python3 scripts/bench_phase7_vs_xwp.py --wordexact-only --cpu-cap 0.10 --mem-cap-mb 16 --trials 3 --out-dir reference/phase8_bench_nopango
python3 scripts/verify_ci_parity.py --reports-dir reference/phase8_ci_local/out --platforms linux-x86_64,linux-i686,linux-armv7 --expected-freetype 2.13.2

# 13. Phase 9 Milestone 1 (M2/M3 layout fixes, tabs, indents, hyphenation, keep/advance/delay, Draft/Two-Page, WP charsets)
python3 scripts/diff_phase9_m1.py --live-oracle --gui-xvfb --font-dir reference/wp81/usr/X11R6/lib/X11/fonts/Type1
python3 scripts/diff_phase9_m1.py --wp-cli-only --font-dir reference/wp81/usr/X11R6/lib/X11/fonts/Type1

# 14. Phase 9 Milestone 2 (footnotes/endnotes, watermarks, comments, bookmarks, hyperlinks, outlines/counters, TOC/Index/TOA/XRef, master/subdocs, compare)
python3 scripts/diff_phase9_m2.py --live-oracle --gui-xvfb --font-dir /usr/share/fonts/X11/Type1
python3 scripts/diff_phase9_m2.py --wp-cli-only --font-dir /usr/share/fonts/X11/Type1

# 15. Phase 9 Milestone 3 (graphics boxes, WPG/raster/EPS codecs, vector draw/charts, equations, Table Pro & floating cells)
python3 scripts/diff_phase9_m3.py --wp-cli-only --gui-xvfb --font-dir /usr/share/fonts/X11/Type1

# 16. Phase 9 Milestone 4 (proofing, QuickCorrect, thesaurus, mail merge, envelopes/labels, sort, converters, print, full macro)
python3 scripts/diff_phase9_m4.py --wp-cli-only --gui-xvfb --font-dir /usr/share/fonts/X11/Type1
python3 scripts/diff_phase9_m4.py --corpus-legacy --wp-cli target/release/wp-cli
```

See [reference/NOTES.md](reference/NOTES.md) for required runtime `.deb`s, the `overlayfs` + `libc5` `getcwd()` `--tmpfs` workaround, and Ghidra 12.1.4 headless analysis commands.

## Roadmap Status

See [ROADMAP.md](ROADMAP.md) for full milestones and phase gates. "Complete" below means implemented and tested inside wordexact; the [2026-12-30 audit](docs/AUDIT-2026-12-30.md) lists where that does not match real WP 8.1.

- **Phase 0 — Reference Lab & Binary Triage:** Complete (`docs/re/00-triage.md`, `docs/re/01-symbols.md`, live Docker + `Xvfb` oracle verified with `.wpd` open/save round-trip).
- **Phase 1 — Minimal `.wpd` & Reveal Codes Engine (`wp-core`):** Complete (`docs/re/02-wpd-format.md`, `docs/re/03-corpus-testing.md`; live WP 8.1 Gate A–D round-trip verification and 335-file `corpus-v1` stress test passing 100% with 0 panics).
- **Phase 2 — Font Metrics & Pixel-Exact Canvas (`wp-render`):** Complete (`docs/re/04-font-metrics-layout.md`; 100% line-wrap parity across `phase2_gate.wpd`, `minimal_hello.wpd`, and `margins_and_attrs.wpd`, 1px-tolerant ink F1 `0.909–0.980`, `<= 1.16 px` baseline delta; later improved on `phase2_gate.wpd` to `f1_1px = 0.9331` / `max_dxR = 3 px` in Phase 4).
- **Phase 3 — Hybrid FLTK Desktop Shell (`wp-gui`):** Complete for Linux & Windows (`docs/re/05-hybrid-gui-shell.md`; `0` differing pixels on `850x568` `fl_draw_image()` blit parity in `Xvfb`, and bit-for-bit Linux ↔ Windows CI parity across all 5 cases in [`.github/workflows/ci.yml`](.github/workflows/ci.yml)). macOS CI is opt-in via `workflow_dispatch` (`include_macos=true`) pending GitHub's Dec 2026 hosted macOS runner outage.
- **Phase 4 — Automated Differential Testing (`wp-cli`):** Complete (`docs/re/06-differential-testing.md`; 6/6 live WP 8.1 replay scenarios passing canonical `.wpd` byte parity, exact line-wrap parity, `f1_1px = 0.9570–0.9908`, `0`-px Ghostscript PS↔PDF parity, live `--cross-open-check`, and bit-for-bit Linux ↔ Windows CI parity on run [`52605589642`](https://github.com/skgsara/wordexact/actions/runs/52605589642) — 34/34 `[MATCH]`).
- **Phase 5 — Feature Parity Expansion (Iterative):**
  - **Milestone 1 (multi-page pagination, headers/footers, page numbering):** Complete (`docs/re/07-multipage-headers-pagenum.md`, CI run [`52618653850`](https://github.com/skgsara/wordexact/actions/runs/52618653850) — 40/40 `[MATCH]`).
  - **Milestone 2 (tables, columns, and styles):** Complete (`docs/re/08-tables-columns-styles.md`, CI run [`52629595633`](https://github.com/skgsara/wordexact/actions/runs/52629595633) — 46/46 `[MATCH]`).
  - **Milestone 3 (PostScript / PDF export engine):** Complete (`docs/re/09-postscript-pdf-export.md`; Type 1 `.pfb`/`.afm` embedding, 27-slot CP1252 WinAnsi parity, arbitrary RGB, mixed Portrait/Landscape/Portrait orientations, `/PageLabels`, deterministic `/Info`, `0`-px Ghostscript 100/300 DPI parity, live WP 8.1 cross-open & 49/49 corpus stress, CI run [`52642469316`](https://github.com/skgsara/wordexact/actions/runs/52642469316) — 52/52 `[MATCH]`).
  - **Milestone 4 (macro engine & remaining preference dialogs):** Complete (`docs/re/10-macros-and-preferences.md`; clean-room PerfectScript interpreter & `.wcm` codec/recorder with live-verified `Italics!` / `AttributeRelativeSizeToggle` / `AttributePositionToggle`, 10-category Motif Preferences hub & deterministic `LF`-only INI codec, Find/Replace, Convert Case, Go To, interactive Font chooser, `0x12` Extended Document Summary, 9/9 live WP 8.1 cross-play & cross-open checks, CI run [`52656902708`](https://github.com/skgsara/wordexact/actions/runs/52656902708) — 58/58 `[MATCH]`).
- **Phase 6 — Authentic WP 8.1 FLTK GUI & Clean-Room Motif Icon Set (`wp-gui`):** Complete (`docs/re/11-motif-gui-and-icons.md`; 40 clean-room 16-color VGA/Motif icons + etched disabled variants, 22-icon Toolbar with QuickTips, context-sensitive Property Bar, toggleable `Alt+Shift+F3` / `--ruler` Ruler Bar, scrollbar `@-38|>`/`@-32|>` page-jump buttons, interactive 4-well Application Bar, static Document/Reveal Codes QuickMenus, and illustrated 10-icon Preferences Hub; 5/5 live `Xvfb` checks passing with `0` diff blit px, leaving `wp-core`/`wp-render` untouched).
- **Phase 7 — Core Performance Architecture, MDI & Head-to-Head Benchmark vs `xwp`:** Complete (`docs/re/12-performance-mdi-benchmark.md`; pure-safe `GapBuffer<Token>`, bounded delta `UndoLog` `5,056×` smaller on 20-page docs, `Document::doc_id()` cache guard, `AfmHeader` lazy indexing `10.15 ms` / `0 → 3` AFMs on Corel 504-AFM corpus, `IncrementalLayoutCache` `15.3×–44.4×` speedup rebuilding `1` page, 1-bit packed glyph LRU `3,891 B` for 90 glyphs, persistent `PixelBuffer` + `1 px` caret dirty-rect repaint, single-buffer Motif MDI tabs & cascaded child windows `5/5` debug & release in `Xvfb`, stripped LTO `2.8 MiB` `wp-gui` vs `7.8 MiB` `xwp`, and constrained Docker benchmark at `0.10` CPU / `24 MiB`: **2.8× faster** cold startup, **3.1× faster** multipage open, `20.11 MiB` 5-doc MDI Peak RSS with `+0.43 MiB` delta for 4 extra docs; **83/83** debug & release tests passing with 0 warnings and all **58/58** offline CI parity checks green).
- **Phase 8 — 9-Platform Build & Bit-Exact Parity Matrix:** Complete for Linux & Windows; 2 macOS targets opt-in (`docs/re/13-cross-platform-parity-matrix.md`; pure-integer `wp-render` with `0` floats, statically bundled FreeType `2.13.2` via `freetype-sys-nopng 0.24.0` + `ft_ffi.rs` + Linux `hide_ft.map` ELF symbol isolation, 32-bit overflow audit & streaming SHA-256, optional Linux `no-pango` FLTK build + `BLIT_STRIP_ROWS = 32` strip-blitting achieving **`14.61 MiB`** cold / **`14.93 MiB`** multipage / **`15.24 MiB`** 5-doc MDI Peak RSS inside `16 MiB` Docker cap with full host fontconfig and `0` OOMs; **85/85** debug & release tests with 0 warnings; live GitHub Actions run [`52684111180`](https://github.com/skgsara/wordexact/actions/runs/52684111180) (`0a2dca9`): **58/58 `[MATCH]`** bit-for-bit across `linux-x86_64`, `linux-aarch64`, `linux-i686`, `linux-armv7`, `windows-x86_64`, `windows-i686`, and `windows-aarch64`).
- **Phase 9 — Complete WordPerfect 8.1 Feature Parity (Iterative):**
  - **Milestone 1 (typography & layout completeness):** Complete (`docs/re/14-typography-layout-charsets.md`; M2 `0xD3 0x05` mid-line flush `f1_1px=0.8863` and M3 fixed-pitch `0 WPU` auto-leading + truncating `size_50pt / 3` `f1_1px=0.8765` up from `0.7100`, custom tab stops & dot leaders, inline `TabTarget` same-line `CenterOnMargins`+`FlushRight`, multi-tab `Decimal`/`Right`/`Center` wrap math, Left/Hanging/Double indents with line-1 right margin & Back Tab, hyphenation & clean-room H-Zone engine, Keep Together / Widow-Orphan / Center Page, Advance 6 modes, Delay Codes `0xD1 0x15`+`0x08`, Draft & Two-Page Views, all 15 WP Character Sets `Ctrl+W` with verified Set 3/6/7/8 indices, zero-float procedural fallbacks, Box Drawing vector + conditional Base-14 `Symbol`/`/WESymbolToUnicode` export; **91/91** debug & release tests with 0 warnings, **0** floats in `wp-render`, **64/64 `[MATCH]`** local determinism digests, live WP 8.1 cross-open & GUI `Xvfb` suites passing, `no-pango` `FT_SYMBOLS=0`, and **49/49** `--embed-fonts` corpus PDFs / `1,331` pages).
  - **Milestone 2 (long-document & legal/academic tools):** Complete (`docs/re/15-longdoc-legal-academic.md`; Footnotes & Endnotes `0xD7`/`0xDA` + Endnote Placement `0xD3 0x14/15`, Watermarks A/B `0xD6 0x04/05` with `25%` shading and `SUPPRESS_WATERMARK_A = 0x40`, Comments `0xD4 0x1D` → `0x1B` → `0x08` with `#FFFFC8` left-margin bubbles excluded from `pdftotext`, Bookmarks & QuickMark `0xD4 0x25` → `0x09`, Hyperlinks `0xDB 0x40/41` with raised button bevels and PDF `/Annots` `/URI`/`/Dest`, Outlines/Bullets/Counters remapped to collision-free `0xDC 0x50..=0x55`, Generated Lists TOC/Index (`2-4`)/TOA (`passim`)/Cross-References `0xDB 0x50..=0x69` with idempotent fixed-point `generate_document`, Master/Subdocuments `0xDB 0x70..=0x72` with PID remap & cycle guard, and Document Compare LCS/Myers `[Redln]`/`[Stkout]` Accept/Reject; **95/95** debug & release tests with 0 warnings, **0** floats in `wp-render`, **70/70 `[MATCH]`** local determinism digests and **65/65 `[MATCH]`** unchanged vs M1 CI baseline, live WP 8.1 cross-open `p1_ink_px=4500`, 7-page `[0,0,0,0,0,0,0]` GS parity, all **5/5** `Xvfb` GUI suites, `no-pango` `FT_COUNT=0`, and **49/49** `--embed-fonts` corpus PDFs / `1,415` pages).
  - **Milestone 3 (graphics boxes, images, full tables & equations):** Complete (`docs/re/16-graphics-equations-table-pro.md`; Graphics Boxes `0xDB 0x80` with authentic WP `SquareLeft`/`SquareRight` wrap, borders, shading, and captions; 7 pure-Rust codecs PNG/BMP/JPEG/TIFF/EPS/WPG 1.0/WPG 2.0; clean-room Vector Draw & Chart tool compiling `WEV1` into `0x6F`; pure-integer WP Equation Editor; Table Pro `0xDB 0x82..=0x84` with `Tab`/`Shift+Tab`/`Ctrl+Tab`, row/col insert/delete & formula ref shifting, repeating header rows, custom borders/shading, `#CYCLE!` detection, numeric `IF`/`SUM`/`AVE`/`PMT`, and inline Floating Cells `0xDB 0x85/86`; conditional PDF `/XObject /Image /ASCIIHexDecode` embedding; 8 Motif modal dialogs with live `wp-render` previews; and Windows `pdftotext -enc UTF-8` CI fix; **105/105** debug & release tests with 0 warnings, **0** floats in `wp-render`, 3-page `[0,0,0]` GS parity, all **6/6** `Xvfb` GUI suites, **49/49** `--embed-fonts` corpus PDFs / `1,416` pages, **183/183** real corpus `0x6F` WPG 2.0 packets decoded with `0` panics, and live GitHub Actions CI run [`52765625235`](https://github.com/skgsara/wordexact/actions/runs/52765625235) (`5bb5f54`): **76/76 `[MATCH]`** across `linux-x86_64`, `linux-aarch64`, `linux-i686`, `linux-armv7`, `windows-x86_64`, `windows-i686`, and `windows-aarch64`).
  - **Milestone 4 (proofing, mail merge, converters & native printing):** Complete (`docs/re/17-proofing-merge-converters-printing.md`; clean-room Spell-As-You-Go & Spell Checker with English lexicon + morphology + Hunspell `.dic`/`.aff` and pure-integer wavy red squiggles `[220,20,20,255]`, QuickCorrect as-you-type + batch, Thesaurus + custom `.ths` & recursive drill-down UI, Mail Merge `0xDB 0x90..=0x9B` with `IF`/`IFBLANK`/`IFNOTBLANK`/`ELSE`/`ENDIF`/`NEXTRECORD`/`DATE` & blank-line removal, #10–DL Envelopes with pure-integer USPS POSTNET WPG 2.0 barcode, Avery 5160–5167 Labels, Multi-Key Sort, OLE2 CFBF v3/v4 / WP 4.2–5.1 / bidirectional RTF 1.5, HTML5 & Plain Text (UTF-8/UTF-16/CP1252) / XOR-encrypted `.wpd` converters, native OS printing via CUPS `lp`/`lpr`/`lpstat` and Win32/PowerShell raw spooling, full M1–M4 PerfectScript macro coverage, and `wp-cli` 8 MiB main-thread stack fix (`fc23cd3`); **120/120** debug & release tests with 0 warnings, **0** floats in `wp-render`, `no-pango` `5.8 MiB` / `FT_SYMBOLS=0` / `25` libs, **9/9** offline diff suites with `[0]` GS on M4 envelope & `[0,0,0]` on M3, **7/7** `Xvfb` GUI suites, `335`-file `test_wpd_corpus.py`, **284/286** legacy corpus conversions with `0` panics, and live GitHub Actions CI run [`52778553250`](https://github.com/skgsara/wordexact/actions/runs/52778553250) (`fc23cd3`): **82/82 `[MATCH]`** across `linux-x86_64`, `linux-aarch64`, `linux-i686`, `linux-armv7`, `windows-x86_64`, `windows-i686`, and `windows-aarch64`).

## Hard Clean-Room Rules

- **Never commit** Corel Linux ISOs, `.deb` packages, `xwp` binaries, Corel Type 1 fonts (`.pfb`/`.afm`), Ghidra project databases (`*.rep`, `*.gpr`), `.wprc/` state, proprietary Corel `.wcm` files, or non-fixture `.wpd` files.
- Only small synthetic clean-room `.wpd` fixtures are allowed in [tests/fixtures/](tests/fixtures/README.md), and clean-room uncompiled `.wcm` fixtures in [tests/macros/](tests/macros/README.md).
- Keep `crates/wp-core` strictly free of GUI and OS-specific rendering dependencies.
- Run `cargo test --workspace` after every code change. See [AGENTS.md](AGENTS.md) for full agent instructions.

## License

Licensed under either the [MIT license](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at your option. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for included software.
