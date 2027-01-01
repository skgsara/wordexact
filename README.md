# wordexact

Clean-room-style Rust reimplementation of **WordPerfect 8.1 for Linux**, targeting **bit-for-bit `.wpd` / PDF parity** and **pixel-exact document canvas rendering** across macOS, Windows, and Linux.

Uses a **Hybrid UI architecture**: `fltk-rs` provides the classic Motif-style window chrome, menus, and dialogs, while `wp-render` renders the document page and Reveal Codes split pane into a pure-Rust RGBA pixel buffer blitted via `fl_draw_image()`.

> **Status: in development, not ready for release.** wordexact does not yet reach WP 8.1 parity. A check against the real program found large gaps in file compatibility, display, speed and features: see [the current status](docs/STATUS.md), [the audit](docs/AUDIT-2026-12-30.md) and [ROADMAP.md](ROADMAP.md) Phases 10-15.

The help pages of the program are in [docs/user](docs/user/index.md) (F1 in the program). How packages for Linux and Windows are built and tested is in [docs/re/36-packaging.md](docs/re/36-packaging.md).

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

Download the pinned [corpus-v1 release](https://github.com/skgsara/wordexact/releases/tag/corpus-v1) (335 unique files, 8.24 MiB compressed) into gitignored `reference/corpus/` and run the `wp-cli` differential stress test:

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
cargo build --release -p wp-gui --features no-pango --target-dir target-nopango
python3 scripts/bench_vs_xwp.py --cpu 0.10 --mem 24 --trials 3 --gate

# 12. Phase 8 optional Linux no-pango build
cargo build --release -p wp-gui --features no-pango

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

**The goal is not met yet.** Current figures, known defects and the next steps are in
[docs/STATUS.md](docs/STATUS.md); the plan is [ROADMAP.md](ROADMAP.md); the checks against the real
program are [the audit of 2026-12-30](docs/AUDIT-2026-12-30.md) and
[the goal check of 2026-12-31](docs/AUDIT-2026-12-31.md).

| Phase | State |
|---|---|
| 0 Reference lab, 1 `.wpd` engine, 3 desktop shell, 4 differential testing, 6 Motif look and icons, 8 platform matrix | Done for Linux and Windows. macOS has never run in CI |
| 2 Canvas | Built. Letters are drawn with FreeType and do not match WP's pixels (Phase 13) |
| 5 Pages, tables, columns, styles, export, macros | Built. Parts differ from WP (Phases 11, 13, 14) |
| 7 Speed and memory | Built. Its first benchmark was wrong and its claims are withdrawn (Phase 12) |
| 9 Typography, long documents, graphics, tables, proofing, merge, converters | Built. Features first stored in codes of our own now use WP's codes (Phase 11); parts differ from WP |
| 10 Data safety | Open: gate not passed |
| 11 Native file compatibility | Open: gate not passed |
| 12 Speed and memory against WP 8.1 | Open: slower than WP in some steps, more memory |
| 13 Canvas and print fidelity | Open |
| 14 Missing features and interface | Open: about 84 of WP's 200 menu commands are missing |
| 15 Packaging and release | Not started |

Figures in older notes under `docs/re/` (test counts, binary sizes, `f1_1px` scores, "58/58" to
"82/82" digests) describe the day they were written. Equal digests show that wordexact gives the
same output on every platform, not that it matches WordPerfect.

## Hard Clean-Room Rules

- **Never commit** Corel Linux ISOs, `.deb` packages, `xwp` binaries, Corel Type 1 fonts (`.pfb`/`.afm`), Ghidra project databases (`*.rep`, `*.gpr`), `.wprc/` state, proprietary Corel `.wcm` files, or non-fixture `.wpd` files.
- Only small synthetic clean-room `.wpd` fixtures are allowed in [tests/fixtures/](tests/fixtures/README.md), and clean-room uncompiled `.wcm` fixtures in [tests/macros/](tests/macros/README.md).
- Keep `crates/wp-core` strictly free of GUI and OS-specific rendering dependencies.
- Run `cargo test --workspace` after every code change. See [AGENTS.md](AGENTS.md) for full agent instructions.

## License

Licensed under either the [MIT license](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at your option. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for included software.
