# Reference Lab Notes (Local Only — Never Commit Assets)

> **Hard Rule:** Everything under `/reference/` except this `NOTES.md` file is gitignored.
> Never commit Corel Linux ISOs, `.deb` packages, `xwp` binaries, Type 1 fonts (`.pfb`/`.afm`),
> or Ghidra project databases (`*.rep`, `*.gpr`).

## 1. Acquiring Reference Binaries & Fonts

Run from the repository root:

```bash
./scripts/setup_reference.sh
```

Or pass an already-downloaded ISO:

```bash
./scripts/setup_reference.sh --iso /path/to/corel_linux_1.2.iso
```

Source archive:
- `https://archive.org/details/corel_linux_1.2` (Corel Linux 1.2 Deluxe)
- Expected file: `reference/iso/corel_linux_1.2.iso`
- SHA-1: `0986af734e505d11a9e30afc5a78c5199522e6d7`
- Extracted packages (`reference/debs/` -> `reference/wp81/`):
  - `wp-full_8.1-12_i386.deb`
  - `fonts-16_1.0-5.deb`
  - `fonts-69_1.0-4.deb`
  - `fonts-115_1.0-4.deb`

## 2. Running the Native `libc5` Binary in `Xvfb` (Live Oracle)

WordPerfect 8.1 for Linux (`xwp`) is a 32-bit `i386` binary linked against legacy `libc5` (with X11 and Motif statically linked).
For installing natively on modern Debian/Ubuntu desktops, see **https://xwp8users.com** (Peter Stone's `wp-utils` compatibility setup).

For reproducible headless oracle testing in cloud/container VMs (with `CONFIG_IA32_EMULATION=y` and Docker), use:

```bash
./scripts/run_wp81_xvfb.sh --screenshot reference/wp81_shot.png [optional.wpd]
```

This script idempotently builds `reference/sysroot/` from:
- `reference/debs/*.deb`
- Runtime `.deb`s extracted from `reference/iso/corel_linux_1.2.iso`:
  - `ldso_1.9.11-9.deb` (`/lib/ld-linux.so.1.9.11`)
  - `libc5_5.4.46-3.deb`
  - `xlib6_3.3.6-2.99.slink.1_i386.deb` (`/usr/lib/libc5-compat/`)
  - `xlib6g_3.3.6-2.99.slink.1_i386.deb` (`/usr/X11R6/lib/X11/locale/`, `XKeysymDB`)
  - `xpm4.7_3.4j-0.6.deb`
- Host packages: `docker`, `xvfb`, `imagemagick`, `xdotool`, `xfonts-base`, `xfonts-75dpi`, `xfonts-100dpi`.

### Why Docker `--tmpfs /work` + `--tmpfs /home/wp`?
1997 `libc5` implements `getcwd()` in userspace by walking `..` and matching `st_ino == d_ino`.
On Linux `overlayfs`, `st_ino` does not match `parent d_ino`, causing `xwp` to think default directories are invalid and crash inside `FilePreferences_s` (`XtSetSensitive(NULL, FALSE)`).
Running native `xwp` in `debian:bookworm-slim` with `--tmpfs /work` and `--tmpfs /home/wp` (plus host `Xvfb` shared via `/tmp/.X11-unix`) eliminates both `overlayfs` and `qemu-i386 -L` `lstat("/")` redirection bugs.

## 3. Reverse Engineering / Ghidra Storage

Store Ghidra (use **12.1.4** for OpenJDK 21; 12.2 requires Java 25) and project databases strictly inside `/reference/`:
- Tooling: `reference/tools/ghidra_12.1.4_PUBLIC/`
- Projects: `reference/ghidra/` (`*.rep/`, `*.gpr`)

Regenerate symbol map after analysis:

```bash
reference/tools/ghidra_12.1.4_PUBLIC/support/analyzeHeadless \
  reference/ghidra wp81 \
  -process xwp -noanalysis \
  -scriptPath scripts/ghidra \
  -postScript ExportSymbolMap.java "$PWD/docs/re/01-symbols.md"
```

Record clean-room findings in `docs/re/`.

## 4. Real-World WP `<= 8.1` Test Corpus (Local Only)

Fast path — download and SHA-256-verify the pinned public-domain / permissive [`corpus-v1` GitHub Release](https://github.com/skgsara/wordexact/releases/tag/corpus-v1) into gitignored `reference/corpus/` (five files are circulars, copyright International Maritime Organization, and not public domain; see `docs/re/03-corpus-testing.md`, section 6):

```bash
python3 scripts/fetch_wpd_corpus.py --from-release
cargo build -p wp-cli
python3 scripts/test_wpd_corpus.py
```

Future release refreshes can be published reproducibly via `.github/workflows/publish-corpus.yml` (manual `workflow_dispatch`).

Full local rebuild from upstream (adds optional `libwpd_fuzz`, archive ISOs, web probe, and local `wp81_local` samples; never upload `wp81_local` or `libwpd_fuzz` to public releases):

```bash
python3 scripts/fetch_wpd_corpus.py --govdocs-shards 100 --with-archive-isos --with-web-pages
cargo build -p wp-cli
python3 scripts/test_wpd_corpus.py
```

See `docs/re/03-corpus-testing.md` for the empirical `0x5E` Prefix TimeStamp filter (`wp_major` at bytes `10..12`, `u16` LE), `corpus-v1` provenance, and stress-test results.

## 5. Phase 2 Visual & Line-Wrap Diff Harness (Local Only)

Reproduce the Phase 2 Gate against live WordPerfect 8.1 (`xwp` under Docker `--tmpfs` + host `Xvfb` at `100x100 dpi`):

```bash
python3 scripts/diff_phase2_visual.py \
  tests/fixtures/phase2_gate.wpd \
  tests/fixtures/minimal_hello.wpd \
  tests/fixtures/margins_and_attrs.wpd
```

All captured screenshots, WP 8.1-saved `.wpd` files, rendered PNGs, and side-by-side / overlay diff PNGs are written strictly under gitignored `reference/phase2_diff/`. Pass `--reuse-capture` after local renderer/layout edits to re-score against cached captures. See `docs/re/04-font-metrics-layout.md` for font substitution rules, WPU formulas, Reveal Codes specs, and Gate results.

## 6. Phase 3 Live Xvfb GUI Verification (Local Only)

Reproduce the Phase 3 Motif FLTK shell verification (`fl_draw_image()` RGBA8 blit parity, native smoke mode, `Alt+F3` Reveal Codes toggle, bold typing, mouse drag selection, `[Select]` marker, and `Ctrl+S` save round-trip):

```bash
cargo build -p wp-gui -p wp-cli
python3 scripts/test_phase3_gui_xvfb.py
```

All screenshots, scratch `.wpd` files, and diff images are written strictly under gitignored `reference/phase3_verify/`. See `docs/re/05-hybrid-gui-shell.md` for architecture notes, `Xvfb` results (`0` differing blit pixels), and Linux ↔ Windows CI parity hashes (macOS CI opt-in via `workflow_dispatch` `-f include_macos=true`).

## 7. Phase 4 Automated Differential Replay (Local Only)

Reproduce the Phase 4 live keystroke differential gate across all 6 clean-room scenarios in `tests/scenarios/` (comparing live WP 8.1 under Docker `--tmpfs` + `Xvfb` + `xdotool` against `wp-cli json`, validating canonical `.wpd` bytes, pixels, and Ghostscript PS/PDF raster output):

```bash
cargo build -p wp-cli
python3 scripts/diff_phase4_replay.py
python3 scripts/diff_phase4_replay.py --reuse-wp81 --cross-open-check tests/scenarios/01_basic_typing_and_tabs.json tests/scenarios/06_edit_fixture_reveal_and_export.json
python3 scripts/diff_phase4_replay.py --wp-cli-only
```

All saved `.wpd` files, screenshots, overlays, `.ps`/`.pdf` exports, and JSON reports are written strictly under gitignored `reference/phase4_diff/`. See `docs/re/06-differential-testing.md` for verified WP 8.1 quirks and Gate results (`6/6` canonical `.wpd` byte parity and `f1_1px` `0.9570–0.9908`).

## 8. Phase 5 Milestone 1 Multi-Page Verification Harness (Local Only)

Reproduce the Phase 5 Milestone 1 verification suite (`tests/fixtures/phase5_multipage.wpd` offline check, 7 Stage 1 live WP 8.1 layout probes + 5 top-of-page / inter-page gap visual checks, and live WP 8.1 `--cross-open-check` under Docker `--tmpfs` + `Xvfb`):

```bash
cargo build -p wp-cli -p wp-gui
python3 scripts/diff_phase5_multipage.py --wp-cli-only
python3 scripts/diff_phase5_multipage.py
python3 scripts/diff_phase5_multipage.py --cross-open-check
```

Note: omit `--font-dir` for local live-probe runs so `wp-cli` uses `PageRenderer::new()`'s built-in Corel Type 1 directories (`reference/wp81/usr/X11R6/lib/X11/fonts/Type1` and `reference/wp81/usr/lib/wp8/shlib10`), not `shlib10/fonts/` (which holds only X11 `.bdf`/`.pcf` bitmap fonts). All probe captures, visual diffs, cross-open screenshots, exported `.ps`/`.pdf` files, and JSON summaries stay strictly under gitignored `reference/phase5_probes/` and `reference/phase5_diff/`. See `docs/re/07-multipage-headers-pagenum.md` for binary format notes, WPU/pixel formulas, WP 8.1 quirks, and verified Gate results.

## 9. Phase 5 Milestone 2 Tables, Columns & Styles Verification Harness (Local Only)

Reproduce the Phase 5 Milestone 2 verification suite (`tests/fixtures/phase5_m2_tables_cols_styles.wpd` offline check, 7 Stage 1 live WP 8.1 probes + 6 visual ink/gridline checks, and live WP 8.1 `--cross-open-check` under Docker `--tmpfs` + `Xvfb`):

```bash
cargo build -p wp-cli -p wp-gui
python3 scripts/diff_phase5_m2.py --wp-cli-only
python3 scripts/diff_phase5_m2.py
python3 scripts/diff_phase5_m2.py --cross-open-check
```

Note: omit `--font-dir` for local live-probe runs so `wp-cli` resolves Corel Type 1 `Roman-WP`. In `1024x768` `Xvfb`, WP 8.1 opens `phase5_m2_tables_cols_styles.wpd` scrolled to the Page 1→2 split table; `--cross-open-check` captures `p2_top.png` first and drags the vertical scrollbar thumb at `x=871` to the top for `p1_top.png` and `p1_reveal.png`. All probe captures, visual diffs, cross-open screenshots, exported `.ps`/`.pdf` files, and JSON summaries stay strictly under gitignored `reference/phase5_m2_probes/` and `reference/phase5_m2_diff/`. See `docs/re/08-tables-columns-styles.md` for schemas, quirks (including the `0xDD 0x02` `tail = 0xFF` fix), and verified results.

## 10. Phase 5 Milestone 3 PostScript/PDF Export Verification Harness (Local Only)

Reproduce the Phase 5 Milestone 3 verification suite (`tests/fixtures/phase5_m3_export_layout.wpd` across Base-14 PS/PDF, embedded Type 1 PS/PDF, and reversed subset PDF; Ghostscript 100/300 DPI PS↔PDF parity; Poppler `pdfinfo`/`pdffonts`/`pdftotext` checks; and live WP 8.1 `--cross-open-check` under Docker `--tmpfs` + `Xvfb`):

```bash
cargo build -p wp-cli -p wp-gui
python3 scripts/diff_phase5_m3.py --wp-cli-only --out-dir reference/phase5_m3_diff/corel
python3 scripts/diff_phase5_m3.py --wp-cli-only --font-dir /usr/share/fonts/X11/Type1 --out-dir reference/phase5_m3_diff/charter
python3 scripts/diff_phase5_m3.py --cross-open-check --out-dir reference/phase5_m3_diff/live
```

Host packages required for full checks: `ghostscript` and `poppler-utils`. Note: in `1280x960` `Xvfb`, `--cross-open-check` clicks body line 1 (`108, 248`) to avoid Header A subdocument focus (`y=203..218`) and Shadow Cursor `[Hd Left Ind]` whitespace artifacts, presses `Ctrl+End` then double `Ctrl+Home` to force WP 8.1 lazy pagination (`Page 1 of 3`), and advances Pages 2–3 via the vertical scrollbar Next Page (`▼`) button at `(871, 784)`. All outputs stay strictly under gitignored `reference/phase5_m3_diff/`. See `docs/re/09-postscript-pdf-export.md` for native `xwppmgr` triage, binary quirks (including `0xD4 0x1A`/`0x1B`), architecture, and verified results.

## 11. Phase 5 Milestone 4 Macro & Preferences Verification Harness (Local Only)

Reproduce the Phase 5 Milestone 4 verification suite (`tests/macros/01_formatting_and_layout.wcm`, `02_variables_loops_and_editing.wcm`, record→pause→resume→stop→replay parity, deterministic `LF`-only INI preferences round-trip & `WpBlue`/ratio/diamond render diff, `0x12` Extended Document Summary + Find/Replace + ConvertCase, live `xwp -macro` auto-compilation cross-play, shipped `transpos.wcm`/`capital.wcm`, and `summary.wpd` cross-open):

```bash
cargo build -p wp-cli -p wp-gui
python3 scripts/diff_phase5_m4.py --wp-cli-only --font-dir /usr/share/fonts/X11/Type1 --out-dir reference/phase5_m4_diff/charter
python3 scripts/diff_phase5_m4.py --live-cross-play --out-dir reference/phase5_m4_diff/live
```

Note: `docker cp` does not read `--tmpfs /work` inside Docker, so `scripts/diff_phase5_m4.py` bind-mounts `live/` at `/out` and extracts auto-compiled `.wcm` and saved `.wpd` files via `docker exec cp /work/... /out/...`. In live `xwp`, Save As focuses `Name Search:` initially (clear `Filename/Current Selection:` at `(300, 224)` with `End` + repeated `BackSpace`, then click `OK` at `(225, 657)`), and `File -> Properties -> Document Summary...` opens cleanly by focusing the doc on text, clicking `File` `(22, 16)`, clicking `Properties` `(55, 211)`, and clicking `Document Summary...` `(215, 217)`. All probe captures, auto-compiled `.wcm` copies, and diffs stay strictly under gitignored `reference/phase5_m4_probes/` and `reference/phase5_m4_diff/`. See `docs/re/10-macros-and-preferences.md` for live WP 8.1 quirks (including plural `Italics!` and `Tab ()` → `[Hd Left Ind]`), `0x12` schema, and verified results.

## 12. Phase 7 MDI Verification & Constrained Head-to-Head Benchmark (Local Only)

Reproduce the Phase 7 MDI Xvfb check, headless 20-page micro-benchmarks, and constrained Docker head-to-head benchmark against live 32-bit `xwp`:

```bash
cargo build --release --workspace
./target/release/wp-cli bench --pages 20
./target/release/wp-cli bench --pages 20 --font-dir reference/sysroot/usr/X11R6/lib/X11/fonts/Type1
python3 scripts/test_phase7_mdi_xvfb.py
python3 scripts/test_phase7_mdi_xvfb.py --binary target/release/wp-gui
cargo build --release -p wp-gui --features no-pango --target-dir target-nopango
python3 scripts/bench_vs_xwp.py --display 162 --trials 3 --gate
```

Note: `bench_vs_xwp.py` mounts WP read-only, starts one Xvfb per trial on `--display` and writes documents and `results.json` under gitignored `reference/bench_vs_xwp/`. Method and results: `docs/re/28-performance.md`.

## 13. Phase 9 Milestone 1 Typography, Layout & Charset Verification Harness (Local Only)

Reproduce the Phase 9 M1 verification suite (`tests/fixtures/phase9_m1_typography.wpd`, offline Page/Draft/Two-Page PNG digests, Box Drawing vector + conditional Base-14 `Symbol`/`/WESymbolToUnicode` PS/PDF export, Ghostscript 0-px parity, `pdftotext` check, live WP 8.1 cross-open, and `wp-gui` `--draft`/`--two-page`/`Ctrl+W` Xvfb smoke tests):

```bash
cargo build --workspace
python3 scripts/diff_phase9_m1.py --build-fixture --live-oracle --gui-xvfb \
  --font-dir reference/wp81/usr/X11R6/lib/X11/fonts/Type1
python3 scripts/diff_phase9_m1.py --wp-cli-only \
  --font-dir reference/wp81/usr/X11R6/lib/X11/fonts/Type1
```

All generated screenshots, live oracle captures, Ghostscript glyph grids (`charset_probe/`), CI font staging (`ci_fonts/`), and JSON parity reports stay strictly under gitignored `reference/phase9_m1_diff/`. See `docs/re/14-typography-layout-charsets.md` for M2/M3 root-cause fixes, verified `0xE0`/`0xD1`/`0xD3`/`0xD4` wire formats, `EncodingScheme WP 6 Full 1 238 1` PFB slot offset notes, and full verification numbers.

## 14. Phase 9 Milestone 2 Long-Document & Legal/Academic Harness (Local Only)

Reproduce the Phase 9 M2 verification suite (`tests/fixtures/phase9_m2_longdoc.wpd` + `phase9_m2_subdoc.wpd`, 12 offline checks including idempotent 2-pass generation, watermark suppression, footnote rule/body, master expand/condense, compare accept/reject, PDF `/Annots` `/URI`/`/Dest`, comment exclusion from `pdftotext`, 7-page `0`-px Ghostscript PS↔PDF parity, live WP 8.1 cross-open, and `wp-gui` Xvfb smoke):

```bash
cargo build --release --workspace
python3 scripts/diff_phase9_m2.py --build-fixture --live-oracle --gui-xvfb \
  --font-dir /usr/share/fonts/X11/Type1
python3 scripts/diff_phase9_m2.py --wp-cli-only \
  --wp-cli target/release/wp-cli --font-dir /usr/share/fonts/X11/Type1
```

All generated PDFs, Ghostscript renders, live oracle captures (`live_oracle/`), bisect probes (`reference/phase9_m2_probes/`), staged CI Charter fonts (`reference/ci_stage_fonts/`), and parity reports (`reference/ci_parity_m2/`) stay strictly under gitignored `reference/`. See `docs/re/15-longdoc-legal-academic.md` for empirical wire formats, the `0xDC 0x11` collision bisect/fix, live WP 8.1 cross-open quirks, and full verification counts.

## 15. WP's Own Print Output and Glyph Bitmaps (Local Only)

Genuine WP 8.1 PostScript is the print reference and the source of WP's glyph bitmaps. Both scripts
keep everything under gitignored directories here; nothing of it may be committed.

```bash
python3 scripts/wp_print_reference.py setup --display 97     # once, about 45 s, needs Docker and Xvfb
python3 scripts/wp_print_reference.py print some.wpd --out /tmp/ps
python3 scripts/compare_real_files.py printed --sets native shipped
python3 scripts/glyph_reference.py collect --faces base       # then: compare --faces base
```

- `reference/print/xwppmgr`: private copy of Print Manager with one byte changed (why and which:
  `docs/re/09-postscript-pdf-export.md`, section 1). Used only for the one-time printer setup.
- `reference/print/wprc/`: the two settings files WP wrote for the printer "Passthru PostScript"
  with destination Disk. With them `wprint` prints headless.
- `reference/glyphs/<face>/<size>.json`: WP's bitmaps of the characters 33-126, taken from the
  Type 3 fonts of its PostScript (`docs/re/29-glyph-rasterizer.md`, section 0.1).

### Free fonts in the lab copy of WP

WP knows a Type 1 face only if `shlib10/wp.drs` lists it, and `shbin10/wpfi` (run without
arguments) writes that list from the `.pfb`/`.afm` pairs in `/usr/X11R6/lib/X11/fonts/Type1`. To
print the bundled TeX Gyre fonts with WP, without touching the sysroot:

```bash
python3 scripts/glyph_reference.py free-setup            # reference/free_fonts/{type1,shlib10}
python3 scripts/glyph_reference.py collect --free --sizes 3,3.5,4,6,8,8.4,12
python3 scripts/glyph_reference.py compare --free        # wp-cli glyph-dump against WP's bitmaps
python3 scripts/glyph_reference.py export                # crates/wp-render/tests/data/wp_glyphs_texgyre.txt
```

- `reference/free_fonts/type1`: a copy of the Type 1 directory plus the 12 bundled faces (their
  `.afm` unpacked); `reference/free_fonts/shlib10`: a copy of `shlib10` with the `wp.drs` that
  `wpfi` wrote for that directory. `wp_print_reference.print_files(type1_dir=, shlib_dir=)` mounts
  both in place of the originals for one print run.
- WP's names for the faces are `TeXGyreTermes-`, `TeXGyreTermes- Bold`, `TeXGyreTermes- Italic`,
  `TeXGyreTermes- Bold Italic` (likewise `TeXGyreHeros-`, `TeXGyreCursor-`); a font code with any
  other name prints in Roman-WP.
- `reference/glyphs_free/<face>/<size>.json`: WP's bitmaps of the free fonts. Only these, as the
  text file written by `export`, may be committed; nothing from `reference/glyphs/` may.
