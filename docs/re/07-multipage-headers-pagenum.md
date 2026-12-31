# Phase 5 Milestone 1: Multi-Page Pagination, Headers/Footers, and Page Numbering

Clean-room specification and live WordPerfect 8.1 (`xwp`) verification results for `wordexact`'s multi-page pagination engine, headers/footers, inline page/total-page display numbers, page numbering/formats/suppression, stacked multi-page rendering, and deterministic multi-page PostScript/PDF 1.4 export.

No proprietary Corel binaries, fonts, screenshots, corpus files, or probe `.wpd` captures are committed to Git. All live oracle outputs live strictly inside gitignored `reference/phase5_probes/` and `reference/phase5_diff/`.

## 1. Architecture Summary

| Component | Key Additions |
| --- | --- |
| [`crates/wp-core/src/wpd/prefix.rs`](../../crates/wp-core/src/wpd/prefix.rs), [`wpd/mod.rs`](../../crates/wp-core/src/wpd/mod.rs) | `PACKET_SUBDOCUMENT = 0x08`, `PACKET_PAGE_COUNT = 0x10`, `PACKET_PAGE_NUM_FORMAT = 0x62`, packet codecs, and `WpdPrefix::{append_packet, add_subdocument_packet, add_page_num_format_packet}`. |
| [`crates/wp-core/src/codes.rs`](../../crates/wp-core/src/codes.rs) | `HeaderFooterKind`, `HeaderFooterOccurrence`, `PageNumberPosition`, `PageNumberMethod` (integer `format_number()`), `InlineNumberKind`, `SUPPRESS_*` (`0x01..=0x80`), variable function helpers (`0xD6`, `0xD1`, `0xD8`, `0xD9`, `0xDA`), `[HRt-SPg]`/`[SRt-SPg]` detection and labels; hides `0xDA 0x05`/`0x15` end markers. |
| [`crates/wp-core/src/document.rs`](../../crates/wp-core/src/document.rs) | Leading `0xD1 0x11` paper-size scan; subdocument/format lookup; builders for inserting/discontinuing headers & footers, header/footer distance, page number position/method/value/format, and suppress masks. |
| [`crates/wp-core/src/layout.rs`](../../crates/wp-core/src/layout.rs) | Extended `PageLayout` (`all_drawable_lines()`, `#[serde(default)]` chrome fields), `DocumentCursor`, `DocumentLayout`, `layout_document_pages()` (hoisting, revert order, `0xF1` deleted-span skip, `0x08` subdocument layout, shared outer chrome edge row, two-pass `total_pages`), with `layout_document()` delegating to Page 1. |
| [`crates/wp-core/src/export.rs`](../../crates/wp-core/src/export.rs) | `export_postscript_document()` and `export_pdf_document()` using exact integer centipt math (`all_drawable_lines()`), preserving byte-identical 1-page output via shared helpers. |
| [`crates/wp-render/src/renderer.rs`](../../crates/wp-render/src/renderer.rs), [`buffer.rs`](../../crates/wp-render/src/buffer.rs) | `INTER_PAGE_GAP_PX = 9`, `PageScreenRect`, `RenderConfig::page_index`, stacked multi-page rendering, `#CCCCCC` header/footer separators, non-editable chrome pass, `FitPage` targeting, page-aware hit testing/cursor rects, `PixelBuffer::get_pixel()`. |
| [`crates/wp-gui/src/`](../../crates/wp-gui/src/main.rs) | `DocumentStats::pages`, multi-page `Pg`/`Ln`/`Pos` status readout, multi-page vertical navigation & scroll bounds, and Motif modal dialogs for `Insert -> Header/Footer...`, `Format -> Page Numbering...`, and `Format -> Suppress...`. |
| [`crates/wp-cli/src/`](../../crates/wp-cli/src/main.rs) | `--page` on `render` and JSON commands, `page_count`/`pages` on `layout`, Phase 5 JSON builders, multi-page `export-ps`/`export-pdf`, and canonical stripping of deletable `0xD1 0x02`/`0x1A`/`0x1B`, `0xD8 0x02`, and `0xD9 0x02` payloads in `diff.rs`. |
| [`tests/fixtures/phase5_multipage.wpd`](../../tests/fixtures/phase5_multipage.wpd) | Synthetic 3-page fixture (1,448 B, 6 packets, 405 tokens) exercising Header A (`Page X of Y`, discontinued on Page 3), Footer A, Bottom Right page numbers, and Page 1 suppression. |
| [`scripts/diff_phase5_multipage.py`](../../scripts/diff_phase5_multipage.py) | Verification harness supporting `--wp-cli-only` (CI-safe offline gate), Stage 1 live probe layout & visual checks, and `--cross-open-check` in live WP 8.1 (`Xvfb`). |

## 2. Binary Format Specification (WP 6.0–8.1 Verified)

Empirically verified across 57 WP 6.0–8.1 files in the corpus and live 32-bit `xwp` probes (`p1`, `p1b`, `p2a`, `p2b`, `p2c`, `p3a`, `p3b`). Note that `0xD5` and packet `0x0A` do not exist for headers/footers in WP 6.0–8.1.

### Prefix Packets
- **`0x08` Subdocument (`PACKET_SUBDOCUMENT`):** 10-byte header `<count:u16=1, inner_off:u32=10, inner_len:u32>` followed by the inner token stream. Live WP 8.1 wraps the start of an inner stream in `[Open Style]` (`0xDD 0x0A` system style `0x27` = Header A, `0x28` = Header B, `0x29` = Footer A, `0x2A` = Footer B, closed by `0xDD 0x0B`), though live WP 8.1 renders clean-room `0x08` streams without that wrapper identically (confirmed in `--cross-open-check`).
- **`0x10` Page Count (`PACKET_PAGE_COUNT`):** Stored page-count packet constant.
- **`0x62` Page Number Format (`PACKET_PAGE_NUM_FORMAT`):** UTF-16LE format string referenced by `0xD1 0x18`, using `\u{F920}` for `[Pg #]`, `F921` secondary page, `F922` chapter, `F923` volume and `F926` for the total (WP's own dialog, saved files). Early wordexact files have `F924` for the total; it is still read.
- **Numbers of long documents** (live WP 8.1, Format > Page > Page Numbering > Value and Options). Subgroups `02` page, `03` secondary page, `04` chapter, `05` volume in four groups: `D8` set (`01 00` + u16), `D9` method (`00` + method; `D9 0A` = method of the total), `DB` add one, `DC` take one (nd = `00`). Shown in text by `DA 06/07`, `08/09`, `0A/0B`.
  - The secondary page number grows with each page. Chapter and volume only change by codes; both may be 0.
  - In the text a number is the one at that place. The page number line, headers and footers show the ones at the end of the page, also at the top of the page.
  - The total is the number of the last page, not the count of pages: 1 for pages 20, 21, 1.
  - Not followed: WP writes the total on every page with the last method in the document; wordexact uses the method in force at that place.
  - Macro commands: `PageNumber`, `SecondaryPageNumber`, `ChapterNumber`, `VolumeNumber` with `Increment`, `Decrement`, `Display`, `Method`; `PageNumberTotalPagesDisplay`, `PageNumberTotalPagesMethod`.

### Variable Function Codes
- **`0xD6 0x00..=0x03`:** Header A (`0x00`), Header B (`0x01`), Footer A (`0x02`), Footer B (`0x03`), referencing a `0x08` subdocument packet ID (or discontinuing the slot).
- **`0xDA 0x04`..`0x05` / `0x14`..`0x15`:** Inline Page Number (`0x04`/`0x05`) and Total Pages (`0x14`/`0x15`) spans. Cached text inside the span is replaced dynamically at layout time; unclosed tags terminate cleanly at line breaks. End markers `0xDA 0x05`/`0x15` are hidden in Reveal Codes.
- **`0xD1 0x02` (Suppress):** 8-bit page suppression mask (`0x01` Page Number, `0x02` Print Page Number at Bottom Center — overrides `0x01`, `0x04..=0x80` Header/Footer/Watermark A & B).
- **`0xD1 0x03` (Page Number Position):** `nd[7]` values `0..=8` (None, TopLeft, TopCenter, TopRight, AlternatingTop, BottomLeft, BottomCenter, BottomRight, AlternatingBottom).
- **`0xD1 0x11` (Paper Size):** Scanned from leading tokens in `Document` for document dimensions.
- **`0xD1 0x18` (Page Number Format):** References packet `0x62`.
- **`0xD1 0x1A` / `0x1B`:** Header/footer separation distance in WPU (default `200 WPU` = `0.167"`).
- **`0xD8 0x02` (New Page Number):** Sets displayed page number counter.
- **`0xD9 0x02` (Page Numbering Method):** `0..=4` (Arabic, lowercase letters, uppercase letters, lowercase Roman, uppercase Roman).
- **`0xD0 0x05` / `0x06` (`[HRt-SPg]` / `[SRt-SPg]`):** Soft page breaks paired with hard or soft returns; canonicalized cleanly by `wp-cli diff-wpd`.

### Verified WP 8.1 Quirks
1. **`0xF1` Deleted Spans in Pagination & Header Distance:** Confirming Phase 4 polarity, `0xF1 00 xx xx F1`..`0xF1 01 xx xx F1` wraps **deleted/ignored** tokens. Live probes caught both a stray deleted space `0x80` inside `p1_autopaginate.wpd` and a stale deleted `D1:1A = 360 WPU` inside `p3b_clean.wpd`; skipping `00..01` spans reproduces exact live WP 8.1 spacing.
2. **Mid-Page Margin Hoisting & Revert Order:** Top/bottom margin changes (`p1b_mid_margins.wpd`) hoist to the top of the current page if they fit before overflow, and revert if pushed past the page end. Leading pre-scan (`pre_idx`) must execute **before** applying `accepted_hoists` so later mid-page tokens override earlier leading tokens on the same page.
3. **Alternating Parity Uses Displayed Page Number:** In `p2c_roman_alt.wpd`, starting at displayed page `5` (`v`) places `Page v` on the **Right** (odd) and `Page vi` on the **Left** (even).
4. **Shared Outer Edge Row (Verified in Live `cross_open/p3_top.png`):** WP 8.1 does **not** stack headers/footers and top/bottom page numbers vertically. Top page numbers anchor at `margin_top_wpu` (`body_top_wpu = max(header_sep, pn_bottom + 200)`), and bottom page numbers and footers both anchor flush above `page_height_wpu - margin_bottom_wpu` (`body_bottom_wpu = min(footer_sep, pn_top - 200)`). On Pages 2–3 of `phase5_multipage.wpd`, Footer A (`"Confidential — Multi-Page Layout Gate"`, Left) and page number `"2"` (Right) share `y_top = 11776 WPU` and `body_bottom_wpu = 11576 WPU`.
5. **Lazy `[Total Pgs]` Refresh on Open:** When live WP 8.1 first opens a multi-page `.wpd` containing `[Total Pgs]` (`0xDA 0x14`), it initially displays `"of 1"` (`p3a_page1_top.png`: `"Header A - Page 1 of 1"`; `phase5_multipage.wpd` `p1_top.png`: `"wordexact Phase 5 — Page 1 of 1"`) until pagination reaches the end of the document (after `Ctrl+End` + `Ctrl+Home`, `p1_reveal.png` refreshes to `"wordexact Phase 5 — Page 1 of 3"`). `wordexact` resolves `[Total Pgs]` eagerly via a two-pass layout (`layout_all_pages_pass`).

## 3. WPU Layout, Rendering, and Export Math

- **US Letter baseline (`10200 x 13200 WPU`, 1" = `1200 WPU` margins, 12pt `Roman-WP` `224 WPU` line height):**
  - Plain page: body height `1200..12000 WPU` (`10800 WPU`, `10800 / 224 = 48.21` -> `48` lines).
  - With `2.0"` top/bottom margins (`p1b_mid_margins.wpd`, `2400..10800 WPU`): `37` lines.
  - With 1-line header + `200 WPU` default separation: `body_top_wpu = 1200 + 224 + 200 = 1624 WPU` (`1.353"` -> live status bar `Ln 1.35"`).
  - With 1-line footer + `200 WPU` default separation: `footer_top_y = 12000 - 224 = 11776 WPU`, `body_bottom_wpu = 11576 WPU`.
  - With both 1-line Header A and 1-line Footer A (`p3a_headers_footers.wpd`, `phase5_multipage.wpd` Page 1): `44` body lines (`1624..11576 WPU`); `Line 44` sits at `1624 + 43 * 224 = 11256 WPU = 9.38"` (exact match to live WP 8.1 `Ln 9.38"`).
  - Trailing `[HRt]` at bottom overflow creates a blank next page (`force_next_page`).
- **Stacked Multi-Page View (`wp-render`):**
  - `INTER_PAGE_GAP_PX = 9`: exact row sequence `[5 px #000000, 3 px #C1C1C1, 1 px #000000]`. Multi-page `PageDirect` suppresses the top `paper_border` row on `page_index > 0` so the bottom black line of the gap stays exact.
  - Header/footer separator rules render as `#CCCCCC` horizontal guides at `header_separator_y_wpu` / `footer_separator_y_wpu`.
  - Chrome lines render in a separate non-editable pass; `FitPage` targets the active cursor page.
  - 1-page `PageDirect` preserves exact Phase 2/3/4 pixel digests.
- **Multi-Page PS & PDF 1.4 Export (`wp-core::export`):**
  - Iterates `all_drawable_lines()` per page with exact integer centipts (`1 WPU = 6 centipt`).
  - PostScript emits `%%Pages: N`, font union across all pages, and `setpagedevice` only on page-dimension changes.
  - PDF 1.4 uses deterministic object IDs: Catalog `1`, Pages `2`, page `i` = `3 + 2*i`, content `4 + 2*i`, Base-14 font dicts `3 + 2*N..`.

## 4. Verification Results

### 4.1 Live WP 8.1 Probes (`python3 scripts/diff_phase5_multipage.py`)

All **7/7** layout probes passed exact WPU, page-count, line-count, header/footer, and page-number assertions:

| Probe | Checks | Result |
| --- | --- | :---: |
| `p1_autopaginate` | `pages=2`, pg1 `lines=48`, `body_top=1200` | **PASS** |
| `p1b_mid_margins` | `pages=2`, pg1 `lines=37`, `body=2400..10800` | **PASS** |
| `p2a_bottom_center` | `pages=2`, pg1 `lines=46`, `pn="1"` `Center` | **PASS** |
| `p2b_top_right_suppress` | `pages=3`, pg1 `lines=48` `pn=None`, pg2 `body_top=1624` `pn="2"` `Right` | **PASS** |
| `p2c_roman_alt` | `pages=2`, pg1 disp `5` `body_top=1624` `"Page v"` `Right`, pg2 disp `6` `body_top=1624` `"Page vi"` `Left` | **PASS** |
| `p3a_headers_footers` | `pages=4`, pg1 `lines=44` `body=1624..11576` `"Header A - Page 1 of 4"`, pg4 `hdr=[]` | **PASS** |
| `p3b_clean` | `pages=2`, pg1 `body_top=1948` `["HdrA1", "HdrA2"]`, pg2 `body_top=1724` `["HdrB Even"]` | **PASS** |

All **5/5** top-of-page and inter-page-gap visual probes (real Corel `Roman-WP` Type 1 glyphs, `ox = 0`, Page 2 aligned via `gap_y + 9`, `black_ink_metrics` sliced to `[y_lo, y_hi)`):

| Visual Probe | Bands (ref / got) | Max `|Δy|` | `f1_1px` | `9 px` Gap Exact |
| --- | :---: | ---: | ---: | :---: |
| `p2c_p1` | `2 / 2` | `0.699 px` | **`1.0000`** | n/a |
| `p2c_p2` | `1 / 1` | `0.680 px` | **`0.8460`** | **`true`** |
| `p3a_p1` | `16 / 16` | `1.174 px` | **`0.9797`** | n/a |
| `p3b_p1` | `3 / 3` | `0.953 px` | **`0.9854`** | n/a |
| `p3b_p2` | `1 / 1` | `0.972 px` | **`0.9785`** | **`true`** |

*(Note: `p3a_p1` reflects WP 8.1's lazy `"1"` vs `wordexact`'s eager `"4"` in `"Header A - Page 1 of _"`.)*

### 4.2 Clean-Room Fixture & Offline CI Gate (`tests/fixtures/phase5_multipage.wpd`)

Command: `python3 scripts/diff_phase5_multipage.py --wp-cli-only` (wired into [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) across all matrix OSes):
- **Layout assertions:** `page_count = 3`, body lines `[44, 2, 1]`, Header A `"wordexact Phase 5 — Page 1 of 3"` / `"Page 2 of 3"` / discontinued on Page 3, Footer A `"Confidential — Multi-Page Layout Gate"` on all 3 pages, Page 1 page number suppressed, Pages 2–3 `"2"` / `"3"` Right-aligned, **shared bottom row `y_top = 11776 WPU` and `body_bottom_wpu = 11576 WPU`**.
- **Deterministic digests:**
  - `wpd_sha256`: `ee26f3675f85ced29774542e337265477202e3ce40edd0a7e9a48c48d20a6875`
  - `page1_png_sha256`: `0d3f627dc56f90317a24221a462930dcc9019331f81738f8114e2f2f8a57ce02`
  - `page2_png_sha256`: `975e0c7b587ece10a7e113538b9d94269fe6cab36e5b3be3fc6178c44ff70177`
  - `page3_png_sha256`: `fa9e2c6901f151f991f78b4155df5e32ef58452040b0629b0a929b39491a3308`
  - `ps_sha256`: `76d92b83c698ebc8313cf664f7c8ecbcefb2bc038b5df36e64f467f6607cce59` (10,091 B)
  - `pdf_sha256`: `b3d8b9fe8be126a3117052b999360190feee5e33828345c6a74bff5b1a2bc474` (15,214 B)
- **Ghostscript 10.02.1 PS ↔ PDF parity:** `gs_pages = 3`, `gs_ps_dark_px = gs_pdf_dark_px = 10267`, `gs_ps_pdf_diff_px = [0, 0, 0]`.
- **Cross-OS CI parity:** Verified green on GitHub Actions run [`52618653850`](https://github.com/skgsara/wordexact/actions/runs/52618653850) (`c4dd4ee`): **40/40 `[MATCH]`** bit-for-bit across `ubuntu-latest` and `windows-latest` (5 Phase 3 `wp-gui` canvas digests + 29 Phase 4 scenario artifact digests + 6 Phase 5 multi-page digests).

### 4.3 Live WP 8.1 Cross-Open Check
Opening `tests/fixtures/phase5_multipage.wpd` in live `xwp` under Docker `--tmpfs` + `Xvfb` (`--cross-open-check`, WM-free `Ctrl+End` / `Up` / `Ctrl+Home` / `Alt+F3` navigation):
- `p1_top.png`: Header A rendered without needing the `0xDD 0x0A`/`0xDD 0x0B` wrapper (`"wordexact Phase 5 — Page 1 of 1"` initially due to lazy pagination), body `Line 01` at `Ln 1.35" Pos 1"`.
- `p1_bot.png`: `Line 44` at `Ln 9.38"` (exact match to `11256 WPU`), Footer A, 9 px inter-page gap, Page 2 Header A `"wordexact Phase 5 — Page 2 of 3"`, `Line 45`, `Line 46`.
- `p3_top.png`: Page 2 Footer A + Bottom Right `"2"` sharing the same outer bottom row above the 9 px gap; Page 3 top with Header A discontinued (`Pg 3 Ln 1" Pos 3.27"`).
- `p1_reveal.png`: Header A refreshed to `"wordexact Phase 5 — Page 1 of 3"`; Reveal Codes displays `[Open Style: InitialStyle][Header A][Footer A][Pg Num Pos][Suppress]`.

### 4.4 Corpus Stress & Regression Checks
- `cargo test --workspace`: **47/47 passed**, 0 warnings (`wp-cli` 5/5, `wp-core` 25/25 + 5/5 `wpd_roundtrip`, `wp-gui` 7/7, `wp-render` 5/5).
- `python3 scripts/test_wpd_corpus.py`: 335 files clean (`6/6` `wp60`, `43/43` `wp61_81_bare`, `0` fail, `0` panic; older formats cleanly rejected).
- Real-world pagination + PDF export stress test (`target/release/wp-cli json` with default Corel Type 1 discovery, `resolved_font = 'Roman-WP'`): **49/49** WP 6.0–8.1 bare corpus files passed in `34.6s` (`total_pages = 1343`, `max_pages = 196` on `d39c81409ec2_191076.wp`), every PDF starting with `%PDF-1.4\n` and ending with `%%EOF`.
- Phase 3 Xvfb regression (`python3 scripts/test_phase3_gui_xvfb.py`): `diff_pixels = 0`, all 4 interactive checks passed.
- Phase 3 `fallback_plain` SHA-256 unchanged: `b58a765e696f9df8e9be86781de30ac61ab85ac42eae67b674ded204266afad1`.
- Phase 4 offline replay (`python3 scripts/diff_phase4_replay.py --wp-cli-only`): **6/6 PASS** (`rt = True`).
