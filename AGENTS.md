# wordexact — Agent Instructions

## Mission
`wordexact` is a reverse-engineered, clean-room-style Rust reimplementation of WordPerfect 8.1 for Linux, targeting macOS, Windows, and Linux with **bit-for-bit `.wpd` / PDF parity** and **pixel-exact document canvas rendering**.

## Hard Rules (Never Violate)
1. **No Copyrighted Assets in Git:** Never commit Corel Linux ISOs, `.deb` packages, `xwp` binaries, Corel Type 1 fonts (`.pfb`/`.afm`), or Ghidra project databases (`*.rep`, `*.gpr`). All reference materials live strictly inside `/reference/` (gitignored except `/reference/NOTES.md`).
2. **Strict Core Decoupling:** `crates/wp-core` must have **zero GUI or OS-specific rendering dependencies**. All `.wpd` parsing/serialization, Reveal Codes stream logic, WPU (1200 units/inch) layout math, and PostScript/PDF generation belong here.
3. **Hybrid UI Boundary:** `crates/wp-gui` uses `fltk-rs` for Motif-style window chrome, menus, and dialogs. The document view and Reveal Codes pane MUST be rendered into an RGBA pixel buffer by `crates/wp-render` (using FreeType with fixed hinting flags) and blitted via `fl_draw_image()`.
4. **Verify Before Advancing:** Run `cargo test --workspace` after every code change. Every behavioral quirk or layout rule implemented from reverse engineering must be documented in `docs/re/` and verified against the live WP 8.1 reference binary in `Xvfb` when possible.

## Workspace Layout
- `crates/wp-core`: Headless document model, Reveal Codes token stream, `.wpd` I/O, pagination/WPU math.
- `crates/wp-render`: Type 1 font loader + pure-Rust RGBA software renderer for document & Reveal Codes panes.
- `crates/wp-gui`: `fltk-rs` desktop shell.
- `crates/wp-cli`: Headless CLI & JSON command harness for automated differential testing against real WP 8.1.
- `docs/re/`: Ghidra notes, binary triage logs, and file format specs.
- `scripts/`: Reference extraction and differential test scripts.
- `tests/fixtures/`: Small synthetic `.wpd` test fixtures (whitelisted in `.gitignore`).
- `tests/scenarios/`: Clean-room JSON keystroke replay scenarios for Phase 4 differential testing.

## Workflow
- Work through `ROADMAP.md` **one milestone at a time**.
- Do not start a new phase until the current phase's **Gate** check passes.

## Reference Oracle & Phase Handoff
- Phase 0 triage and symbol maps are complete in [`docs/re/00-triage.md`](docs/re/00-triage.md) and [`docs/re/01-symbols.md`](docs/re/01-symbols.md).
- Phase 1 `.wpd` binary format spec, corpus round-trip results, and live WP 8.1 Gate A–D verification are complete in [`docs/re/02-wpd-format.md`](docs/re/02-wpd-format.md) (header bytes 14–15 confirmed and serialized as `index_area_ptr = 0x0200`) and [`docs/re/03-corpus-testing.md`](docs/re/03-corpus-testing.md).
- Pinned public-domain WP `<= 8.1` test corpus (`corpus-v1`, 335 unique files, 8.24 MiB compressed): fetch with `python3 scripts/fetch_wpd_corpus.py --from-release` (verified into gitignored `reference/corpus/`) and stress-test with `python3 scripts/test_wpd_corpus.py`. Reproducible release publishing lives in [`.github/workflows/publish-corpus.yml`](.github/workflows/publish-corpus.yml) (manual `workflow_dispatch`).
- Acquire WP 8.1 assets locally with `./scripts/setup_reference.sh` and launch the live headless oracle with `./scripts/run_wp81_xvfb.sh` (see [`reference/NOTES.md`](reference/NOTES.md) for the Docker `--tmpfs` + `Xvfb` setup). Note: in fresh cloud VMs, `/reference/` is gitignored and unpopulated until `scripts/setup_reference.sh` / `fetch_wpd_corpus.py --from-release` are run.
- Phase 2 font metrics, deterministic FreeType monochrome rasterization, WPU layout math, Reveal Codes split-pane visuals, and live WP 8.1 Gate visual diff verification are complete in [`docs/re/04-font-metrics-layout.md`](docs/re/04-font-metrics-layout.md). Reproduce the Gate with `python3 scripts/diff_phase2_visual.py tests/fixtures/phase2_gate.wpd tests/fixtures/minimal_hello.wpd tests/fixtures/margins_and_attrs.wpd`.
- **Phase 3 complete (Linux & Windows; macOS CI deferred):** Hybrid Motif-style `fltk-rs` desktop shell in `crates/wp-gui` (8 menus, toolbar, scrollbars, 3-well `Pg`/`Ln`/`Pos` status bar, custom `DocumentCanvas` blitting `wp-render`'s RGBA8 buffer via `fl_draw_image()`, keyboard shortcuts, 530 ms blinking cursor, paired-attribute-safe selection, `[Select]` Reveal Codes marker, split-divider drag, and `.wpd` open/save) is verified on Linux `Xvfb` via `python3 scripts/test_phase3_gui_xvfb.py` (`0` differing blit pixels; notes in [`docs/re/05-hybrid-gui-shell.md`](docs/re/05-hybrid-gui-shell.md)) and matches bit-for-bit across Linux (`ubuntu-latest`) and Windows (`windows-latest`) in [`.github/workflows/ci.yml`](.github/workflows/ci.yml) (all 5 `rgba_sha256` digests identical). macOS CI is temporarily opt-in (`workflow_dispatch` `include_macos=true`) due to the Dec 2026 GitHub-wide hosted macOS runner outage.
- **Phase 4 complete:** Expanded `wp-cli` JSON command protocol (`type_text`, `press_key`, selection, justification/line spacing, `export_ps`/`export_pdf`, `render_png`, `dump_layout`), canonical `.wpd` differ (`wp-cli diff-wpd`), pure-Rust integer-centipt PostScript/PDF 1.4 exporters (`wp-core::export`), shared `wp-core::sha256_hex`, 6 clean-room scenarios in `tests/scenarios/`, and differential runner `scripts/diff_phase4_replay.py` (live WP 8.1 + `--wp-cli-only` offline CI mode wired into `.github/workflows/ci.yml`). All 6/6 live scenarios pass canonical `.wpd` byte parity, exact line-wrap parity, `dy <= 0.75 px`, `f1_1px = 0.9570–0.9908`, `0`-px Ghostscript PS↔PDF parity, and live WP 8.1 `--cross-open-check` (details & verified WP 8.1 quirks in [`docs/re/06-differential-testing.md`](docs/re/06-differential-testing.md)). Verified green on GitHub Actions run [`52605589642`](https://github.com/skgsara/wordexact/actions/runs/52605589642) (`23b1ee9`): **34/34 `[MATCH]`** bit-for-bit across `ubuntu-latest` and `windows-latest` (5 Phase 3 `wp-gui` canvas digests + 29 Phase 4 scenario artifact digests). **Next milestone:** Phase 5 feature parity expansion (multi-page pagination, headers/footers, tables/columns/styles, enhanced Type 1-embedded PS/PDF export, macros/dialogs; also re-run macOS CI once GitHub restores hosted macOS runner capacity).
