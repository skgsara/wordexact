# Phase 5 Milestone 3 — PostScript (DSC 3.0) & PDF 1.4 Export Engine

Clean-room specification, reverse-engineered WP 8.1 quirks, and verification results for **Phase 5 Milestone 3**: deterministic PostScript and PDF 1.4 export matching WordPerfect 8.1's exact page layout, Type 1 font embedding, full WinAnsi/CP1252 encoding, mixed page orientations, arbitrary RGB text color, stretched-space underlines, merged closed-path vector fills, `/PageLabels`, and Motif/CLI print-export controls.

---

## 1. Native WP 8.1 Printing Pipeline Triage (Dead-End Documented)

Inspection of the reference WP 8.1 installation (`reference/wp81/usr/lib/wp8/`) established how native printing works:

- **Tools & drivers:** `wprint -> wpformat -> wppx` drive printer resources `default.prs` (PCL) and `pssave.prs` (PostScript), with destination config handled by `xwpdest` and `wpdest.def`.
- **Blocker:** Running `wprint` / `wpformat` outside a configured desktop requires `.wprc` / `.wpc8x.set` printer setup state, and `xwppmgr` immediately crashes with `SIGSEGV` (`si_addr = 0x30`) before writing `.wpc8x.set`.
- **Verification strategy:** Rather than patching around `xwppmgr`, Phase 5 Milestone 3 verifies layout and export parity via:
  1. Live WP 8.1 (`xwp`) running under Docker `--tmpfs` + `Xvfb` (cross-open screenshots, Reveal Codes inspection, and ink-band visual comparison against Ghostscript 100 DPI rasters of `wordexact`'s embedded-font PDFs).
  2. Ghostscript (`10.02.1`) raster parity comparing `wordexact`'s PostScript and PDF outputs page-for-page at both **100 DPI** and **300 DPI**.
  3. Poppler (`24.02.0`: `pdfinfo`, `pdffonts`, `pdftotext`) structural, page-size, embedding, metadata, and `/ToUnicode` checks.

---

## 2. Verified Binary Schemas & WP 8.1 Quirks

### New / Expanded `.wpd` Codes & Prefix Packets
- **Text Color (`0xD4 0x18`, `16 B`):** Non-deletable variable function storing `[R, G, B]` in `non_del[0..3]`. Added `RawVariableFunction::text_color(r, g, b)`, `Document::insert_text_color`, `LayoutState::text_color_rgb`, `PositionedGlyph::color_rgb` (omitted from serde JSON when black `[0, 0, 0]`), and RGB rendering in `wp-render`. Reveal Codes label: `[Color:#RRGGBB]`.
- **Paper Size / Orientation (`0xD1 0x11`, `340 B` WP 8.1 packet / `40 B` minimum):** Sets per-page `(width_wpu, height_wpu)` (e.g., Portrait `10200 x 13200` = `8.5" x 11.0"`, Landscape `13200 x 10200` = `11.0" x 8.5"`). Added `RawVariableFunction::paper_size`, `Document::insert_paper_size` (also updates `Document::page` when inserted before the first printable text token), and `LayoutState::apply_page_token`. Reveal Codes label: `[Paper:W"xH"]`.
- **Desired Font (`0x55`) Packet Builder:** Added `WpdPrefix::add_desired_font_packet(font_name)` with case-insensitive packet reuse, verified 24-byte metrics headers for `Roman-WP`, `Helve-WP`, and `Courier-WP`, UTF-16LE font name, and `"Type 1"` tail.
- **Font Face (`0xD4 0x1A`, `31 B`) vs Font Size (`0xD4 0x1B`, `31 B`):**
  - **Live WP 8.1 Quirk (`0xD4 0x1A` sets face ONLY):** Although `0xD4 0x1A` embeds a size word in `non_del[0..2]` (and `wordexact`'s layout parser reads `font_size_50pt()` from both `0x1A` and `0x1B` for corpus compatibility), live `xwp` ignores the size field inside `0xD4 0x1A` and leaves the toolbar and glyphs at `12 pt` unless `0xD4 0x1B` (`RawVariableFunction::font_size(sz)`) follows it.
  - **Fix:** `Document::insert_font_face(family, size_50pt)` emits `0xD4 0x1A` followed immediately by `0xD4 0x1B` whenever `size_50pt` is `Some(sz)`. Confirmed visually in live `xwp` (`18pt Helve-WP`, `14pt Helve-WP`, `12pt Roman-WP`, `10pt Courier-WP`).
  - Regenerating `tests/fixtures/phase5_m3_export_layout.wpd` increased its size from `4,189 B` to **`4,437 B`** (exact `+8 × 31 = +248 B` for the 8 explicit font-size changes), while `wordexact`'s Base-14/embedded PS/PDF SHA-256 digests remained bit-for-bit identical.
- **Canonical Diff Support (`wp-cli diff-wpd`):** Added volatile counts and canonicalizers in `crates/wp-cli/src/diff.rs` for `0xD4 0x18`, `0xD1 0x11`, and `0xD4 0x1A`/`0x1B` deletable tails.

### Empirical Live WP 8.1 & Font Asset Quirks
1. **Lazy background pagination on open:** Opening a multi-page `.wpd` in `xwp` displays `Page 1 of 1` in Header A until the user jumps past the end (`Ctrl+End`), which forces pagination across all 3 pages (`Page 1 of 3`).
2. **Header A focus & Shadow Cursor hazards:**
   - Clicking `(108, 205)` on `phase5_m3_export_layout.wpd` lands inside Header A's subdocument (`y = 203..218` at `1280x960`), causing `Ctrl+End` to stay inside Header A (`Page 1 of 1`) and `Alt+F3` to display Header A's Reveal Codes (`[Pg Num Disp] of [Tot Pgs Disp]`).
   - Clicking blank whitespace at `(350, 260)` triggers WP 8.1's Shadow Cursor, spuriously inserting three `[Hd Left Ind]` codes.
   - Clicking directly on body line 1 (`"WordExact"` at `(108, 248)`) avoids both issues cleanly; `Alt+F3` opens body Reveal Codes with zero `[Hd Left Ind]` artifacts and explicit `[Font: ...][Font Size: ...pt]` chips.
3. **Corel `Roman-WP` (`wpro____.afm` / `.pfb`) lacks `/Euro`:** Both live `xwp` and Ghostscript render a blank gap where `€` appears on Page 1, while `pdftotext` still extracts `€` (`U+20AC`) via `wordexact`'s PDF `/ToUnicode` CMap.
4. **Corel Type 1 `.pfb` binary quirks (verified across 548 local `.pfb` files):**
   - All 548 files use `(1, 2, 1, 3)` segments with `eexec` and `cleartomark`.
   - Six files (`futurmci.pfb`, `kabelbn.pfb`, `monalren.pfb`, and uppercase duplicates) carry 4 trailing padding bytes **after** the `0x80 0x03` EOF marker.
   - ASCII headers use CR (`\r`) line endings.
   - `parse_pfb_segments()` in `crates/wp-core/src/export.rs` stops at `0x80 0x03` (ignoring trailing padding) and normalizes `CRLF`/`CR` to `LF` with a single trailing `\n` on the ASCII header segment.

---

## 3. Pure-Rust DSC 3.0 PostScript & PDF 1.4 Architecture

All export logic lives strictly inside `crates/wp-core/src/export.rs` (zero GUI, FreeType, or OS dependencies; pure integer arithmetic where `1 WPU = 6 centipt` and `1/50 pt = 2 centipt`, `LF`-only, `BTreeMap` ordering, zero timestamps or random IDs).

### Public API & Re-exports (`wp_core`)
- `ExportError`, `EmbeddedType1Font`, `PfbSegments`, `FontEmbedProvider`
- `FontEmbedMode` (`Base14`, `EmbedType1`)
- `PageSubset` (`parse`, `select_indices` — supports ranges like `"2-3"` and optional `reverse_order`)
- `ExportMetadata` (`title`, `author`, `subject`, `creator`), `ExportOptions`
- `parse_pfb_segments`, `pfb_to_pfa` (64 uppercase hex chars/line), `extract_pfb_font_name`
- Backward-compatible `export_postscript*` / `export_pdf*` wrappers alongside `export_postscript_with_options` / `export_pdf_with_options`
- `wp-render`: `pfb_bytes_cache` + `impl FontEmbedProvider for FontCatalog`, and `PageRenderer::export_postscript_with_options` / `export_pdf_with_options`.

### Parity & Encoding Details
- **Full 27-slot CP1252 WinAnsi parity:** Added the remaining 11 CP1252 glyph names (`florin`, `circumflex`, `perthousand`, `Scaron`, `guilsinglleft`, `Zcaron`, `tilde`, `scaron`, `guilsinglright`, `zcaron`, `Ydieresis`) plus `oe`/`OE` in `crates/wp-core/src/afm.rs`, and wired all 27 CP1252 slots in `char_to_winansi` / `winansi_to_unicode`.
- **PostScript `ISOLatin1Encoding` alignment:** `/WE_MakeWinAnsi` overrides slots `39 /quotesingle`, `45 /hyphen`, and `96 /grave` plus all 27 CP1252 slots so PostScript matches PDF `WinAnsiEncoding` with **0 differing pixels** across Ghostscript 100 DPI and 300 DPI rasters.
- **Type 1 Embedding:**
  - PostScript: `%%DocumentSuppliedResources: font ...`, `%%DocumentNeededResources`, `%%BeginResource: font ...` (PFA-converted stream), `%%EndResource`.
  - PDF 1.4: `/FontDescriptor` (integer centidegree `ItalicAngle`, `/Flags` `32 | (fixed ? 1 : 0) | (italic ? 64 : 0)`, `/StemV` `80 | 120`), `/FontFile` (`/Length1`, `/Length2`, `/Length3`), and chunked `/ToUnicode` CMap (`<= 100` entries per `beginbfchar` block).
- **Geometry, Colors & Vector Parity:**
  - Arbitrary RGB via `fmt_rgb_unit` in both PostScript (`setrgbcolor`) and PDF (`rg`/`RG`).
  - Stretched-space underline continuity via expanded `advance_wpu` in `finalize_line_into()` (`crates/wp-core/src/layout.rs`).
  - `merge_horizontal_rects` (2 WPU tolerance) and unconditional closed-path `/TF` fills across all vector rectangles (underlines, double underlines, strikeouts, reverse-video boxes, table rules).
  - Per-page orientation & media size: DSC `%%Orientation`, `%%PageBoundingBox`, `%%PageOrientation`, `<< /PageSize [W H] >> setpagedevice`, and per-page PDF `/MediaBox [0 0 W H]`.
  - Deterministic PDF `/PageLabels` (tracking `PageLayout::page_number_method` captured at page start) and deterministic `/Info` dictionary (omitting `/CreationDate` and `/ModDate`).

### CLI & Motif GUI Integration
- **`wp-cli`:** Added `--embed-fonts`, `--pages`, `--reverse`, `--title`, and `--author` flags to `export-ps` and `export-pdf`, matching optional fields on JSON `Command::ExportPs`/`ExportPdf`, plus JSON commands `insert_paper_size`, `insert_text_color`, `insert_font_face`, and `insert_font_size`.
- **`wp-gui`:** Added `&File -> Print / Export...` (`Ctrl+P` / `Cmd+P`), `&File -> Export PDF...`, `&File -> Export PostScript...`, `&Format -> Page Size...`, toolbar `Print` button, and Motif dialogs (`show_print_export_dialog`, `show_page_size_dialog`, `save_pdf_file_dialog`, `save_ps_file_dialog`).

---

## 4. Verification Results

### Synthetic Fixture: `tests/fixtures/phase5_m3_export_layout.wpd` (`4,437 B`)
- **WPD SHA-256:** `22664ec1bd7d1224fd98fc66caff6c88b3dedd5fee9d31625f0b71a41ae13aed`
- **3 pages:** Portrait (`8.5" x 11.0"`) → Landscape (`11.0" x 8.5"`) → Portrait (`8.5" x 11.0"`), Header A (`Page X of Y`), Footer A, Bottom Right page numbering (suppressed on Page 1), `18pt`/`14pt Helve-WP`, `12pt Roman-WP`, `10pt Courier-WP`, full-justified continuous underline & double underline across stretched spaces, all key attributes, 4 RGB colors (`#003399`, `#006633`, `#990033`, `#000000`), verified WP extended WinAnsi chars (`' ` — – “ ” ‘ ’ € ™ © ® • … « » £ ¥ ¢ § ¶ é ß`), 3×2 merged table, 2-column landscape newspaper layout, and tabbed metric table. *(Note: `†`, `‡`, `œ`, `Œ` are not mapped by `unicode_to_wp_extended_char` in `codes.rs`, so those 4 remain unit-tested in `export.rs` directly.)*

| Font Configuration | `base14.ps` SHA-256 | `base14.pdf` SHA-256 | `embed.ps` SHA-256 | `embed.pdf` SHA-256 | `subset.pdf` (`2-3 --reverse`) | Embedded Fonts |
| --- | --- | --- | --- | --- | --- | --- |
| **Corel WP 8.1** (`reference/wp81`) | `b2222b48fb7b04a26607e15cd4571b5c9ebe9a5b44b40749f94fc6e044e661d7` | `87af4c741d040c7d3f541803d851e817703ef9050298d6b2ad804ad5e638176a` | `ac37c5cc13d509b22890ac5b8eaf39d6ec5fb740369c465c744b110da5913596` | `3f6a34ad65f8238d8b792c874dac25f5df036c63af6dee1e31a5a9cb1d947614` | `a0070f929566416570c400029c93695c9302520b757c2e160201ef4db2ece87d` | 5 (`Courier-WP`, `Helve-WP-Bold`, `Roman-WP`, `Roman-WP-Bold`, `Roman-WP-Italic`) |
| **Full X11 Type1** (`/usr/share/fonts/X11/Type1`) | `47b8a5aa1fa62803b6a29bdb83009279bf7c58d191ff58f54148791501fc46cd` | `9a3630cc1171f4ca6028f4ad622bc68b6c5526bf1b311195611d1beefa311b1c` | `efd4b24cb03bac9fa901fd053dcd26046ea33b334bcbb910a9f2876ee852f98c` | `6d4c7901efe6e7a0cd0e7e2c226c058d6b3afd2a302176015ec3ae868ae69d3e` | `cbf1593c885f77789846deab2f85340db29b3f859297aca4e65d131597d16ae5` | 4 (`CharterBT-{Bold,Italic,Roman}`, `Courier10PitchBT-Roman`) |
| **CI 2-file Charter** (`c0648bt_.{pfb,afm}`) | `e44fb19b627c538f4c79bc60ac38e1ef99fe9cd9a3c09be9efa511f429d66a0f` | `b313350d65942c3b17a81b7f975be5c3ff5e8b362c285350c774b05afc3c1d9a` | `9c832435d092999944cfd172fe5d5fe4ccd64e1c79da2853fd18b873548fb2b0` | `04f827e47644cbe26743acfcbd4799058453808531fd0972d4ee94c061ad825c` | `d498125a069ae49afde802e6fd9ae2ca35230bd31801b7228103097fe897ba86` | 1 (`CharterBT-Roman`) |

- **Artifact sizes (Corel):** `base14.ps` `27,674 B`, `base14.pdf` `41,338 B`, `embed.ps` `378,093 B`, `embed.pdf` `239,493 B`, `subset.pdf` `99,720 B`.
- **Ghostscript `10.02.1` PS ↔ PDF raster parity (ALL 3 font configs):**
  - `base14_100`: `diff_px = [0, 0, 0]`, sizes `[[850, 1100], [1100, 850], [850, 1100]]`
  - `base14_300`: `diff_px = [0, 0, 0]`, sizes `[[2550, 3300], [3300, 2550], [2550, 3300]]`
  - `embed_100`: `diff_px = [0, 0, 0]`, sizes `[[850, 1100], [1100, 850], [850, 1100]]`
  - `embed_300`: `diff_px = [0, 0, 0]`, sizes `[[2550, 3300], [3300, 2550], [2550, 3300]]`
- **Poppler `24.02.0` checks (ALL 3 font configs):**
  - `pdfinfo`: `embed.pdf` = `[[612.0, 792.0], [792.0, 612.0], [612.0, 792.0]]` pts; `subset.pdf` = `[[612.0, 792.0], [792.0, 612.0]]` pts (Page 3 then Page 2 reversed); `/Title` and `/Author` verified; no `/CreationDate`.
  - `pdffonts`: all embedded fonts report `emb = yes`, `uni = yes`.
  - `pdftotext`: `missing_text = []` (including `€` via `/ToUnicode`).

### Live WP 8.1 Oracle & Cross-Open (`scripts/diff_phase5_m3.py --cross-open-check`)
- **Cross-open (`tests/fixtures/phase5_m3_export_layout.wpd`) — PASS:**
  - `p1_live.png`: `Page 1 of 3`, `Pg 1 Ln 1.35" Pos 1"`, `18pt Helve-WP` bold title, `12pt Roman-WP`, `10pt Courier-WP`, full-justified underlined spans, attributes, 4 RGB colors, WinAnsi glyphs, and 3×2 merged table — zero error dialogs or attribute leaks.
  - `p1_reveal.png`: clean body Reveal Codes (`[Open Style: InitialStyle]`, `[Header A: Every Page, ...]`, `[Font: Roman-WP][Font Size: 12pt]`, `[Font: Courier-WP][Font Size: 10pt]`, zero `[Hd Left Ind]` artifacts).
  - `p2_live.png`: `Pg 2 Ln 1.35" Pos 1"`, toolbar `Helve-WP | 14`, `Page 2 of 3`, Landscape `11.0" x 8.5"` with 2-column newspaper layout and tabbed metric table.
  - `p3_live.png`: `Pg 3 Ln 1.35" Pos 1"`, toolbar `Helve-WP | 14`, `Page 3 of 3`, restored Portrait `8.5" x 11.0"` with persistent Header A / Footer A.
- **Ghostscript 100 DPI embedded PDF vs live `xwp` Page 1 (`f1_1px`):**
  - `phase2_gate.wpd`: **`0.9335`** (`prec = 0.9271`, `rec = 0.9400`, `10/10` bands matched, `dy = -0.07 .. +1.18 px`).
  - `phase5_multipage.wpd`: **`0.9905`** (`prec = 0.9864`, `rec = 0.9947`, `24/24` bands matched, `dy = -0.39 .. +0.93 px`).
  - `phase5_m3_export_layout.wpd`: **`0.7100`** (`prec = 0.6562`, `rec = 0.7735`, `11/11` bands matched; `dy = -0.02 px` on Header A, `+0.19 px` on `18pt Helve-WP`, `+3.97 px` on `10pt Courier-WP` band 3 propagating `+1.73..+2.99 px` to body lines 4–9 and `+1.11 px` on the table; additionally PDF renders `Reverse` as a solid black box with white text whereas `xwp`'s X11 screen driver displays uninverted black-on-white text).
  - `phase5_m2_tables_cols_styles.wpd`: `0.4183` — **pre-existing M2 layout delta (not modified here):** band measurement confirms `Heading 1` (`dy = +1.18 px`) and `Inline important` (`dy = -0.02 px`) align, while the table top sits `19 px` (`1` line height) higher in `wordexact` than live `xwp` because `xwp` adds an extra blank line spacer between `CalloutPara` and `[Tbl Def]`.

### Corpus Stress Test & Regressions
- **49-file filtered corpus (`wp60` 6 + `wp61_81_bare` 43) with `target/release/wp-cli --embed-fonts`:**
  - `49/49` exported to both `.ps` and `.pdf`, `pdfinfo_ok = 49/49`, **`total_pages = 1310`**, **`failures = 0`**.
  - Earlier in the same M3 export engine, `11/11` diverse multi-page documents (`67` pages total) verified at **`0` diff px** in Ghostscript 100 DPI PS↔PDF comparison (`050194.wp` 4p, `145272.wp` 5p, `216361.wp` 8p, `658431.wp` 8p, `485739.wp` 8p, `TOPOPREC.WPD` 7p, `233401.wp` 7p, `664903.wp` 6p, `503941.wp` 5p, `521383.wp` 5p, `552268.wp` 4p).
- **Workspace & regressions:**
  - `cargo test --workspace`: **61/61 passed, 0 warnings** (`wp-cli` 7, `wp-core` 31 + 7 `wpd_roundtrip`, `wp-gui` 9, `wp-render` 7).
  - `diff_phase4_replay.py --wp-cli-only`: `6/6` PASS.
  - `diff_phase5_multipage.py --wp-cli-only`: PASS.
  - `diff_phase5_m2.py --wp-cli-only`: PASS.
  - `test_phase3_gui_xvfb.py`: `diff_pixels = 0`, ALL PASSED.
  - `test_wpd_corpus.py`: `wp60` `6/6`, `wp61_81_bare` `43/43`, `0` fail, `0` panic.
- **Cross-platform CI (`.github/workflows/ci.yml`):** Verified green on GitHub Actions run [`52642469316`](https://github.com/skgsara/wordexact/actions/runs/52642469316) (`a9524be`): **52/52 `[MATCH]`**, `0` `[MISMATCH]` bit-for-bit across `ubuntu-latest` and `windows-latest` (5 Phase 3 + 29 Phase 4 + 6 Phase 5 M1 + 6 Phase 5 M2 + 6 Phase 5 M3 digests).
