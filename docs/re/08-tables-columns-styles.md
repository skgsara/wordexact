# Phase 5 Milestone 2: Tables, Columns, and Styles

Clean-room specification and live WordPerfect 8.1 (`xwp`) verification results for `wordexact`'s tables, newspaper/balanced/parallel columns, and character/paragraph/open styles across `.wpd` I/O, integer-WPU layout, `wp-render` gridline & Reveal Codes rendering, `wp-gui` Motif dialogs, `wp-cli` JSON/diff support, and deterministic PostScript/PDF 1.4 export.

No proprietary Corel binaries, fonts, screenshots, corpus files, or probe `.wpd` captures are committed to Git. All live oracle outputs live strictly inside gitignored `reference/phase5_m2_probes/` and `reference/phase5_m2_diff/`.

## 1. Architecture Summary

| Component | Key Additions |
| --- | --- |
| [`crates/wp-core/src/wpd/prefix.rs`](../../crates/wp-core/src/wpd/prefix.rs), [`wpd/mod.rs`](../../crates/wp-core/src/wpd/mod.rs) | `PACKET_BORDER_STYLE = 0x42`, `PACKET_FILL_STYLE = 0x43`, `StyleKind`, `StyleDefinition`, `compute_style_hash`, `system_style_name` / `system_style_id_for_name` (`0x00A1`, `0x00C4..=0x00C8`), `PrefixPacket::{parse_style_data, make_style_data}`, and `WpdPrefix::{add_style_data_packet, update_style_data_packet, add_default_table_border_packet}`. |
| [`crates/wp-core/src/codes.rs`](../../crates/wp-core/src/codes.rs) | `TableCellSpan`, `TableCellMeta`, `TableColDef`, `ColumnType`, `ColumnWidthSpec`, `ColumnDef`, `StyleMarkerKind`; builders & parsers for tables (`0xD4 0x2A/2C/2B`, `0xD0 0x0A/0B/11`), columns (`0xD2 0x02`, `0xD0 0x07/1A`), styles (`0xDD 0x00..=0x0B`), and line alignment (`0xE0 0x40/50`); hides internal `0xD4 0x2C/2B` and `0xDD` off/sub markers in `Display`. |
| [`crates/wp-core/src/document.rs`](../../crates/wp-core/src/document.rs) | `insert_table()`, `insert_columns_define()`, `insert_column_break()`, `insert_columns_off()`, `styles()`, `style_name_by_pid()`, `reveal_label_for_token()`, `create_style()` (auto-mirrors `AttrOff` / `Just:Left`), `ensure_builtin_heading_style(1..=5)`, `apply_style_to_range()`, `insert_open_style()`, and `update_style()`. |
| [`crates/wp-core/src/layout.rs`](../../crates/wp-core/src/layout.rs) | `LayoutRect`, `LayoutRule`, `PageLayout::{table_fills, table_rules}` (`skip_serializing_if = "Vec::is_empty"`), horizontal disambiguation in `hit_test_wpu()`/`line_at_pos_wpu()`, depth-aware `parse_table_at()` and recursive `layout_region_lines()` (depth limit 8), `layout_table_on_page()` (spans, multi-page splitting with closed borders, deduplicated `12`-WPU rules), `layout_columns_on_page()` (Newspaper, BalancedNewspaper, Parallel/ParallelBlockProtect, cross-page continuation), `pending_line_just`, `0xD0 0x02/0x03` soft-space flow, and `0x8C`/`0x88` ignore handling. |
| [`crates/wp-core/src/export.rs`](../../crates/wp-core/src/export.rs) | Integer-centipt `rule_rect_centipt()` (corner-closed `(x1 - x0) + t` / `(y1 - y0) + t`), PDF `re f` rectangles before text, and conditional PostScript `/TF` closed-path fill operator emitted only when tables are present (preserving byte-identical non-table `.ps` output). |
| [`crates/wp-render/src/renderer.rs`](../../crates/wp-render/src/renderer.rs) | Draws `table_fills` and `table_rules` (`>= 1 px`, clipped to `doc_clip`, corner-closed) before selection/text; filters internal `0xD4 0x2C/2B` and `0xDD` off/sub chips; renders right-pointed `CharBeginOn`/`ParaBeginOn1` and left-pointed `CharEndOn`/`ParaEndOn` chips with resolved style names via `doc.reveal_label_for_token()`. |
| [`crates/wp-gui/src/`](../../crates/wp-gui/src/main.rs) | Undoable table/column/style mutators in `state.rs`; `UiAction::{ShowCreateTableDialog, ShowColumnsDialog, ShowStylesDialog}` in `canvas.rs`; Motif modal dialogs `show_create_table_dialog()`, `show_columns_dialog()`, and `show_styles_dialog()` (+ `show_create_style_subdialog()`) in `dialogs.rs`; `&Insert/&Table...` (`F12`), `&Format/Colu&mns...`, and `&Format/&Styles...` (`Ctrl+Shift+F8`) in `main.rs`. |
| [`crates/wp-cli/src/`](../../crates/wp-cli/src/main.rs) | `TableSpanArg` + `InsertTable` (inline `[Bold On]`/`[Italic On]`/`[Und On]` markup and `cell_tokens`), `InsertColumnsDefine`, `InsertColumnBreak`, `InsertColumnsOff`, `CreateStyle`, `ApplyStyle`, `UpdateStyle`; `table_rule_count`/`table_fill_count` in `dump_layout`; `styles` in `get_state`; canonicalization of `0xD0` table/column boundaries and `0xD2 0x02` deletable payloads in `diff.rs`. |
| [`tests/fixtures/phase5_m2_tables_cols_styles.wpd`](../../tests/fixtures/phase5_m2_tables_cols_styles.wpd) | Synthetic 2-page fixture (3,049 B, 8 packets, 501 tokens) covering `Heading 1`, `EmphChar`, `CalloutPara`, a 3×3 merged table with wrapped/bold cells, Newspaper/Balanced/Parallel columns, and a 6×3 split table (`S1C1..S6C3`). |
| [`scripts/diff_phase5_m2.py`](../../scripts/diff_phase5_m2.py) | Verification harness supporting `--wp-cli-only` (offline CI gate wired into [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml)), all 7 Stage 1 live WP 8.1 layout probes + 6 visual ink/gridline checks, and `--cross-open-check` under Docker `--tmpfs` + `Xvfb`. |

## 2. Binary Format Specification (WP 6.0–8.1 Verified)

Empirically verified against live 32-bit `xwp` probes (`t1`, `t2`, `c1`, `c2a`, `c2b`, `s1`, `s2`) and the 49-file filtered WP 6.0–8.1 corpus.

### 2.1 Tables (`0xD4 0x2A/2C/2B`, `0xD0 0x0A/0B/11`, packet `0x42`)
- **Border Style packet (`0x42`, `PACKET_BORDER_STYLE`) / Fill Style packet (`0x43`, `PACKET_FILL_STYLE`):** Default WP 8.1 single-line grid border packet emitted via `WpdPrefix::add_default_table_border_packet()` (reused across tables).
- **`0xD4 0x2A` (Table Definition):** Defines column count, column widths, table border PID (`0x42`), and default left/right cell padding (`100 WPU` = `0x0064`).
- **`0xD4 0x2C` (Table Column Definition) & `0xD4 0x2B` (Table Definition End):** Per-column definitions and trailer marker; hidden in Reveal Codes display.
- **`0xD0 0x0B` (Table Row / Cell 0), `0xD0 0x0A` (Table Cell), `0xD0 0x11` (Table Off):** Boundary markers separating rows and cells.
- **Merged Cells & Spans (`0x85 <col_byte> <row_byte> 0x85`):** Verified in corpus `0a24993c7583_044846.wp` right before the `0x20` terminator inside `0xD0 0x0A/0B` `non_del` payloads:
  - `85 02 01 85` -> `col_span = 2`
  - `85 03 01 85` -> `col_span = 3`
  - `85 01 05 85` -> `row_span = 5`
  - `85 81 01 85` -> `covered_from_above = true` (bit `0x80` marks placeholder cells spanned vertically by an earlier row)

### 2.2 Columns (`0xD2 0x02`, `0xD0 0x07/0x1A/0x02/0x03`)
- **`0xD2 0x02` (Column Define / Off):** Encodes `ColumnType` (`0` Newspaper, `1` BalancedNewspaper, `2` Parallel, `3` ParallelBlockProtect), column count, gutter width (`0.50"` = `600 WPU` default), optional custom widths (`ColumnWidthSpec`), and parallel row spacing (`fp16` lines; default `1.0` = `224 WPU` at 12pt `Roman-WP`).
- **`0xD0 0x07` (Hard Column Break `[HCol]`) & `0xD0 0x1A` (End of Column/Block):** Advances to the next column (or next parallel row when on the last column) and terminates the column block.
- **Rows of columns (printed by WP 8.1, `crates/wp-core/tests/column_rows.rs`):** in Newspaper columns a break behind the last column starts a new row of columns below the longest column of the same page; in Balanced columns every break ends the row, and the lines are spread as evenly as possible with the extra ones in the first columns (7 lines in 3 columns are 3, 2, 2). The row spacing applies to all four kinds, between rows and also below the last one; an empty last row adds none. A return just before a break leaves an empty line, which counts. A column of proportional width stores its part of the whole in 1/65536 (`0x5555` for thirds).
- **Ctrl+Enter / `HardPageBreak ()`** insert `D0 07` inside columns and a page break elsewhere.
- **`0xD0 0x02` / `0x03` (Soft Column `[SCol]`):** Verified in live `c2a_balanced.wpd` — WP 8.1 replaces the soft space between `"twelve"` and `"thirteen"` with `[SCol]`. Letting `0xD0 0x02/0x03` flow through `is_soft_eol()` instead of skipping it preserves exact word separation.

### 2.3 Styles (`0x30`, `0xDD 0x00..=0x0B`, `0xE0 0x40/0x50`)
- **`0x30` Style Data packet (`PACKET_STYLE_DATA`):**
  - Header `[0x01, 0x00, 0x00, 0x00, 0x04, 0x00]`, followed by five `u32` LE fields (`off_codes`, `len_on1`, `len_on2`, `len_off1`, `len_off2`), `kind: u8` (`1` Open, `2` Character, `3` Paragraph), `flags: u8`, `hash: u16` LE, `name_end_off: u16` LE.
  - When `name_end_off == 0x24`, bytes `32..36` hold a built-in system style ID (`0x00A1` `InitialStyle`, `0x00C4` `Heading 1`, `0x00C5` `Heading 2`, `0x00C6` `Heading 3`, `0x00C7` `Heading 4`, `0x00C8` `Heading 5`), repeated at `36..40`. Otherwise bytes `32..name_end_off` contain the null-terminated UTF-16LE name followed by a 2-byte zero pad before `off_codes`.
  - Verified live `s1`/`s2` style definitions:
    - `s1` `Heading 1`: `kind=3`, `sys_id=0x00C4`, `on_part1=[Bold On, VeryLarge On]`, `on_part2=[0xE0 0x40 Center on Margins]`, `off_part2=[Bold Off, VeryLarge Off]`.
    - `s1` `Heading 2`: `kind=3`, `sys_id=0x00C5`, `on_part1=[Bold On, Large On]`, `off_part2=[Bold Off, Large Off]`.
    - `s2` `EmphChar`: `kind=2`, `on_part1=[Bold On, Italic On]`, `off_part2=[Bold Off, Italic Off]`.
    - `s2` `CalloutPara`: `kind=3`, `on_part1=[0xD3 0x05 Just:Center]`.
- **Inline Style Expansion (`0xDD 0x00..=0x0B`):**
  - Character styles wrap content with `DD:00` (`CharBeginOn`, `flags=0x82`, `nd=[hash_lo, hash_hi, 0xFF]`) .. `on` codes .. `DD:01` .. text .. `DD:02` (`CharEndOn`, `flags=0x82`, `nd=[hash_lo, hash_hi, 0xFF]`) .. `off` codes .. `DD:03`.
  - Paragraph styles use `DD:04`/`DD:05` .. `on` codes .. text .. `DD:08` (`ParaEndOn`, `flags=0x83`, `nd=[hash_lo, hash_hi]`, 8-byte deletable offset trailer) .. `off` codes .. `DD:09` The second part of the start codes stands in `DD:06`/`DD:07`, written even when empty: without that pair live WP hangs (100 % CPU) on editing when a table row limited to a single line, whose text is cut off, follows the heading.
  - Open styles use `DD:0A` (`OpenOn`, `flags=0x83`, `nd=[0x02, 0x00, sys_num]`) .. codes .. `DD:0B` (`del=[0x04]`).
- **Line Alignment (`0xE0 0x40` Center on Margins / `0xE0 0x50` Flush Right):** Stored in `pending_line_just` so inline formatting tokens (`AttrOn`/`AttrOff`) do not clear line alignment before `HardReturn`/`HardPage`/`SoftReturn`/block end.
- **Internal Ignore Codes:** `0x8C` and `0x88` emitted around style boundaries in live `xwp` output are ignored during layout.

### 2.4 Verified WP 8.1 Quirks
1. **`0xDD 0x02` (`CharEndOn`) Tail Byte Must Be `0xFF`:** Discovered during live `--cross-open-check` on `phase5_m2_tables_cols_styles.wpd` and confirmed across 96 occurrences in corpus `2ad3c2e1ba7c_784533.wp`: when `0xDD 0x02` ended with `0x00` instead of `0xFF`, live WP 8.1 omitted the closing `[<Char Style: EmphChar]` Reveal Codes chip and leaked `Bold + Italic` onto every subsequent paragraph, table, and column block in the document. Changing `style_char_end_on()` to emit `tail = &[0xFF]` immediately restored exact closing chip display and eliminated all attribute leakage (also covered by a unit-test assertion in `crates/wp-core/src/lib.rs`).
2. **Corpus Back-Offset Fields:** In live `s1`/`s2` and `2ad3c2e1ba7c_784533.wp`, `DD:02` carries an 8-byte deletable trailer beginning with the `u32` doc-area offset of `DD:00`, and `DD:08` carries `[u32 off(DD:04), u32 off(DD:06)]`. Live `xwp` accepts `DD:02` with empty deletable bytes (as long as `tail = 0xFF`) and `DD:08` with zeroed 8-byte trailer without error or attribute leakage.
3. **Scroll Position on Opening Fixture:** Live WP 8.1 opens `phase5_m2_tables_cols_styles.wpd` scrolled at the Page 1→2 split table (`S1C1..S6C3`, `Pg 2 Ln 2.24" Pos 1"`). In `1024x768` `Xvfb`, the vertical scrollbar track center is at `x=871`.

## 3. Layout, Rendering, and Vector Export Details

- **Table Cell Geometry:** Default padding `(left, right, top, bottom) = (100, 100, 100, 48)` WPU (`1`-line row = `372 WPU` = `31 px`, `3`-line row = `820 WPU` = `68 px`). Horizontal and vertical rules are deduplicated at `12 WPU` (`0.72 pt`) black.
- **Multi-Page Tables & Columns:** Tables split cleanly at row boundaries across pages with closed top/bottom borders on each page. Columns defer to the next page when a single line cannot fit above `body_bottom_wpu` after prior content; parallel rows enforce exact `224 WPU` (`1.0`-line) vertical spacing between rows.
- **PostScript `/TF` vs PDF `re f` Thin-Rect Parity:** Ghostscript applies Level 2 snapping to PostScript `rectfill` (`/RF`) on `0.72 pt` (`1 px`) borders, producing `[498, 1419]` px diffs against PDF `re f`. Emitting a conditional `/TF` closed-path fill operator (`{ 4 2 roll moveto 1 index 0 rlineto 0 exch rlineto neg 0 rlineto closepath fill } bind def`) strictly for table fills/rules (only when `has_tables` is true) yields **`gs_ps_pdf_diff_px = [0, 0]`** while keeping non-table `.ps` exports 100% byte-identical. Corners close cleanly by extending horizontal rules by `+t` width and vertical rules by `+t` height anchored at `y1 + t`.
- **Fixture Split Note:** Under `wp-core` `FallbackMetrics` (and `wp-cli` offline CI), the 6-row split table places `S1..S4` on Page 1 and `S5..S6` on Page 2 (`p1` `table_rule_count = 53`, `p2` `table_rule_count = 17`). Live WP 8.1 renders `S1..S2` on Page 1 and `S3..S6` on Page 2 with cleanly closed borders on both pages.

## 4. Verification Results

### 4.1 Live WP 8.1 Probes (`python3 scripts/diff_phase5_m2.py`)

All **7/7** live layout probes passed:

| Probe | Checks | Result |
| --- | --- | :---: |
| `t1_basic_table` | `page_count_1`, `table_rules`, `has_a1_a3` | **PASS** |
| `t2_split` | `page_count_2`, `p1_rules`, `p2_rules` | **PASS** |
| `c1_newspaper_cols` | `page_count_1`, `col2_x_5400` | **PASS** |
| `c2a_balanced` | `page_count_1`, `scol_space`, `balanced_col2` | **PASS** |
| `c2b_parallel` | `page_count_1`, `col2_x_5400`, `row2_present` | **PASS** |
| `s1_builtin_styles` | `heading1_2_decoded`, `main_heading_centered` | **PASS** |
| `s2_custom_styles` | `custom_styles_decoded`, `page_count_1` | **PASS** |

All **6/6** visual ink/gridline probes (`black_ink_metrics`, real Corel `Roman-WP` Type 1 fonts, threshold `f1_1px >= 0.70`):

| Tag | `f1_1px` | Precision | Recall | Dark px (ref / got) | Result |
| --- | ---: | ---: | ---: | :---: | :---: |
| `t1` | **`0.9913`** | `0.9871` | `0.9955` | `5094 / 5715` | **PASS** |
| `c1` | **`0.9038`** | `0.9018` | `0.9059` | `3081 / 3992` | **PASS** |
| `c2a` | **`0.9917`** | `0.9920` | `0.9915` | `2466 / 3111` | **PASS** |
| `c2b` | **`0.9908`** | `0.9949` | `0.9866` | `1569 / 1971` | **PASS** |
| `s1` | **`0.9828`** | `0.9972` | `0.9688` | `2052 / 2155` | **PASS** |
| `s2` | **`0.9805`** | `0.9886` | `0.9726` | `584 / 701` | **PASS** |

### 4.2 Clean-Room Fixture & Offline CI Gate (`tests/fixtures/phase5_m2_tables_cols_styles.wpd`)

Command: `python3 scripts/diff_phase5_m2.py --wp-cli-only` (wired into [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml)):
- **Layout assertions:** `page_count = 2`, styles `{"Heading 1", "EmphChar", "CalloutPara"}` decoded, full `"WordExact Phase 5 Milestone 2"` centered, `"Centered callout style block"` centered, table rules on Pages 1 & 2, Newspaper/Balanced/Parallel column 2 at `x_start_wpu = 5400`, parallel row gap `224 WPU`, split table cells `S5C1`/`S6C3` on Page 2.
- **Deterministic digests (2,997 B fixture, 10,715 B PS, 14,693 B PDF):**
  - `wpd_sha256`: `0353cbe87f129e912c9552df30f95aa3d372b9c4c8c83bc70219554a19a91c16`
  - `page1_png_sha256`: `f5634c512adf857ee4a16d31991f6a60f0f236d31c65363be254fd8b80fa0bab`
  - `page2_png_sha256`: `137ef898402cc08c2db0e85d3b52867c3b58ba83113b79d17a8d234c99af425b`
  - `reveal_png_sha256`: `147bb721acfd4f8fc66217e931f954471aa9eadf98be209440878fac91660dbe`
  - `ps_sha256`: `db66bf38e09cdc75e3976c030d98f404763715ccbd606fca30e8341eab6de5dc`
  - `pdf_sha256`: `054aa1e62d666126b13c3eb990b70578e964a57d789e39849f1afb9009d23a8b`
- **Ghostscript PS ↔ PDF parity:** `gs_pages = 2`, `gs_ps_dark_px = gs_pdf_dark_px = 25556`, **`gs_ps_pdf_diff_px = [0, 0]`**.
- **Cross-OS CI parity:** Verified green on GitHub Actions run [`52629595633`](https://github.com/skgsara/wordexact/actions/runs/52629595633) (`54a2417`): **46/46 `[MATCH]`** bit-for-bit across `ubuntu-latest` and `windows-latest` (5 Phase 3 `wp-gui` canvas digests + 29 Phase 4 scenario artifact digests + 6 Phase 5 Milestone 1 digests + 6 Phase 5 Milestone 2 digests).

### 4.3 Live WP 8.1 Cross-Open Check
Opening `tests/fixtures/phase5_m2_tables_cols_styles.wpd` in live `xwp` under Docker `--tmpfs` + `Xvfb` (`python3 scripts/diff_phase5_m2.py --cross-open-check`):
- `p1_top.png`: Full `"WordExact Phase 5 Milestone 2"` rendered bold VeryLarge centered; `"Inline "` plain, `"important"` bold italic, `" character style."` plain; `"Centered callout style block"` plain centered; 3×3 merged table (`Merged Header` colspan 2, `Span` rowspan 2, wrapped `R2C2`, bold `"Bold C2"`, plain remaining cells); Newspaper, Balanced Newspaper, and Parallel column blocks all plain and aligned.
- `p1_reveal.png`: Displays `Open Style: InitialStyle`, `Para Style: Heading 1;[Bold][Very Large][Hd Center on Marg]>WordExact Phase 5 Milestone 2[HRt]`, both `Char Style: EmphChar>` and `<Char Style: EmphChar]`, `Para Style: CalloutPara>` and `<Para Style: CalloutPara]`, and `[Tbl Def][Row]Merged Header[Cell]`.
- `p2_top.png`: Displays `S1C1..S2C3` (Page 1 bottom), inter-page gap, and `S3C1..S6C3` (Page 2 top) with closed borders and plain (non-bold, non-italic) text; toolbar `B`/`I` buttons unpressed (`Pg 2 Ln 2.24" Pos 1"`).

### 4.4 Corpus Stress & Regression Checks
- `cargo test --workspace`: **54/54 passed**, 0 warnings (`wp-cli` 6/6, `wp-core` 28/28 + 6/6 `wpd_roundtrip`, `wp-gui` 8/8, `wp-render` 6/6).
- **49-file filtered corpus layout + PDF stress test** (`target/release/wp-cli json` `open_wpd` -> `dump_layout` -> `export_pdf` over all 6 `wp60` + 43 `wp61_81_bare` files, including uppercase `3417815c24d7_TOPOPREC.WPD`): **49/49 passed** in `35.96s` (`total_pages = 1310`, valid `%PDF-1.4\n`..`%%EOF\n`, 0 panics/hangs).
- `python3 scripts/test_wpd_corpus.py`: 335 files clean (`6/6` `wp60`, `43/43` `wp61_81_bare`, `0` fail, `0` panic; older formats cleanly rejected).
- **Unchanged regression gates:**
  - `diff_phase5_multipage.py --wp-cli-only`: PASS (`wpd=ee26f3675f85 p1=0d3f627dc56f p2=975e0c7b587e p3=fa9e2c6901f1 ps=76d92b83c698 pdf=b3d8b9fe8be1`).
  - `diff_phase4_replay.py --wp-cli-only`: 6/6 PASS (all digests unchanged).
  - `test_phase3_gui_xvfb.py`: `diff_pixels=0`, all 4 checks PASS.
  - `wp-gui` `fallback_plain`: `b58a765e696f9df8e9be86781de30ac61ab85ac42eae67b674ded204266afad1` (unchanged).
