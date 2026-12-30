# Phase 9 Milestone 2 — Long-Document & Legal/Academic Tools

Clean-room specification and live WP 8.1 (`xwp`) verification notes for Phase 9 Milestone 2: Footnotes & Endnotes (with Endnote Placement), Watermarks A/B, Comments, Bookmarks & QuickMark, Hyperlinks, Outlining / Bullets & Numbering / Counters, Generated Lists (TOC, Index, Table of Authorities, Cross-References), Master/Subdocuments, and Document Compare.

## 1. Empirically Verified WP 8.1 Wire Formats

Verified directly against native `xwp` probe captures (`p_wmk2.wpd`, `p_ftn2.wpd`, `p_bmk.wpd`) and live cross-open checks in `Xvfb`:

| Feature | Group / Subgroup | Framing / Prefix Packet | Notes |
|---|---|---|---|
| **Footnote On / Off** | `0xD7 0x00` / `0xD7 0x01` | `18 B` (`83 01 <pid_le> 00×7`) → `0x08` subdoc | Paired wrapper around inline ref; off closes note |
| **Endnote On / Off** | `0xD7 0x02` / `0xD7 0x03` | `13 B` (`83 01 <pid_le> 00 00`) → `0x08` subdoc | Paired wrapper around inline ref |
| **Inline Note Number** | `0xDA 0x0E`/`0x0F` (FN), `0x10`/`0x11` (EN) | `InlineNumberKind::{FootnoteNumber, EndnoteNumber}` | Displayed superscript/inline ref inside note wrapper |
| **Endnote Placement** | `0xD3 0x14` / `0xD3 0x15` | `22 B` (restart flag `body[4]`) + `14 B` | Flushes pending endnotes at marker |
| **Watermark A / B** | `0xD6 0x04` / `0xD6 0x05` | `21 B` framing → `0x08` subdoc (`0` = discontinue) | `HeaderFooterOccurrence` (`Every`/`Odd`/`Even`) |
| **Text Shading** | `0xD4 0x19` | Shading percentage byte | `25%` default → RGB `[191, 191, 191]` |
| **Page Suppress Mask** | `0xD1 0x08` (`Suppress`) | `SUPPRESS_WATERMARK_A = 0x40` (64), `SUPPRESS_WATERMARK_B = 0x80` (128) | Empirically verified on Page 2 (`p_wmk2.wpd`) |
| **Comment** | `0xD4 0x1D` | `27 B` → Packet `0x1B` (`flags=0x01`, `[01 00 <pid_le> 00]`) → `0x08` subdoc | Excluded from PDF body text / `pdftotext` |
| **Bookmark / QuickMark** | `0xD4 0x25` | `13 B` → Packet `0x09` (`0x08` point, `0x48` QuickMark, `0x88`/`0xC8` paired start/end) | Selected bookmarks wrap range |
| **Note Set Number / Method** | `0xD8 0x03`/`0x04`, `0xD9 0x03`/`0x04` | Same family as page/chapter numbering | Resets/formats footnote & endnote sequences |

## 2. Opcode Collision Discovery & Clean-Room Subgroup Remap

During live WP 8.1 cross-open of `phase9_m2_longdoc.wpd`, `xwp` initially rendered a blank solid-gray canvas with zero dialogs or stderr warnings. Bisecting isolated sections of the fixture traced the failure solely to a clean-room **`0xDC 0x11`** opcode colliding with real WP 6–8 `Decrement Counter` (which expects `flags & 0x80`).

A corpus scan across `wp60` + `wp61_81_bare` confirmed additional real-world WP 6–8 opcodes in `0xDB`/`0xDC`:
- `0xDB 0x03` (`Increment Footnote`, 5 hits)
- `0xDC 0x02` (`Decrement Secondary Page`, 2 hits)
- `0xE1 0x00`/`0x01` and `0xD4 0x54`

All clean-room Phase 9 M2 extensions were remapped to collision-free subgroup ranges in [`crates/wp-core/src/codes.rs`](../../crates/wp-core/src/codes.rs) (keeping `0xD4 0x60` FootnoteOptions and `0xDB 0x40`/`0x41` Hyperlink unchanged):

| Subgroup Range | Purpose |
|---|---|
| `0xD4 0x60` | Footnote/Endnote options (separator rule length, spacing, numbering restart) |
| `0xDB 0x40` / `0xDB 0x41` | Hyperlink Begin (`HyperlinkDef`: external URI or `#bookmark`, `is_button`) / End |
| `0xDB 0x50` / `0xDB 0x51` | Mark Table of Contents Begin (`level 1..=5`) / End |
| `0xDB 0x52` | Mark Index (`heading`, `subheading`) |
| `0xDB 0x53` / `0xDB 0x54` | Mark Table of Authorities Full (`section 1..=16`, `short_form`, `subdoc_pid`) / Short |
| `0xDB 0x58` | Cross-Reference Target (`name`) |
| `0xDB 0x59` / `0xDB 0x5A` | Cross-Reference Begin (`CrossRefKind`, `target`) / End |
| `0xDB 0x60` / `0xDB 0x61` / `0xDB 0x62` | Define TOC (`DefToc`), Define Index (`TocPageFormat`), Define TOA (`DefToa`) |
| `0xDB 0x68` / `0xDB 0x69` | Generated Text Begin / End (`[Gen Txt]`) |
| `0xDB 0x70` / `0xDB 0x71` / `0xDB 0x72` | Subdocument Link, Expanded Begin, Expanded End |
| `0xDC 0x50` | Outline Define (`0x31` Outline Style packet PID + `OutlinePreset`) |
| `0xDC 0x51` / `0xDC 0x52` | Outline / Bullet Item On (`level 1..=8`, `is_bullet`) / Off |
| `0xDC 0x53` | Counter Define (`0x11` Counters Data packet PID + levels) |
| `0xDC 0x54` / `0xDC 0x55` | Counter Action (`name`, `level`, `CounterAction`) / Counter Display End |

## 3. Live WP 8.1 Cross-Open Quirks

Opening `tests/fixtures/phase9_m2_longdoc.wpd` in live `xwp` (`diff_phase9_m2.py --live-oracle`) confirmed:
1. **Clean fallback on unknown clean-room subgroups:** `xwp` cleanly skips `0xDB 0x50..=0x72` and `0xDC 0x50..=0x55` with zero crashes, dialogs, or blank-canvas stalls (`p1_ink_px = 4500`).
2. **Note reference double-digit rendering (`¹¹`):** Because `0xD7` wraps an inline `0xDA` number token alongside cached text `'1'`, live `xwp` displays `Footnote ref¹¹ and endnote ref¹¹`, confirming both the `0xD7` framing and `0xDA 0x0E/0x10` inline tokens are recognized natively.
3. **Cached counter text (`1.Figure 0.0`):** For unknown `0xDC 0x54` counter actions, `xwp` preserves and renders the cached fallback string (`'0'`), matching our expected graceful degradation.

## 4. Engine Architecture (`wp-core`, `wp-render`, `wp-gui`, `wp-cli`)

### 4.1 Core Modules (`crates/wp-core/src/`)
- **[`outline.rs`](../../crates/wp-core/src/outline.rs):** 7 built-in `OutlinePreset` styles (`Paragraph`, `Outline`, `Legal`, `Legal2`, `Numbers`, `Bullets`, `Headings`), 8-level bullet glyphs (`•`, `◦`, `▪`, `–`), `format_outline_marker()`, `advance_outline_counts()`, `CounterValue` (incrementing a level resets deeper child levels to `0`), and `CounterAction`.
- **[`generate.rs`](../../crates/wp-core/src/generate.rs):**
  - `collapse_page_ranges()` (e.g., `2,3,4` → `"2-4"`).
  - `generate_document()`: idempotent fixed-point generator producing TOC, Index (with range collapsing), Table of Authorities (supporting `use_passim` when a citation spans many pages), and Cross-References (`Page`, `Chapter`, `Volume`, `Footnote`, `Endnote`, `Paragraph`, `Counter`).
  - `expand_master_document()` / `condense_master_document()`: resolves relative subdocument links, remaps prefix packet PIDs cleanly without collision, guards against include cycles, and wraps expanded content in `0xDB 0x71`/`0x72`.
- **[`compare.rs`](../../crates/wp-core/src/compare.rs):** LCS/Myers diff across Word, Phrase, Sentence, and Paragraph granularities; emits `[Redln]`/`[Stkout]` markings and moved-text banners; `remove_compare_markings()` implements Accept, Delete Strikeout Only, and Reject.
- **[`layout.rs`](../../crates/wp-core/src/layout.rs):**
  - Fixed a page-level chrome hoist bug by removing the `if lines.is_empty() && current.is_empty()` bypass so leading non-printing tokens (Bookmark, Comment) placed before a Watermark still trigger `compute_page_chrome` retry.
  - Fixed trailing endnote continuation pages emitting a spurious blank body line (`ended_after_block = true`).
  - Added footnote separator rules, bottom-anchored footnote layout, Endnote Placement flushing, watermark shading (`25%` default), comment anchors, outline/bullet/counter expansion, and hyperlink hit-test spans.
- **[`export.rs`](../../crates/wp-core/src/export.rs):** Renders watermark underlays, footnote rules/bodies, endnote bodies, raised button hyperlink bevels, and PDF 1.4 `/Annots` (`/Link` with `/URI` for external links and `/Dest` for internal `#bookmark` jumps). Comments are excluded from exported document body text (`pdftotext` check passes).

### 4.2 Pure-Integer Renderer (`crates/wp-render/src/renderer.rs`)
- Preserves **0 floats** (`f32`/`f64`) across `crates/wp-render/src/`.
- Added `RenderConfig::show_comments` (default `true`, leaving `DisplayPrefs` unchanged), `RenderedView::hyperlink_at_px` / `comment_at_px`, and shared `comment_bubble_rect`.
- Z-ordered M2 paint layers: watermark underlay → body/rules/footnotes/endnotes → `20×14 px` `#FFFFC8` left-margin comment bubbles → `1 px` raised Motif bevels on `is_button` hyperlinks.
- Reveal Codes skips off/end tokens cleanly and displays pointed paired chips (`Hyperlink`, `Gen Txt`, `Subdoc`, `Bookmark:<name>`).

### 4.3 Motif GUI & CLI (`crates/wp-gui`, `crates/wp-cli`)
- **`wp-gui`:** `Cursor::Hand` hover over hyperlinks, `Ctrl+Click` `FollowHyperlink`, click `EditCommentAt`, `DocumentSession::show_comments` toggle, undoable M2 mutators, bookmark selector inside `show_go_to_dialog`, 10 Motif modal dialogs, and menu wiring under `&File/&Document`, `&View`, `&Insert`, and `&Tools` preserving all existing shortcuts.
- **`wp-cli`:** 41 M2 JSON commands (plus `SetRenderConfig::show_comments`), optional non-empty M2 fields in `layout_json()` (backwards-compatible), and standalone `generate` / `compare` CLI subcommands.
- **Windows CI UTF-8 fix:** Added explicit `encoding="utf-8"` on `text=True` subprocess calls in `scripts/{diff_phase4_replay.py,diff_phase5_m3.py,diff_phase9_m1.py,diff_phase9_m2.py,run_ci_parity.py}` to avoid `cp1252` decode failures on Windows runners.

## 5. Verification Results

| Check | Result |
|---|---|
| `cargo test --workspace` (debug) | **95/95** passed (`wp-cli` 10, `wp-core` 48 + 7 roundtrip, `wp-gui` 17, `wp-render` 13), **0 warnings** |
| `cargo test --workspace --release` | **95/95** passed, **0 warnings** |
| Zero-float audit (`rg '\bf32\b|\bf64\b' crates/wp-render/src/`) | **0 matches** (`RELEASE_TESTS_AND_ZERO_FLOATS_OK`) |
| `cargo build --release -p wp-gui --features no-pango` | `4.2 MiB`, `FT_COUNT=0`, `25` shared libs, zero Pango/Cairo/HarfBuzz/GLib/Pixman |
| Offline diff suites (`target/release/wp-cli`, `/usr/share/fonts/X11/Type1`) | All **7/7 `[PASS]`**: `diff_phase4_replay`, `diff_phase5_multipage`, `diff_phase5_m2`, `diff_phase5_m3` (`[0,0,0]` GS 100/300 DPI, `missing_text=[]`), `diff_phase5_m4`, `diff_phase9_m1`, `diff_phase9_m2` |
| Local CI parity (`run_ci_parity.py` ×2 + `verify_ci_parity.py`, staged 2-file Charter fonts, FreeType `2.13.2`, incl. `no_pango_gui_smoke`) | **70/70 `[MATCH]`** bit-for-bit (`run1` vs `run2`) |
| Zero-regression check vs M1 baseline (`52745921173`, `parity-linux-x86_64.json`) | **65/65 `[MATCH]`**, `0` mismatches (all 64 prior parity digests + `no_pango_gui_smoke` unchanged) |
| `tests/fixtures/phase9_m2_longdoc.wpd` (`2,922 B`, `ba577e878285...`) + `phase9_m2_subdoc.wpd` (`867 B`) | **12/12 checks PASS**: canonical round-trip, idempotent 2-pass generate (TOC/Index `2-4`/TOA `passim`/XRef), watermark Page 1 present & Page 2 suppressed, footnote rule/body, master expand/condense, compare accept/reject, PDF `/Annots` (`/URI` & `/Dest`), comment exclusion from `pdftotext`, deterministic PS (`15,589 B`) / PDF (`22,945 B`), **7-page `[0,0,0,0,0,0,0]`** Ghostscript PS↔PDF parity (`13,517` dark px each) |
| Live WP 8.1 cross-open (`diff_phase9_m2.py --live-oracle`) | **PASS** (`p1_ink_px = 4500`, clean canvas, left-margin comment bubble, `DRAFT` watermark, all lines legible; see §3 quirks) |
| GUI `Xvfb` regression suites | `test_phase3_gui_xvfb.py` (`diff_pixels=0`), `test_phase6_gui_xvfb.py` (5/5, `diff_px=0`, `p1->p2=63490 px`), `test_phase7_mdi_xvfb.py` release (5/5), `diff_phase9_m1.py --gui-xvfb` (`draft` `6278e395e85b`, `ctrl_w diff_px=117352`), `diff_phase9_m2.py --gui-xvfb` (`smoke` `f9c61e5d4429...`, clean `Ctrl+Q` `rc=0`) — **all PASS** |
| Corpus stress tests (`corpus-v1`) | `wp60` **6/6**, `wp61_81_bare` **43/43**, `0` failures, `0` panics, `286/286` pre-WP6 rejected; **49/49** `--embed-fonts` PDF export (`1,415` pages, `0` failures) |
