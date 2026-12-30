# 16 — Graphics Boxes, WPG/Raster/EPS Codecs, Vector Draw/Charts, Equation Editor & Table Pro (Phase 9 Milestone 3)

## Overview
Phase 9 Milestone 3 implements full desktop-publishing graphics, embedded math typesetting, and spreadsheet-capable tables across `wp-core`, `wp-render`, `wp-gui`, and `wp-cli` while maintaining **zero floating-point arithmetic in `crates/wp-render/src/`**, **zero GUI/OS dependencies in `wp-core`**, **0-pixel Ghostscript PS↔PDF parity**, and **76/76 bit-exact determinism digests** (with zero regressions across all 70 pre-M3 digests).

> **Note on Live Reference Binary:** `reference/wp81` was not populated in this cloud VM environment, so live `xwp` cross-open probing was not run here. All binary non-collision checks and real-world WPG 2.0 packet decoding were verified against the pinned public-domain `corpus-v1` corpus (`49` filtered WP 6.0–8.1 documents, `183` real `0x6F` WPG 2.0 packets).

---

## Corpus Packet Survey (`reference/corpus/filtered/`)
Scanning all 49 filtered WP 6.0–8.1 documents confirmed:

| Item | Count | Files | Observation |
| --- | ---: | ---: | --- |
| `0xDB` subgroups observed | 5 | — | Only `0x03` seen; zero collision with `0xDB 0x80..=0x86` |
| Prefix packet `0x40` | 184 | 11 | Graphics box child PID list referencing `0x6F` |
| Prefix packet `0x6F` | 183 | 11 | **100% WPG 2.0** (`file_type=22, major=2, minor=0, doc_ptr=0x1A=26`) |
| Doc ops referencing `0x40` | 125 | — | `0xDF 0x00` (6), `0xDF 0x01` (11), `0xDF 0x02` (108) |
| Prefix packet `0x42` (Border) | 113 | 38 | Border style definitions |
| Prefix packet `0x43` (Fill) | 26 | 19 | Fill style definitions |
| Prefix packet `0x44` | 90 | 28 | Companion graphics/table style data |
| Prefix packet `0x59` | 0 | 0 | Graphics box position packet absent in filtered sample |

All **183/183** extracted real corpus `0x6F` WPG 2.0 packets decoded cleanly via `wp-cli inspect-graphic` with **`0` errors** and **`0` panics**.

---

## Clean-Room `0xDB 0x80..=0x86` Wire Format
To keep document-stream round-tripping lossless and non-colliding with existing WP 6–8 `0xDB` subgroups (and canonicalized cleanly by `wp-cli diff-wpd` via `db_80_86_canonicalized`):

- **`0xDB 0x80`** — Graphics Box (`GraphicsBoxDef` + content packet PID + optional caption subdocument PID `0x08`).
  - Anchors: `Page`, `Paragraph`, `Character`.
  - Horizontal/Vertical alignment: `Left`, `Center`, `Right`, `Full`, `OffsetFromLeft`; `Top`, `Center`, `Bottom`, `OffsetFromTop`, `Baseline`.
  - Text wrap modes (authentic WP semantics): `SquareLeft` (text wraps on the left side of the box), `SquareRight` (text wraps on the right side of the box), `SquareBoth`, `SquareLargest`, `NeitherSide`, `NoWrapBehind`, `NoWrapInFront`, `ContourBoth`.
  - Borders (`Single`, `Double`, `Dashed`, etc.), arbitrary RGB fill + shading %, and captions (`TopOutside`, `BottomOutside`, `TopInside`, `BottomInside`, `None`).
- **`0xDB 0x82`** — Table Pro table-level metadata (`TableProMeta`: table name, `header_rows`, default border style, header fill RGB/shading, alternating row fill RGB/shading) attached to the following `0xD4 0x2A`.
- **`0xDB 0x83`** — Table row metadata (`is_header` repeating header flag for multi-page table splits).
- **`0xDB 0x84`** — Table cell style/formula metadata (per-cell borders, shading, vertical alignment, formula string, `CellNumberFormat`).
- **`0xDB 0x85` / `0xDB 0x86`** — Paired inline **Floating Cell** (`FloatingCellDef { name, formula, num_format }` + cached formatted display tokens).

---

## Codecs, Vector Draw/Charts, Equation Editor & Table Pro

### 1. Pure-Rust Image & Vector Codecs (`crates/wp-core/src/graphics.rs`)
Zero new GUI/OS deps (`png.workspace = true` and `serde_json.workspace = true` only):
- **PNG**: RGBA/indexed/grayscale decode via `png` crate.
- **BMP**: 1/4/8/24/32-bit uncompressed + RLE4/RLE8 decode.
- **JPEG**: pure-integer baseline `SOF0` decode + deterministic encoder helper.
- **TIFF**: uncompressed, PackBits, and LZW decode (LE/BE IFDs).
- **EPS**: `%%BoundingBox` parser, vector operator subset (`rectfill`, `setrgbcolor`, `moveto`/`show`, etc.), plus DOS-EPS TIFF / `%%BeginPreview` fallback.
- **WPG 1.0 & WPG 2.0**: deterministic decode + encode (round-tripped in unit tests and verified on all 183 real corpus `0x6F` WPG 2.0 packets).

### 2. Clean-Room Vector Draw & Chart Tool (`crates/wp-core/src/chart.rs`)
- `VectorScene` (`Rect`, rounded rect, `Ellipse`, `Line` with arrows/dash, `Polygon`/`Polyline`, `Text`) and `ChartSpec` (`Bar`, `StackedBar`, `Line`, `Pie`, `Area`, `Scatter`, plus table-to-chart import via `Document::current_table_grid_text()`).
- Compiles deterministically to WPG 2.0 inside prefix packet `0x6F` with embedded `WEV1` editable scene metadata.
- Uses integer milli-units (`wp_core::chart::parse_milli_int`) for deterministic cross-platform chart serialization.

### 3. WP Equation Editor (`crates/wp-core/src/equation.rs`)
- Clean-room WP equation syntax parser (`OVER`, `SQRT`, `SUM FROM ... TO ...`, `LEFT [ MATRIX { ... & ... # ... } RIGHT ]`, superscripts/subscripts, Greek tokens) and pure-integer 2D math layout engine.
- Shared `equation_origin_wpu(bx, eq)` positions both inline (`Character`-anchored baseline-aligned) and display equations identically across `wp-render` and `wp-core::export`.

### 4. Full Table Pro & Floating Cells (`crates/wp-core/src/table_formula.rs`, `document.rs`)
- Navigation: `Tab` next cell (auto-append row at last cell), `Shift+Tab` previous cell (including entering the last non-covered cell when cursor sits at `table_end`), `Ctrl+Tab` literal tab inside a cell (preserving MDI `Ctrl+Tab` outside tables).
- Editing: row/column insert & delete with automatic formula reference shifting, rectangular merge & unmerge/split, repeating header rows across multi-page splits, per-table/per-cell borders, shading, and vertical alignment.
- Spreadsheet formula engine: `+`/`-`/`*`/`/`/`=`, ranges (`A1:B5`, `A1..B5`), cross-table references (`Table1.D19`), `SUM`, `AVE`, `IF` (numeric), `PMT`, `AND`/`OR`, cycle detection (`#CYCLE!`), and deterministic integer-scaled half-away-from-zero number formatting (`General`, `Currency(n)`, `Percent(n)`, etc.).
- Inline **Floating Cells** (`0xDB 0x85`/`0x86`) evaluate against tables and recalculate idempotently via `Document::recalculate_tables()` / `wp-cli recalc`.

### 5. Rendering & Export (`crates/wp-render`, `crates/wp-core/src/export.rs`)
- `crates/wp-render/src/buffer.rs` adds pure-integer clipped primitives (`blit_rgba_scaled_clipped`, `draw_line_thick_clipped`, `stroke_polyline_clipped`, `fill_polygon_clipped`, `fill_ellipse_clipped`, `stroke_ellipse_clipped`).
- `crates/wp-render/src/renderer.rs` draws graphics boxes in 3 Z-order passes (`NoWrapBehind` → table fills/rules → normal/wrapped → body/notes/headers/footers/page_num → `NoWrapInFront` → comment bubbles/hyperlink bevels), paired pointed Floating Cell Reveal Codes chips (`0xDB 0x85`/`0x86`), and tracks `graphics_boxes` in `pages_equal_visual`.
- `crates/wp-core/src/export.rs` shares integer-centipt helpers across DSC 3.0 PostScript and PDF 1.4, wraps equation strokes in `gsave`/`grestore` and `q`/`Q` so linewidth never leaks, allocates `/XObject /Image /DeviceRGB /ASCIIHexDecode` strictly after `info_id` and `annot_objects`, and emits `/XObject << ... >>` only on pages containing rasters (zero byte drift on all 70 pre-M3 digests).
- Memory: a laid-out box holds a `SharedGraphic` (`crates/wp-core/src/graphics.rs`), which keeps the encoded bytes and decodes on use; decoded pictures stay in one process-wide cache of at most 128 MiB, least recently used first out. PS and PDF write a picture that is shown several times once (`/ReusableStreamDecode` in the PS setup, one image object in the PDF). If the distinct pictures of one export exceed 128 Mi pixels together, all are reduced by the same whole factor.

### 6. Motif GUI & CLI (`crates/wp-gui`, `crates/wp-cli`)
- `wp-gui`: 18 new `UiAction` variants, `&Insert/&Graphics/...`, `&Insert/E&quation...`, `&Insert/F&loating Cell...`, `&Format/Ta&ble/...` menus (preserving exact 8 top-level menus), and 8 Motif modal dialogs (Vector Draw, Chart, and Equation dialogs include live `wp-render` preview blitted via `fltk::draw::draw_image(..., ColorDepth::Rgba8)`).
- `wp-cli`: `recalc` and `inspect-graphic` subcommands, 18 JSON session commands, conditional `graphics_box_count` in `layout` page JSON, and `db_80_86_canonicalized` canonicalizer in `diff-wpd`.

---

## Bugs Found & Fixed During Verification
1. **Leading `pre_idx` pre-scan skipping M3 tokens (`crates/wp-core/src/layout.rs`):** The pre-scan loop skipped past `0xDB 0x80` (`graphics_box_full`), `0xDB 0x82` (`table_pro_meta`), and `0xDB 0x85` (`floating_cell_begin`) before dispatch; added all three to the `break;` guard.
2. **Whole-table rewrite cursor loss (`crates/wp-core/src/document.rs`):** `replace_tok_span()` moved the cursor to `table_end` whenever editing inside a table span. Added `restore_table_cursor(table_index, row, col)` and called it in `insert_table_col`, `delete_table_col`, `merge_table_cells`, `split_table_cell`, `set_table_pro_meta`, `set_table_row_header`, `set_table_cell_style`, and `set_table_cell_formula` (after `recalculate_tables()`). Also allowed `table_move_prev_cell()` to enter the last non-covered cell when `t.table_end == self.cursor`.
3. **Soft-wrap ignoring `active_exclusions` (`crates/wp-core/src/layout.rs`):** Visually inspecting `reference/phase9_m3_diff/page1.png` caught that soft-wrap resets cleared `line_margin_left`/`line_margin_right` without re-applying `constrain_margins_for_exclusions` (because `tail`/`item` made `current` non-empty, bypassing the `current.is_empty()` guard). Fixed both soft-wrap branches (guarded by `!active_exclusions.is_empty()` so zero pre-M3 digests change).
4. **Consecutive paragraph-anchored box collision (`crates/wp-core/src/layout.rs`):** Added collision push-down against prior `active_exclusions` (for `NeitherSide` or overlapping boxes) immediately after `build_graphics_box_layout`, rebuilding the box at the pushed-down `y_top_wpu`. Confirmed visually on `page1.png`: text wraps cleanly beside Fig 1 (PNG) and Fig 2 (WPG 2.0), and the shaded `Callout Summary` TextBox sits cleanly below Fig 2's caption.
5. **JPEG unit test MCU average (`crates/wp-core/src/graphics.rs`):** Replaced the 2×2 red/green input with a 16×8 two-block red/green image for DC-only JPEG testing.
6. **Windows CI `pdftotext` UTF-8 failure (GitHub Actions run `52755813661`):** Added `"-enc", "UTF-8"` to `pdftotext` invocations in `scripts/diff_phase5_m3.py`, `scripts/diff_phase9_m1.py`, and `scripts/diff_phase9_m2.py` (in addition to `scripts/diff_phase9_m3.py`).
7. **Numeric `IF` in M3 fixture (`scripts/diff_phase9_m3.py`):** `table_formula.rs` evaluates expressions to `f64`, so replaced the string-valued `Order Tier` row (`IF(D19>500, "High", "Normal")`) with numeric `Volume Disc.` (`IF(D19>500, D19*0.1, 0)` → `$140.90`).

---

## Verification Metrics
- **Fixture:** `tests/fixtures/phase9_m3_graphics_tables_eq.wpd` (`16,702` B, SHA-256 `9c9e198639287cffc98a3d4031d66011fd805817e6a7d7dc9f9a069074b1ffcb`)
  - 3 pages (`p1_boxes = 6`, `p2_boxes = 2`, repeated Table 1 header row + 2 Floating Cells `$1,409.00` / `$112.72` on Page 3).
  - `page1_png_sha256`: `28b4e4509cde89e335142cb26f5472ef24c7ce002aa5b9571c126870fe57f837`
  - `page2_png_sha256`: `590c2ad8a2fb0911fd11c9e0df4eafb426e1a975fe6433becb47ca2c131ac876`
  - `page3_png_sha256`: `ee2829eb6f9639233723b9b1094a5ed17392a1096eb47a211726247fbe196105`
  - `ps_sha256`: `56cbb992774467703a84c7f749b93764107ee6b299ed78ac7800db29bc63acbb` (`61,802` B)
  - `pdf_sha256`: `9cf30264e398756143b5a91e44816aec9c45382de1d2405ad4784cf2a089ca1e` (`80,487` B)
  - Ghostscript PS↔PDF parity: **`[0, 0, 0]`** differing pixels across all 3 pages (`92,758` dark px on both PS and PDF).
  - `diff_phase9_m3.py --wp-cli-only`: **12/12 checks passed** (canonical round-trip, idempotent `recalc` on 22 cells + 2 floating cells with 0 errors, all 7 codecs inspected, PDF `/XObject /Image /ASCIIHexDecode`, `pdftotext -enc UTF-8`, deterministic PS/PDF, 0-px GS).
- **Tests:** `cargo test --workspace` & `cargo test --release --workspace` — **105/105 passed**, **0 warnings** (`wp-core` 55/55, `wpd_roundtrip` 7/7, `wp-render` 14/14, `wp-gui` 18/18, `wp-cli` 11/11).
- **Zero-float check:** `rg '\bf32\b|\bf64\b' crates/wp-render/src/` → **0 matches**.
- **Linux `no-pango` `wp-gui`:** `5.0 MiB` stripped LTO, `FT_COUNT=0`, `25` linked shared libraries, zero Pango/Cairo/HarfBuzz/GLib/Pixman.
- **All 8 offline diff scripts:** 8/8 passing (`diff_phase5_m3`: `[0, 0, 0]` GS at 100 & 300 DPI for both Base-14 and embedded fonts).
- **Determinism parity:** **76/76 `[MATCH]`** bit-for-bit across two independent runs (`FreeType 2.13.2`, incl. `no_pango_gui_smoke`), with **0 diffs** against the live M2 CI baseline (`52755813661`, 71/71 overlapping SHA-256 keys).
- **GUI `Xvfb` suites:** 6/6 passing — Phase 3 (`diff_pixels=0`), Phase 6 (`diff_px=0`), Phase 7 MDI (5/5), Phase 9 M1 (`ctrl_w_symbols_dialog`), Phase 9 M2 (`smoke` + `interactive_quit`), Phase 9 M3 (`smoke_ok` + `ctrl_q_rc=0`).
- **Corpus stress test:** `wp60` 6/6, `wp61_81_bare` 43/43, **49/49** `--embed-fonts` PDFs (`1,416` pages, `0` failures), **183/183** real corpus `0x6F` WPG 2.0 packets decoded (`0` errors, `0` panics).
- **Live Cross-Platform CI:** Verified green on GitHub Actions run [`52765625235`](https://github.com/skgsara/wordexact/actions/runs/52765625235) (`5bb5f54`): **7/7** live runners green (`linux-x86_64`, `linux-aarch64`, `linux-i686`, `linux-armv7`, `windows-x86_64`, `windows-i686`, `windows-aarch64`) with **`ALL 76/76 [MATCH] BIT-FOR-BIT (FreeType 2.13.2)`** — confirming the Windows `pdftotext -enc UTF-8` fix across all 3 Windows architectures (macOS CI remains opt-in via `include_macos=true`).
