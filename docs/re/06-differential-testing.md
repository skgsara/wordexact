# Phase 4 Automated Differential Testing (`wp-cli`)

Clean-room specification and live verification results for `wordexact`'s Phase 4 differential testing harness, expanded JSON command protocol, canonical `.wpd` differ, deterministic pure-Rust PostScript/PDF exporters, and newly uncovered WordPerfect 8.1 (`xwp`) keyboard/save/layout quirks.

No proprietary Corel binaries, fonts, screenshots, or reference `.wpd` captures are committed to Git. All live replay outputs live strictly inside gitignored `reference/phase4_diff/`.

## 1. Architecture & CLI Surface

| Component | Role |
| --- | --- |
| [`crates/wp-core/src/hash.rs`](../../crates/wp-core/src/hash.rs) | Pure-Rust RFC 6234 `sha256_hex()` (moved from `wp-gui::state`, zero external dependencies). |
| [`crates/wp-core/src/export.rs`](../../crates/wp-core/src/export.rs) | Deterministic pure-Rust PostScript (DSC 3.0) and PDF 1.4 exporters using exact integer centipt coordinates (`1 WPU = 6 centipt`, `1/50 pt = 2 centipt`), WinAnsi encoding, Base-14 font mapping, and zero timestamps/random IDs. |
| [`crates/wp-cli/src/json_session.rs`](../../crates/wp-cli/src/json_session.rs) | Stateful `JsonSession` and expanded line-delimited JSON command protocol (`wp-cli json`). |
| [`crates/wp-cli/src/diff.rs`](../../crates/wp-cli/src/diff.rs) | Structural and canonical `.wpd` differ (`wp-cli diff-wpd`) with full accounting of stripped volatile WP 8.1 runtime codes. |
| [`crates/wp-cli/src/main.rs`](../../crates/wp-cli/src/main.rs) | Adds `export-ps`, `export-pdf`, `diff-wpd`, and `--font-dir`/`--script`/viewport/error-handling flags on `json`. |
| [`tests/scenarios/`](../../tests/scenarios/README.md) | 6 clean-room JSON keystroke replay scenarios. |
| [`scripts/diff_phase4_replay.py`](../../scripts/diff_phase4_replay.py) | Differential runner replaying identical scenarios in live WP 8.1 (Docker `--tmpfs` + `Xvfb` + `xdotool`) and `wp-cli json`, plus `--wp-cli-only` offline CI parity mode, `--reuse-wp81`, `--cross-open-check`, and Ghostscript PS/PDF raster validation. |

### Key `wp-cli json` Commands
- Document lifecycle: `new_doc`, `open_wpd`, `save_wpd` (returns byte count and `sha256`).
- Text & special codes: `insert_text` (raw `'-'` -> `0x2D`), `type_text` (keyboard-faithful `'-'` -> `0x84` breakable hyphen), `insert_tab`, `insert_hard_space`, `insert_hard_page`, `insert_margin`, `insert_justification`, `insert_line_spacing`.
- Formatting & selection: `toggle_attr` (wraps active selection via `apply_attribute_to_range`, or toggles at caret), `apply_attr_range`, `set_cursor`, `set_selection`, `clear_selection`, `move_cursor` (with visual-line `home`/`end`/`up`/`down` and `extend`), `delete_backward`, `delete_forward`.
- Keyboard replay: `press_key` (`Return`, `Tab`, `BackSpace`, `Delete`, arrows, `Home`/`End`, `Ctrl+Home`/`End`/`Left`/`Right`, `Shift+` selection chords, `Ctrl+b`/`i`/`u`, `Ctrl+l`/`j`/`e`/`r`, `Ctrl+space`, `Ctrl+Return`, `Alt+F3`).
- Inspection, render & export: `toggle_reveal_codes`, `set_render_config`, `render_png` (non-mutating per-call overrides, returns `rgba_sha256`), `export_ps`, `export_pdf`, `dump_reveal_codes`, `dump_layout`, `get_state`.

All commands emit structured JSON lines (`{"ok": false, "error": "..."}` on invalid input instead of panicking).

## 2. Deterministic PostScript & PDF 1.4 Export Spec

Implemented strictly inside headless `wp-core::export` (zero GUI/FreeType/OS deps, zero new crates):
- **Exact integer math:** `1 WPU = 72/1200 pt = 0.06 pt` (`wpu * 6` centipt); `1/50 pt = 0.02 pt` (`size_50pt * 2` centipt). Formatted via integer `fmt_centipt()` (e.g., `7200 -> "72.00"`, `-150 -> "-1.50"`) with top-down WPU converted to bottom-up page coordinates (`(page_height_wpu - y_wpu) * 6`).
- **Fonts & encoding:** Maps families to PDF/PS Base-14 names (`Times-*`, `Helvetica*`, `Courier*`) in deterministic sorted order with WinAnsi encoding (`0x20..=0x7E`, Latin-1 `0xA0..=0xFF`, plus `€`, `‚`, `„`, `…`, `‘`, `’`, `“`, `”`, `•`, `–`, `—`, `™`). Escapes `(`, `)`, `\`, and emits octal `\ooo` for bytes `>= 0x80`.
- **Decorations:** Supports `reverse_video`, `redline` (`0.75 0 0`), `underline`, `double_underline`, `strikeout`, `shadow`, and `outline` (`1 Tr` in PDF; `false charpath 0.30 setlinewidth stroke` in PS).
- **PostScript (`%!PS-Adobe-3.0`):** Uses `/WE_MakeWinAnsi` (copying `ISOLatin1Encoding dup length array copy`, patching ASCII `45` to `/hyphen` plus CP1252 slots to match PDF `WinAnsiEncoding` with `0` differing Ghostscript pixels, assigning `/Encoding exch def`), DSC bounding box, single page `%%Page: 1 1`, `showpage`, `%%Trailer`, `%%EOF`.
- **PDF 1.4 (`%PDF-1.4\n%\xE2\xE3\xCF\xD3\n`):** Fixed object ordering (Catalog `1`, Pages `2`, Page `3`, Content `4`, Base-14 Type1 Fonts `5..`), LF-only endings, exact 10-digit byte-offset `xref` table, `trailer`, `startxref`, `%%EOF`. No `/CreationDate` or `/ID`.

## 3. Empirically Verified Live WP 8.1 Quirks

Probed and verified directly against live 32-bit `xwp` under Docker `--tmpfs` + `Xvfb` (`1024x768x24`, `100 DPI`):

1. **`0xF1` undo span polarity:**
   - `0xF1 00 <id> 00 0xF1` .. `0xF1 01 <id> 00 0xF1` wraps **deleted** undo spans (skip inner tokens completely).
   - `0xF1 02 <id> 00 0xF1` .. `0xF1 03 <id> 00 0xF1` wraps **inserted** spans (strip markers, keep inner tokens).
   - Note: `scripts/diff_phase2_visual.py` had `02/03` inverted (left untouched to avoid Phase 2 script churn); `crates/wp-cli/src/diff.rs` implements the verified `00/01` polarity.
2. **Keyboard hyphen `'-'` emits `0x84`:** Typing `-` in live `xwp` emits breakable hyphen `0x84` (`[- Hyphen]`), not ASCII `0x2D` (non-breaking). `Token::Char('-')` remains `0x2D` in `wp-core::wpd::stream` for corpus round-trip parity; `Token::RawSingleByte(0x84).to_plain_text()` now returns `Some('-')`, and `wp-cli` `type_text` emits `0x84`.
3. **`Ctrl+Return` emits variable Hard Page `0xD0 0x09`:** Not `0xC7`. `wp-core::codes::RawVariableFunction::is_hard_page()` now separates `0xD0 0x09`/`0x1C` from `is_hard_eol()`, displays `[HPg]`, and breaks page 1 in `layout_document()`. Plain `Return` emits `0xCC` or variable `0xD0 0x04` (21 B) on formatted lines.
4. **Justification shortcuts (`0xD3 0x05`) & deletable history byte:** `Ctrl+l` (`0`), `Ctrl+j` (`1`), `Ctrl+e` (`2`), and `Ctrl+r` (`3`) all work live and append a 1-byte deletable previous-justification value (`size = 12`). `RawVariableFunction::justification(code)` emits the canonical non-deletable 11-byte form, and `diff-wpd` strips the deletable byte with full accounting.
5. **QuickIndent (`0xE0 0x30`, `[Hd Left Ind]`) on mid-line `Tab`:** Pressing `Tab` at the start of a line emits `0xE0 0x11` (`[Left Tab]`); pressing `Tab` after text on a line emits `0xE0 0x30` (`[Hd Left Ind]`) with a 2-byte deletable tab-stop WPU payload. `wp-cli` `press_key("Tab")` matches this exact behavior.
6. **Minimum tab clearance (~1 regular space):** Live `xwp` requires ~1 space width of clearance before advancing to a tab stop (`aaaaar` at `511 WPU` -> `2.00"` / `2400 WPU`; `aaaaac` and `Item 1` at `533 WPU` -> `2.50"` / `3000 WPU`). Implemented in `wp-core::layout` via `((cur_wpu + sp_wpu) / interval_wpu + 1) * interval_wpu`.
7. **Bold spaces use regular-face width:** Although `wprob___.afm` lists `WX 389 ; N space`, live `xwp` measures spaces under Bold using `Roman-WP` regular `WX 333 ; N space` (verified identically: 20 bold spaces == 20 normal spaces, `Y x = 225..233`, `0 px` delta). Applying `bold: false` for space metrics fixed scenario `03` wrapping (`7820.6` -> `7775.8 <= 7800 WPU`) and also improved `phase2_gate.wpd` (`max_dxR`: `5 px` -> `3 px`, `f1_1px`: `0.9086` -> `0.9331`, `MAE`: `0.02699` -> `0.02578`).
8. **Focus & caret parking:** Clicking `(108, 205)` + `Ctrl+Home` focuses `xwp` with zero Shadow Cursor artifacts. Keeping line 0 left-justified lets `Ctrl+Home` park `xwp`'s 1 px vertical caret cleanly at `x = 100` (outside the `x >= 102` ink-band mask).
9. **Check As You Go (`0xD4 0x5F`) & `0xBC` (`ISRt`):** Volatile formatter codes stripped and counted during canonical `.wpd` diffing alongside leading `[Open Style: InitialStyle]` (`0xDD 0x0A`/`0xDD 0x0B`), `0xF1` markers/deleted spans, `0xD0` EOL/page normalization, `0xCF` soft returns, and `0xD3 0x05`/`0xD3 0x01`/`0xE0 0x30` deletable payloads.

### Unreadable text in WP's Reveal Codes after Page Down

After two or more Page Downs in a freshly opened document of several pages, WP 8.1 can show characters
and codes in Reveal Codes that are not in the file. This is WP's own behaviour and no damage: it shows
text that it has not formatted yet. Plain text with hard page breaks is enough, and a file that WP saved
itself after an edit on its first page does the same. Files that WP saved after Ctrl+End do not. Press
Ctrl+End first when looking at the codes of a file.

## 4. Live Phase 4 Gate Verification Results

Command: `python3 scripts/diff_phase4_replay.py` (strict mode, exit code `0`, Ghostscript 10.02.1 validation enabled, font `Roman-WP`).

| Scenario | Canonical `.wpd` Parity | Wrap | Bands | Max `|Δy|` | Max `|Δx|` L / R | `f1_1px` | `exact_iou` | GS PS / PDF Dark px |
| --- | :---: | :---: | :---: | ---: | ---: | ---: | ---: | ---: |
| `01_basic_typing_and_tabs` | **100 B = 100 B** (raw 441 B) | **Exact** | 3/3 | `0.54 px` | `0 / 2 px` | **`0.9816`** | `0.4178` | `1300 / 1300` |
| `02_paired_attributes` | **77 B = 77 B** (raw 416 B) | **Exact** | 2/2 | `0.41 px` | `0 / 1 px` | **`0.9737`** | `0.4190` | `1160 / 1160` |
| `03_word_wrap_paragraph` | **201 B = 201 B** (raw 460 B) | **Exact** | 3/3 | `0.66 px` | `0 / 2 px` | **`0.9570`** | `0.3401` | `3870 / 3870` |
| `04_cursor_nav_and_editing` | **52 B = 52 B** (raw 304 B) | **Exact** | 4/4 | `0.60 px` | `0 / 0 px` | **`0.9908`** | `0.4511` | `1108 / 1108` |
| `05_selection_and_special_codes` | **69 B = 69 B** (raw 365 B) | **Exact** | 3/3 | `0.63 px` | `0 / 1 px` | **`0.9905`** | `0.4721` | `1141 / 1141` |
| `06_edit_fixture_reveal_and_export` | **159 B = 159 B** (raw 441 B) | **Exact** | 6/6 | `0.75 px` | `1 / 1 px` | **`0.9878`** | `0.4427` | `2213 / 2213` |

### Stripped Volatile Counts (Live WP 8.1 Side `a`)
- `01`: `d0_hard_eol=1`, `d4_5f=11`, `e0_30_del=2`, `f1_ins=20`, `open_style=2`
- `02`: `d0_hard_eol=1`, `d4_5f=5`, `del_skipped=4`, `f1_del=8`, `f1_ins=32`, `open_style=2`
- `03`: `d4_5f=6`, `del_skipped=2`, `f1_del=4`, `f1_ins=14`, `open_style=2`, `soft_ret=2`
- `04`: `d4_5f=5`, `del_skipped=5`, `f1_del=4`, `f1_ins=24`, `open_style=2`
- `05`: `d0_hard_eol=1`, `d0_hard_page=1`, `d4_5f=6`, `del_skipped=3`, `f1_del=2`, `f1_ins=24`, `open_style=2`
- `06`: `d0_hard_eol=1`, `d3_05_del=3`, `d4_5f=10`, `f1_ins=14`, `open_style=2`

### Live Cross-Open & Regression Checks
- `--cross-open-check` confirmed live WP 8.1 opens, edits, and re-saves `wordexact_saved.wpd` cleanly (`01_basic_typing_and_tabs`: `1370 B`; `06_edit_fixture_reveal_and_export`: `1464 B`).
- Ghostscript PS ↔ PDF pixel parity: **`0` differing RGB pixels** between `gs_ps.png` and `gs_pdf.png` across all 6/6 scenarios after adding `dup 45 /hyphen put` to `/WE_MakeWinAnsi`.
- Offline CI mode (`python3 scripts/diff_phase4_replay.py --wp-cli-only`) passed **6/6** with deterministic `.wpd` round-trip, PNG, PS, and PDF digests.
- Phase 2 regression (`diff_phase2_visual.py`): `phase2_gate.wpd` **13/13** (`f1_1px=0.9331`, `max_dxR=3 px`), `minimal_hello.wpd` **2/2** (`f1_1px=0.9798`), `margins_and_attrs.wpd` **3/3** (`f1_1px=0.9341`).
- Phase 3 regression (`test_phase3_gui_xvfb.py`): `diff_pixels=0`, `gui_drawn=True`, and all 4 interactive checks passed.
- CI integration & verified run: [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) builds `wp-cli` alongside `wp-gui`, runs `diff_phase4_replay.py --wp-cli-only`, and asserts bit-exact cross-OS SHA-256 parity across `wpd_sha256`, `page_rgba_sha256`, `reveal_rgba_sha256`, `ps_sha256`, and `pdf_sha256` for all 6 scenarios (in addition to all 5 Phase 3 `wp-gui` cases). Verified green on GitHub Actions run [`52605589642`](https://github.com/skgsara/wordexact/actions/runs/52605589642) (`23b1ee9`): **34/34 `[MATCH]`** bit-for-bit across `ubuntu-latest` and `windows-latest` (5 Phase 3 `wp-gui` canvas digests + 29 Phase 4 scenario artifact digests). *(macOS CI remains opt-in via `workflow_dispatch` `-f include_macos=true` pending GitHub's hosted macOS runner capacity.)*
